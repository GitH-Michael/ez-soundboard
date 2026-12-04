//! The cable watch's edges (#73): a return keeps the mic first saved, a recording end
//! switched off alone, a listing that fails for a moment.

use super::super::{device_changed, Change, Listed};
use super::{
    all_roles, both, held, keeper, no_devices, nothing_listed, playback_only, temp_dir, Fake,
};
use super::{Role, ROLES};
use super::{CABLE, HEADSET, WAVE};

/// The cable returns (`listed` as Windows lists it then): opened again, as #71's return.
fn returns(fake: Fake, listed: fn() -> Option<Listed>) -> (Fake, super::CableDefault, bool) {
    let keeper = keeper(&fake);
    let Change::Back(fake, keeper, now) =
        device_changed(false, false, true, listed, || true, || Some((fake, keeper)))
    else {
        panic!("the cable is back")
    };
    (fake, keeper, now)
}

#[test]
fn a_cable_back_after_windows_moved_the_default_gives_back_the_first_saved_mic() {
    let dir = temp_dir("moved");
    let mut fake = Fake::new(&dir, WAVE);
    assert!(keeper(&fake).take(&mut fake));
    let gone = device_changed::<Fake>(
        true,
        true,
        true,
        nothing_listed,
        || panic!("streams opened with no cable"),
        no_devices,
    );
    assert!(matches!(gone, Change::Gone));
    // While it is away, Windows moves the default to the headset.
    for role in ROLES {
        fake.defaults.insert(role, HEADSET.into());
    }
    let (mut fake, keeper, now) = returns(fake, both);
    assert!(now);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    assert_eq!(
        held(&fake),
        Some(all_roles(WAVE)),
        "the first saved mic stays"
    );
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_recording_end_switched_off_is_a_removal_and_its_return_a_return() {
    let dir = temp_dir("mic-off");
    let mut fake = Fake::new(&dir, WAVE);
    assert!(keeper(&fake).take(&mut fake));
    // "ez-soundboard mic" is switched off; the playback end stays.
    let off = device_changed::<Fake>(
        true,
        true,
        true,
        playback_only,
        || panic!("the streams were opened again"),
        no_devices,
    );
    assert!(
        matches!(off, Change::Gone),
        "streams closed, keeper dropped"
    );
    assert_eq!(held(&fake), Some(all_roles(WAVE)), "the saved mic stays");
    for role in ROLES {
        fake.defaults.insert(role, HEADSET.into());
    }
    let (mut fake, keeper, now) = returns(fake, both);
    assert!(now);
    assert_eq!(fake.all(), [CABLE, CABLE, CABLE]);
    keeper.give_back(&mut fake);
    assert_eq!(fake.all(), [WAVE, WAVE, WAVE]);
}

#[test]
fn a_listing_error_keeps_the_streams() {
    for keeper in [true, false] {
        let change = device_changed::<Fake>(
            true,
            keeper,
            true,
            || None,
            || panic!("the streams were opened again"),
            no_devices,
        );
        assert!(matches!(change, Change::Nothing));
    }
    let away = device_changed::<Fake>(
        false,
        false,
        true,
        || None,
        || panic!("streams opened on a failed listing"),
        no_devices,
    );
    assert!(matches!(away, Change::Nothing));
}

#[test]
fn a_role_with_no_first_saved_mic_saves_the_one_there_on_return() {
    let dir = temp_dir("partial");
    let mut fake = Fake::new(&dir, WAVE);
    fake.defaults.insert(Role::Communications, HEADSET.into());
    assert!(keeper(&fake).take(&mut fake));
    let mut saved = held(&fake).unwrap();
    saved.communications = None;
    ezsb_core::mic_state::write(&fake.state, &saved).unwrap();
    for role in ROLES {
        fake.defaults.insert(role, HEADSET.into());
    }
    let (fake, _, _) = returns(fake, both);
    let saved = held(&fake).unwrap();
    assert_eq!(saved.previous.as_deref(), Some(WAVE));
    assert_eq!(saved.communications.as_deref(), Some(HEADSET));
}
