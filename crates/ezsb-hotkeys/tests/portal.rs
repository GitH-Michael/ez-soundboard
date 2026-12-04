//! The portal backend against a mocked GlobalShortcuts portal on a private session bus
//! (`dbus-daemon`, in the dev container): what it registers, a press from the desktop
//! reaching the app, the desktop's dialog, and the fall back to the command line when the
//! portal is missing or fails.

#![cfg(all(unix, not(target_os = "macos")))]

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use ezsb_hotkeys::{Action, BackendKind, HotkeyBackend, PortalBackend};

mod support;
use support::mock_portal::{Asked, Behaviour, MockPortal, PrivateBus};

fn connect(bus: &PrivateBus) -> Result<(PortalBackend, Receiver<u32>), String> {
    let (tx, rx) = mpsc::channel();
    let backend = PortalBackend::connect_to(
        &bus.address,
        Arc::new(move |id| {
            let _ = tx.send(id);
        }),
    )?;
    Ok((backend, rx))
}

fn action(id: u32, name: &str, description: &str, key: Option<&str>) -> Action {
    Action {
        id,
        name: name.into(),
        description: description.into(),
        key: key.map(|k| k.parse().unwrap()),
    }
}

fn board() -> Vec<Action> {
    vec![
        action(0, "stop-all", "Stop all sounds", Some("Ctrl+Alt+S")),
        action(1, "sound-airhorn", "Play Air horn", Some("Super+Shift+F1")),
        action(2, "sound-drums", "Play Drums", None),
    ]
}

#[test]
fn every_action_is_registered_with_the_key_the_config_suggests() {
    let bus = PrivateBus::start();
    let portal = MockPortal::serve(&bus.address, Behaviour::default());
    let (mut backend, _presses) = connect(&bus).expect("the portal backend starts");
    assert_eq!(backend.kind(), BackendKind::Portal);
    assert_eq!(backend.trouble(), None);
    backend.set_actions(&board());
    assert!(
        portal.wait_for(|seen| !seen.binds.is_empty()),
        "nothing bound"
    );
    let asked = portal.seen().binds[0].1.clone();
    let asked_for = |id: &str, description: &str, preferred: Option<&str>| Asked {
        id: id.into(),
        description: description.into(),
        preferred: preferred.map(str::to_owned),
    };
    assert_eq!(
        asked,
        vec![
            asked_for("stop-all", "Stop all sounds", Some("CTRL+ALT+s")),
            asked_for("sound-airhorn", "Play Air horn", Some("SHIFT+LOGO+F1")),
            asked_for("sound-drums", "Play Drums", None),
        ]
    );
    assert_eq!(backend.kind(), BackendKind::Portal);
}

#[test]
fn a_press_from_the_desktop_calls_back_with_the_actions_id() {
    let bus = PrivateBus::start();
    let portal = MockPortal::serve(&bus.address, Behaviour::default());
    let (mut backend, presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    assert!(portal.wait_for(|seen| !seen.binds.is_empty()));
    portal.activate("sound-drums");
    assert_eq!(presses.recv_timeout(Duration::from_secs(5)), Ok(2));
    portal.activate("stop-all");
    assert_eq!(presses.recv_timeout(Duration::from_secs(5)), Ok(0));
    // A shortcut the app didn't ask for (left from an older list) does nothing.
    portal.activate("sound-gone");
    assert!(presses.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn a_changed_list_is_bound_again_in_a_new_session() {
    let bus = PrivateBus::start();
    let portal = MockPortal::serve(&bus.address, Behaviour::default());
    let (mut backend, presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    assert!(portal.wait_for(|seen| seen.binds.len() == 1));
    let mut longer = board();
    longer.push(action(3, "sound-bell", "Play Bell", None));
    backend.set_actions(&longer);
    assert!(
        portal.wait_for(|seen| seen.binds.len() == 2),
        "not bound again"
    );
    {
        let seen = portal.seen();
        assert_eq!(seen.binds[1].1.len(), 4);
        assert_ne!(
            seen.binds[0].0, seen.binds[1].0,
            "the same session bound twice"
        );
        assert_eq!(seen.closed, vec![seen.binds[0].0.clone()]);
    }
    portal.activate("sound-bell");
    assert_eq!(presses.recv_timeout(Duration::from_secs(5)), Ok(3));
}

#[test]
fn the_desktops_dialog_opens_on_request() {
    let bus = PrivateBus::start();
    let portal = MockPortal::serve(&bus.address, Behaviour::default());
    let (mut backend, _presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    backend.configure();
    assert!(portal.wait_for(|seen| seen.configured == 1), "no dialog");
}

#[test]
fn an_older_portal_shows_its_dialog_by_binding_again() {
    let bus = PrivateBus::start();
    let behaviour = Behaviour {
        version: 1,
        ..Behaviour::default()
    };
    let portal = MockPortal::serve(&bus.address, behaviour);
    let (mut backend, _presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    backend.configure();
    assert!(
        portal.wait_for(|seen| seen.binds.len() == 2),
        "not bound again"
    );
    assert_eq!(portal.seen().configured, 0);
}

#[test]
fn no_portal_on_the_bus_falls_back_to_the_command_line() {
    let bus = PrivateBus::start();
    let why = connect(&bus)
        .err()
        .expect("no portal: the backend doesn't start");
    assert!(why.contains("portal"), "{why}");
    let started = ezsb_hotkeys::start_portal(Some(&bus.address), Arc::new(|_| {}));
    assert_eq!(started.backend.kind(), BackendKind::CommandLine);
    let reason = started.backend.trouble().expect("the reason is kept");
    assert_eq!(Some(reason), started.why);
}

#[test]
fn a_portal_error_falls_back_to_the_command_line() {
    let bus = PrivateBus::start();
    let behaviour = Behaviour {
        bind_response: 2,
        ..Behaviour::default()
    };
    let portal = MockPortal::serve(&bus.address, behaviour);
    let (mut backend, _presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    assert!(portal.wait_for(|seen| !seen.binds.is_empty()));
    let fell_back = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        backend.kind() == BackendKind::CommandLine
    });
    assert!(fell_back, "still on the portal after its error");
    assert!(backend.trouble().is_some());
}

#[test]
fn cancelling_the_desktops_dialog_is_no_error() {
    let bus = PrivateBus::start();
    let behaviour = Behaviour {
        bind_response: 1,
        ..Behaviour::default()
    };
    let portal = MockPortal::serve(&bus.address, behaviour);
    let (mut backend, _presses) = connect(&bus).expect("the portal backend starts");
    backend.set_actions(&board());
    assert!(portal.wait_for(|seen| !seen.binds.is_empty()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(backend.kind(), BackendKind::Portal);
    assert_eq!(backend.trouble(), None);
}
