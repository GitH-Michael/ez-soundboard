//! What is set for single sounds (their volume, for now), kept per tab by file name, as
//! the config's `[[tabs.sounds]]` keeps it.

use std::path::Path;

use ezsb_core::settings::MAX_VOLUME;
use ezsb_core::SoundConfig;

use crate::tabs::BoardTab;
use crate::App;

/// A sound's key in its tab: the file's name inside the tab's folder.
fn file_key(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

impl BoardTab {
    /// The settings of the sound at `path`, if any are set.
    pub fn sound_config(&self, path: &Path) -> Option<&SoundConfig> {
        let file = file_key(path)?;
        self.sound_settings.iter().find(|s| s.file == file)
    }

    /// The settings of the sound at `path`, made if it has none yet.
    pub fn sound_config_mut(&mut self, path: &Path) -> Option<&mut SoundConfig> {
        let file = file_key(path)?;
        let i = match self.sound_settings.iter().position(|s| s.file == file) {
            Some(i) => i,
            None => {
                self.sound_settings.push(SoundConfig {
                    file,
                    ..SoundConfig::default()
                });
                self.sound_settings.len() - 1
            }
        };
        self.sound_settings.get_mut(i)
    }

    /// How loud the sound at `path` plays, in percent.
    pub fn volume(&self, path: &Path) -> u8 {
        self.sound_config(path).map_or(MAX_VOLUME, |s| s.volume)
    }

    /// The settings to save: only the sounds with something set.
    pub fn sounds_to_save(&self) -> Vec<SoundConfig> {
        let set = self.sound_settings.iter().filter(|s| !s.is_default());
        set.cloned().collect()
    }
}

impl App {
    /// The volume of the sound at `path` in tab `tab` (100 % if there is no such tab).
    /// Each tab keeps its own, so two tabs on one folder don't share them.
    pub(crate) fn sound_volume(&self, tab: usize, path: &Path) -> u8 {
        self.tabs.get(tab).map_or(MAX_VOLUME, |t| t.volume(path))
    }

    /// Sets the volume of the sound at `path` in tab `tab` (from its next play) and
    /// saves it when `done` (the slider is let go).
    pub(crate) fn set_sound_volume(&mut self, tab: usize, path: &Path, volume: u8, done: bool) {
        let Some(entry) = self.tabs.get_mut(tab) else {
            return;
        };
        if let Some(sound) = entry.sound_config_mut(path) {
            sound.volume = volume.min(MAX_VOLUME);
        }
        if done && entry.saved {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ezsb_core::{SortMode, Tab};
    use std::path::PathBuf;

    fn board_tab() -> BoardTab {
        BoardTab::unsaved(Tab {
            name: "t".into(),
            path: PathBuf::from("/sounds"),
            sort: SortMode::default(),
            sounds: Vec::new(),
        })
    }

    #[test]
    fn a_volume_is_kept_by_file_name_and_only_saved_when_set() {
        let mut tab = board_tab();
        let path = Path::new("/sounds/beep.wav");
        assert_eq!(tab.volume(path), 100);
        tab.sound_config_mut(path).unwrap().volume = 40;
        assert_eq!(tab.volume(path), 40);
        assert_eq!(tab.volume(Path::new("/sounds/other.wav")), 100);
        let saved = tab.sounds_to_save();
        assert_eq!(saved.len(), 1);
        assert_eq!((saved[0].file.as_str(), saved[0].volume), ("beep.wav", 40));

        tab.sound_config_mut(path).unwrap().volume = 100;
        assert!(tab.sounds_to_save().is_empty(), "back at 100 %: not saved");
    }
}
