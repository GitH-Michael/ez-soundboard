//! The PipeWire side of the virtual mic, on a thread of its own that blocks in PipeWire's
//! loop: the source stream, the capture of the real mic, and the default source watch.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use pw::stream::{StreamFlags, StreamRc, StreamState};
use pw::types::ObjectType;

use super::default_source::Keeper;
use super::graph::{name_in, Graph};
use super::mix::Mix;
use super::pw_server::{roundtrip, Metadata, PwServer, CONFIGURED_KEY};
use super::{DefaultMic, SharedMicStatus, DESCRIPTION, NODE_NAME};
use crate::mic_tap::{MicTap, MIC_RATE};
use crate::mixer::{Waker, CHANNELS};
use crate::output::OutputError;

/// Bytes per frame: stereo f32.
const STRIDE: usize = CHANNELS * std::mem::size_of::<f32>();
/// Most real-mic samples that wait for the source (about 85 ms).
const REAL_BACKLOG: usize = 4096 * CHANNELS;
/// Real-mic samples waiting for the source.
type RealMic = Arc<Mutex<VecDeque<f32>>>;

/// What the app asks of the loop thread.
enum Msg {
    /// Make the virtual mic the default microphone (true) or put the old one back (false).
    Default(bool),
    Quit,
}

/// The thread; dropping it puts the old default microphone back and ends the loop, which
/// removes the virtual mic.
pub(super) struct Handle {
    tx: pw::channel::Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub(super) fn spawn(
        tap: MicTap,
        status: SharedMicStatus,
        waker: Waker,
        setup: DefaultMic,
    ) -> Result<Handle, OutputError> {
        let (tx, rx) = pw::channel::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("ezsb-virtual-mic".into())
            .spawn(move || {
                let mic = Status { status, waker };
                if let Err(e) = run(tap, mic, setup, rx, &ready_tx) {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| OutputError::new(format!("can't start the virtual mic: {e}")))?;
        let handle = Handle {
            tx,
            thread: Some(thread),
        };
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(handle),
            Ok(Err(e)) => Err(OutputError::new(format!("no virtual mic: {e}"))),
            Err(_) => Err(OutputError::new("no virtual mic: its thread ended")),
        }
    }

    /// Makes the virtual mic the default microphone, or puts the old one back.
    pub(super) fn set_default(&self, take: bool) {
        let _ = self.tx.send(Msg::Default(take));
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The shared status and who to tell when it changes.
#[derive(Clone)]
struct Status {
    status: SharedMicStatus,
    waker: Waker,
}

impl Status {
    fn update(&self, change: impl FnOnce(&mut super::MicStatus)) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let before = s.clone();
        change(&mut s);
        let changed = *s != before;
        drop(s);
        if changed {
            (self.waker)();
        }
    }
}

/// Raw stereo f32 at the mic rate, so PipeWire converts whatever the graph runs at.
fn format_param() -> Vec<u8> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(MIC_RATE);
    info.set_channels(CHANNELS as u32);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let object = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &object)
        .expect("a fixed format serializes")
        .0
        .into_inner()
}

/// The capture of the real mic. It is connected to the default source's node by id: left
/// to pick one by itself, the session manager may link it to the virtual mic (a loop).
struct Capture {
    stream: StreamRc,
    format: Vec<u8>,
    real: Arc<Mutex<VecDeque<f32>>>,
    target: Cell<Option<u32>>,
    recorded: Cell<bool>,
}

impl Capture {
    /// Follows the real mic to node `id` (`None`: no real mic, nothing captured).
    fn retarget(&self, id: Option<u32>) {
        if id == self.target.get() {
            return;
        }
        if self.target.take().is_some() {
            let _ = self.stream.disconnect();
        }
        self.real.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let Some(id) = id else { return };
        let pod = spa::pod::Pod::from_bytes(&self.format).expect("a serialized format is a pod");
        let flags = StreamFlags::AUTOCONNECT
            | StreamFlags::MAP_BUFFERS
            | StreamFlags::RT_PROCESS
            | StreamFlags::INACTIVE;
        if self
            .stream
            .connect(spa::utils::Direction::Input, Some(id), flags, &mut [pod])
            .is_ok()
        {
            self.target.set(Some(id));
            if self.recorded.get() {
                let _ = self.stream.set_active(true);
            }
        }
    }

    /// Captures only while something records from the virtual mic.
    fn set_recorded(&self, recorded: bool) {
        self.recorded.set(recorded);
        if !recorded {
            self.real.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        if self.target.get().is_some() {
            let _ = self.stream.set_active(recorded);
        }
    }
}

/// Makes the virtual mic the default microphone (`take`) or puts the old one back, and has
/// the capture follow the real mic.
fn apply(keeper: &Keeper, server: &mut PwServer, take: bool, follow: &dyn Fn(&Graph)) {
    let previous = if take {
        keeper.take(server).flatten()
    } else {
        keeper.give_back(server);
        None
    };
    let mut g = server.graph.borrow_mut();
    g.previous = previous;
    follow(&g);
}

fn run(
    tap: MicTap,
    status: Status,
    setup: DefaultMic,
    rx: pw::channel::Receiver<Msg>,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
    let core = context
        .connect_rc(None)
        .map_err(|e| format!("PipeWire isn't running ({e})"))?;
    // Messages wait here; the loop stops to handle them (work that waits for the server
    // can't run inside a callback).
    let inbox: Rc<RefCell<VecDeque<Msg>>> = Rc::default();
    let _rx = rx.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        let inbox = inbox.clone();
        move |msg| {
            inbox.borrow_mut().push_back(msg);
            mainloop.quit();
        }
    });

    let real = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(REAL_BACKLOG)));
    let (capture, _capture_listener) = capture_real_mic(&core, &real)?;
    let (source, _source_listener) = virtual_mic_source(&core, tap, &status, &capture, real)?;
    let (graph, follow, registry, metadata, _registry_listener) =
        follow_graph(&core, &mainloop, &status, &capture)?;

    // What the server has: its objects, then the default metadata's values. A run that
    // ended without putting the old default microphone back puts it back now.
    roundtrip(&mainloop, &core);
    roundtrip(&mainloop, &core);
    let keeper = Keeper::new(setup.state);
    let mut server = PwServer {
        mainloop: &mainloop,
        core: &core,
        registry: &registry,
        graph: &graph,
        metadata: &metadata,
    };
    keeper.recover(&mut server);

    source
        .connect(
            spa::utils::Direction::Output,
            None,
            StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut [spa::pod::Pod::from_bytes(&capture.format).expect("a serialized format is a pod")],
        )
        .map_err(|e| e.to_string())?;

    let _ = ready.send(Ok(()));
    if setup.take {
        apply(&keeper, &mut server, true, &*follow);
    }
    'run: loop {
        loop {
            let msg = inbox.borrow_mut().pop_front();
            match msg {
                None => break,
                Some(Msg::Quit) => break 'run,
                Some(Msg::Default(take)) => apply(&keeper, &mut server, take, &*follow),
            }
        }
        mainloop.run();
    }
    keeper.give_back(&mut server);
    status.update(|s| *s = super::MicStatus::default());
    Ok(())
}

/// The real mic: captured into `real`, only while the virtual mic is recorded from.
fn capture_real_mic(
    core: &pw::core::CoreRc,
    real: &RealMic,
) -> Result<(Rc<Capture>, pw::stream::StreamListener<RealMic>), String> {
    let capture = StreamRc::new(
        core.clone(),
        "ez-soundboard real mic",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Communication",
            *pw::keys::NODE_NAME => "ez-soundboard-real-mic",
            *pw::keys::APP_NAME => "ez-soundboard",
            // We follow the default source ourselves (Capture::retarget).
            "node.dont-reconnect" => "true",
        },
    )
    .map_err(|e| e.to_string())?;
    let listener = capture
        .add_local_listener_with_user_data(real.clone())
        .process(|stream, real| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let size = data.chunk().size() as usize;
            let Some(bytes) = data.data() else { return };
            let bytes = &bytes[..size.min(bytes.len())];
            let mut real = real.lock().unwrap_or_else(|e| e.into_inner());
            real.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b)),
            );
            let excess = real.len().saturating_sub(REAL_BACKLOG);
            real.drain(..excess);
        })
        .register()
        .map_err(|e| e.to_string())?;
    let capture = Rc::new(Capture {
        stream: capture,
        format: format_param(),
        real: real.clone(),
        target: Cell::new(None),
        recorded: Cell::new(false),
    });
    Ok((capture, listener))
}

/// The virtual mic itself: plays the app's sounds mixed with the real mic.
fn virtual_mic_source(
    core: &pw::core::CoreRc,
    tap: MicTap,
    status: &Status,
    capture: &Rc<Capture>,
    real: RealMic,
) -> Result<(StreamRc, pw::stream::StreamListener<Mix>), String> {
    let source = StreamRc::new(
        core.clone(),
        DESCRIPTION,
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CLASS => "Audio/Source",
            *pw::keys::NODE_NAME => NODE_NAME,
            *pw::keys::NODE_DESCRIPTION => DESCRIPTION,
            *pw::keys::APP_NAME => "ez-soundboard",
        },
    )
    .map_err(|e| e.to_string())?;
    let listener = source
        .add_local_listener_with_user_data(Mix::default())
        .state_changed({
            let status = status.clone();
            let capture = capture.clone();
            move |_, _, _, new| {
                let live = matches!(new, StreamState::Paused | StreamState::Streaming);
                status.update(|s| s.live = live);
                capture.set_recorded(matches!(new, StreamState::Streaming));
            }
        })
        .process(move |stream, mix| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let requested = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let Some(bytes) = data.data() else { return };
            let mut frames = bytes.len() / STRIDE;
            if requested > 0 {
                frames = frames.min(requested);
            }
            mix.buffer.resize(frames * CHANNELS, 0.0);
            let voice = tap.pull(&mut mix.buffer).voice;
            {
                let mut real = real.lock().unwrap_or_else(|e| e.into_inner());
                let n = real.len().min(mix.buffer.len()) / CHANNELS * CHANNELS;
                mix.add_voice(real.drain(..n), voice);
            }
            for (out, s) in bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(mix.buffer.iter())
            {
                *out = s.clamp(-1.0, 1.0).to_le_bytes();
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = STRIDE as i32;
            *chunk.size_mut() = (frames * STRIDE) as u32;
        })
        .register()
        .map_err(|e| e.to_string())?;
    Ok((source, listener))
}

/// The default source and the names of nodes, followed for the status line and the
/// capture. Returns the graph, the follow-up to call after a change, and what must stay alive.
#[allow(clippy::type_complexity)]
fn follow_graph(
    core: &pw::core::CoreRc,
    mainloop: &pw::main_loop::MainLoopRc,
    status: &Status,
    capture: &Rc<Capture>,
) -> Result<
    (
        Rc<RefCell<Graph>>,
        Rc<dyn Fn(&Graph)>,
        pw::registry::RegistryRc,
        Metadata,
        pw::registry::Listener,
    ),
    String,
> {
    let graph = Rc::new(RefCell::new(Graph::default()));
    let follow: Rc<dyn Fn(&Graph)> = Rc::new({
        let status = status.clone();
        let capture = capture.clone();
        move |g: &Graph| {
            let real_mic = g.real_mic();
            let default = g.configured.as_deref() == Some(NODE_NAME);
            status.update(|s| {
                s.real_mic = real_mic;
                s.default = default;
            });
            capture.retarget(g.real_mic_id());
        }
    });
    let registry = core.get_registry_rc().map_err(|e| e.to_string())?;
    let metadata = Metadata::default();
    let listener = registry
        .add_listener_local()
        .global({
            let registry = registry.downgrade();
            let graph = graph.clone();
            let metadata = metadata.clone();
            let follow = follow.clone();
            let mainloop = mainloop.clone();
            move |obj| {
                let Some(props) = obj.props else { return };
                match obj.type_ {
                    ObjectType::Node => {
                        let Some(name) = props.get(*pw::keys::NODE_NAME) else {
                            return;
                        };
                        let shown = props
                            .get(*pw::keys::NODE_DESCRIPTION)
                            .or_else(|| props.get(*pw::keys::NODE_NICK))
                            .unwrap_or(name);
                        let mut g = graph.borrow_mut();
                        g.nodes.insert(obj.id, (name.into(), shown.into()));
                        follow(&g);
                    }
                    ObjectType::Metadata => {
                        if props.get("metadata.name") != Some("default") {
                            return;
                        }
                        let Some(registry) = registry.upgrade() else {
                            return;
                        };
                        let Ok(meta) = registry.bind::<pw::metadata::Metadata, _>(obj) else {
                            return;
                        };
                        let listener = meta
                            .add_listener_local()
                            .property({
                                let graph = graph.clone();
                                let follow = follow.clone();
                                let mainloop = mainloop.clone();
                                move |_, key, _, value| {
                                    let name = value.and_then(name_in);
                                    let mut g = graph.borrow_mut();
                                    match key {
                                        Some("default.audio.source") => g.set_default_source(name),
                                        // A change someone waits for (PwServer).
                                        Some(CONFIGURED_KEY) => {
                                            g.configured = name;
                                            mainloop.quit();
                                        }
                                        // Every key cleared.
                                        None => {
                                            g.set_default_source(None);
                                            g.configured = None;
                                            mainloop.quit();
                                        }
                                        _ => return 0,
                                    }
                                    follow(&g);
                                    0
                                }
                            })
                            .register();
                        metadata.borrow_mut().push((obj.id, meta, listener));
                    }
                    _ => {}
                }
            }
        })
        .global_remove({
            let graph = graph.clone();
            let follow = follow.clone();
            move |id| {
                let mut g = graph.borrow_mut();
                if g.nodes.remove(&id).is_some() {
                    follow(&g);
                }
            }
        })
        .register();
    Ok((graph, follow, registry, metadata, listener))
}
