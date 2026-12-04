use std::path::{Path, PathBuf};

use ezsb_core::mic_state::{self, MicState};

use super::{Keeper, Server, NODE_NAME};

const YETI: &str = "alsa_input.usb-Blue_Yeti-00.analog-stereo";
const HEADSET: &str = "usb-headset";

/// A PipeWire server in memory. Each change checks that the state file already names the
/// default the virtual mic replaces, whenever the virtual mic becomes the default.
struct Fake {
    configured: Option<String>,
    ours_present: bool,
    /// Whether the server confirms changes (false: it went away).
    answers: bool,
    state: PathBuf,
    sets: Vec<Option<String>>,
}

impl Fake {
    fn new(dir: &Path, configured: Option<&str>) -> Fake {
        Fake {
            configured: configured.map(String::from),
            ours_present: false,
            answers: true,
            state: dir.join("mic-state.toml"),
            sets: Vec::new(),
        }
    }
}

impl Server for Fake {
    fn configured(&self) -> Option<String> {
        self.configured.clone()
    }

    fn set_configured(&mut self, name: Option<&str>) -> bool {
        if name == Some(NODE_NAME) {
            let held = mic_state::read(&self.state).unwrap();
            assert_eq!(
                held,
                Some(MicState {
                    previous: self.configured.clone(),
                    ..MicState::default()
                }),
                "the default changed before the state file named the old one"
            );
        }
        self.sets.push(name.map(String::from));
        if self.answers {
            self.configured = name.map(String::from);
        }
        self.answers
    }

    fn ours_present(&self) -> bool {
        self.ours_present
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-default-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn held(fake: &Fake) -> Option<MicState> {
    mic_state::read(&fake.state).unwrap()
}

fn yeti() -> Option<MicState> {
    Some(MicState {
        previous: Some(YETI.into()),
        ..MicState::default()
    })
}

#[test]
fn taking_records_the_old_default_then_gives_it_back_and_forgets() {
    let dir = temp_dir("take");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(Some(pw.state.clone()));
    assert_eq!(keeper.take(&mut pw), Some(Some(YETI.into())));
    assert_eq!(pw.configured.as_deref(), Some(NODE_NAME));
    assert_eq!(held(&pw), yeti());
    // Taking again changes nothing.
    assert_eq!(keeper.take(&mut pw), Some(Some(YETI.into())));
    assert_eq!(pw.sets.len(), 1);
    keeper.give_back(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(YETI));
    assert_eq!(held(&pw), None);
}

#[test]
fn with_no_old_default_giving_back_chooses_none() {
    let dir = temp_dir("none");
    let mut pw = Fake::new(&dir, None);
    let keeper = Keeper::new(Some(pw.state.clone()));
    assert_eq!(keeper.take(&mut pw), Some(None));
    assert_eq!(
        held(&pw),
        Some(MicState {
            previous: None,
            ..MicState::default()
        })
    );
    keeper.give_back(&mut pw);
    assert_eq!(pw.configured, None);
    assert_eq!(pw.sets, [Some(NODE_NAME.to_string()), None]);
}

#[test]
fn a_default_the_user_changed_meanwhile_is_left_alone() {
    let dir = temp_dir("user");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(Some(pw.state.clone()));
    keeper.take(&mut pw);
    pw.configured = Some(HEADSET.into());
    keeper.give_back(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(HEADSET));
    assert_eq!(pw.sets.len(), 1, "nothing set when giving back");
    assert_eq!(held(&pw), None);
}

#[test]
fn after_a_crash_the_next_start_puts_the_old_default_back() {
    let dir = temp_dir("crash");
    let mut pw = Fake::new(&dir, Some(YETI));
    Keeper::new(Some(pw.state.clone())).take(&mut pw);
    // The app is killed: the record and the configured default stay as they were.
    let keeper = Keeper::new(Some(pw.state.clone()));
    keeper.recover(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(YETI));
    assert_eq!(held(&pw), None);
}

#[test]
fn recovery_leaves_the_default_to_a_running_virtual_mic() {
    let dir = temp_dir("running");
    let mut pw = Fake::new(&dir, Some(YETI));
    Keeper::new(Some(pw.state.clone())).take(&mut pw);
    pw.ours_present = true;
    Keeper::new(Some(pw.state.clone())).recover(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(NODE_NAME));
    assert_eq!(held(&pw), yeti());
}

#[test]
fn a_missing_or_corrupt_state_file_never_changes_the_default() {
    let dir = temp_dir("corrupt");
    let mut pw = Fake::new(&dir, Some(NODE_NAME));
    let keeper = Keeper::new(Some(pw.state.clone()));
    keeper.recover(&mut pw);
    keeper.give_back(&mut pw);
    std::fs::write(&pw.state, "version = 1\nprevious = ").unwrap();
    keeper.recover(&mut pw);
    keeper.give_back(&mut pw);
    // Ours without a record: taking keeps it and records nothing.
    assert_eq!(keeper.take(&mut pw), None);
    assert!(pw.sets.is_empty(), "the default was changed: {:?}", pw.sets);
    assert!(std::fs::read_to_string(&pw.state).unwrap().ends_with("= "));
}

#[test]
fn without_a_state_file_the_default_is_never_touched() {
    let dir = temp_dir("no-file");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(None);
    assert_eq!(keeper.take(&mut pw), None);
    keeper.give_back(&mut pw);
    keeper.recover(&mut pw);
    assert!(pw.sets.is_empty());
}

#[test]
fn a_state_file_that_can_t_be_written_leaves_the_default() {
    let dir = temp_dir("unwritable");
    let mut pw = Fake::new(&dir, Some(YETI));
    // A folder where the file should be: the write fails.
    std::fs::create_dir_all(dir.join("mic-state.toml.tmp")).unwrap();
    let keeper = Keeper::new(Some(pw.state.clone()));
    assert_eq!(keeper.take(&mut pw), None);
    assert!(pw.sets.is_empty());
}

/// A busy machine: the session manager hasn't confirmed ours yet when the option goes off
/// (and may still apply it later). The old default is put back all the same, so a late
/// change can't leave ours the default with no record.
#[test]
fn a_give_back_after_an_unconfirmed_take_still_puts_the_old_default_back() {
    let dir = temp_dir("slow-take");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(Some(pw.state.clone()));
    pw.answers = false;
    keeper.take(&mut pw);
    pw.answers = true;
    keeper.give_back(&mut pw);
    assert_eq!(pw.sets.last(), Some(&Some(YETI.to_string())));
    assert_eq!(pw.configured.as_deref(), Some(YETI));
    assert_eq!(held(&pw), None);
}

/// A busy machine, and the user chose another mic after a take that wasn't confirmed
/// (default_mic loop, 2026-11-19): that mic is theirs and stays.
#[test]
fn a_mic_chosen_after_an_unconfirmed_take_stays() {
    let dir = temp_dir("slow-take-chosen");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(Some(pw.state.clone()));
    pw.answers = false;
    keeper.take(&mut pw);
    pw.answers = true;
    pw.configured = Some(HEADSET.to_string());
    keeper.give_back(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(HEADSET));
    assert_eq!(held(&pw), None);
}

#[test]
fn an_unconfirmed_give_back_keeps_the_record_for_the_next_start() {
    let dir = temp_dir("unconfirmed");
    let mut pw = Fake::new(&dir, Some(YETI));
    let keeper = Keeper::new(Some(pw.state.clone()));
    keeper.take(&mut pw);
    pw.answers = false;
    keeper.give_back(&mut pw);
    assert_eq!(held(&pw), yeti());
    pw.answers = true;
    keeper.recover(&mut pw);
    assert_eq!(pw.configured.as_deref(), Some(YETI));
    assert_eq!(held(&pw), None);
}
