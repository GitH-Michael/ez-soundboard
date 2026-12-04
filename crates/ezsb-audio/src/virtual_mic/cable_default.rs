//! Windows: making the cable's recording end ("ez-soundboard mic", or "CABLE Output" before
//! the tidy) Windows' default recording device while the app runs, and putting the user's
//! own back: the rules, apart from Windows (the cable thread's endpoints are the
//! [`Devices`]). The Linux twin is `default_source`.
//!
//! Windows keeps one default per role; all three are set, as the Sound panel sets console
//! and multimedia together and call apps set to "Default" use communications. Before they
//! change, the ones they replace go into the state file (`ezsb_core::mic_state`, by endpoint
//! id), and the file goes only once they are back, so a crash, a power cut or an end in Task
//! Manager never loses them: the next start puts them back. A default the user changed while
//! the app ran is theirs and stays.

use std::path::{Path, PathBuf};

use ezsb_core::mic_state::{self, MicState};

/// One of Windows' default-device roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// What most apps use ("Default Device").
    Console,
    /// Media players; the Sound panel sets it with console.
    Multimedia,
    /// Call apps ("Default Communications Device").
    Communications,
}

/// Every role, in the order they are set.
pub const ROLES: [Role; 3] = [Role::Console, Role::Multimedia, Role::Communications];

/// Windows' default recording devices.
pub trait Devices {
    /// The default recording device for `role`, by endpoint id.
    fn default_mic(&self, role: Role) -> Option<String>;
    /// Makes the device `id` the default recording device for `role`. False: it didn't.
    fn set_default_mic(&mut self, id: &str, role: Role) -> bool;
}

/// The default `role` had before, in `state`.
fn previous(state: &MicState, role: Role) -> Option<&String> {
    match role {
        Role::Console => state.previous.as_ref(),
        Role::Multimedia => state.multimedia.as_ref(),
        Role::Communications => state.communications.as_ref(),
    }
}

fn set_previous(state: &mut MicState, role: Role, id: Option<String>) {
    match role {
        Role::Console => state.previous = id,
        Role::Multimedia => state.multimedia = id,
        Role::Communications => state.communications = id,
    }
}

/// How many times [`wait_for_cable`] looks again for a missing cable, one pause
/// (a second, on Windows) before each look.
pub const CABLE_WAITS: usize = 30;

/// A cable missing at start may only be late (at sign-in, the autostart can run before
/// Windows lists every audio endpoint): this looks again, up to [`CABLE_WAITS`] times with
/// a `pause` before each, while there is something to do.
///
/// - The cable shows up: `open` starts its streams first, then hands Windows' devices and
///   the keeper for the cable's recording end (`None`: the streams didn't open or the
///   devices can't be reached; the default is then left alone, as a default nothing plays
///   into would silence the user in a call). When `take` (the setting "Use ez-soundboard
///   mic as my default microphone"), the cable becomes the default now, recording the old
///   mic as at a normal start (with no state file, `state` `None`, the keeper never touches
///   the default, but the streams still open). Returns them and whether the cable is the default, so
///   the setting works on for the rest of the run. A record a crash left stays either way.
/// - It doesn't (uninstalled after a crash left the cable the default): Windows has already
///   picked another default, so the record of what the cable replaced is left over and goes.
///   A waiting time was chosen over remembering that the cable was once installed, as a
///   late cable and a removed one look the same at that moment.
/// - `pause` false: the app is quitting; the wait ends, nothing changes, the record stays.
///
/// With no record and `take` off there is nothing to wait for.
pub fn wait_for_cable<D: Devices>(
    state: Option<&Path>,
    take: bool,
    mut cable_present: impl FnMut() -> bool,
    mut pause: impl FnMut() -> bool,
    open: impl FnOnce() -> Option<(D, CableDefault)>,
) -> Option<(D, CableDefault, bool)> {
    let record = state.filter(|path| path.exists());
    if record.is_none() && !take {
        return None;
    }
    for _ in 0..CABLE_WAITS {
        if !pause() {
            return None;
        }
        if cable_present() {
            return pick_up_cable(take, open);
        }
    }
    if let Some(path) = record {
        if let Err(e) = mic_state::remove(path) {
            eprintln!("ez-soundboard: can't remove {}: {e}", path.display());
        }
    }
    None
}

/// A cable Windows lists now that was missing (in [`wait_for_cable`], or later while the app
/// runs, when Windows reports a device change): `open` starts its streams first and hands
/// Windows' devices and the keeper (`None`: they didn't open; the default is left alone).
/// When `take` (the setting as it is now), the cable becomes the default. Returns them and
/// whether the cable is the default.
pub fn pick_up_cable<D: Devices>(
    take: bool,
    open: impl FnOnce() -> Option<(D, CableDefault)>,
) -> Option<(D, CableDefault, bool)> {
    pick_up(take, false, open)
}

/// [`pick_up_cable`]; `returning`: a cable back while the app runs keeps the mic first
/// saved ([`CableDefault::take_back`]).
fn pick_up<D: Devices>(
    take: bool,
    returning: bool,
    open: impl FnOnce() -> Option<(D, CableDefault)>,
) -> Option<(D, CableDefault, bool)> {
    let (mut devices, keeper) = open()?;
    let now = take
        && if returning {
            keeper.take_back(&mut devices)
        } else {
            keeper.take(&mut devices)
        };
    Some((devices, keeper, now))
}

/// What Windows lists of the cable at a device change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The playback end ("CABLE Input"), the streams play into.
    pub playback: bool,
    /// The recording end ("ez-soundboard mic"), switched on.
    pub recording: bool,
}

/// What a device change means for the cable ([`device_changed`]).
pub enum Change<D> {
    /// Nothing to do.
    Nothing,
    /// The running cable is no longer listed (removed, disabled, a driver reinstall), or
    /// its recording end is switched off while the app holds a keeper for it: the
    /// caller closes its streams and drops the keeper without giving the default back, so
    /// the saved mic stays for when it returns (or for the next start).
    Gone,
    /// The cable's devices and keeper, and whether the cable is the default now, as
    /// [`pick_up_cable`].
    Back(D, CableDefault, bool),
}

/// Windows reported a device change while the app runs (`streams`: the cable's streams
/// run; `keeper`: there is a keeper for its recording end).
///
/// - `listed` fails (`None`, a listing error for a moment): nothing; a listing error is
///   not a removal, and the next change looks again.
/// - Streams run and the playback end isn't listed, or the keeper's recording end isn't
///   (switched off alone): [`Change::Gone`].
/// - Streams and keeper there: nothing (an unrelated device).
/// - Otherwise the cable may be (partly) back. Sound settings enables the two ends one at
///   a time, each with its own change, so the playback end may come first: then
///   `open_streams` starts the streams and `devices` finds no recording end yet (`None`);
///   a later change, with the streams running, only looks for the devices again (also a
///   recording end hidden at start and enabled later). Then as [`pick_up_cable`], except
///   that the mic first saved stays saved ([`CableDefault::take_back`]).
pub fn device_changed<D: Devices>(
    streams: bool,
    keeper: bool,
    take: bool,
    listed: impl FnOnce() -> Option<Listed>,
    open_streams: impl FnOnce() -> bool,
    devices: impl FnOnce() -> Option<(D, CableDefault)>,
) -> Change<D> {
    let Some(listed) = listed() else {
        return Change::Nothing;
    };
    if streams && (!listed.playback || (keeper && !listed.recording)) {
        return Change::Gone;
    }
    if (streams && keeper) || (!streams && !(listed.playback && open_streams())) {
        return Change::Nothing;
    }
    match pick_up(take, true, devices) {
        Some((devices, keeper, now)) => Change::Back(devices, keeper, now),
        None => Change::Nothing,
    }
}

/// Keeps the state file and Windows' defaults in step for the cable's recording end.
pub struct CableDefault {
    /// The state file; `None`: the default is never touched.
    state: Option<PathBuf>,
    /// The cable's recording end, by endpoint id.
    cable: String,
}

impl CableDefault {
    /// The keeper for the cable's recording end `cable` (its endpoint id).
    pub fn new(state: Option<PathBuf>, cable: String) -> CableDefault {
        CableDefault { state, cable }
    }

    fn is_cable(&self, id: Option<&String>) -> bool {
        id == Some(&self.cable)
    }

    /// Makes the cable the default for every role, after recording the ones it replaces.
    /// A role the cable already holds keeps what an earlier run recorded for it (a crash
    /// left it). True: the cable is the default now.
    pub fn take(&self, devices: &mut impl Devices) -> bool {
        self.take_as(devices, false)
    }

    /// [`Self::take`] for a cable back while the app runs (removed, or its recording end
    /// switched off, then back): the mic saved when the app first took over stays saved,
    /// even for a role whose default Windows moved to another mic meanwhile, so quitting
    /// gives back the user's usual mic. A role with nothing saved saves what is there now.
    pub fn take_back(&self, devices: &mut impl Devices) -> bool {
        self.take_as(devices, true)
    }

    fn take_as(&self, devices: &mut impl Devices, returning: bool) -> bool {
        let Some(path) = &self.state else {
            return false;
        };
        // An unreadable record can't be put back anyway: a new one replaces it.
        let held = mic_state::read(path).ok().flatten();
        let mut state = MicState::default();
        let mut missing = Vec::new();
        for role in ROLES {
            let current = devices.default_mic(role);
            let earlier = held.as_ref().and_then(|h| previous(h, role)).cloned();
            if self.is_cable(current.as_ref()) {
                set_previous(&mut state, role, earlier);
            } else {
                let saved = if returning {
                    earlier.or(current)
                } else {
                    current
                };
                set_previous(&mut state, role, saved);
                missing.push(role);
            }
        }
        if missing.is_empty() {
            return true;
        }
        if let Err(e) = mic_state::write(path, &state) {
            eprintln!(
                "ez-soundboard: the default microphone stays: can't write {}: {e}",
                path.display()
            );
            return false;
        }
        let mut all = true;
        for role in missing {
            all &= devices.set_default_mic(&self.cable, role);
        }
        if !all {
            eprintln!("ez-soundboard: Windows didn't make ez-soundboard mic the default");
        }
        all
    }

    /// Puts back the defaults the state file names, for each role the cable still holds
    /// (a default the user chose since is theirs), then lets the file go. If one doesn't
    /// come back (unplugged), the file stays and the next start tries again.
    pub fn give_back(&self, devices: &mut impl Devices) {
        let Some(path) = &self.state else { return };
        let state = match mic_state::read(path) {
            Ok(Some(state)) => state,
            Ok(None) => return,
            Err(e) => {
                eprintln!("ez-soundboard: the default microphone is left as it is: {e}");
                return;
            }
        };
        let mut back = true;
        for role in ROLES {
            if !self.is_cable(devices.default_mic(role).as_ref()) {
                continue;
            }
            // None: no default was chosen before; Windows can't choose none, so it stays.
            if let Some(id) = previous(&state, role) {
                back &= devices.set_default_mic(id, role);
            }
        }
        if !back {
            eprintln!("ez-soundboard: Windows didn't put the old default microphone back");
            return;
        }
        if let Err(e) = mic_state::remove(path) {
            eprintln!("ez-soundboard: can't remove {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "cable_default_tests.rs"]
mod tests;
