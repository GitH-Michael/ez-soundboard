use super::*;
use crate::appearance::{ThemeChoice, ViewMode};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-config-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tab(name: &str, path: &str, sort: SortMode) -> TabConfig {
    TabConfig {
        name: name.into(),
        path: path.into(),
        sort,
        ..TabConfig::default()
    }
}

fn two_tabs() -> Config {
    Config {
        tabs: vec![
            tab("Memes", "/sounds/memes", SortMode::DateDesc),
            tab("Music", "/sounds/music", SortMode::NameAsc),
        ],
        ..Config::default()
    }
}

#[test]
fn a_missing_file_is_the_empty_config() {
    let dir = temp_dir("missing");
    let store = ConfigStore::open(dir.join("config.toml"));
    assert_eq!(store.config(), &Config::default());
    assert_eq!(store.problem(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn save_then_open_round_trips_and_creates_the_folder() {
    let dir = temp_dir("round-trip");
    let path = dir.join("sub/config.toml");
    let mut store = ConfigStore::open(path.clone());
    *store.config_mut() = two_tabs();
    store.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("version = 1\n"), "{text}");
    assert!(text.contains("sort = \"date-desc\""), "{text}");
    let again = ConfigStore::open(path.clone());
    assert_eq!(again.config(), &two_tabs());
    assert_eq!(again.problem(), None);
    assert!(!temp_path(&path).exists(), "the temp file was renamed");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_crash_between_temp_write_and_rename_leaves_the_old_config() {
    let dir = temp_dir("crash");
    let path = dir.join("config.toml");
    save(&path, &two_tabs()).unwrap();

    // The process dies after writing the temp file, before the rename.
    let mut newer = two_tabs();
    newer.tabs.clear();
    let temp = write_temp(&path, &newer).unwrap();
    assert!(temp.exists());

    let store = ConfigStore::open(path.clone());
    assert_eq!(store.config(), &two_tabs());
    assert_eq!(store.problem(), None);
    // The next save goes through and replaces the stale temp file.
    store.save().unwrap();
    assert_eq!(ConfigStore::open(path).config(), &two_tabs());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_save_goes_through_the_temp_file_and_a_failed_one_leaves_the_old_config() {
    let dir = temp_dir("atomic");
    let path = dir.join("config.toml");
    save(&path, &two_tabs()).unwrap();
    let before = std::fs::read(&path).unwrap();

    // A folder where the temp file goes: a save that really writes there first must fail.
    std::fs::create_dir(temp_path(&path)).unwrap();
    let mut newer = two_tabs();
    newer.tabs.clear();
    assert!(save(&path, &newer).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_newer_version_is_read_but_never_overwritten() {
    let dir = temp_dir("newer");
    let path = dir.join("config.toml");
    let text = "version = 2\nshiny = true\n\n[[tabs]]\nname = \"Memes\"\npath = \"/m\"\n";
    std::fs::write(&path, text).unwrap();

    let mut store = ConfigStore::open(path.clone());
    assert_eq!(store.config().tabs, [tab("Memes", "/m", SortMode::NameAsc)]);
    let problem = store.problem().expect("the user is told").to_owned();
    assert!(problem.contains("newer ez-soundboard"), "{problem}");
    assert!(problem.contains("not saved"), "{problem}");

    store.config_mut().tabs.clear();
    assert_eq!(store.save(), Err(problem));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(!temp_path(&path).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unreadable_file_is_not_overwritten() {
    let dir = temp_dir("broken");
    let path = dir.join("config.toml");
    for text in ["version = [", "version = \"one\"\n", "tabs = 3\n"] {
        std::fs::write(&path, text).unwrap();
        let store = ConfigStore::open(path.clone());
        assert_eq!(store.config(), &Config::default(), "{text}");
        let problem = store.problem().expect("the user is told");
        assert!(problem.starts_with("Can't read the config"), "{problem}");
        assert!(store.save().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_without_version_or_sort_reads_with_defaults() {
    let dir = temp_dir("defaults");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[[tabs]]\nname = \"A\"\npath = \"/a\"\n").unwrap();
    let store = ConfigStore::open(path);
    assert_eq!(store.config().version, CONFIG_VERSION);
    assert_eq!(store.config().tabs, [tab("A", "/a", SortMode::NameAsc)]);
    assert_eq!(store.config().settings, AudioSettings::default());
    assert_eq!(store.problem(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sound_settings_round_trip_and_missing_ones_take_defaults() {
    let dir = temp_dir("settings");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[settings]\nmic_volume = 40\noverlap = false\n").unwrap();
    let store = ConfigStore::open(path.clone());
    let read = &store.config().settings;
    assert_eq!((read.local_volume, read.mic_volume), (100, 40));
    assert!(!read.overlap && !read.sync_volumes);
    assert_eq!(read.output_device, None);
    assert!(
        !read.mute_voice,
        "a file from before the option leaves it off"
    );

    let mut config = two_tabs();
    config.settings = AudioSettings {
        local_volume: 25,
        mic_volume: 25,
        sync_volumes: true,
        overlap: false,
        output_device: Some("Headphones".into()),
        close_to_tray: false,
        language: Some("ja".into()),
        view: ViewMode::List,
        theme: ThemeChoice::Light,
        stop_all_key: Some("Ctrl+F12".into()),
        hotkeys_tab_only: true,
        mute_voice: true,
        default_mic: false,
        first_run_done: true,
        start_with_windows: false,
    };
    save(&path, &config).unwrap();
    assert_eq!(ConfigStore::open(path).config(), &config);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn view_and_theme_read_from_the_file_and_default_to_grid_and_system() {
    let dir = temp_dir("appearance");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[settings]\nview = \"list\"\ntheme = \"light\"\n").unwrap();
    let read = ConfigStore::open(path.clone()).config().settings.clone();
    assert_eq!(
        (read.view, read.theme),
        (ViewMode::List, ThemeChoice::Light)
    );

    std::fs::write(&path, "[settings]\nmic_volume = 40\n").unwrap();
    let read = ConfigStore::open(path).config().settings.clone();
    assert_eq!(
        (read.view, read.theme),
        (ViewMode::Grid, ThemeChoice::System)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn per_sound_settings_round_trip_under_their_tab() {
    let dir = temp_dir("sounds");
    let path = dir.join("config.toml");
    let mut config = two_tabs();
    config.tabs[0].sounds = vec![
        SoundConfig {
            file: "boom.wav".into(),
            favourite: true,
            ..SoundConfig::default()
        },
        SoundConfig {
            file: "quiet.ogg".into(),
            volume: 50,
            ..SoundConfig::default()
        },
    ];
    assert!(
        !config.tabs[0].sounds[0].is_default(),
        "a favourite is a setting"
    );
    assert!(
        !config.tabs[0].sounds[1].is_default(),
        "half volume is a setting"
    );
    save(&path, &config).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("[[tabs.sounds]]").count(), 2, "{text}");
    assert_eq!(ConfigStore::open(path).config(), &config);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hotkeys_round_trip_and_none_are_written_when_unset() {
    let dir = temp_dir("hotkeys");
    let path = dir.join("config.toml");
    let mut config = two_tabs();
    config.tabs[0].sounds = vec![SoundConfig {
        file: "boom.wav".into(),
        hotkey: Some("Ctrl+Alt+B".into()),
        ..SoundConfig::default()
    }];
    assert!(
        !config.tabs[0].sounds[0].is_default(),
        "a hotkey is a setting"
    );
    config.settings.stop_all_key = Some("Ctrl+Alt+S".into());
    config.settings.hotkeys_tab_only = true;
    save(&path, &config).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("hotkey = \"Ctrl+Alt+B\""), "{text}");
    assert!(text.contains("stop_all_key = \"Ctrl+Alt+S\""), "{text}");
    assert_eq!(ConfigStore::open(path.clone()).config(), &config);

    // Unset, nothing is written and an old file reads as no hotkeys, every tab's working.
    save(&path, &two_tabs()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("hotkey =") && !text.contains("stop_all"),
        "{text}"
    );
    let read = ConfigStore::open(path).config().settings.clone();
    assert_eq!((read.stop_all_key, read.hotkeys_tab_only), (None, false));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_tab_without_sound_settings_writes_none_and_missing_fields_take_defaults() {
    let dir = temp_dir("sound-defaults");
    let path = dir.join("config.toml");
    save(&path, &two_tabs()).unwrap();
    assert!(!std::fs::read_to_string(&path)
        .unwrap()
        .contains("tabs.sounds"));

    let text = "[[tabs]]\nname = \"A\"\npath = \"/a\"\n[[tabs.sounds]]\nfile = \"x.wav\"\n";
    std::fs::write(&path, text).unwrap();
    let store = ConfigStore::open(path);
    let sound = &store.config().tabs[0].sounds[0];
    assert_eq!(sound.file, "x.wav");
    assert!(!sound.favourite);
    assert_eq!(sound.volume, 100);
    assert!(sound.is_default());
    assert_eq!(store.problem(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_default_path_is_config_toml_in_an_ez_soundboard_folder() {
    if let Some(path) = default_path() {
        assert!(path.ends_with("ez-soundboard/config.toml"), "{path:?}");
    }
}
