//! Making the virtual mic the system's default microphone and putting the user's own back:
//! the rules, apart from PipeWire (the loop thread is the [`Server`]).
//!
//! The default is PipeWire's *configured* default source (`default.configured.audio.source`,
//! what the user picks in the system settings and the session manager keeps). Before it is
//! changed, the one it replaces goes into the state file (`ezsb_core::mic_state`), and the
//! file goes only once that one is back, so a crash never loses it: the next start puts it
//! back first ([`Keeper::recover`]). A default the user changed while the app ran is theirs
//! and stays. Without a state file, or with one that can't be read, nothing is put back.

use std::cell::Cell;
use std::path::PathBuf;

use ezsb_core::mic_state::{self, MicState};

use super::NODE_NAME;

/// The configured default source, as the PipeWire server has it.
pub(super) trait Server {
    /// The configured default source's node name, if one is chosen.
    fn configured(&self) -> Option<String>;
    /// Chooses `name` as the configured default (`None`: none, the session manager picks)
    /// and waits until the server has it. False: the server didn't confirm it.
    fn set_configured(&mut self, name: Option<&str>) -> bool;
    /// Whether a virtual mic node (another ez-soundboard's) is in the graph.
    fn ours_present(&self) -> bool;
}

/// Keeps the state file and the configured default in step.
pub(super) struct Keeper {
    /// The state file; `None`: the default is never touched.
    state: Option<PathBuf>,
    /// The last take wasn't confirmed: the session manager may still make ours the default.
    unconfirmed: Cell<bool>,
}

impl Keeper {
    pub(super) fn new(state: Option<PathBuf>) -> Keeper {
        Keeper {
            state,
            unconfirmed: Cell::new(false),
        }
    }

    /// At start, before the virtual mic is there: a run that ended without putting the old
    /// default back (a crash) left its state file, and the old default comes back now.
    pub(super) fn recover(&self, server: &mut impl Server) {
        if !server.ours_present() {
            self.give_back(server);
        }
    }

    /// Makes the virtual mic the default, after recording the one it replaces. Returns that
    /// one (`Some(None)`: none was chosen), or `None` if the default is left as it is.
    pub(super) fn take(&self, server: &mut impl Server) -> Option<Option<String>> {
        let path = self.state.as_ref()?;
        let configured = server.configured();
        let held = mic_state::read(path);
        if configured.as_deref() == Some(NODE_NAME) {
            // Already ours: with our record, keep it; without one (the user chose it, or the
            // record is lost), there is nothing to put back later.
            return held.ok().flatten().map(|s| s.previous);
        }
        let state = MicState {
            previous: configured,
            ..MicState::default()
        };
        if let Err(e) = mic_state::write(path, &state) {
            eprintln!(
                "ez-soundboard: the default microphone stays: can't write {}: {e}",
                path.display()
            );
            return None;
        }
        let confirmed = server.set_configured(Some(NODE_NAME));
        self.unconfirmed.set(!confirmed);
        if !confirmed {
            eprintln!("ez-soundboard: PipeWire didn't confirm the new default microphone");
        }
        Some(state.previous)
    }

    /// Puts back the default the state file names, if the virtual mic still holds its
    /// place (a default the user chose since is theirs), then lets the file go.
    pub(super) fn give_back(&self, server: &mut impl Server) {
        let Some(path) = &self.state else { return };
        let state = match mic_state::read(path) {
            Ok(Some(state)) => state,
            Ok(None) => return,
            Err(e) => {
                eprintln!("ez-soundboard: the default microphone is left as it is: {e}");
                return;
            }
        };
        // After an unconfirmed take ours may still arrive late: while the old one is still
        // there, it is set again (after ours, so it wins). Another one is the user's.
        let unconfirmed = self.unconfirmed.take();
        let configured = server.configured();
        let ours = configured.as_deref() == Some(NODE_NAME)
            || (unconfirmed && configured == state.previous);
        if ours && !server.set_configured(state.previous.as_deref()) {
            // The record stays: the next start puts it back.
            eprintln!("ez-soundboard: PipeWire didn't confirm the old default microphone");
            return;
        }
        if let Err(e) = mic_state::remove(path) {
            eprintln!("ez-soundboard: can't remove {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "default_source_tests.rs"]
mod tests;
