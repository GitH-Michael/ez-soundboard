//! The Windows side of the virtual mic: a cpal (WASAPI) output stream on "CABLE Input"
//! that plays the [`CableFeed`], and an input stream on the default recording device that
//! feeds its real mic. The streams live on a thread of their own until it is dropped. That
//! thread also makes the cable's recording end Windows' default mic and puts the old one
//! back ([`CableDefault`]), and picks up a cable Windows lists only after the start.

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use super::cable::{
    cable_mic, choose_real_mic, find_cable, needs_tidy, real_mic_path, remember_mic,
    remembered_mic, CableFeed, RealMic,
};
use super::cable_default::{device_changed, wait_for_cable, CableDefault, Change, Listed};
use super::device_watch::DeviceWatch;
use super::endpoints::Endpoints;
use super::{DefaultMic, MicStatus, SharedMicStatus};
use crate::mic_tap::MicTap;
use crate::mixer::{Waker, CHANNELS};
use crate::output::{write_frames, OutputError};

/// Most frames the feed fills at once; a bigger device buffer is filled in several goes.
const MAX_FRAMES: usize = 4096;

/// What the cable thread is told.
enum Msg {
    /// Take (true) or give back (false) the default mic: the setting switched.
    Take(bool),
    /// Windows added an audio device or changed one's state: the cable may be listed now.
    Devices,
    /// The handle goes (quit).
    Quit,
}

/// The streams' thread; dropping it gives the default mic back and stops them.
pub(super) struct Handle {
    tx: mpsc::Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    /// Opens the streams and sets `status`: not live and `cable_missing` when VB-CABLE
    /// isn't installed (no error: the panels explain it). Then the cable's recording end
    /// becomes Windows' default mic if `default.take`, or a default a crashed run left
    /// replaced comes back.
    pub(super) fn spawn(
        tap: MicTap,
        status: SharedMicStatus,
        waker: Waker,
        default: DefaultMic,
    ) -> Result<Handle, OutputError> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let shared = status.clone();
        let wake = waker.clone();
        let watch_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("ez-soundboard cable".into())
            .spawn(move || {
                // Built on the thread: the streams and Windows' devices stay on it.
                let cable = Cable {
                    // Beside the state file, a small file remembers the last real mic,
                    // for runs where the default is the cable.
                    remember: default.state.as_deref().map(real_mic_path),
                    tap,
                    shared,
                    wake,
                    default,
                    streams: Vec::new(),
                    keeper: None,
                };
                cable.run(ready_tx, rx, watch_tx)
            })
            .map_err(|e| OutputError::new(format!("can't start the virtual mic: {e}")))?;
        let new = ready_rx
            .recv()
            .map_err(|_| OutputError::new("the virtual mic stopped at start"))??;
        *status.lock().unwrap_or_else(|e| e.into_inner()) = new;
        waker();
        Ok(Handle {
            tx,
            thread: Some(thread),
        })
    }

    /// Takes (true) or gives back (false) Windows' default mic, on the thread.
    pub(super) fn set_default(&self, take: bool) {
        let _ = self.tx.send(Msg::Take(take));
    }
}

/// The cable thread's own state.
struct Cable {
    tap: MicTap,
    remember: Option<PathBuf>,
    shared: SharedMicStatus,
    wake: Waker,
    /// The state file and the setting at start (`take` follows [`Msg::Take`] after).
    default: DefaultMic,
    /// The running streams; empty while the cable is missing.
    streams: Vec<cpal::Stream>,
    keeper: Option<DefaultKeeper>,
}

impl Cable {
    fn run(
        mut self,
        ready: mpsc::Sender<Result<MicStatus, OutputError>>,
        rx: mpsc::Receiver<Msg>,
        watch_tx: mpsc::Sender<Msg>,
    ) {
        let mut new = match open(self.tap.clone(), self.remember.as_deref()) {
            Ok((streams, new)) => {
                self.streams = streams;
                new
            }
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let missing = new.cable_missing;
        // Before the start is answered, so no device change is missed. Only Windows'
        // callbacks wake the thread; nothing runs while no device changes.
        // For the app's whole life: a cable that comes late, goes, or comes back.
        let _watch = DeviceWatch::start(move || {
            let _ = watch_tx.send(Msg::Devices);
        })
        .map_err(|e| {
            eprintln!("ez-soundboard: a cable added or removed later needs a restart: {e}")
        })
        .ok();
        if !missing {
            self.keeper = DefaultKeeper::open(self.default.state.clone());
            if let Some(k) = &mut self.keeper {
                new.default = k.apply(self.default.take);
            }
        }
        let _ = ready.send(Ok(new));
        // After the start is answered: the wait for a late cable holds nothing up.
        let mut quit = false;
        if missing {
            quit = self.wait(&rx);
        }
        while !quit {
            match rx.recv() {
                Ok(Msg::Take(take)) => self.set_take(take),
                Ok(Msg::Devices) => self.devices_changed(),
                Ok(Msg::Quit) | Err(_) => quit = true,
            }
        }
        if let Some(k) = &mut self.keeper {
            k.apply(false);
        }
    }

    /// Windows added, removed or changed a device: the cable may have come, gone or
    /// come back ([`device_changed`]).
    fn devices_changed(&mut self) {
        let state = self.default.state.clone();
        match device_changed(
            !self.streams.is_empty(),
            self.keeper.is_some(),
            self.default.take,
            cable_ends,
            || self.open_streams(),
            || DefaultKeeper::parts(state),
        ) {
            Change::Nothing => {}
            Change::Back(endpoints, keeper, now) => self.attach(Some((endpoints, keeper, now))),
            Change::Gone => {
                // Dropped without giving the default back: Windows already picked another,
                // and the saved mic stays for when the cable returns.
                self.keeper = None;
                self.streams.clear();
                *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = MicStatus {
                    cable_missing: true,
                    ..MicStatus::default()
                };
                (self.wake)();
            }
        }
    }

    /// The start-up wait for a missing cable ([`wait_for_cable`]); true: quit came.
    fn wait(&mut self, rx: &mpsc::Receiver<Msg>) -> bool {
        let mut take = self.default.take;
        let mut quit = false;
        let state = self.default.state.clone();
        let late = wait_for_cable(
            state.as_deref(),
            self.default.take,
            cable_listed,
            || pause(rx, &mut take, &mut quit),
            // The streams first: a default with nothing playing into it would silence the
            // user in a call.
            || {
                self.open_streams()
                    .then(|| DefaultKeeper::parts(state.clone()))
                    .flatten()
            },
        );
        self.attach(late);
        // The setting switched during the wait: it holds now.
        if take != self.default.take {
            self.set_take(take);
        }
        quit
    }

    /// Opens the streams on a cable that showed up and updates the panel. False: they
    /// didn't open (the cable stays missing; a later device change tries again).
    fn open_streams(&mut self) -> bool {
        let (streams, status) = match open(self.tap.clone(), self.remember.as_deref()) {
            Ok(opened) if !opened.1.cable_missing => opened,
            Ok(_) => return false,
            Err(e) => {
                eprintln!("ez-soundboard: the late VB-CABLE: {e}");
                return false;
            }
        };
        self.streams = streams;
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = status;
        (self.wake)();
        true
    }

    /// Keeps the late cable's devices and keeper, and shows whether it is the default.
    fn attach(&mut self, late: Option<(Endpoints, CableDefault, bool)>) {
        if let Some((endpoints, keeper, now)) = late {
            self.keeper = Some(DefaultKeeper { endpoints, keeper });
            self.show_default(now);
        }
    }

    /// The setting switched in Settings.
    fn set_take(&mut self, take: bool) {
        self.default.take = take;
        if let Some(k) = &mut self.keeper {
            let now = k.apply(take);
            self.show_default(now);
        }
    }

    fn show_default(&self, now: bool) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .default = now;
        (self.wake)();
    }
}

/// One pause of the start-up wait: a second, whatever else comes meanwhile. A switched
/// setting goes into `take`. False: quit came (it also sets `quit`).
fn pause(rx: &mpsc::Receiver<Msg>, take: &mut bool, quit: &mut bool) -> bool {
    let end = Instant::now() + Duration::from_secs(1);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Msg::Take(t)) => *take = t,
            Ok(Msg::Devices) => {}
            Ok(Msg::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                *quit = true;
                return false;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => return true,
        }
    }
}

/// The cable's [`CableDefault`] with Windows' endpoints, both on the cable thread.
struct DefaultKeeper {
    endpoints: Endpoints,
    keeper: CableDefault,
}

impl DefaultKeeper {
    /// `None` when Windows' devices can't be reached or the cable's recording end isn't
    /// there (the default is then left alone).
    fn open(state: Option<std::path::PathBuf>) -> Option<DefaultKeeper> {
        let (endpoints, keeper) = DefaultKeeper::parts(state)?;
        Some(DefaultKeeper { endpoints, keeper })
    }

    /// Windows' endpoints and the keeper for the cable's recording end, as [`Self::open`].
    fn parts(state: Option<std::path::PathBuf>) -> Option<(Endpoints, CableDefault)> {
        let endpoints = Endpoints::open()
            .map_err(|e| eprintln!("ez-soundboard: the default microphone stays: {e}"))
            .ok()?;
        let list = endpoints
            .list()
            .map_err(|e| eprintln!("ez-soundboard: the default microphone stays: {e}"))
            .ok()?;
        let cable = cable_mic(&list)?.to_string();
        Some((endpoints, CableDefault::new(state, cable)))
    }

    /// Takes the default (`true`) or gives it back; whether the cable holds it now.
    fn apply(&mut self, take: bool) -> bool {
        if take {
            self.keeper.take(&mut self.endpoints)
        } else {
            self.keeper.give_back(&mut self.endpoints);
            false
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Explicit, as the device watch holds a sender of its own.
        let _ = self.tx.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Whether Windows lists VB-CABLE's playback end now.
fn cable_listed() -> bool {
    matches!(cable_output(&cpal::default_host()), Ok((Some(_), _)))
}

/// What Windows lists of the cable now, both ends; `None`: the listing failed (not a
/// removal: the next device change looks again).
fn cable_ends() -> Option<Listed> {
    let (playback, _) = cable_output(&cpal::default_host())
        .map_err(|e| eprintln!("ez-soundboard: {e}"))
        .ok()?;
    let list = Endpoints::open()
        .and_then(|endpoints| endpoints.list())
        .map_err(|e| eprintln!("ez-soundboard: can't list the audio devices: {e}"))
        .ok()?;
    Some(Listed {
        playback: playback.is_some(),
        recording: cable_mic(&list).is_some(),
    })
}

/// VB-CABLE's playback end (`None` when Windows doesn't list it) and the names of all
/// the outputs.
fn cable_output(host: &cpal::Host) -> Result<(Option<cpal::Device>, Vec<String>), OutputError> {
    let outputs: Vec<cpal::Device> = host
        .output_devices()
        .map_err(|e| OutputError::new(format!("can't list the audio outputs: {e}")))?
        .collect();
    let names: Vec<String> = outputs.iter().map(|d| d.to_string()).collect();
    let cable = find_cable(&names)
        .and_then(|cable_name| outputs.into_iter().find(|d| d.to_string() == cable_name));
    Ok((cable, names))
}

/// The running streams (none when the cable is missing) and the status they make.
fn open(
    tap: MicTap,
    remember: Option<&std::path::Path>,
) -> Result<(Vec<cpal::Stream>, MicStatus), OutputError> {
    let host = cpal::default_host();
    let (cable, names) = cable_output(&host)?;
    let Some(cable) = cable else {
        return Ok((
            Vec::new(),
            MicStatus {
                cable_missing: true,
                ..MicStatus::default()
            },
        ));
    };
    let supported = cable
        .default_output_config()
        .map_err(|e| OutputError::new(format!("VB-CABLE can't be used: {e}")))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let feed = CableFeed::new(tap, config.sample_rate);

    let mut streams = Vec::new();
    let mut real_mic = None;
    // When Windows' default recording device is the cable itself (the usual VB-CABLE
    // setup), another real mic is captured: the last one used, else the first one there.
    let inputs: Vec<cpal::Device> = host
        .input_devices()
        .map(|d| d.collect())
        .unwrap_or_default();
    let input_names: Vec<String> = inputs.iter().map(|d| d.to_string()).collect();
    let cable_untidy = needs_tidy(&names) || needs_tidy(&input_names);
    let default_name = host.default_input_device().map(|d| d.to_string());
    let last = remember.and_then(remembered_mic);
    let chosen = choose_real_mic(default_name.as_deref(), &input_names, last.as_deref());
    let input = chosen.and_then(|name| inputs.into_iter().find(|d| d.to_string() == name));
    if let Some(device) = input {
        match capture(&device, &feed) {
            Ok(stream) => {
                let name = device.to_string();
                if let Some(path) = remember.filter(|_| last.as_deref() != Some(&name)) {
                    if let Err(e) = remember_mic(path, &name) {
                        eprintln!("ez-soundboard: can't remember the real mic: {e}");
                    }
                }
                real_mic = Some(name);
                streams.push(stream);
            }
            Err(e) => eprintln!("ez-soundboard: the real mic: {e}"),
        }
    }

    let stream = match format {
        SampleFormat::F32 => play::<f32>(&cable, config, feed),
        SampleFormat::I16 => play::<i16>(&cable, config, feed),
        SampleFormat::I32 => play::<i32>(&cable, config, feed),
        SampleFormat::U16 => play::<u16>(&cable, config, feed),
        other => Err(OutputError::new(format!(
            "VB-CABLE's sample format {other} is not supported"
        ))),
    }?;
    streams.push(stream);
    for s in &streams {
        s.play()
            .map_err(|e| OutputError::new(format!("the virtual mic didn't start: {e}")))?;
    }
    let status = MicStatus {
        live: true,
        real_mic,
        cable_untidy,
        ..MicStatus::default()
    };
    Ok((streams, status))
}

fn play<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut feed: CableFeed,
) -> Result<cpal::Stream, OutputError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut stereo = vec![0.0f32; MAX_FRAMES * CHANNELS];
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                for out in data.chunks_mut(MAX_FRAMES * channels) {
                    let frames = out.len() / channels;
                    let s = &mut stereo[..frames * CHANNELS];
                    feed.fill(s);
                    write_frames(out, channels, s);
                }
            },
            |e| eprintln!("ez-soundboard: VB-CABLE: {e}"),
            None,
        )
        .map_err(|e| OutputError::new(format!("VB-CABLE can't be opened: {e}")))
}

/// The input stream that pushes the real mic into `feed`.
fn capture(device: &cpal::Device, feed: &CableFeed) -> Result<cpal::Stream, OutputError> {
    let supported = device
        .default_input_config()
        .map_err(|e| OutputError::new(e.to_string()))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let real = feed.real_mic(config.sample_rate, usize::from(config.channels));
    match format {
        SampleFormat::F32 => record::<f32>(device, config, real),
        SampleFormat::I16 => record::<i16>(device, config, real),
        SampleFormat::I32 => record::<i32>(device, config, real),
        SampleFormat::U16 => record::<u16>(device, config, real),
        other => Err(OutputError::new(format!(
            "sample format {other} is not supported"
        ))),
    }
}

fn record<T>(
    device: &cpal::Device,
    config: StreamConfig,
    real: RealMic,
) -> Result<cpal::Stream, OutputError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut buf = Vec::new();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                buf.clear();
                buf.extend(data.iter().map(|s| s.to_sample::<f32>()));
                real.push(&buf);
            },
            |e| eprintln!("ez-soundboard: the real mic: {e}"),
            None,
        )
        .map_err(|e| OutputError::new(e.to_string()))
}
