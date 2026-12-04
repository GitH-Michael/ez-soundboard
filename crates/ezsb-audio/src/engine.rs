//! The engine: what the window talks to. It decodes (or takes from the cache), hands sounds
//! to the mixer and opens the output on the first play; the output closes again once the
//! mixer has been idle for a moment, so nothing runs while nothing plays.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::cache::ClipCache;
use crate::decode::{DecodeError, Decoder};
use crate::mic_tap::MicTap;
use crate::mixer::{Command, Event, Gains, Mixer, MixerLink, Source, VoiceId, Waker};
use crate::output::{Output, OutputError, Running};

/// Clips this long or shorter are decoded once and kept in memory; longer files stream.
pub const CACHE_MAX_SECONDS: f64 = 10.0;

/// Default cap of the clip cache, in bytes of decoded samples.
pub const DEFAULT_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Why a sound did not play.
#[derive(Debug)]
pub enum PlayError {
    /// The file can't be read or decoded: the sound is unplayable.
    Decode(DecodeError),
    /// The output device could not be opened: no sound plays until it can.
    Output(OutputError),
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlayError::Decode(e) => write!(f, "{e}"),
            PlayError::Output(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PlayError {}

struct Open {
    link: MixerLink,
    rate: u32,
    _running: Box<dyn Running>,
}

/// Plays sounds on one output.
pub struct Engine {
    output: Box<dyn Output>,
    open: Option<Open>,
    playing: Vec<(VoiceId, PathBuf)>,
    cache: ClipCache,
    next_id: VoiceId,
    waker: Option<Waker>,
    /// Kept here, since each open makes a fresh mixer.
    gains: Gains,
    overlap: bool,
    device: Option<String>,
    /// The rate the output last ran at on this device (`None`: not opened on it yet).
    last_rate: Option<u32>,
    mic_tap: Option<MicTap>,
    mute_voice: bool,
    /// The output stays open while idle, so the next sound starts without opening it.
    keep_open: bool,
}

impl Engine {
    /// An engine playing on `output`, both buses at full volume, sounds overlapping, on
    /// the default device. Nothing is opened until the first play.
    pub fn new(output: Box<dyn Output>) -> Engine {
        Engine {
            output,
            open: None,
            playing: Vec::new(),
            cache: ClipCache::new(DEFAULT_CACHE_BYTES),
            next_id: 1,
            waker: None,
            gains: Gains::default(),
            overlap: true,
            device: None,
            last_rate: None,
            mic_tap: None,
            mute_voice: false,
            keep_open: false,
        }
    }

    /// Sets how loud each bus plays (1.0: as recorded, 0.0: silent). Takes effect within a
    /// buffer, and stays when the output re-opens.
    pub fn set_gains(&mut self, gains: Gains) {
        self.gains = gains;
        self.send(Command::SetGains(gains));
    }

    /// How loud each bus plays.
    pub fn gains(&self) -> Gains {
        self.gains
    }

    /// Whether a new sound plays alongside the ones playing (true) or stops them (false).
    pub fn set_overlap(&mut self, overlap: bool) {
        self.overlap = overlap;
    }

    /// Whether sounds overlap.
    pub fn overlap(&self) -> bool {
        self.overlap
    }

    /// The output's devices to choose from, looked up now (see [`Output::devices`]).
    pub fn output_devices(&self) -> Vec<String> {
        self.output.devices()
    }

    /// Moves playback to the device called `name` (`None`: the system's default). What
    /// plays stops; the next sound opens the chosen device.
    pub fn set_output_device(&mut self, name: Option<String>) {
        if name == self.device {
            return;
        }
        self.output.set_device(name.clone());
        self.device = name;
        // Another device may run at another rate.
        self.last_rate = None;
        self.close();
        if self.keep_open {
            let _ = self.ensure_open();
        }
    }

    /// The chosen output device (`None`: the system's default).
    pub fn output_device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// Sets what the output thread calls when the engine has news (a sound ended), so the
    /// caller can run [`Engine::update`] without polling. Takes effect when the output
    /// next opens.
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// Sends the mic bus to `tap` too (for the virtual mic). Takes effect when the output
    /// next opens.
    pub fn set_mic_tap(&mut self, tap: MicTap) {
        tap.set_mute_voice(self.mute_voice);
        self.mic_tap = Some(tap);
    }

    /// Whether the virtual mic leaves the real mic out while a sound plays, bringing it
    /// back when the last sound ends. Takes effect at once.
    pub fn set_mute_voice(&mut self, on: bool) {
        self.mute_voice = on;
        if let Some(tap) = &self.mic_tap {
            tap.set_mute_voice(on);
        }
    }

    /// Whether the real mic is left out while a sound plays.
    pub fn mute_voice(&self) -> bool {
        self.mute_voice
    }

    /// Plays the file at `path` from the start: alongside whatever already plays, or, with
    /// overlap off, in its place. A file not cached at the output's rate is checked before
    /// the output opens, so a broken one is a [`PlayError::Decode`] and never opens the
    /// device (nor stops what plays).
    pub fn play(&mut self, path: &Path) -> Result<VoiceId, PlayError> {
        self.play_with_gain(path, 1.0)
    }

    /// [`Engine::play`] at a volume of the sound's own: `gain` (1.0: as recorded, 0.0:
    /// silent) scales this play on both buses, on top of the bus gains. Other plays of the
    /// same file keep theirs.
    pub fn play_with_gain(&mut self, path: &Path, gain: f32) -> Result<VoiceId, PlayError> {
        // A closed output is expected back at the rate it last ran at on this device.
        let expected = self.open.as_ref().map(|o| o.rate).or(self.last_rate);
        let decoder = if expected.is_some_and(|rate| self.cache.contains(path, rate)) {
            None
        } else {
            let mut decoder = Decoder::open(path).map_err(PlayError::Decode)?;
            decoder.prime().map_err(PlayError::Decode)?;
            Some(decoder)
        };
        let was_open = self.open.is_some();
        let rate = self.ensure_open().map_err(PlayError::Output)?;
        let source = match self.source(path, decoder, rate) {
            Ok(source) => source,
            Err(e) => {
                // The device came back at another rate and the file broke since it was
                // cached: don't leave the output open for nothing.
                if !was_open {
                    self.close();
                }
                return Err(PlayError::Decode(e));
            }
        };
        if !self.overlap {
            // The mixer takes both in the same buffer: the old sound ends as the new starts.
            self.stop_all();
        }
        let id = self.next_id;
        self.next_id += 1;
        let open = self.open.as_ref().expect("output is open");
        if open
            .link
            .commands
            .send(Command::Play(id, source, gain))
            .is_err()
        {
            // The output thread died (device unplugged): open a fresh one next time.
            self.close();
            return Err(PlayError::Output(OutputError::new(
                "the audio output stopped",
            )));
        }
        self.playing.push((id, path.to_path_buf()));
        Ok(id)
    }

    /// Stops every playing instance of the file at `path`.
    pub fn stop(&mut self, path: &Path) {
        let ids: Vec<VoiceId> = self
            .playing
            .iter()
            .filter(|(_, p)| p == path)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.send(Command::Stop(id));
        }
        self.playing.retain(|(_, p)| p != path);
    }

    /// Stops everything.
    pub fn stop_all(&mut self) {
        self.send(Command::StopAll);
        self.playing.clear();
    }

    /// Forgets the decoded clips (the window hid to the tray): they decode again on the next
    /// play. Sounds playing now keep their samples until they end.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Whether the file at `path` plays.
    pub fn is_playing(&self, path: &Path) -> bool {
        self.playing.iter().any(|(_, p)| p == path)
    }

    /// Whether anything plays.
    pub fn any_playing(&self) -> bool {
        !self.playing.is_empty()
    }

    /// Keeps the output open while nothing plays (true; it opens now), or lets it close when
    /// idle (false). An output opened after a quiet minute can take well over 50 ms to
    /// start its first sound; one kept open starts it at once, for a little idle CPU. If the
    /// output can't open now, the next play tries again and says why.
    pub fn set_keep_open(&mut self, keep: bool) {
        self.keep_open = keep;
        if keep {
            if let Ok(rate) = self.ensure_open() {
                crate::resample::warm(rate);
            }
        }
    }

    /// Whether the output is open (it closes when idle unless kept open).
    pub fn is_output_open(&self) -> bool {
        self.open.is_some()
    }

    /// Takes in the mixer's news: forgets sounds that ended and closes an idle output.
    pub fn update(&mut self) {
        let mut idle = false;
        if let Some(open) = &self.open {
            for event in open.link.events.try_iter() {
                match event {
                    Event::Finished(id) => self.playing.retain(|(v, _)| *v != id),
                    Event::Idle => idle = true,
                }
            }
        }
        if idle && self.playing.is_empty() && !self.keep_open {
            self.close();
        }
    }

    fn send(&self, cmd: Command) {
        if let Some(open) = &self.open {
            let _ = open.link.commands.send(cmd);
        }
    }

    fn ensure_open(&mut self) -> Result<u32, OutputError> {
        if let Some(open) = &self.open {
            return Ok(open.rate);
        }
        let (mut mixer, link) = Mixer::new(self.waker.clone());
        mixer.set_gains(self.gains);
        mixer.mic_tap = self.mic_tap.clone();
        let running = self.output.open(mixer)?;
        let rate = running.rate();
        self.last_rate = Some(rate);
        self.open = Some(Open {
            link,
            rate,
            _running: running,
        });
        Ok(rate)
    }

    fn close(&mut self) {
        self.open = None;
        self.playing.clear();
    }

    /// The clip from the cache, or the sound from `decoder` (opened now if `None`).
    fn source(
        &mut self,
        path: &Path,
        decoder: Option<Decoder>,
        rate: u32,
    ) -> Result<Source, DecodeError> {
        if let Some(clip) = self.cache.get(path, rate) {
            return Ok(Source::Clip(clip));
        }
        let decoder = match decoder {
            Some(d) => d,
            // Cached at the expected rate, but the device came back at another one.
            None => {
                let mut decoder = Decoder::open(path)?;
                decoder.prime()?;
                decoder
            }
        };
        match decoder.duration_seconds() {
            Some(d) if d <= CACHE_MAX_SECONDS => {
                let clip: std::sync::Arc<[f32]> = decoder.decode_all(rate)?.into();
                self.cache.insert(path, rate, clip.clone());
                Ok(Source::Clip(clip))
            }
            _ => Ok(Source::Stream(decoder.stream(rate))),
        }
    }
}
