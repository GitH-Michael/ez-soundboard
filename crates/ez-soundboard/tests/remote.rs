//! Commands from the socket, run by the app on the offline output (no window, no socket).

use std::path::{Path, PathBuf};

use ez_soundboard::{App, Command};
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::{AudioSettings, ConfigStore, SortMode, TabConfig};

const FRAMES: usize = 1024;

fn sound_folder(name: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    let dir = std::env::temp_dir().join(format!("ezsb-remote-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (from, to) in [
        ("tone.wav", "Beep.wav"),
        ("tone.ogg", "chime.ogg"),
        ("corrupt.mp3", "broken.mp3"),
    ] {
        std::fs::copy(fixtures.join(from), dir.join(to)).unwrap();
    }
    dir
}

fn app(dir: &Path) -> (App, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let tab = ezsb_core::scan_folder(dir).unwrap();
    (App::new(Some(tab), Engine::new(Box::new(output))), handle)
}

fn loud(handle: &OfflineHandle) -> bool {
    handle.render(FRAMES).local.iter().any(|s| s.abs() > 0.01)
}

fn play(target: &str) -> Command {
    Command::Play(target.into())
}

#[test]
fn play_by_name_or_id_plays_and_status_shows_it() {
    let dir = sound_folder("play");
    let (mut app, handle) = app(&dir);
    assert_eq!(app.handle(&Command::Status), Ok("nothing playing".into()));

    assert_eq!(app.handle(&play("beep")), Ok("playing 0:0 Beep".into()));
    assert!(loud(&handle));
    assert_eq!(app.handle(&play("0:2")), Ok("playing 0:2 chime".into()));
    assert_eq!(
        app.handle(&Command::Status),
        Ok("0:0 Beep\n0:2 chime".into())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stop_and_stop_all_end_sounds() {
    let dir = sound_folder("stop");
    let (mut app, handle) = app(&dir);
    app.handle(&play("Beep")).unwrap();
    app.handle(&play("chime")).unwrap();
    assert_eq!(
        app.handle(&Command::Stop("0:0".into())),
        Ok("stopped 0:0 Beep".into())
    );
    assert_eq!(app.handle(&Command::Status), Ok("0:2 chime".into()));
    assert_eq!(
        app.handle(&Command::StopAll),
        Ok("stopped everything".into())
    );
    assert_eq!(app.handle(&Command::Status), Ok("nothing playing".into()));
    handle.render(FRAMES);
    assert!(!loud(&handle));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn list_prints_tabs_and_sounds_with_ids() {
    let dir = sound_folder("list");
    let (mut app, _handle) = app(&dir);
    let name = dir.file_name().unwrap().to_string_lossy();
    assert_eq!(
        app.handle(&Command::List),
        Ok(format!("tab 0 {name}\n0:0 Beep\n0:1 broken\n0:2 chime"))
    );
    // Once a sound failed, list says so.
    assert!(app.handle(&play("broken")).is_err());
    let list = app.handle(&Command::List).unwrap();
    assert!(list.contains("0:1 broken (can't play)"), "{list}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unknown_and_unplayable_sounds_are_errors() {
    let dir = sound_folder("errors");
    let (mut app, _handle) = app(&dir);
    assert_eq!(app.handle(&play("horn")), Err("no sound 'horn'".into()));
    assert_eq!(
        app.handle(&Command::Stop("9:9".into())),
        Err("no sound '9:9'".into())
    );
    let first = app.handle(&play("broken")).unwrap_err();
    assert!(first.starts_with("can't play broken: "), "{first}");
    // A second try gives the same reason without decoding again.
    assert_eq!(app.handle(&play("broken")), Err(first));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two saved tabs, `a` (shown) and `b`, in a folder of their own with the config:
/// a: 0:0 Beep, 0:1 chime; b: 1:0 broken, 1:1 chime, 1:2 horn.
fn two_tabs(name: &str, settings: AudioSettings) -> (App, OfflineHandle, PathBuf) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    let root = std::env::temp_dir().join(format!("ezsb-remote-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (folder, from, to) in [
        ("a", "tone.wav", "Beep.wav"),
        ("a", "tone.ogg", "chime.ogg"),
        ("b", "corrupt.mp3", "broken.mp3"),
        ("b", "tone.wav", "chime.wav"),
        ("b", "tone.ogg", "horn.ogg"),
    ] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::copy(fixtures.join(from), root.join(folder).join(to)).unwrap();
    }
    let mut store = ConfigStore::open(root.join("config.toml"));
    for folder in ["a", "b"] {
        store.config_mut().tabs.push(TabConfig {
            name: folder.into(),
            path: root.join(folder),
            sort: SortMode::default(),
            ..TabConfig::default()
        });
    }
    store.config_mut().settings = settings;
    store.save().unwrap();
    let (output, handle) = OfflineOutput::new(48_000);
    let app = App::new(None, Engine::new(Box::new(output)))
        .with_config(ConfigStore::open(root.join("config.toml")));
    (app, handle, root)
}

#[test]
fn list_prints_every_tab_and_ids_reach_a_tab_that_is_not_shown() {
    let (mut app, handle, root) = two_tabs("second-tab", AudioSettings::default());
    assert_eq!(
        app.handle(&Command::List),
        Ok("tab 0 a\n0:0 Beep\n0:1 chime\ntab 1 b\n1:0 broken\n1:1 chime\n1:2 horn".into())
    );
    assert_eq!(app.handle(&play("1:2")), Ok("playing 1:2 horn".into()));
    assert!(loud(&handle));
    assert_eq!(app.handle(&Command::Status), Ok("1:2 horn".into()));
    assert_eq!(
        app.handle(&Command::Stop("horn".into())),
        Ok("stopped 1:2 horn".into())
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_name_plays_its_first_match_across_tabs() {
    let (mut app, _handle, root) = two_tabs("first-match", AudioSettings::default());
    // Only in the second tab.
    assert_eq!(app.handle(&play("horn")), Ok("playing 1:2 horn".into()));
    assert_eq!(app.handle(&play("HORN")), Ok("playing 1:2 horn".into()));
    // In both tabs: the first one wins.
    assert_eq!(app.handle(&play("chime")), Ok("playing 0:1 chime".into()));
    assert_eq!(app.handle(&play("1:1")), Ok("playing 1:1 chime".into()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_broken_sound_in_any_tab_answers_an_error_and_never_opens_the_output() {
    let (mut app, handle, root) = two_tabs("broken", AudioSettings::default());
    let why = app.handle(&play("broken")).unwrap_err();
    assert!(why.starts_with("can't play broken: "), "{why}");
    assert_eq!(app.handle(&play("1:0")), Err(why));
    assert_eq!(handle.times_opened(), 0);
    assert_eq!(app.handle(&Command::Status), Ok("nothing playing".into()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_play_command_follows_the_overlap_setting() {
    let (mut app, _handle, root) = two_tabs("overlap", AudioSettings::default());
    app.handle(&play("Beep")).unwrap();
    app.handle(&play("horn")).unwrap();
    assert_eq!(
        app.handle(&Command::Status),
        Ok("0:0 Beep\n1:2 horn".into())
    );
    std::fs::remove_dir_all(root).unwrap();

    let no_overlap = AudioSettings {
        overlap: false,
        ..AudioSettings::default()
    };
    let (mut app, _handle, root) = two_tabs("no-overlap", no_overlap);
    app.handle(&play("Beep")).unwrap();
    app.handle(&play("horn")).unwrap();
    assert_eq!(app.handle(&Command::Status), Ok("1:2 horn".into()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_empty_board_lists_nothing() {
    let mut app = App::default();
    assert_eq!(app.handle(&Command::List), Ok("no sounds".into()));
    assert_eq!(app.handle(&Command::Show), Ok("shown".into()));
}

/// The socket thread runs commands itself: a minimised or hidden window may get no frame
/// (Wayland sends none), and a command must not wait for one. No frame ever runs here, so a
/// command that waited for one would never be answered: the client gives up after its own
/// reply limit (15 s) and `send` fails. That, not a wall-clock limit, is what fails the
/// test; a busy machine only makes the reply slow (4.3 s at a load of ~40), which is logged.
#[cfg(unix)]
#[test]
fn commands_are_answered_while_the_window_draws_no_frame() {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use ez_soundboard::ipc::{self, Claim};

    let dir = sound_folder("no-frame");
    let (app, handle) = app(&dir);
    let app = Arc::new(Mutex::new(app));
    let path = dir.join("ez-soundboard.sock");
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    let ctx = eframe::egui::Context::default();
    let (shell, _wakes) = ez_soundboard::Shell::new();
    shell.attach(ctx.clone());
    ez_soundboard::serve(server, app.clone(), shell).unwrap();

    let start = Instant::now();
    let reply = ipc::send(&path, &play("chime"))
        .unwrap_or_else(|e| panic!("no reply without a frame: {e:?}"));
    let waited = start.elapsed();
    if waited > Duration::from_secs(5) {
        eprintln!("slow: the first reply took {:.1} s", waited.as_secs_f32());
    }
    assert_eq!(reply, Ok("playing 0:2 chime".into()));
    assert!(loud(&handle));
    let reply = ipc::send(&path, &Command::Status).unwrap();
    assert_eq!(reply, Ok("0:2 chime".into()));
    // `show` asks the window to come forward the next time it runs.
    assert_eq!(
        ipc::send(&path, &Command::Show).unwrap(),
        Ok("shown".into())
    );
    assert_eq!(ctx.cumulative_pass_nr(), 0, "no frame ran");
    std::fs::remove_dir_all(dir).unwrap();
}
