//! Output backends: where the mixer's local bus goes. The engine opens one on the first
//! play and drops it when idle.
//!
//! - [`DeviceOutput`]: the system's default output device (cpal).
//! - [`NullOutput`]: plays in real time into nothing (for measuring without a device).
//! - [`OfflineOutput`]: renders into memory when asked (for tests).

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::mixer::{Mixer, CHANNELS};

mod device;
mod pace;

#[cfg(windows)]
pub(crate) use device::write_frames;
pub use device::DeviceOutput;

/// An output that could not be opened, with a message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputError(String);

impl OutputError {
    /// An error with `message`.
    pub fn new(message: impl Into<String>) -> OutputError {
        OutputError(message.into())
    }
}

impl fmt::Display for OutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OutputError {}

/// Somewhere the mixer can play. `Send`: the app runs commands from its socket off the
/// window thread.
pub trait Output: Send {
    /// Starts pulling buffers from `mixer`; they stop when the returned handle is dropped.
    fn open(&mut self, mixer: Mixer) -> Result<Box<dyn Running>, OutputError>;

    /// Names of the devices this output can play on, looked up now (it may take a moment:
    /// call it when the list is shown, not every frame). Empty: only the default.
    fn devices(&self) -> Vec<String> {
        Vec::new()
    }

    /// Chooses the device the next [`Output::open`] plays on, by name; `None`: the
    /// system's default.
    fn set_device(&mut self, _name: Option<String>) {}
}

/// An open output. Dropping it closes the output.
pub trait Running: Send {
    /// Frames per second the mixer renders at.
    fn rate(&self) -> u32;
}

/// Frames per buffer for the null and offline outputs.
pub const BUFFER_FRAMES: usize = 1024;

/// Plays in real time into nothing: a thread renders a buffer, then sleeps until the next is
/// due on the wall clock.
/// The thread runs only while the output is open.
pub struct NullOutput {
    rate: u32,
}

impl NullOutput {
    /// A null output at `rate` frames per second.
    pub fn new(rate: u32) -> NullOutput {
        NullOutput { rate }
    }
}

struct NullRunning {
    rate: u32,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Output for NullOutput {
    fn open(&mut self, mut mixer: Mixer) -> Result<Box<dyn Running>, OutputError> {
        mixer.set_rate(self.rate);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let period = Duration::from_secs_f64(BUFFER_FRAMES as f64 / f64::from(self.rate));
        let thread = std::thread::Builder::new()
            .name("ezsb-null-output".into())
            .spawn(move || {
                let mut local = vec![0.0; BUFFER_FRAMES * CHANNELS];
                let mut mic = local.clone();
                let mut pace = pace::Pacer::new(period, Instant::now());
                while !flag.load(Ordering::Relaxed) {
                    mixer.render(&mut local, &mut mic);
                    std::thread::sleep(pace.rendered(Instant::now()));
                }
            })
            .map_err(|e| OutputError::new(format!("can't start the null output: {e}")))?;
        Ok(Box::new(NullRunning {
            rate: self.rate,
            stop,
            thread: Some(thread),
        }))
    }
}

impl Running for NullRunning {
    fn rate(&self) -> u32 {
        self.rate
    }
}

impl Drop for NullRunning {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Default)]
struct OfflineState {
    mixer: Option<Mixer>,
    opened: usize,
    /// The device the last open played on (`None`: the default).
    opened_on: Option<String>,
}

/// Renders into memory, a buffer at a time when the test asks ([`OfflineHandle::render`]).
/// Streaming sounds wait for their decoder, so the result does not depend on timing.
pub struct OfflineOutput {
    rate: u32,
    state: Arc<Mutex<OfflineState>>,
    devices: Vec<String>,
    device: Option<String>,
}

/// The test's end of an [`OfflineOutput`].
#[derive(Clone)]
pub struct OfflineHandle {
    state: Arc<Mutex<OfflineState>>,
}

/// One rendered stretch of both buses (stereo, interleaved).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rendered {
    /// What you hear.
    pub local: Vec<f32>,
    /// What the virtual mic gets.
    pub mic: Vec<f32>,
}

impl OfflineOutput {
    /// An offline output at `rate`, and the handle that renders it.
    pub fn new(rate: u32) -> (OfflineOutput, OfflineHandle) {
        let state = Arc::new(Mutex::new(OfflineState::default()));
        let handle = OfflineHandle {
            state: state.clone(),
        };
        let output = OfflineOutput {
            rate,
            state,
            devices: Vec::new(),
            device: None,
        };
        (output, handle)
    }

    /// Pretends to have these devices to choose from (a fake device list for tests).
    pub fn with_devices(mut self, names: &[&str]) -> OfflineOutput {
        self.devices = names.iter().map(|n| n.to_string()).collect();
        self
    }
}

struct OfflineRunning {
    rate: u32,
    state: Arc<Mutex<OfflineState>>,
}

impl Output for OfflineOutput {
    fn open(&mut self, mut mixer: Mixer) -> Result<Box<dyn Running>, OutputError> {
        if let Some(name) = &self.device {
            if !self.devices.contains(name) {
                return Err(device_missing(name));
            }
        }
        mixer.set_rate(self.rate);
        mixer.set_blocking(true);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.mixer = Some(mixer);
        state.opened += 1;
        state.opened_on = self.device.clone();
        Ok(Box::new(OfflineRunning {
            rate: self.rate,
            state: self.state.clone(),
        }))
    }

    fn devices(&self) -> Vec<String> {
        self.devices.clone()
    }

    fn set_device(&mut self, name: Option<String>) {
        self.device = name;
    }
}

/// The error for a chosen device that isn't there (unplugged, renamed).
fn device_missing(name: &str) -> OutputError {
    OutputError::new(format!(
        "the output device \"{name}\" isn't there; choose another"
    ))
}

impl Running for OfflineRunning {
    fn rate(&self) -> u32 {
        self.rate
    }
}

impl Drop for OfflineRunning {
    fn drop(&mut self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).mixer = None;
    }
}

impl OfflineHandle {
    /// Renders `frames` frames, in buffers of [`BUFFER_FRAMES`] (silence while closed).
    pub fn render(&self, frames: usize) -> Rendered {
        let mut out = Rendered {
            local: vec![0.0; frames * CHANNELS],
            mic: vec![0.0; frames * CHANNELS],
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mixer) = state.mixer.as_mut() {
            let n = BUFFER_FRAMES * CHANNELS;
            for (local, mic) in out.local.chunks_mut(n).zip(out.mic.chunks_mut(n)) {
                mixer.render(local, mic);
            }
        }
        out
    }

    /// Whether the output is open.
    pub fn is_open(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mixer
            .is_some()
    }

    /// How many times the output has been opened.
    pub fn times_opened(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).opened
    }

    /// The device the output last opened on (`None`: the default).
    pub fn opened_on(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .opened_on
            .clone()
    }
}
