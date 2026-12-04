//! "Import from Soundux": offered on the first-run screen when Soundux's config is there
//! and always in Settings; it adds Soundux's tabs, lists what it left out and only reads
//! Soundux's file.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_core::{Config, ConfigStore};

mod support;
use support::wait_for_probe;

const IMPORT: &str = "Import from Soundux";

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("import-{name}"));
    dir
}

/// A folder `root/<name>` with one sound in it, Airhorn.wav.
fn sound_folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    std::fs::copy(tone, dir.join("Airhorn.wav")).unwrap();
    dir
}

// Soundux's key codes: X11 keycodes on Linux, virtual-key codes on Windows (the import
// tells them apart by the tabs' paths, which are Windows paths there).
#[cfg(not(windows))]
const CTRL_A: &str = "[37, 38]";
#[cfg(windows)]
const CTRL_A: &str = "[162, 65]";
#[cfg(not(windows))]
const UNKNOWN_KEY: &str = "[87]";
#[cfg(windows)]
const UNKNOWN_KEY: &str = "[255]";
#[cfg(not(windows))]
const UNKNOWN_KEY_NAME: &str = "KEY_87";
#[cfg(windows)]
const UNKNOWN_KEY_NAME: &str = "KEY_255";

/// A Soundux config in `root` with the tab Memes on `memes` (Airhorn on Ctrl+A, starred;
/// Pad on a key ez-soundboard doesn't know) and the tab Gone on a folder that isn't there.
fn soundux_config(root: &Path, memes: &Path) -> PathBuf {
    // A path inside a JSON string: Windows' `\` must be escaped there.
    let json = |path: &Path| path.display().to_string().replace('\\', r"\\");
    let memes = json(memes);
    let gone = json(&root.join("Gone"));
    let (airhorn_keys, pad_keys) = (CTRL_A, UNKNOWN_KEY);
    let text = format!(
        r#"{{"data": {{"tabs": [
            {{"id": 1, "name": "Memes", "path": "{memes}", "sortMode": 2, "sounds": [
                {{"id": 1, "name": "Airhorn", "path": "{memes}/Airhorn.wav", "hotkeys": {airhorn_keys},
                  "hotkeySequence": "Control_L + a", "isFavorite": true}},
                {{"id": 2, "name": "Pad", "path": "{memes}/Pad.wav", "hotkeys": {pad_keys},
                  "hotkeySequence": ""}}]}},
            {{"id": 2, "name": "Gone", "path": "{gone}", "sounds": []}}]}},
          "settings": {{"language": null, "localVolume": 40, "theme": 1}}}}"#
    );
    let path = root.join("soundux").join("config.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// The window on the config at `config`, importing from `soundux`.
fn harness(app: App, config: &Path, soundux: Option<&Path>) -> Harness<'static, App> {
    let mut app = app.with_config(ConfigStore::open(config.to_path_buf()));
    app.set_soundux_config(soundux.map(Path::to_path_buf));
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness
}

fn click(harness: &mut Harness<App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

fn saved(config: &Path) -> Config {
    ConfigStore::open(config.to_path_buf()).config().clone()
}

#[test]
fn the_first_run_screen_offers_the_import_only_when_soundux_s_config_is_there() {
    let dir = temp("offer");
    let soundux = soundux_config(&dir, &sound_folder(&dir, "Memes"));
    let h = harness(App::default(), &dir.join("none.toml"), None);
    assert!(h.query_by_label("Welcome to ez-soundboard").is_some());
    assert!(h.query_by_label(IMPORT).is_none(), "nothing to import");

    let h = harness(App::default(), &dir.join("found.toml"), Some(&soundux));
    let found = format!(
        "Adds the tabs, stars, volumes and hotkeys from {}, and takes its settings. \
         Soundux's file stays as it is.",
        soundux.display()
    );
    assert!(h.query_by_label(&found).is_some());
    assert!(!h.get_by_label(IMPORT).accesskit_node().is_disabled());
}

#[test]
fn the_import_adds_the_tabs_and_lists_what_it_left_out_without_touching_soundux_s_file() {
    let dir = temp("first-run");
    let memes = sound_folder(&dir, "Memes");
    let soundux = soundux_config(&dir, &memes);
    let long_ago = SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
    let file = std::fs::File::options().write(true).open(&soundux).unwrap();
    file.set_modified(long_ago).unwrap();
    drop(file);
    let bytes = std::fs::read(&soundux).unwrap();
    let config = dir.join("config.toml");

    let mut h = harness(App::default(), &config, Some(&soundux));
    click(&mut h, IMPORT);
    wait_for_probe(&mut h);

    h.get_by_label("Imported. New tabs: Memes.");
    h.get_by_label("Not imported:");
    let gone = dir.join("Gone");
    h.get_by_label(&format!(
        "• Tab “Gone”: its folder {} isn't there.",
        gone.display()
    ));
    h.get_by_label(&format!(
        "• Hotkey {UNKNOWN_KEY_NAME} of “Pad” in “Memes”: ez-soundboard doesn't know that key."
    ));
    // The first-run screen's list of folders has the tab too.
    h.get_by_label("Your sound folders: Memes");

    let saved = saved(&config);
    assert_eq!(saved.tabs.len(), 1);
    let tab = &saved.tabs[0];
    assert_eq!(
        (tab.name.as_str(), tab.path.as_path()),
        ("Memes", memes.as_path())
    );
    assert_eq!(tab.sort, ezsb_core::SortMode::NameAsc);
    let airhorn = &tab.sounds[0];
    assert_eq!(airhorn.file, "Airhorn.wav");
    assert_eq!(airhorn.hotkey.as_deref(), Some("Ctrl+A"));
    assert!(airhorn.favourite);
    assert_eq!(saved.settings.local_volume, 40);
    assert_eq!(saved.settings.theme, ezsb_core::ThemeChoice::Dark);

    assert_eq!(
        std::fs::read(&soundux).unwrap(),
        bytes,
        "Soundux's file is unchanged"
    );
    let modified = std::fs::metadata(&soundux).unwrap().modified().unwrap();
    assert_eq!(modified, long_ago, "and not written");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn settings_imports_again_without_adding_a_tab_twice() {
    let dir = temp("settings");
    let soundux = soundux_config(&dir, &sound_folder(&dir, "Memes"));
    let config = dir.join("config.toml");
    let mut h = harness(App::default().without_first_run(), &config, Some(&soundux));
    click(&mut h, "Settings");
    click(&mut h, IMPORT);
    wait_for_probe(&mut h);
    h.get_by_label("Imported. New tabs: Memes.");

    click(&mut h, IMPORT);
    h.get_by_label("Imported. No new tabs.");
    h.get_by_label("• Tab “Memes”: its folder is a tab already.");
    assert_eq!(saved(&config).tabs.len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn settings_says_when_there_is_no_soundux_config_or_it_can_t_be_read() {
    let dir = temp("none");
    let mut h = harness(
        App::default().without_first_run(),
        &dir.join("a.toml"),
        None,
    );
    click(&mut h, "Settings");
    h.get_by_label("No Soundux settings found.");
    assert!(h.get_by_label(IMPORT).accesskit_node().is_disabled());

    let broken = dir.join("config.json");
    std::fs::write(&broken, "not json").unwrap();
    let mut h = harness(
        App::default().without_first_run(),
        &dir.join("b.toml"),
        Some(&broken),
    );
    click(&mut h, "Settings");
    click(&mut h, IMPORT);
    h.get_by_label_contains(&format!("Couldn't import: {}: not JSON", broken.display()));
    assert!(saved(&dir.join("b.toml")).tabs.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
