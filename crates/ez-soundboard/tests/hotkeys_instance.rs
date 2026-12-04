//! Global hotkeys in the real binary under its own Xvfb: `xdotool key` presses an assigned
//! combination while no window of the app has the keyboard, and `status` over the socket
//! tells what plays. Needs Xvfb and xdotool on PATH (the dev container has both). The keys
//! are Ctrl+Shift+F-keys: Xvfb's keymap switches consoles with Ctrl+Alt+F-keys.

#![cfg(all(unix, not(target_os = "macos")))]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use common::{wait_until, write_tone, Xvfb};
use ezsb_core::{ConfigStore, SoundConfig, TabConfig};

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");

/// The app on a config of two tabs, each with a 10 s `long.wav`: First's on Ctrl+Shift+F5,
/// Second's on Ctrl+Shift+F6, and Stop all on Ctrl+Shift+F7. Killed on drop.
struct Board {
    dir: PathBuf,
    child: Child,
    x: Xvfb,
}

impl Board {
    fn start(name: &str, tab_only: bool) -> Board {
        let dir =
            std::env::temp_dir().join(format!("ezsb-hotkeys-x-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        let mut store = ConfigStore::open(dir.join("config.toml"));
        for (tab, key) in [("First", "Ctrl+Shift+F5"), ("Second", "Ctrl+Shift+F6")] {
            let folder = dir.join(tab);
            std::fs::create_dir_all(&folder).unwrap();
            write_tone(&folder.join("long.wav"), 440.0, 10);
            store.config_mut().tabs.push(TabConfig {
                name: tab.into(),
                path: folder,
                sounds: vec![SoundConfig {
                    hotkey: Some(key.into()),
                    ..SoundConfig::new("long.wav")
                }],
                ..TabConfig::default()
            });
        }
        let settings = &mut store.config_mut().settings;
        settings.stop_all_key = Some("Ctrl+Shift+F7".into());
        settings.hotkeys_tab_only = tab_only;
        store.save().unwrap();

        let x = Xvfb::start();
        let child = Command::new(BIN)
            .args(["--output", "null", "--config"])
            .arg(dir.join("config.toml"))
            .env("DISPLAY", &x.display)
            .env("XDG_RUNTIME_DIR", dir.join("run"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_SESSION_TYPE")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("binary runs");
        let mut board = Board { dir, child, x };
        let Board { dir, child, .. } = &mut board;
        wait_until("the app answers on the socket", || {
            assert!(child.try_wait().unwrap().is_none(), "the app exited");
            cli_in(dir, &["status"]).status.success()
        });
        board
    }

    fn cli(&self, args: &[&str]) -> Output {
        cli_in(&self.dir, args)
    }

    fn status(&self) -> String {
        let out = self.cli(&["status"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn key(&self, combination: &str) {
        let status = Command::new("xdotool")
            .args(["key", combination])
            .env("DISPLAY", &self.x.display)
            .status()
            .expect("xdotool runs");
        assert!(status.success(), "xdotool key {combination}");
    }

    /// Presses `combination` until `status` says `want`: the app grabs its keys in its
    /// first frames, so the first press may come before them, and on a busy machine those
    /// frames can take many seconds. Each new status is logged, shown if the test fails.
    fn press_until(&self, combination: &str, want: &str) {
        let mut last = None;
        wait_until(&format!("{combination} gives {want:?}"), || {
            self.key(combination);
            std::thread::sleep(Duration::from_millis(200));
            // A press that came late may have started the sound a second time.
            let mut status: Vec<String> = self.status().lines().map(str::to_owned).collect();
            status.dedup();
            let status = status.join("\n") + "\n";
            if last.as_ref() != Some(&status) {
                eprintln!("{combination}: status says {status:?}");
            }
            let done = status == want;
            last = Some(status);
            done
        });
    }
}

/// Runs the binary's command line against the app whose runtime folder is in `dir`.
fn cli_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .output()
        .expect("binary runs")
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn an_assigned_key_plays_its_sound_and_the_stop_key_stops_everything() {
    let board = Board::start("play", false);
    board.press_until("ctrl+shift+F5", "0:0 long\n");
    // Without "only for current tab" a key of the other tab plays too.
    board.press_until("ctrl+shift+F6", "0:0 long\n1:0 long\n");
    board.press_until("ctrl+shift+F7", "nothing playing\n");
    // Its modifiers are part of it: F5 alone is no hotkey.
    board.key("F5");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(board.status(), "nothing playing\n");
}

#[test]
fn with_tab_only_on_a_key_of_another_tab_does_nothing() {
    let board = Board::start("tab-only", true);
    // First is the open tab: its key works, which also shows the keys are grabbed.
    board.press_until("ctrl+shift+F5", "0:0 long\n");
    board.press_until("ctrl+shift+F7", "nothing playing\n");
    board.key("ctrl+shift+F6");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(board.status(), "nothing playing\n", "Second's key played");
}
