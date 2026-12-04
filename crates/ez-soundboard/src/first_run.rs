//! The first-run screen: what the app does in plain words, the "use ez-soundboard mic as my
//! default microphone" option and the first sound folder. It stands alone (no tab bar) until
//! "Start", and can be shown again from Settings.

use eframe::egui;
use ezsb_core::t;

use crate::{App, TITLE};

/// Widest the screen's text runs, so lines stay easy to read in a wide window.
pub(crate) const COLUMN: f32 = 560.0;

/// Space between the screen's parts.
const GAP: f32 = 20.0;

impl App {
    /// Draws the first-run screen; "Start" finishes it.
    pub(crate) fn first_run_screen(&mut self, ui: &mut egui::Ui) {
        column(ui, 0.0, |ui| self.first_run_column(ui));
    }

    fn first_run_column(&mut self, ui: &mut egui::Ui) {
        ui.add_space(GAP);
        ui.heading(t!("first_run.welcome", programName = TITLE));
        ui.add_space(4.0);
        ui.label(t!("first_run.intro"));

        let (cable_missing, cable_untidy) = {
            let status = self.mic_status.lock().unwrap_or_else(|e| e.into_inner());
            (status.cable_missing, status.cable_untidy)
        };
        if cable_missing {
            ui.add_space(GAP);
            crate::mic_setup::cable_missing(ui, &self.cable_setup);
        } else if cable_untidy {
            ui.add_space(GAP);
            crate::mic_setup::cable_untidy(ui, &self.cable_setup);
        }

        if crate::mic_setup::HAS_MIC {
            ui.add_space(GAP);
            self.default_mic_option(ui);
        }

        if self.has_soundux_config() {
            ui.add_space(GAP);
            self.import_section(ui);
        }

        ui.add_space(GAP);
        self.first_folder(ui);

        ui.add_space(GAP);
        ui.weak(t!("first_run.other_apps", panel = t!("tabs.mic_setup")));

        ui.add_space(GAP);
        let start = egui::Button::new(egui::RichText::new(t!("first_run.start")).strong())
            .fill(ui.visuals().selection.bg_fill);
        // Padding, not a minimum size, so the word stays centred in the button.
        let clicked = ui
            .scope(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(28.0, 8.0);
                ui.add(start).clicked()
            })
            .inner;
        if clicked {
            self.finish_first_run();
        }
        ui.add_space(GAP);
    }

    /// "Your sounds": the folders added so far, and the button that adds one.
    fn first_folder(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(t!("first_run.sounds")).strong());
        ui.label(t!("first_run.sounds_hint"));
        ui.add_space(4.0);
        let add = self.add_folder_button(ui);
        if self.picking.is_some() {
            ui.weak(t!("first_run.picking"));
        }
        if let Some(notice) = &self.notice {
            ui.colored_label(ui.visuals().error_fg_color, notice);
        }
        let saved: Vec<&str> = self
            .tabs
            .iter()
            .filter(|t| t.saved)
            .map(|t| t.tab.name.as_str())
            .collect();
        if !saved.is_empty() {
            ui.label(t!("first_run.folders", names = saved.join(", ")));
        }
        if add {
            self.notice = None;
            self.pick_folder();
        }
    }
}

/// Lays `add` out in a column at most [`COLUMN`] wide, centred in the window, scrolling
/// when it is taller than the window less `below` (the room kept for what comes after).
pub(crate) fn column(ui: &mut egui::Ui, below: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui.available_height() - below).max(0.0))
        .show(ui, |ui| {
            let width = ui.available_width().min(COLUMN);
            let side = (ui.available_width() - width) / 2.0;
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    add(ui);
                });
            });
        });
}
