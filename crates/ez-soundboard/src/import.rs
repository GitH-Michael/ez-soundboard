//! "Import from Soundux": on the Settings screen, and on the first-run screen when Soundux's
//! config is there. It adds Soundux's tabs and takes its settings (see
//! [`ezsb_core::import`]), then lists what couldn't come over. Soundux's file is only read.

use std::path::PathBuf;

use eframe::egui;
use ezsb_core::import::{HotkeyProblem, Import, LeftOut};
use ezsb_core::{t, Config};

use crate::tabs::BoardTab;
use crate::App;

/// Tallest the list of what was left out grows before it scrolls.
const LIST_HEIGHT: f32 = 180.0;

/// What the last import did.
pub(crate) enum Outcome {
    /// The names of the tabs added, and what was left out.
    Done {
        added: Vec<String>,
        left_out: Vec<LeftOut>,
    },
    /// Why Soundux's config couldn't be read.
    Failed(String),
}

impl App {
    /// The Soundux config "Import from Soundux" reads (none: no Soundux config was found).
    pub fn set_soundux_config(&mut self, path: Option<PathBuf>) {
        self.soundux = path;
    }

    /// Whether there is a Soundux config to import.
    pub(crate) fn has_soundux_config(&self) -> bool {
        self.soundux.is_some()
    }

    /// The import: its button (off with no Soundux config), the file it reads, and what
    /// the last import did.
    pub(crate) fn import_section(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(t!("import.title")).strong());
        let button = egui::Button::new(t!("import.button"));
        let clicked = ui.add_enabled(self.soundux.is_some(), button).clicked();
        match &self.soundux {
            Some(path) => ui.weak(t!("import.found", path = path.display())),
            None => ui.weak(t!("import.not_found")),
        };
        self.import_outcome(ui);
        if clicked {
            self.import_soundux();
        }
    }

    fn import_outcome(&self, ui: &mut egui::Ui) {
        let (added, left_out) = match &self.imported {
            None => return,
            Some(Outcome::Failed(why)) => {
                let error = ui.visuals().error_fg_color;
                ui.colored_label(error, t!("import.cant_read", error = why));
                return;
            }
            Some(Outcome::Done { added, left_out }) => (added, left_out),
        };
        if added.is_empty() {
            ui.label(t!("import.nothing_new"));
        } else {
            ui.label(t!("import.done", tabs = added.join(", ")));
        }
        if left_out.is_empty() {
            return;
        }
        ui.label(t!("import.left_out"));
        egui::ScrollArea::vertical()
            .id_salt("import-left-out")
            .max_height(LIST_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for item in left_out {
                    ui.label(format!("• {}", left_out_text(item)));
                }
            });
    }

    /// Adds Soundux's tabs after the board's, takes its settings and saves.
    pub(crate) fn import_soundux(&mut self) {
        let Some(path) = self.soundux.clone() else {
            return;
        };
        // Every tab on the board, so a folder open for this run only isn't added twice.
        let config = Config {
            tabs: self.tabs.iter().map(BoardTab::config).collect(),
            settings: self.settings.clone(),
            ..Config::default()
        };
        let import = match Import::from_file(&path, &config) {
            Ok(import) => import,
            Err(e) => {
                self.imported = Some(Outcome::Failed(e));
                return;
            }
        };
        let added = import.tabs.iter().map(|t| t.name.clone()).collect();
        for tab in &import.tabs {
            self.tabs.push(BoardTab::load(tab));
            let i = self.tabs.len() - 1;
            self.forget_marks(i);
            self.queue_probe(i);
        }
        self.apply_settings(import.settings);
        // Soundux's "use as default device" takes effect at once, like the option's own
        // checkbox; on the first-run screen, finishing it does that.
        if self.settings.first_run_done {
            self.apply_default_mic();
        }
        self.save();
        let left_out = import.left_out;
        self.imported = Some(Outcome::Done { added, left_out });
    }
}

/// One line of the list of what was left out.
fn left_out_text(item: &LeftOut) -> String {
    match item {
        LeftOut::TabThere { tab } => t!("import.tab_there", tab = tab),
        LeftOut::FolderMissing { tab, path } => t!("import.folder_missing", tab = tab, path = path),
        LeftOut::SoundOutside { tab, sound } => {
            t!("import.sound_outside", tab = tab, sound = sound)
        }
        LeftOut::Hotkey {
            tab,
            sound,
            keys,
            problem,
        } => t!(
            "import.hotkey",
            keys = keys,
            sound = sound,
            tab = tab,
            why = why(*problem)
        ),
        LeftOut::VolumeCapped {
            tab,
            sound,
            volume,
            app,
        } => t!(
            "import.volume_capped",
            tab = tab,
            sound = sound,
            volume = volume,
            app = app
        ),
        LeftOut::MicVolume {
            tab,
            sound,
            volume,
            now,
        } => t!(
            "import.mic_volume",
            tab = tab,
            sound = sound,
            volume = volume,
            now = now
        ),
        LeftOut::StopKey { keys, problem } => {
            t!("import.stop_key", keys = keys, why = why(*problem))
        }
        LeftOut::StopKeyKept { keys } => t!("import.stop_key_kept", keys = keys),
        LeftOut::Language { language } => t!("import.language", language = language),
        LeftOut::LaunchpadView => t!("import.launchpad"),
        LeftOut::PushToTalk { keys } => t!("import.push_to_talk", keys = keys),
        LeftOut::MinimizeToTray => t!("import.tray"),
        LeftOut::AppOutputs => t!("import.app_outputs"),
    }
}

/// Why a hotkey can't be one here.
fn why(problem: HotkeyProblem) -> String {
    match problem {
        HotkeyProblem::UnknownKey => t!("import.why_unknown"),
        HotkeyProblem::MouseButton => t!("import.why_mouse"),
        HotkeyProblem::MoreThanOneKey => t!("import.why_chord"),
        HotkeyProblem::OnlyModifiers => t!("import.why_modifiers"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use ezsb_core::ConfigStore;

    use crate::App;

    /// A folder with a config (`first_run_done` as given) and a Soundux config with no
    /// tabs whose "use as default device" is `default_mic`.
    fn configs(name: &str, first_run_done: bool, default_mic: bool) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ezsb-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        let ours = format!("[settings]\nfirst_run_done = {first_run_done}\ndefault_mic = true\n");
        std::fs::write(&config, ours).unwrap();
        let soundux = dir.join("soundux.json");
        let text = format!(
            r#"{{"data": {{"tabs": []}}, "settings": {{"useAsDefaultDevice": {default_mic}}}}}"#
        );
        std::fs::write(&soundux, text).unwrap();
        (config, soundux)
    }

    fn import(config: &Path, soundux: &Path) -> App {
        let mut app = App::default().with_config(ConfigStore::open(config.to_path_buf()));
        app.set_soundux_config(Some(soundux.to_path_buf()));
        app.import_soundux();
        app
    }

    #[test]
    fn an_import_after_the_first_run_puts_the_default_mic_option_into_effect() {
        for on in [false, true] {
            let (config, soundux) = configs(&format!("mic-{on}"), true, on);
            let app = import(&config, &soundux);
            assert_eq!(app.default_mic(), on);
            assert_eq!(app.told_default_mic.get(), Some(on));
            let _ = std::fs::remove_dir_all(config.parent().unwrap());
        }
    }

    #[test]
    fn an_import_on_the_first_run_leaves_the_mic_to_its_end() {
        let (config, soundux) = configs("mic-first-run", false, false);
        let app = import(&config, &soundux);
        assert!(!app.default_mic());
        assert_eq!(app.told_default_mic.get(), None);
        let _ = std::fs::remove_dir_all(config.parent().unwrap());
    }
}
