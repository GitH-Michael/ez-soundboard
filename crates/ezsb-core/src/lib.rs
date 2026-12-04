//! ez-soundboard's model: config, Soundux import, languages and search.
//!
//! For now: folders of sound files read as tabs, the saved config and the languages.

pub mod appearance;
pub mod config;
pub mod folder;
pub mod i18n;
pub mod import;
mod import_keys;
pub mod mic_state;
pub mod search;
pub mod settings;

pub use appearance::{ThemeChoice, ViewMode};
pub use config::{Config, ConfigStore, SoundConfig, TabConfig, CONFIG_VERSION};
pub use folder::{folder_name, scan_folder, SortMode, Sound, Tab};
pub use settings::AudioSettings;

// The strings of every language, built in from `locales/` (see `i18n/strings.toml`).
rust_i18n::i18n!("locales", fallback = "en");
