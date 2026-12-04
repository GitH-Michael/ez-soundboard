//! The saved config: the tabs and the settings, one TOML file in the platform's config
//! folder (`~/.config/ez-soundboard/config.toml` on Linux).
//!
//! The file carries a `version`. A file from a newer ez-soundboard is read as far as it
//! can be but never written over, and neither is a file that can't be read: the user is
//! told instead ([`ConfigStore::problem`]). Every write goes to a temp file next to the
//! config first and is then renamed over it, so a crash mid-write leaves the old file.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::folder::SortMode;
use crate::settings::AudioSettings;

/// The config version this build writes and understands.
pub const CONFIG_VERSION: u32 = 1;

/// Everything ez-soundboard keeps between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The format version of the file ([`CONFIG_VERSION`] when written by this build).
    pub version: u32,
    /// The tabs, in the order they are shown.
    pub tabs: Vec<TabConfig>,
    /// App-wide settings: volumes, their sync, overlap and the output device.
    pub settings: AudioSettings,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            version: CONFIG_VERSION,
            tabs: Vec::new(),
            settings: AudioSettings::default(),
        }
    }
}

/// One saved tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabConfig {
    /// The name shown on the tab.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
    /// The order of the sounds.
    #[serde(default)]
    pub sort: SortMode,
    /// Settings of single sounds in the folder: only sounds with a setting that isn't the
    /// default have an entry. An entry stays when its file is gone, so the setting comes
    /// back with the file.
    ///
    /// These settings belong to the tab, not to the file: two tabs on one folder (a config
    /// can hold them) each keep their own volume and star for the same file. A sound plays
    /// at the volume of the tab it is played from (over the socket: the tab in its
    /// `<tab>:<sound>` id, or the first tab that has a sound of that name).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundConfig>,
}

/// The settings of one sound in a tab's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundConfig {
    /// The file name inside the tab's folder (not a path, not a position).
    pub file: String,
    /// Starred: shown in the favourites.
    pub favourite: bool,
    /// The sound's own volume in percent, 0 to 100, like the app-wide volumes.
    pub volume: u8,
    /// The global key combination that plays it (`Ctrl+Alt+F1`); `None`: no hotkey.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
}

impl Default for SoundConfig {
    fn default() -> SoundConfig {
        SoundConfig {
            file: String::new(),
            favourite: false,
            volume: crate::settings::MAX_VOLUME,
            hotkey: None,
        }
    }
}

impl SoundConfig {
    /// The settings of the file `file`, all at their defaults.
    pub fn new(file: impl Into<String>) -> SoundConfig {
        SoundConfig {
            file: file.into(),
            ..SoundConfig::default()
        }
    }

    /// Whether every setting is at its default (such an entry isn't kept).
    pub fn is_default(&self) -> bool {
        *self == SoundConfig::new(self.file.clone())
    }
}

/// Where the config lives by default: `config.toml` in the platform's config folder for
/// ez-soundboard (`%APPDATA%\ez-soundboard\config.toml` on Windows, without the extra
/// `config` folder `directories` puts there). None if the system has no home folder.
pub fn default_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let folder = directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("ez-soundboard"));
    #[cfg(not(windows))]
    let folder = directories::ProjectDirs::from("", "", "ez-soundboard")
        .map(|dirs| dirs.config_dir().to_path_buf());
    folder.map(|folder| folder.join("config.toml"))
}

/// The temp file a save writes before renaming it over `path`: same folder, so the rename
/// stays on one file system.
pub fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// First half of a save: writes `config` to the temp file next to `path` and flushes it
/// to disk. `path` itself is not touched until [`commit`].
pub fn write_temp(path: &Path, config: &Config) -> io::Result<PathBuf> {
    let text = toml::to_string(config).map_err(io::Error::other)?;
    write_temp_text(path, &text)
}

/// [`write_temp`] for any text: writes it to the temp file next to `path`, flushed.
fn write_temp_text(path: &Path, text: &str) -> io::Result<PathBuf> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let temp = temp_path(path);
    let mut file = std::fs::File::create(&temp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(temp)
}

/// Second half of a save: renames the temp file over `path` in one step.
pub fn commit(temp: &Path, path: &Path) -> io::Result<()> {
    std::fs::rename(temp, path)?;
    // Make the rename itself durable where the system allows syncing a folder.
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        if let Ok(dir) = std::fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Writes `config` to `path` atomically: temp file, then rename.
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    let temp = write_temp(path, config)?;
    commit(&temp, path)
}

/// Writes `text` to `path` atomically, like [`save`] (for files beside the config).
pub fn save_text(path: &Path, text: &str) -> io::Result<()> {
    let temp = write_temp_text(path, text)?;
    commit(&temp, path)
}

/// The config file and what was read from it.
#[derive(Debug)]
pub struct ConfigStore {
    path: PathBuf,
    config: Config,
    problem: Option<String>,
}

impl ConfigStore {
    /// Reads the config at `path`. A missing file gives the empty config. A file that can't
    /// be read, or one from a newer version, is kept as it is: [`problem`](Self::problem)
    /// says why, and [`save`](Self::save) refuses to write over it.
    pub fn open(path: PathBuf) -> ConfigStore {
        let (config, problem) = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Config::default(), None),
            Err(e) => (Config::default(), Some(unreadable(&path, &e))),
            Ok(text) => parse(&path, &text),
        };
        ConfigStore {
            path,
            config,
            problem,
        }
    }

    /// The config file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The config as read (or as changed since).
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The config, to change before a [`save`](Self::save).
    pub fn config_mut(&mut self) -> &mut Config {
        &mut self.config
    }

    /// Why changes are not saved (a newer or unreadable file), for the user.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Writes the config to the file, unless [`problem`](Self::problem) says it must stay.
    pub fn save(&self) -> Result<(), String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let mut config = self.config.clone();
        config.version = CONFIG_VERSION;
        save(&self.path, &config)
            .map_err(|e| format!("Can't save the config {}: {e}", self.path.display()))
    }
}

fn parse(path: &Path, text: &str) -> (Config, Option<String>) {
    let version = match toml::from_str::<toml::Table>(text) {
        Ok(table) => match table.get("version") {
            None => CONFIG_VERSION.into(),
            // Not a number: the full parse below reports it.
            Some(v) => v.as_integer().unwrap_or(0),
        },
        Err(e) => return (Config::default(), Some(unreadable(path, &e))),
    };
    if version > CONFIG_VERSION.into() {
        // Show what can be read of it, but never write it back.
        let config = toml::from_str(text).unwrap_or_default();
        let problem = format!(
            "The config {} is from a newer ez-soundboard (version {version}; this one reads \
             version {CONFIG_VERSION}). It is left as it is: changes made now are not saved.",
            path.display()
        );
        return (config, Some(problem));
    }
    match toml::from_str(text) {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(unreadable(path, &e))),
    }
}

fn unreadable(path: &Path, e: &dyn std::fmt::Display) -> String {
    format!(
        "Can't read the config {}: {}. It is left as it is: changes made now are not saved.",
        path.display(),
        e.to_string().trim()
    )
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
