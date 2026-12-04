//! The sound settings the window shows and the config saves.

use serde::{Deserialize, Serialize};

use crate::appearance::{ThemeChoice, ViewMode};

/// Both volumes, their sync, overlap, the output device, closing to the tray, the language,
/// the view and theme of the window, the stop-all hotkey with the tab-only switch, whether
/// the voice is muted while a sound plays, the default-mic option and whether the first run
/// is done. The config saves it as it is, under `[settings]`. Every field has a default
/// (`#[serde(default)]`), so a file written before a field existed still loads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// What you hear (the local bus), in percent: 0 to 100.
    pub local_volume: u8,
    /// What others hear (the mic bus), in percent: 0 to 100.
    pub mic_volume: u8,
    /// Moving one volume slider sets the other to the same value.
    pub sync_volumes: bool,
    /// A new sound plays alongside the ones playing; off, it stops them.
    pub overlap: bool,
    /// The output device for the local bus, by name; `None`: the system's default.
    pub output_device: Option<String>,
    /// Closing the window hides it to the tray icon (sounds, hotkeys and the socket keep
    /// working); off, closing quits.
    pub close_to_tray: bool,
    /// The window's language, by tag (`ja`, `pt-BR`); `None`: the system's language.
    pub language: Option<String>,
    /// The sounds as a list or a grid.
    pub view: ViewMode,
    /// The colour theme.
    pub theme: ThemeChoice,
    /// The global key combination that stops every sound (`Ctrl+Alt+S`); `None`: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_all_key: Option<String>,
    /// Only the open tab's hotkeys work (the stop-all key always does).
    pub hotkeys_tab_only: bool,
    /// The virtual mic leaves the real mic out while a sound plays.
    pub mute_voice: bool,
    /// Make "ez-soundboard mic" the system's default microphone while the app runs (and
    /// put the user's own back when it quits). Takes effect once the first run is done.
    pub default_mic: bool,
    /// The first-run screen was finished: it isn't shown by itself again.
    pub first_run_done: bool,
    /// Windows starts the app at sign-in, straight to the tray (a Run entry for the
    /// installed copy; Windows only).
    pub start_with_windows: bool,
}

/// The highest volume, in percent.
pub const MAX_VOLUME: u8 = 100;

impl Default for AudioSettings {
    /// Both volumes full, not synced, sounds overlapping, the default device, closing to
    /// the tray, the system's language, the voice going in with the sounds.
    fn default() -> AudioSettings {
        AudioSettings {
            local_volume: MAX_VOLUME,
            mic_volume: MAX_VOLUME,
            sync_volumes: false,
            overlap: true,
            output_device: None,
            close_to_tray: true,
            language: None,
            view: ViewMode::default(),
            theme: ThemeChoice::default(),
            stop_all_key: None,
            hotkeys_tab_only: false,
            mute_voice: false,
            default_mic: true,
            first_run_done: false,
            start_with_windows: true,
        }
    }
}

impl AudioSettings {
    /// A volume in percent as a gain: 100 % is 1.0, 0 % silence. Above 100 counts as 100.
    pub fn gain(volume: u8) -> f32 {
        f32::from(volume.min(MAX_VOLUME)) / f32::from(MAX_VOLUME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_full_volume_unsynced_overlapping_on_the_default_device() {
        let s = AudioSettings::default();
        assert_eq!((s.local_volume, s.mic_volume), (100, 100));
        assert!(!s.sync_volumes);
        assert!(s.overlap);
        assert_eq!(s.output_device, None);
        assert!(!s.mute_voice, "the voice goes in with the sounds");
        assert_eq!((s.view, s.theme), (ViewMode::Grid, ThemeChoice::System));
        assert!(s.default_mic, "the mic option is on by default");
        assert!(!s.first_run_done, "a new config has its first run ahead");
    }

    #[test]
    fn settings_saved_before_the_mic_option_load_with_it_on_and_the_first_run_ahead() {
        let s: AudioSettings = toml::from_str("local_volume = 40\n").unwrap();
        assert_eq!(s.local_volume, 40);
        assert!(s.default_mic);
        assert!(!s.first_run_done);
    }

    #[test]
    fn closing_hides_to_the_tray_by_default_also_in_files_from_before() {
        assert!(AudioSettings::default().close_to_tray);
        let old: AudioSettings = toml::from_str("mic_volume = 40\n").unwrap();
        assert!(old.close_to_tray);
        let off: AudioSettings = toml::from_str("close_to_tray = false\n").unwrap();
        assert!(!off.close_to_tray);
    }

    #[test]
    fn starting_with_windows_is_on_by_default_also_in_files_from_before() {
        assert!(AudioSettings::default().start_with_windows);
        let old: AudioSettings = toml::from_str("mic_volume = 40\n").unwrap();
        assert!(old.start_with_windows);
        let off: AudioSettings = toml::from_str("start_with_windows = false\n").unwrap();
        assert!(!off.start_with_windows);
    }

    #[test]
    fn percent_maps_onto_gain() {
        assert_eq!(AudioSettings::gain(0), 0.0);
        assert_eq!(AudioSettings::gain(50), 0.5);
        assert_eq!(AudioSettings::gain(100), 1.0);
        assert_eq!(AudioSettings::gain(250), 1.0);
    }
}
