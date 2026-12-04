//! Import from Soundux: reads Soundux's `config.json` (never writes it) and adds its tabs,
//! the stars, volumes and hotkeys of its sounds, and its settings to ez-soundboard's config.
//! Whatever has no place here is listed ([`LeftOut`]), not dropped.
//!
//! The layout is Soundux 0.2.7's (`src/helper/json/bindings.hpp`, `src/core/objects/`,
//! `src/core/enums/enums.hpp`): `data.tabs[]` with `name`, `path`, `sortMode` and `sounds[]`
//! (`name`, `path`, `hotkeys`, `hotkeySequence`, `isFavorite`, `localVolume`,
//! `remoteVolume`), and `settings`. Enums are numbers. Like Soundux, a field that is
//! missing or of the wrong type is skipped: ez-soundboard keeps what it has there.
//!
//! The import adds, it doesn't replace: a tab whose folder already is a tab is left out,
//! and so is Soundux's stop hotkey when ez-soundboard already has one. The settings Soundux
//! has one of (volumes, view, theme, language, switches) are taken from it.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::appearance::{ThemeChoice, ViewMode};
use crate::config::{Config, SoundConfig, TabConfig};
use crate::folder::{same_folder, SortMode};
use crate::import_keys::{describe, translate};
use crate::settings::{AudioSettings, MAX_VOLUME};

pub use crate::import_keys::{HotkeyProblem, KeyCodes};

/// Where Soundux keeps its config on this system: its own config folder (Linux:
/// `~/.config/Soundux/`, or under `$XDG_CONFIG_HOME`; Windows: `%APPDATA%\Soundux\`), and on
/// Linux `~/.config/Soundux/` and Soundux's Flatpak's.
pub fn locations() -> Vec<PathBuf> {
    match directories::BaseDirs::new() {
        Some(dirs) => locations_in(dirs.config_dir(), dirs.home_dir()),
        None => Vec::new(),
    }
}

/// [`locations`] for the config folder `config` and the home folder `home`.
pub fn locations_in(config: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out = vec![config.join("Soundux").join("config.json")];
    if cfg!(not(windows)) {
        // In ez-soundboard's Flatpak `config` is the sandbox's own folder; Soundux's
        // is in the host's (the manifest lets the app read the home folder).
        let host = home.join(".config/Soundux/config.json");
        if host != out[0] {
            out.push(host);
        }
        let flatpak = home.join(".var/app/io.github.Soundux/config/Soundux/config.json");
        out.push(flatpak);
    }
    out
}

/// The Soundux config to import: the most recently written of [`locations`].
pub fn find() -> Option<PathBuf> {
    find_in(&locations())
}

/// The most recently written file of `paths`; none if none is there.
pub fn find_in(paths: &[PathBuf]) -> Option<PathBuf> {
    let written = |p: &PathBuf| Some((std::fs::metadata(p).ok()?.modified().ok()?, p.clone()));
    let newest = paths
        .iter()
        .filter_map(written)
        .max_by_key(|(time, _)| *time);
    newest.map(|(_, path)| path)
}

/// What can't come over from Soundux, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// The tab's folder already is a tab.
    TabThere { tab: String },
    /// The tab's folder isn't there.
    FolderMissing { tab: String, path: String },
    /// A sound that isn't directly in its tab's folder (ez-soundboard shows only those).
    SoundOutside { tab: String, sound: String },
    /// A sound's hotkey (`keys` as Soundux names them).
    Hotkey {
        tab: String,
        sound: String,
        keys: String,
        problem: HotkeyProblem,
    },
    /// A sound's own volume (`volume`, which in Soundux replaces the app-wide one) is louder
    /// than the app-wide volume `app`: here it is a share of that, so it is held to 100 %.
    VolumeCapped {
        tab: String,
        sound: String,
        volume: u8,
        app: u8,
    },
    /// A sound went into the call at `volume` in Soundux and goes at `now` here
    /// (ez-soundboard has one volume per sound: it is set by the one you hear).
    MicVolume {
        tab: String,
        sound: String,
        volume: u8,
        now: u8,
    },
    /// The stop hotkey.
    StopKey {
        keys: String,
        problem: HotkeyProblem,
    },
    /// Soundux's stop hotkey, while ez-soundboard already has one (kept).
    StopKeyKept { keys: String },
    /// A language ez-soundboard doesn't have.
    Language { language: String },
    /// The emulated launchpad view (shown as the grid).
    LaunchpadView,
    /// Push-to-talk keys.
    PushToTalk { keys: String },
    /// Minimise to the tray.
    MinimizeToTray,
    /// Playing into chosen apps (Soundux's outputs).
    AppOutputs,
}

/// What a Soundux config adds to a config: [`Import::apply`] puts it in.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// The tabs to add after the config's own, in Soundux's order.
    pub tabs: Vec<TabConfig>,
    /// The config's settings with Soundux's in them.
    pub settings: AudioSettings,
    /// What has no place, in Soundux's order: the tabs and their sounds, then the settings.
    pub left_out: Vec<LeftOut>,
}

impl Import {
    /// Reads the Soundux config at `path` (and only reads it) against `config`.
    pub fn from_file(path: &Path, config: &Config) -> Result<Import, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("Can't read {}: {e}", path.display()))?;
        Import::from_text(&text, config, Path::is_dir)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Reads the Soundux config `text` against `config`; `folder_exists` says whether a
    /// tab's folder is there.
    pub fn from_text(
        text: &str,
        config: &Config,
        folder_exists: impl Fn(&Path) -> bool,
    ) -> Result<Import, String> {
        let json: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let tabs = json.pointer("/data/tabs").and_then(Value::as_array);
        let tabs = tabs.ok_or("not a Soundux config: it has no data.tabs")?;
        let paths = tabs.iter().filter_map(|t| t.get("path")?.as_str());
        let kind = if paths.clone().any(windows_path) {
            KeyCodes::Windows
        } else {
            KeyCodes::X11
        };
        let mut import = Import {
            tabs: Vec::new(),
            settings: config.settings.clone(),
            left_out: Vec::new(),
        };
        let empty = Value::Null;
        let settings = json.get("settings").unwrap_or(&empty);
        // The app-wide volumes the config has once the settings are in.
        let app = AppVolumes {
            local: percent(settings, "localVolume").unwrap_or(config.settings.local_volume),
            mic: percent(settings, "remoteVolume").unwrap_or(config.settings.mic_volume),
        };
        for tab in tabs {
            import.tab(tab, kind, app, config, &folder_exists);
        }
        import.settings(settings, kind);
        Ok(import)
    }

    /// Adds the tabs to `config` and takes the settings; gives what was left out.
    pub fn apply(self, config: &mut Config) -> Vec<LeftOut> {
        config.tabs.extend(self.tabs);
        config.settings = self.settings;
        self.left_out
    }

    fn tab(
        &mut self,
        tab: &Value,
        kind: KeyCodes,
        app: AppVolumes,
        config: &Config,
        folder_exists: &impl Fn(&Path) -> bool,
    ) {
        let name = text(tab, "name").to_owned();
        let path = text(tab, "path");
        let folder = Path::new(path);
        let mut known = config.tabs.iter().chain(&self.tabs).map(|t| &t.path);
        if known.any(|p| same_folder(p, folder)) {
            self.left_out.push(LeftOut::TabThere { tab: name });
            return;
        }
        if path.is_empty() || !folder_exists(folder) {
            let path = path.to_owned();
            self.left_out
                .push(LeftOut::FolderMissing { tab: name, path });
            return;
        }
        let sort = match number(tab, "sortMode") {
            Some(0) => SortMode::DateAsc,
            Some(2) => SortMode::NameAsc,
            Some(3) => SortMode::NameDesc,
            // Soundux's default.
            _ => SortMode::DateDesc,
        };
        let empty = Vec::new();
        let sounds = tab
            .get("sounds")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        let sounds = sounds
            .iter()
            .filter_map(|s| self.sound(s, &name, path, kind, app));
        let sounds = sounds.collect();
        self.tabs.push(TabConfig {
            name,
            path: folder.to_path_buf(),
            sort,
            sounds,
        });
    }

    /// The settings of the sound `sound` in the tab `tab` on the folder `folder`, if any
    /// isn't the default.
    fn sound(
        &mut self,
        sound: &Value,
        tab: &str,
        folder: &str,
        kind: KeyCodes,
        app: AppVolumes,
    ) -> Option<SoundConfig> {
        let name = text(sound, "name").to_owned();
        let Some(file) = file_in(folder, text(sound, "path"), kind) else {
            let tab = tab.to_owned();
            self.left_out
                .push(LeftOut::SoundOutside { tab, sound: name });
            return None;
        };
        let mut conf = SoundConfig::new(file);
        conf.favourite = flag(sound, "isFavorite").unwrap_or(false);
        self.volume(&mut conf, sound, tab, &name, app);
        let codes = codes(sound, "hotkeys");
        if !codes.is_empty() {
            let sequence = sound.get("hotkeySequence").and_then(Value::as_str);
            match translate(&codes, sequence, kind) {
                Ok(key) => conf.hotkey = Some(key),
                Err(problem) => self.left_out.push(LeftOut::Hotkey {
                    tab: tab.to_owned(),
                    sound: name,
                    keys: sequence
                        .filter(|s| !s.is_empty())
                        .map_or_else(|| describe(&codes, kind), str::to_owned),
                    problem,
                }),
            }
        }
        (!conf.is_default()).then_some(conf)
    }

    /// Takes the sound's own volumes. In Soundux they replace the app-wide ones; here the
    /// sound's volume is a share of the app-wide volume, for you and for the call alike.
    fn volume(
        &mut self,
        conf: &mut SoundConfig,
        sound: &Value,
        tab: &str,
        name: &str,
        app: AppVolumes,
    ) {
        let local = percent(sound, "localVolume");
        let remote = percent(sound, "remoteVolume");
        if local.is_none() && remote.is_none() {
            return;
        }
        if let Some(volume) = local {
            conf.volume = match share(volume, app.local) {
                Some(share) if share <= u32::from(MAX_VOLUME) => share as u8,
                _ => {
                    let (tab, sound) = (tab.to_owned(), name.to_owned());
                    let app = app.local;
                    self.left_out.push(LeftOut::VolumeCapped {
                        tab,
                        sound,
                        volume,
                        app,
                    });
                    MAX_VOLUME
                }
            };
        }
        let volume = remote.unwrap_or(app.mic);
        let now = of(conf.volume, app.mic);
        // A point off is rounding, not a difference anyone hears.
        if volume.abs_diff(now) > 1 {
            let (tab, sound) = (tab.to_owned(), name.to_owned());
            self.left_out.push(LeftOut::MicVolume {
                tab,
                sound,
                volume,
                now,
            });
        }
    }

    fn settings(&mut self, json: &Value, kind: KeyCodes) {
        let ours = &mut self.settings;
        let set = |to: &mut u8, key| *to = percent(json, key).unwrap_or(*to);
        set(&mut ours.local_volume, "localVolume");
        set(&mut ours.mic_volume, "remoteVolume");
        let switches = [
            (&mut ours.sync_volumes, "syncVolumes"),
            (&mut ours.overlap, "allowOverlapping"),
            (&mut ours.mute_voice, "muteDuringPlayback"),
            (&mut ours.hotkeys_tab_only, "tabHotkeysOnly"),
            (&mut ours.default_mic, "useAsDefaultDevice"),
        ];
        for (to, key) in switches {
            *to = flag(json, key).unwrap_or(*to);
        }
        ours.theme = match number(json, "theme") {
            Some(0) => ThemeChoice::System,
            Some(1) => ThemeChoice::Dark,
            Some(2) => ThemeChoice::Light,
            _ => ours.theme,
        };
        match number(json, "viewMode") {
            Some(0) => ours.view = ViewMode::List,
            Some(1) => ours.view = ViewMode::Grid,
            Some(2) => {
                ours.view = ViewMode::Grid;
                self.left_out.push(LeftOut::LaunchpadView);
            }
            _ => {}
        }
        match json.get("language") {
            Some(Value::Null) => self.settings.language = None,
            Some(Value::String(language)) => match language_tag(language) {
                Some(tag) => self.settings.language = Some(tag.to_owned()),
                None => {
                    let language = language.clone();
                    self.left_out.push(LeftOut::Language { language });
                }
            },
            _ => {}
        }
        self.stop_key(&codes(json, "stopHotkey"), kind);
        let push_to_talk = codes(json, "pushToTalkKeys");
        if !push_to_talk.is_empty() {
            let keys = describe(&push_to_talk, kind);
            self.left_out.push(LeftOut::PushToTalk { keys });
        }
        if flag(json, "minimizeToTray") == Some(true) {
            self.left_out.push(LeftOut::MinimizeToTray);
        }
        let outputs = json.get("outputs").and_then(Value::as_array);
        if outputs.is_some_and(|o| !o.is_empty())
            || flag(json, "allowMultipleOutputs") == Some(true)
        {
            self.left_out.push(LeftOut::AppOutputs);
        }
    }

    fn stop_key(&mut self, codes: &[i64], kind: KeyCodes) {
        if codes.is_empty() {
            return;
        }
        match translate(codes, None, kind) {
            Err(problem) => {
                let keys = describe(codes, kind);
                self.left_out.push(LeftOut::StopKey { keys, problem });
            }
            Ok(keys) => match &self.settings.stop_all_key {
                None => self.settings.stop_all_key = Some(keys),
                Some(ours) if *ours == keys => {}
                Some(_) => self.left_out.push(LeftOut::StopKeyKept { keys }),
            },
        }
    }
}

/// Whether `path` is a Windows path (`C:\…`, `\\server\…`).
fn windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("\\\\")
        || (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
            && matches!(bytes[2], b'\\' | b'/')
}

/// The name of the file `sound` if it is directly in the folder `folder`.
fn file_in(folder: &str, sound: &str, kind: KeyCodes) -> Option<String> {
    let seps: &[char] = match kind {
        KeyCodes::Windows => &['\\', '/'],
        KeyCodes::X11 => &['/'],
    };
    let (parent, name) = sound.rsplit_once(seps)?;
    let (parent, folder) = (parent.trim_end_matches(seps), folder.trim_end_matches(seps));
    let same = match kind {
        // Windows paths don't care about case.
        KeyCodes::Windows => parent.eq_ignore_ascii_case(folder),
        KeyCodes::X11 => parent == folder,
    };
    (same && !name.is_empty()).then(|| name.to_owned())
}

/// The language tag ez-soundboard has for Soundux's `language`.
fn language_tag(language: &str) -> Option<&'static str> {
    crate::i18n::find(language)
        .map(|l| l.tag)
        .or_else(|| crate::i18n::match_language(language))
}

fn text<'a>(json: &'a Value, key: &str) -> &'a str {
    json.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(json: &Value, key: &str) -> Option<i64> {
    json.get(key).and_then(Value::as_i64)
}

fn flag(json: &Value, key: &str) -> Option<bool> {
    json.get(key).and_then(Value::as_bool)
}

/// The app-wide volumes, in percent.
#[derive(Clone, Copy)]
struct AppVolumes {
    local: u8,
    mic: u8,
}

/// `volume` as a share of `whole` in percent, rounded; none of nothing (unless `volume` is
/// nothing too).
fn share(volume: u8, whole: u8) -> Option<u32> {
    match (volume, whole) {
        (0, _) => Some(0),
        (_, 0) => None,
        _ => Some((u32::from(volume) * 100 + u32::from(whole) / 2) / u32::from(whole)),
    }
}

/// `share` percent of `volume`, rounded.
fn of(share: u8, volume: u8) -> u8 {
    ((u32::from(share) * u32::from(volume) + 50) / 100) as u8
}

/// A volume, held to 0 to 100.
fn percent(json: &Value, key: &str) -> Option<u8> {
    number(json, key).map(|v| v.clamp(0, i64::from(MAX_VOLUME)) as u8)
}

fn codes(json: &Value, key: &str) -> Vec<i64> {
    let list = json.get(key).and_then(Value::as_array);
    list.map(|l| l.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}
