//! Import from Soundux: hand-written `config.json` files (Linux key codes, Windows key
//! codes) import to the expected config, what can't come over is listed, and Soundux's
//! file is only read.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ezsb_core::import::{find_in, locations_in, HotkeyProblem, Import, LeftOut};
use ezsb_core::{Config, TabConfig};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

fn expected(name: &str) -> Config {
    toml::from_str(&fixture(name)).unwrap()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn s(text: &str) -> String {
    text.to_owned()
}

fn hotkey(tab: &str, sound: &str, keys: &str, problem: HotkeyProblem) -> LeftOut {
    LeftOut::Hotkey {
        tab: s(tab),
        sound: s(sound),
        keys: s(keys),
        problem,
    }
}

/// A sound's own volume, `volume` in Soundux, is held to `app`, the app-wide one.
fn capped(tab: &str, sound: &str, volume: u8, app: u8) -> LeftOut {
    LeftOut::VolumeCapped {
        tab: s(tab),
        sound: s(sound),
        volume,
        app,
    }
}

/// A sound played into the call at `volume` in Soundux and at `now` here.
fn mic(tab: &str, sound: &str, volume: u8, now: u8) -> LeftOut {
    LeftOut::MicVolume {
        tab: s(tab),
        sound: s(sound),
        volume,
        now,
    }
}

#[test]
fn a_linux_config_imports_to_the_expected_config() {
    let mut config = Config::default();
    config.tabs.push(TabConfig {
        name: s("My music"),
        path: "/home/ada/Music".into(),
        ..TabConfig::default()
    });
    let exists = |path: &Path| path != Path::new("/home/ada/Old");

    let import = Import::from_text(&fixture("soundux-linux.json"), &config, exists).unwrap();
    let left_out = import.apply(&mut config);

    assert_eq!(config, expected("soundux-linux.toml"));
    let memes = "Memes";
    assert_eq!(
        left_out,
        vec![
            capped(memes, "airhorn", 80, 40),
            mic(memes, "airhorn", 80, 70),
            hotkey(memes, "numpad", "KP_1", HotkeyProblem::UnknownKey),
            hotkey(memes, "chord", "a + s", HotkeyProblem::MoreThanOneKey),
            LeftOut::SoundOutside {
                tab: s(memes),
                sound: s("nested")
            },
            mic(memes, "loud", 100, 53),
            hotkey(memes, "mouse", "KEY_3", HotkeyProblem::MouseButton),
            LeftOut::FolderMissing {
                tab: s("Gone"),
                path: s("/home/ada/Old")
            },
            LeftOut::TabThere { tab: s("Music") },
            capped("Clips", "clap", 100, 40),
            LeftOut::LaunchpadView,
            LeftOut::PushToTalk { keys: s("Alt") },
            LeftOut::MinimizeToTray,
            LeftOut::AppOutputs,
        ]
    );
}

#[test]
fn a_windows_config_imports_to_the_expected_config() {
    let mut config = Config::default();
    let import =
        Import::from_text(&fixture("soundux-windows.json"), &config, |_: &Path| true).unwrap();
    let left_out = import.apply(&mut config);

    assert_eq!(config, expected("soundux-windows.toml"));
    let tab = "Sounds";
    assert_eq!(
        left_out,
        vec![
            mic(tab, "horn", 40, 60),
            hotkey(tab, "pad", "Num 0", HotkeyProblem::UnknownKey),
            hotkey(tab, "click", "KEY_2", HotkeyProblem::MouseButton),
            LeftOut::SoundOutside {
                tab: s(tab),
                sound: s("far")
            },
        ]
    );
}

#[test]
fn an_app_wide_volume_of_zero_holds_the_sound_s_own_volume() {
    let mut config = Config::default();
    let text = r#"{"data": {"tabs": [{"name": "T", "path": "/home/ada/T", "sounds": [
        {"name": "a", "path": "/home/ada/T/a.wav", "localVolume": 30, "isFavorite": true},
        {"name": "b", "path": "/home/ada/T/b.wav", "localVolume": 0, "isFavorite": true}
    ]}]}, "settings": {"localVolume": 0, "remoteVolume": 0}}"#;

    let left_out = Import::from_text(text, &config, |_: &Path| true)
        .unwrap()
        .apply(&mut config);

    let volumes: Vec<_> = config.tabs[0].sounds.iter().map(|s| s.volume).collect();
    assert_eq!(volumes, [100, 0]);
    assert_eq!(left_out, vec![capped("T", "a", 30, 0)]);
}

#[test]
fn a_volume_missing_from_soundux_s_settings_is_measured_against_ours() {
    let mut config = Config::default();
    config.settings.local_volume = 50;
    config.settings.mic_volume = 80;
    let text = r#"{"data": {"tabs": [{"name": "T", "path": "/home/ada/T", "sounds": [
        {"name": "a", "path": "/home/ada/T/a.wav", "localVolume": 25, "remoteVolume": 40}
    ]}]}, "settings": {}}"#;

    let left_out = Import::from_text(text, &config, |_: &Path| true)
        .unwrap()
        .apply(&mut config);

    assert_eq!(config.tabs[0].sounds[0].volume, 50);
    assert!(left_out.is_empty(), "{left_out:?}");
}

#[test]
fn a_stop_key_already_set_stays_and_soundux_s_is_listed() {
    let mut config = Config::default();
    config.settings.stop_all_key = Some(s("Ctrl+S"));
    let text = r#"{"data": {"tabs": []}, "settings": {"stopHotkey": [37, 40]}}"#;

    let left_out = Import::from_text(text, &config, |_: &Path| true)
        .unwrap()
        .apply(&mut config);

    assert_eq!(config.settings.stop_all_key.as_deref(), Some("Ctrl+S"));
    assert_eq!(left_out, vec![LeftOut::StopKeyKept { keys: s("Ctrl+D") }]);
}

#[test]
fn a_stop_key_that_can_t_be_used_is_listed() {
    let mut config = Config::default();
    let text = r#"{"data": {"tabs": []}, "settings": {"stopHotkey": [37, 87]}}"#;

    let left_out = Import::from_text(text, &config, |_: &Path| true)
        .unwrap()
        .apply(&mut config);

    assert_eq!(config.settings.stop_all_key, None);
    let problem = HotkeyProblem::UnknownKey;
    let keys = s("Ctrl + KEY_87");
    assert_eq!(left_out, vec![LeftOut::StopKey { keys, problem }]);
}

#[test]
fn missing_settings_keep_what_ez_soundboard_has() {
    let mut config = Config::default();
    config.settings.local_volume = 33;
    config.settings.language = Some(s("ja"));
    let before = config.settings.clone();
    let text = r#"{"data": {"tabs": []}, "settings": {}}"#;

    let left_out = Import::from_text(text, &config, |_: &Path| true)
        .unwrap()
        .apply(&mut config);

    assert_eq!(config.settings, before);
    assert!(left_out.is_empty());
}

#[test]
fn a_file_that_is_not_a_soundux_config_is_refused() {
    let config = Config::default();
    for text in ["", "not json", "{}", r#"{"data": {"tabs": 3}}"#] {
        assert!(Import::from_text(text, &config, |_: &Path| true).is_err());
    }
    let missing = temp("missing").join("config.json");
    let error = Import::from_file(&missing, &config).unwrap_err();
    assert!(error.contains("config.json"), "{error}");
}

#[test]
fn soundux_s_file_is_only_read() {
    let dir = temp("read-only");
    let sounds = dir.join("Sounds");
    std::fs::create_dir_all(&sounds).unwrap();
    let text = fixture("soundux-linux.json").replace(
        "/home/ada/Sounds/Memes",
        &sounds.to_str().unwrap().replace('\\', r"\\"),
    );
    let file = dir.join("config.json");
    std::fs::write(&file, &text).unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();

    let mut config = Config::default();
    let import = Import::from_file(&file, &config).unwrap();
    import.apply(&mut config);

    assert_eq!(config.tabs[0].path, sounds);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        modified
    );
}

#[test]
fn soundux_s_config_is_looked_for_in_its_places_newest_first() {
    let places = locations_in(Path::new("/conf"), Path::new("/home/ada"));
    assert_eq!(places[0], Path::new("/conf/Soundux/config.json"));
    if cfg!(not(windows)) {
        // Inside ez-soundboard's own Flatpak the config folder is its sandbox's
        // (`~/.var/app/<id>/config`): the host's `~/.config` is looked in too.
        let host = "/home/ada/.config/Soundux/config.json";
        let flatpak = "/home/ada/.var/app/io.github.Soundux/config/Soundux/config.json";
        assert_eq!(places[1..], [PathBuf::from(host), PathBuf::from(flatpak)]);
        let at_home = locations_in(Path::new("/home/ada/.config"), Path::new("/home/ada"));
        assert_eq!(at_home[1..], [PathBuf::from(flatpak)], "no place twice");
    }

    let dir = temp("find");
    let (old, new) = (dir.join("old.json"), dir.join("new.json"));
    for (path, age) in [(&old, 7200), (&new, 60)] {
        std::fs::write(path, "{}").unwrap();
        let time = SystemTime::now() - Duration::from_secs(age);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }
    let gone = dir.join("gone.json");
    assert_eq!(
        find_in(&[old.clone(), new.clone(), gone.clone()]),
        Some(new)
    );
    assert_eq!(find_in(&[gone.clone(), old.clone()]), Some(old));
    assert_eq!(find_in(&[gone]), None);
}
