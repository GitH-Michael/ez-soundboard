//! The Windows backend against the real `RegisterHotKey` (run under Wine in the dev
//! container). A press can't be sent to a global hotkey there, so these check what is
//! taken and what is refused; the presses are checked on a Windows desktop by hand.
#![cfg(windows)]

use std::sync::Arc;

use ezsb_hotkeys::{BackendKind, HotkeyBackend, KeyProblem, WindowsBackend};

fn backend() -> WindowsBackend {
    WindowsBackend::new(Arc::new(|_| {})).expect("the hotkey thread starts")
}

#[test]
fn takes_free_keys_and_says_which_it_cant() {
    let mut backend = backend();
    assert_eq!(backend.kind(), BackendKind::Windows);
    let keys = [
        (7, "Ctrl+Alt+Shift+F13".parse().unwrap()),
        (8, "Ctrl+Alt+Shift+F30".parse().unwrap()),
        (9, "Ctrl+Alt+Shift+Plus".parse().unwrap()),
    ];
    let problems = backend.set_keys(&keys);
    assert_eq!(
        problems,
        [KeyProblem {
            id: 8,
            reason: "no key on this keyboard gives F30".into()
        }]
    );
    assert_eq!(backend.held_super(), Some(false));
}

#[test]
fn a_key_another_program_has_is_refused_and_freed_when_it_lets_go() {
    let key = [(1, "Ctrl+Alt+Shift+F14".parse().unwrap())];
    let mut first = backend();
    assert!(first.set_keys(&key).is_empty());
    let mut second = backend();
    assert_eq!(
        second.set_keys(&key),
        [KeyProblem {
            id: 1,
            reason: "another app already uses this combination".into()
        }]
    );
    // Setting new keys lets go of the old ones.
    assert!(first.set_keys(&[]).is_empty());
    assert!(second.set_keys(&key).is_empty());
    // Dropping the backend lets go too.
    drop(second);
    assert!(first.set_keys(&key).is_empty());
}
