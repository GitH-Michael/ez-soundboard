//! The "make the virtual mic the default microphone" option and the first-run flag, as the
//! app keeps them (no PipeWire here: the PipeWire side is `tests/default_mic.rs`).

use std::path::{Path, PathBuf};

use ez_soundboard::{App, Command};
use ezsb_audio::{Engine, OfflineOutput};
use ezsb_core::ConfigStore;

fn config(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-option-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("config.toml")
}

fn app(path: &Path) -> App {
    let (output, _) = OfflineOutput::new(48_000);
    let store = ConfigStore::open(path.to_path_buf());
    App::new(None, Engine::new(Box::new(output))).with_config(store)
}

fn saved(path: &Path) -> ezsb_core::AudioSettings {
    ConfigStore::open(path.to_path_buf())
        .config()
        .settings
        .clone()
}

#[test]
fn a_new_config_has_the_option_on_and_the_first_run_ahead() {
    let path = config("new");
    let app = app(&path);
    assert!(app.default_mic());
    assert!(app.first_run_pending());
    assert!(app.show_first_run());
}

#[test]
fn the_option_is_saved() {
    let path = config("saved");
    let mut app = app(&path);
    app.set_default_mic(false);
    assert!(!app.default_mic());
    assert!(!saved(&path).default_mic);
    app.set_default_mic(true);
    assert!(saved(&path).default_mic);
    assert!(
        !saved(&path).first_run_done,
        "the option alone doesn't finish the first run"
    );
}

#[test]
fn finishing_the_first_run_is_saved_and_it_can_be_shown_again() {
    let path = config("first-run");
    let mut app = app(&path);
    app.finish_first_run();
    assert!(!app.first_run_pending());
    assert!(!app.show_first_run());
    assert!(saved(&path).first_run_done);
    assert!(!self::app(&path).first_run_pending(), "it stays finished");
    // Reopened from Settings: shown again, and finishing it again closes it.
    app.reopen_first_run();
    assert!(app.show_first_run());
    assert!(!app.first_run_pending());
    app.finish_first_run();
    assert!(!app.show_first_run());
}

#[test]
fn the_socket_turns_the_option_on_and_off() {
    let path = config("socket");
    let mut app = app(&path);
    assert_eq!(
        app.handle(&Command::DefaultMic(false)),
        Ok("default mic off".into())
    );
    assert!(!saved(&path).default_mic);
    assert_eq!(
        app.handle(&Command::DefaultMic(true)),
        Ok("default mic on".into())
    );
    assert!(saved(&path).default_mic);
    assert_eq!(app.handle(&Command::Quit), Ok("quitting".into()));
}
