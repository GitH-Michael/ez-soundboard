//! The Settings screen: what is set once and kept, one section per setting.

use eframe::egui;
use ezsb_core::i18n::{Language, LANGUAGES};
use ezsb_core::{t, ThemeChoice};

use crate::{strings, App};

/// Width of the language list's button.
const LANGUAGE_WIDTH: f32 = 220.0;

/// Languages whose letters egui joins or stacks wrongly even with a font: it doesn't
/// shape text (no right-to-left, no ligatures, no stacked marks).
const UNSHAPED: [&str; 4] = ["ar", "fa", "ta", "th"];

impl App {
    /// Draws the Settings screen and applies what changed.
    pub(crate) fn settings_screen(&mut self, ui: &mut egui::Ui) {
        ui.heading(t!("tabs.settings"));
        ui.add_space(8.0);
        self.language_section(ui);
        ui.add_space(8.0);
        self.theme_section(ui);
        ui.add_space(8.0);
        self.microphone_section(ui);
        ui.add_space(8.0);
        self.close_to_tray_setting(ui);
        self.start_with_windows_setting(ui);
        ui.add_space(8.0);
        self.hotkeys_section(ui);
        ui.add_space(8.0);
        self.import_section(ui);
    }

    /// The default-mic option, the voice mute, and the way back to the welcome screen.
    fn microphone_section(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(t!("settings.microphone")).strong());
        if crate::mic_setup::HAS_MIC {
            self.default_mic_option(ui);
            ui.add_space(4.0);
        }
        self.mute_voice_section(ui);
        ui.add_space(4.0);
        if ui.button(t!("settings.welcome_again")).clicked() {
            self.reopen_first_run();
        }
    }

    /// Whether the virtual mic leaves the voice out while a sound plays. A change applies
    /// at once and is saved.
    fn mute_voice_section(&mut self, ui: &mut egui::Ui) {
        let mut on = self.settings.mute_voice;
        ui.checkbox(&mut on, t!("settings.mute_voice"));
        ui.weak(t!("settings.mute_voice_hint"));
        if on != self.settings.mute_voice {
            let mut settings = self.settings.clone();
            settings.mute_voice = on;
            self.apply_settings(settings);
            self.save();
        }
    }

    /// The theme choices. A change applies at once and is saved.
    fn theme_section(&mut self, ui: &mut egui::Ui) {
        let mut theme = self.settings.theme;
        ui.label(egui::RichText::new(strings::theme()).strong());
        ui.horizontal(|ui| {
            for choice in ThemeChoice::ALL {
                ui.selectable_value(&mut theme, choice, strings::theme_label(choice));
            }
        });
        ui.weak(strings::theme_hint());
        if theme != self.settings.theme {
            self.settings.theme = theme;
            self.apply_theme(ui.ctx());
            self.save();
        }
    }

    /// The language list: the system's language first, then Soundux's languages, each
    /// named in itself where the window can draw it.
    fn language_section(&mut self, ui: &mut egui::Ui) {
        let chosen = self.settings.language.clone();
        let mut pick = None;
        ui.horizontal(|ui| {
            let label = ui.label(t!("settings.language"));
            let system = self.system_choice_name();
            let selected = match chosen.as_deref().and_then(ezsb_core::i18n::find) {
                Some(language) => self.language_name(language).to_owned(),
                None => system.clone(),
            };
            egui::ComboBox::from_id_salt("language")
                .selected_text(selected)
                .width(LANGUAGE_WIDTH)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(chosen.is_none(), system).clicked() {
                        pick = Some(None);
                    }
                    for language in &LANGUAGES {
                        let on = chosen.as_deref() == Some(language.tag);
                        let name = self.language_name(language);
                        if ui.selectable_label(on, name).clicked() {
                            pick = Some(Some(language.tag.to_owned()));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
        let shown = self.language();
        let name = self.language_name(shown);
        if self.language.font_missing() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t!("settings.no_font", language = shown.english),
            );
        } else if UNSHAPED.contains(&shown.tag) {
            ui.weak(t!("settings.shaping", language = name));
        }
        if let Some(language) = pick.filter(|p| *p != chosen) {
            let mut settings = self.settings.clone();
            settings.language = language;
            self.apply_settings(settings);
            self.sync_language(ui.ctx());
            self.save();
        }
    }

    /// "System language (Deutsch)": the list's first entry.
    fn system_choice_name(&self) -> String {
        let system = self.language.system();
        t!(
            "settings.system_language",
            name = self.language_name(system)
        )
    }

    /// `language`'s name in itself, or in English while its letters can't be drawn.
    fn language_name(&self, language: &Language) -> &'static str {
        if self.language.can_draw(language) {
            language.native
        } else {
            language.english
        }
    }
}
