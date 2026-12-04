//! The X11 backend against a real X server: Xvfb of the test's own, keys pressed with
//! `xdotool` (both are in the dev container).

#![cfg(all(unix, not(target_os = "macos")))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use ezsb_hotkeys::{BackendKind, Hotkey, HotkeyBackend, X11Backend};

/// An X server of the test's own; killed on drop.
struct Xvfb {
    child: Child,
    display: String,
}

impl Xvfb {
    fn start() -> Xvfb {
        let mut child = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "320x240x24",
                "-nolisten",
                "tcp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb runs (run the tests in the dev container: AGENTS.md)");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let display = format!(":{}", line.trim());
        assert_ne!(display, ":", "Xvfb gave no display");
        Xvfb { child, display }
    }

    /// Runs `xdotool` on this display (`key ctrl+shift+F1` presses and lets go). The tests
    /// keep away from Ctrl+Alt+F-keys: the X server's keymap switches consoles with them.
    fn xdotool(&self, args: &[&str]) {
        let status = Command::new("xdotool")
            .args(args)
            .env("DISPLAY", &self.display)
            .status()
            .expect("xdotool runs");
        assert!(status.success(), "xdotool {args:?}");
    }

    fn backend(&self) -> (X11Backend, Receiver<u32>) {
        let (send, presses) = mpsc::channel();
        let on_press = Arc::new(move |id| {
            let _ = send.send(id);
        });
        let backend = X11Backend::connect(Some(&self.display), on_press).expect("connects");
        (backend, presses)
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn key(text: &str) -> Hotkey {
    text.parse().unwrap()
}

fn next(presses: &Receiver<u32>) -> Option<u32> {
    presses.recv_timeout(Duration::from_secs(5)).ok()
}

/// Nothing more arrives within a moment.
fn quiet(presses: &Receiver<u32>) -> bool {
    presses.recv_timeout(Duration::from_millis(300)).is_err()
}

#[test]
fn a_pressed_combination_calls_back_once_with_its_id() {
    let x = Xvfb::start();
    let (mut backend, presses) = x.backend();
    assert_eq!(backend.kind(), BackendKind::X11);
    let problems = backend.set_keys(&[(7, key("Ctrl+Shift+F1")), (9, key("Shift+A"))]);
    assert!(problems.is_empty(), "{problems:?}");

    x.xdotool(&["key", "ctrl+shift+F1"]);
    assert_eq!(next(&presses), Some(7));
    x.xdotool(&["key", "shift+a"]);
    assert_eq!(next(&presses), Some(9));
    // Without its modifiers it isn't the combination.
    x.xdotool(&["key", "F1"]);
    assert!(quiet(&presses));

    // NumLock and CapsLock don't change which combination it is.
    x.xdotool(&["key", "Num_Lock"]);
    x.xdotool(&["key", "ctrl+shift+F1"]);
    assert_eq!(next(&presses), Some(7));
    x.xdotool(&["key", "Num_Lock"]);

    // Held down, it counts once.
    x.xdotool(&["keydown", "ctrl+shift+F1"]);
    std::thread::sleep(Duration::from_millis(800));
    x.xdotool(&["keyup", "ctrl+shift+F1"]);
    assert_eq!(next(&presses), Some(7));
    assert!(quiet(&presses), "a held key played again");
}

#[test]
fn new_keys_replace_the_old_ones() {
    let x = Xvfb::start();
    let (mut backend, presses) = x.backend();
    assert!(backend.set_keys(&[(1, key("Ctrl+Shift+F1"))]).is_empty());
    assert!(backend.set_keys(&[(2, key("Ctrl+Shift+F2"))]).is_empty());
    x.xdotool(&["key", "ctrl+shift+F1"]);
    x.xdotool(&["key", "ctrl+shift+F2"]);
    assert_eq!(next(&presses), Some(2));
    assert!(quiet(&presses));

    assert!(backend.set_keys(&[]).is_empty());
    x.xdotool(&["key", "ctrl+shift+F2"]);
    assert!(quiet(&presses));
}

#[test]
fn a_combination_another_app_holds_is_a_problem_and_the_rest_work() {
    let x = Xvfb::start();
    let (mut other, _) = x.backend();
    assert!(other.set_keys(&[(1, key("Ctrl+Shift+F3"))]).is_empty());

    let (mut backend, presses) = x.backend();
    let problems = backend.set_keys(&[(5, key("Ctrl+Shift+F3")), (6, key("Ctrl+Shift+F4"))]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].id, 5);
    assert!(problems[0].reason.contains("another app"), "{problems:?}");
    x.xdotool(&["key", "ctrl+shift+F4"]);
    assert_eq!(next(&presses), Some(6));

    // Once the other app lets go, it can be taken.
    drop(other);
    let problems = backend.set_keys(&[(5, key("Ctrl+Shift+F3"))]);
    assert!(problems.is_empty(), "{problems:?}");
    x.xdotool(&["key", "ctrl+shift+F3"]);
    assert_eq!(next(&presses), Some(5));
}

#[test]
fn the_backend_tells_whether_super_is_held_and_a_super_key_needs_it() {
    let x = Xvfb::start();
    let (mut backend, presses) = x.backend();
    assert_eq!(backend.held_super(), Some(false));
    x.xdotool(&["keydown", "super"]);
    assert_eq!(backend.held_super(), Some(true));
    x.xdotool(&["keyup", "super"]);
    assert_eq!(backend.held_super(), Some(false));

    assert!(backend.set_keys(&[(3, key("Super+B"))]).is_empty());
    x.xdotool(&["key", "b"]);
    assert!(quiet(&presses), "plain B is not Super+B");
    x.xdotool(&["key", "super+b"]);
    assert_eq!(next(&presses), Some(3));
}
