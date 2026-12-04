use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ezsb_core::mic_state::{self, MicState};

use super::{CableDefault, Change, Devices, Listed, Role, ROLES};

const CABLE: &str = "{0.0.1.00000000}.{cable-output}";
const WAVE: &str = "{0.0.1.00000000}.{elgato-wave-3}";
const HEADSET: &str = "{0.0.1.00000000}.{headset}";

/// Windows' defaults in memory. Each change to the cable checks that the state file
/// already names what the cable replaces in that role.
struct Fake {
    defaults: HashMap<Role, String>,
    /// Devices Windows accepts as a default (others are unplugged).
    present: Vec<&'static str>,
    state: PathBuf,
    sets: Vec<(String, Role)>,
}

impl Fake {
    fn new(dir: &Path, default: &str) -> Fake {
        Fake {
            defaults: ROLES.iter().map(|r| (*r, default.to_string())).collect(),
            present: vec![CABLE, WAVE, HEADSET],
            state: dir.join("mic-state.toml"),
            sets: Vec::new(),
        }
    }

    fn all(&self) -> Vec<&str> {
        ROLES.iter().map(|r| self.defaults[r].as_str()).collect()
    }
}

impl Devices for Fake {
    fn default_mic(&self, role: Role) -> Option<String> {
        self.defaults.get(&role).cloned()
    }

    fn set_default_mic(&mut self, id: &str, role: Role) -> bool {
        if id == CABLE {
            let held = mic_state::read(&self.state).unwrap().unwrap();
            let named = match role {
                Role::Console => held.previous,
                Role::Multimedia => held.multimedia,
                Role::Communications => held.communications,
            };
            // The old one, or on a return the mic first saved (#73).
            assert!(
                named.is_some() || !self.defaults.contains_key(&role),
                "the default changed before the state file named the old one"
            );
        }
        self.sets.push((id.to_string(), role));
        if !self.present.contains(&id) {
            return false;
        }
        self.defaults.insert(role, id.to_string());
        true
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("ezsb-cable-default-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn keeper(fake: &Fake) -> CableDefault {
    CableDefault::new(Some(fake.state.clone()), CABLE.into())
}

fn held(fake: &Fake) -> Option<MicState> {
    mic_state::read(&fake.state).unwrap()
}

fn all_roles(id: &str) -> MicState {
    MicState {
        previous: Some(id.into()),
        multimedia: Some(id.into()),
        communications: Some(id.into()),
    }
}

fn both() -> Option<Listed> {
    Some(Listed {
        playback: true,
        recording: true,
    })
}

fn playback_only() -> Option<Listed> {
    Some(Listed {
        playback: true,
        recording: false,
    })
}

fn nothing_listed() -> Option<Listed> {
    Some(Listed {
        playback: false,
        recording: false,
    })
}

/// For waits where Windows' devices must never be opened.
fn no_devices() -> Option<(Fake, CableDefault)> {
    panic!("Windows' devices were opened")
}

#[test]
fn a_record_left_by_a_crash_goes_once_the_cable_is_uninstalled() {
    let dir = temp_dir("no-cable");
    let path = dir.join("mic-state.toml");
    mic_state::write(&path, &all_roles(WAVE)).unwrap();
    let mut looks = 0;
    let mut pauses = 0;
    let late = super::wait_for_cable(
        Some(&path),
        true,
        || {
            looks += 1;
            false
        },
        || {
            pauses += 1;
            true
        },
        no_devices,
    );
    assert!(late.is_none());
    assert_eq!(mic_state::read(&path), Ok(None));
    // It looked again over the whole wait before giving up.
    assert_eq!(pauses, super::CABLE_WAITS);
    assert_eq!(looks, super::CABLE_WAITS);
    // No record, or no state file at all, is fine.
    super::wait_for_cable(Some(&path), true, || false, || true, no_devices);
    super::wait_for_cable(None, true, || false, || true, no_devices);
}

#[test]
fn a_quit_during_the_wait_keeps_the_record_and_switches_nothing() {
    let dir = temp_dir("quit-waiting");
    let path = dir.join("mic-state.toml");
    mic_state::write(&path, &all_roles(WAVE)).unwrap();
    let mut pauses = 0;
    let late = super::wait_for_cable(
        Some(&path),
        true,
        || false,
        || {
            pauses += 1;
            pauses < 2
        },
        no_devices,
    );
    assert!(late.is_none());
    assert_eq!(pauses, 2);
    assert_eq!(mic_state::read(&path), Ok(Some(all_roles(WAVE))));
}

#[test]
fn a_record_stays_when_the_cable_shows_up_late_at_start() {
    let dir = temp_dir("late-cable");
    let path = dir.join("mic-state.toml");
    mic_state::write(&path, &all_roles(WAVE)).unwrap();
    let mut looks = 0;
    let fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    let late = super::wait_for_cable(
        Some(&path),
        false,
        || {
            looks += 1;
            looks == 3
        },
        || true,
        || Some((fake, keeper)),
    );
    assert_eq!(mic_state::read(&path), Ok(Some(all_roles(WAVE))));
    // It stopped looking once the cable was there.
    assert_eq!(looks, 3);
    // With the setting off, the default is left alone, but the keeper is there for later.
    let (fake, _, now) = late.expect("the cable's devices");
    assert!(!now);
    assert!(fake.sets.is_empty());
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_late_cable_becomes_the_default_once_with_the_old_mic_saved() {
    let dir = temp_dir("late-take");
    let fake = Fake::new(&dir, WAVE);
    let path = fake.state.clone();
    let keeper = keeper(&fake);
    let mut looks = 0;
    let mut opened = 0;
    let late = super::wait_for_cable(
        Some(&path),
        true,
        || {
            looks += 1;
            looks == 5
        },
        || true,
        || {
            opened += 1;
            Some((fake, keeper))
        },
    );
    let (mut fake, keeper, now) = late.expect("the cable's devices");
    assert!(now);
    assert_eq!(opened, 1);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(fake.sets.len(), 3, "each role switched once");
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
    // At quit the old mic comes back as after a normal start.
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_late_cable_whose_streams_fail_to_open_leaves_the_default_alone() {
    let dir = temp_dir("late-fail");
    let fake = Fake::new(&dir, WAVE);
    let path = fake.state.clone();
    mic_state::write(&path, &all_roles(HEADSET)).unwrap();
    let late = super::wait_for_cable(Some(&path), true, || true, || true, || None::<(Fake, _)>);
    assert!(late.is_none());
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
    assert!(fake.sets.is_empty());
    // The cable is there, so the record of a crashed run stays for the next start.
    assert_eq!(held(&fake), Some(all_roles(HEADSET)));
}

#[test]
fn without_a_state_file_a_late_cable_still_opens_but_the_default_stays() {
    let dir = temp_dir("late-no-state");
    let fake = Fake::new(&dir, WAVE);
    let keeper = CableDefault::new(None, CABLE.into());
    let late = super::wait_for_cable(None, true, || true, || true, || Some((fake, keeper)));
    let (fake, _, now) = late.expect("the cable's streams opened");
    assert!(!now);
    assert!(fake.sets.is_empty());
}

#[test]
fn a_cable_listed_after_the_wait_opens_and_becomes_the_default() {
    let dir = temp_dir("later-take");
    let fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    let (mut fake, keeper, now) =
        super::pick_up_cable(true, || Some((fake, keeper))).expect("the cable's devices");
    assert!(now);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_cable_listed_after_the_wait_with_the_setting_off_opens_but_the_default_stays() {
    let dir = temp_dir("later-off");
    let fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    let (fake, _, now) =
        super::pick_up_cable(false, || Some((fake, keeper))).expect("the cable's devices");
    assert!(!now);
    assert!(fake.sets.is_empty());
    assert_eq!(held(&fake), None);
}

#[test]
fn a_cable_listed_after_the_wait_whose_streams_fail_leaves_the_default_alone() {
    assert!(super::pick_up_cable(true, || None::<(Fake, _)>).is_none());
}

/// Sound settings enables the playback end first: its change opens the streams, with no
/// recording end to make the default yet; the next change lists it.
fn playback_end_then_recording_end(take: bool) -> (Fake, bool) {
    let dir = temp_dir(&format!("ends-{take}"));
    let fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    let mut opened = 0;
    let first = super::device_changed::<Fake>(
        false,
        false,
        take,
        playback_only,
        || {
            opened += 1;
            true
        },
        || None,
    );
    assert!(
        matches!(first, Change::Nothing),
        "no recording end yet: no keeper"
    );
    assert_eq!(opened, 1);
    let Change::Back(fake, _, now) = super::device_changed(
        true,
        false,
        take,
        both,
        || panic!("the streams were opened again"),
        || Some((fake, keeper)),
    ) else {
        panic!("the recording end is listed now")
    };
    (fake, now)
}

/// The cable is there at start with its recording end hidden: the streams run with no
/// keeper; enabling the end in Sound settings later is a device change that finds it.
fn recording_end_enabled_later(take: bool) -> Fake {
    let dir = temp_dir(&format!("hidden-{take}"));
    let fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    let Change::Back(fake, _, now) = super::device_changed(
        true,
        false,
        take,
        both,
        || panic!("the streams were opened again"),
        || Some((fake, keeper)),
    ) else {
        panic!("the recording end is enabled now")
    };
    assert_eq!(now, take);
    fake
}

#[test]
fn a_hidden_recording_end_enabled_later_becomes_the_default() {
    let fake = recording_end_enabled_later(true);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
}

#[test]
fn a_hidden_recording_end_enabled_later_with_the_setting_off_sets_nothing() {
    let fake = recording_end_enabled_later(false);
    assert!(fake.sets.is_empty());
    assert_eq!(held(&fake), None);
}

#[test]
fn a_cable_removed_and_added_again_opens_again_and_keeps_the_saved_mic() {
    let dir = temp_dir("removed");
    let mut fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    // The cable goes (a driver reinstall): Windows picks another default.
    let gone = super::device_changed::<Fake>(
        true,
        true,
        true,
        nothing_listed,
        || panic!("streams opened with no cable"),
        no_devices,
    );
    assert!(matches!(gone, Change::Gone));
    assert_eq!(held(&fake), Some(all_roles(WAVE)), "the saved mic stays");
    for role in ROLES {
        fake.defaults.insert(role, WAVE.into());
    }
    fake.sets.clear();
    // A change while it is away opens nothing.
    let away = super::device_changed::<Fake>(
        false,
        false,
        true,
        nothing_listed,
        || panic!("streams opened with no cable"),
        no_devices,
    );
    assert!(matches!(away, Change::Nothing));
    // It comes back.
    let mut opened = 0;
    let keeper = self::keeper(&fake);
    let Change::Back(mut fake, keeper, now) = super::device_changed(
        false,
        false,
        true,
        both,
        || {
            opened += 1;
            true
        },
        || Some((fake, keeper)),
    ) else {
        panic!("the cable is back")
    };
    assert_eq!(opened, 1);
    assert!(now);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn an_unrelated_device_change_while_the_cable_runs_does_nothing() {
    let change = super::device_changed::<Fake>(
        true,
        true,
        true,
        both,
        || panic!("the streams were opened again"),
        no_devices,
    );
    assert!(matches!(change, Change::Nothing));
}

#[test]
fn a_recording_end_listed_after_the_playback_end_becomes_the_default() {
    let (fake, now) = playback_end_then_recording_end(true);
    assert!(now);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
}

#[test]
fn a_recording_end_listed_later_with_the_setting_off_sets_nothing() {
    let (fake, now) = playback_end_then_recording_end(false);
    assert!(!now);
    assert!(fake.sets.is_empty());
}

#[test]
fn a_device_change_without_the_cable_opens_nothing() {
    let late = super::device_changed::<Fake>(
        false,
        false,
        true,
        nothing_listed,
        || panic!("streams opened with no cable"),
        no_devices,
    );
    assert!(matches!(late, Change::Nothing));
}

#[test]
fn with_the_setting_off_and_no_record_there_is_nothing_to_wait_for() {
    let dir = temp_dir("no-record");
    let path = dir.join("mic-state.toml");
    let mut pauses = 0;
    let late = super::wait_for_cable(
        Some(&path),
        false,
        || true,
        || {
            pauses += 1;
            true
        },
        no_devices,
    );
    assert!(late.is_none());
    assert_eq!(pauses, 0);
}

#[test]
fn the_cable_becomes_the_default_for_every_role_and_the_old_mic_comes_back() {
    let dir = temp_dir("take");
    let mut fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));

    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
    assert_eq!(
        held(&fake),
        None,
        "the record goes once the old mic is back"
    );
}

#[test]
fn each_role_gets_its_own_old_default_back() {
    let dir = temp_dir("roles");
    let mut fake = Fake::new(&dir, WAVE);
    fake.defaults.insert(Role::Communications, HEADSET.into());
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, HEADSET]);
}

#[test]
fn a_crashed_run_is_put_right_at_the_next_start() {
    let dir = temp_dir("crash");
    let mut fake = Fake::new(&dir, WAVE);
    assert!(keeper(&fake).take(&mut fake));
    // The app ended in Task Manager: nothing was given back. The next run, with the
    // setting off, puts the old mic back from the file.
    let next = keeper(&fake);
    next.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
    assert_eq!(held(&fake), None);
}

#[test]
fn taking_again_after_a_crash_keeps_the_first_record() {
    let dir = temp_dir("crash-take");
    let mut fake = Fake::new(&dir, WAVE);
    assert!(keeper(&fake).take(&mut fake));
    fake.sets.clear();
    // The next run takes again: the cable is still the default, the record names the Wave.
    let next = keeper(&fake);
    assert!(next.take(&mut fake));
    assert!(fake.sets.is_empty(), "nothing to change");
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
    next.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_default_the_user_chose_meanwhile_stays() {
    let dir = temp_dir("user");
    let mut fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    // In Sound settings the user picks the headset for console and multimedia.
    fake.defaults.insert(Role::Console, HEADSET.into());
    fake.defaults.insert(Role::Multimedia, HEADSET.into());
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [HEADSET, HEADSET, WAVE]);
    assert_eq!(held(&fake), None);
}

#[test]
fn an_unplugged_old_mic_keeps_the_record_for_the_next_start() {
    let dir = temp_dir("unplugged");
    let mut fake = Fake::new(&dir, WAVE);
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    fake.present.retain(|d| *d != WAVE);
    keeper.give_back(&mut fake);
    assert_eq!(held(&fake), Some(all_roles(WAVE)));
}

#[test]
fn without_a_state_file_nothing_changes() {
    let dir = temp_dir("none");
    let mut fake = Fake::new(&dir, WAVE);
    let keeper = CableDefault::new(None, CABLE.into());
    assert!(!keeper.take(&mut fake));
    keeper.give_back(&mut fake);
    assert!(fake.sets.is_empty());
}

#[test]
fn a_cable_the_user_made_default_stays_after_quit() {
    let dir = temp_dir("users-cable");
    let mut fake = Fake::new(&dir, CABLE);
    let keeper = keeper(&fake);
    assert!(keeper.take(&mut fake));
    assert_eq!(held(&fake), None, "nothing to put back");
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
}

#[path = "cable_watch_tests.rs"]
mod watch;
