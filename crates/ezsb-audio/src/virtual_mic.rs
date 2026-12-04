//! The virtual mic "ez-soundboard mic": a PipeWire source that call apps record from (on
//! Windows, VB-CABLE: see [`cable`]). It
//! carries the mic bus (from a [`MicTap`]) plus the user's real mic (the system's default
//! source), so the others hear the voice and the sounds.
//!
//! The source is a stream of the app's own PipeWire connection (`media.class=Audio/Source`),
//! so the server removes it, and every link to it, when the app ends, even when it is
//! killed (spike: `.workflow/notes/7-spike.md`). The real mic is captured only while
//! something records from the virtual mic.

use std::sync::{Arc, Mutex};

use crate::mic_tap::MicTap;
use crate::mixer::Waker;
use crate::output::OutputError;

/// The virtual mic's node name (what `pw-record --target` takes).
pub const NODE_NAME: &str = "ez-soundboard-mic";
/// The name call apps show for it.
pub const DESCRIPTION: &str = "ez-soundboard mic";

/// What the status line shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MicStatus {
    /// Whether the virtual mic is there for apps to record from.
    pub live: bool,
    /// The real mic that feeds it (its name as the system shows it), if any.
    pub real_mic: Option<String>,
    /// Whether it is the system's default microphone (the one the user's settings choose).
    pub default: bool,
    /// Windows: VB-CABLE, which carries the virtual mic there, isn't installed.
    pub cable_missing: bool,
    /// Windows: VB-CABLE is there but not tidied yet (its ends not renamed to
    /// "ez-soundboard mic", or its 16-channel end not hidden): the app offers the tidy.
    pub cable_untidy: bool,
}

/// The status, shared with the thread that keeps it up to date.
pub type SharedMicStatus = Arc<Mutex<MicStatus>>;

/// How the virtual mic treats the system's default microphone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefaultMic {
    /// The state file that remembers the default it replaces
    /// (`ezsb_core::mic_state::state_path`). `None`: the default is never touched.
    pub state: Option<std::path::PathBuf>,
    /// Whether to make the virtual mic the default at start.
    pub take: bool,
}

/// The running virtual mic; dropping it puts the old default microphone back (if it made
/// itself the default) and removes it.
pub struct VirtualMic {
    status: SharedMicStatus,
    #[cfg(target_os = "linux")]
    thread: pw_thread::Handle,
    #[cfg(windows)]
    thread: wasapi::Handle,
}

impl VirtualMic {
    /// Creates the virtual mic, fed from `tap`. `waker` runs when its status changes. At
    /// start it first puts back a default microphone a crashed run left replaced.
    pub fn start(
        tap: MicTap,
        waker: Waker,
        default: DefaultMic,
    ) -> Result<VirtualMic, OutputError> {
        let status = SharedMicStatus::default();
        #[cfg(target_os = "linux")]
        {
            let thread = pw_thread::Handle::spawn(tap, status.clone(), waker, default)?;
            Ok(VirtualMic { status, thread })
        }
        #[cfg(windows)]
        {
            let thread = wasapi::Handle::spawn(tap, status.clone(), waker, default)?;
            Ok(VirtualMic { status, thread })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (tap, waker, status, default);
            Err(OutputError::new(
                "the virtual mic isn't available on this system yet",
            ))
        }
    }

    /// The status, to show and to watch.
    pub fn status(&self) -> SharedMicStatus {
        self.status.clone()
    }

    /// Makes the virtual mic the system's default microphone (`true`, after recording the
    /// one it replaces), or puts that one back (`false`) unless the user chose another
    /// since. Needs a state file ([`DefaultMic::state`]); runs on the virtual mic's thread.
    pub fn set_default(&self, take: bool) {
        #[cfg(any(target_os = "linux", windows))]
        self.thread.set_default(take);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = take;
    }
}

pub mod cable;
pub mod cable_default;
#[cfg(target_os = "linux")]
mod default_source;
#[cfg(windows)]
mod device_watch;
#[cfg(windows)]
pub mod endpoints;
#[cfg(target_os = "linux")]
mod graph;
mod mix;
#[cfg(target_os = "linux")]
mod pw_server;
#[cfg(target_os = "linux")]
mod pw_thread;
#[cfg(windows)]
mod wasapi;
