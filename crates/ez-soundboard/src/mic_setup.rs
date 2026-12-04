//! The "make ez-soundboard mic the default microphone" option and the first-run flag: what
//! the first-run screen and the "Mic setup" panel read and change. The PipeWire side is
//! `ezsb_audio::virtual_mic` (it records and restores the user's own default). The panel
//! itself is drawn here too.

use eframe::egui;
use ezsb_audio::virtual_mic::cable::{CABLE_OUTPUT, CABLE_URL, MIC_NAME};
use ezsb_audio::virtual_mic::{DefaultMic, MicStatus};
use ezsb_core::{mic_state, t, AudioSettings, ConfigStore};

use crate::cable_setup::{megabytes, percent, CableSetup, Failure, Shows};
use crate::{first_run, App};

/// How the virtual mic starts with the config in `store`: it may change the default only
/// with a config file to keep its state file beside, and makes itself the default only
/// once the first run is done and the option is on.
pub(crate) fn default_mic_setup(store: Option<&ConfigStore>) -> DefaultMic {
    let Some(store) = store else {
        return DefaultMic::default();
    };
    let settings: &AudioSettings = &store.config().settings;
    DefaultMic {
        state: Some(mic_state::state_path(store.path())),
        take: settings.default_mic && settings.first_run_done,
    }
}

impl App {
    /// Whether "ez-soundboard mic" is to be the system's default microphone while the app
    /// runs (on by default).
    pub fn default_mic(&self) -> bool {
        self.settings.default_mic
    }

    /// Turns the option on or off and saves it. Once the first run is done it takes effect
    /// at once: on, the virtual mic becomes the default (after recording the user's own);
    /// off, the user's own comes back.
    pub fn set_default_mic(&mut self, on: bool) {
        if self.settings.default_mic != on {
            self.settings.default_mic = on;
            self.save();
        }
        if self.settings.first_run_done {
            self.apply_default_mic();
        }
    }

    /// Whether the first run is still ahead (never finished: the screen shows by itself).
    pub fn first_run_pending(&self) -> bool {
        !self.settings.first_run_done
    }

    /// Whether the first-run screen is to be shown: reopened, or still ahead in a window
    /// on a readable config (where finishing it is remembered: without one it would greet
    /// at every start).
    pub fn show_first_run(&self) -> bool {
        let remembered = self.store.as_ref().is_some_and(|s| s.problem().is_none());
        self.first_run_reopened
            || (self.first_run_pending() && remembered && !self.first_run_waived)
    }

    /// The same app without the first-run screen for this run (nothing is saved): for
    /// windows built in code to test something else on a new config.
    pub fn without_first_run(mut self) -> App {
        self.first_run_waived = true;
        self
    }

    /// Shows the first-run screen again (from Settings), until it is finished.
    pub fn reopen_first_run(&mut self) {
        self.first_run_reopened = true;
    }

    /// The first-run screen was finished: it isn't shown by itself again (saved), and the
    /// option takes effect.
    pub fn finish_first_run(&mut self) {
        self.first_run_reopened = false;
        if !self.settings.first_run_done {
            self.settings.first_run_done = true;
            self.save();
        }
        self.apply_default_mic();
    }

    /// Has the virtual mic follow the option.
    pub(crate) fn apply_default_mic(&self) {
        #[cfg(test)]
        self.told_default_mic.set(Some(self.settings.default_mic));
        if let Some(mic) = &self.virtual_mic {
            mic.set_default(self.settings.default_mic);
        }
    }

    /// The option's checkbox, with what it does underneath. A change is saved at once.
    pub(crate) fn default_mic_option(&mut self, ui: &mut egui::Ui) {
        let mut on = self.default_mic();
        ui.checkbox(&mut on, t!("mic.default_option"));
        ui.weak(t!("mic.default_hint"));
        if on != self.default_mic() {
            self.set_default_mic(on);
        }
    }

    /// The "Mic setup" panel: what ez-soundboard mic is doing now, the option, and plain
    /// steps for apps that have their own microphone list.
    pub(crate) fn mic_setup_screen(&mut self, ui: &mut egui::Ui) {
        let status = self
            .mic_status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // Room for the status line under the panel: a separator and one row.
        let below = ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 3.0 + 6.0;
        first_run::column(ui, below, |ui| {
            ui.heading(t!("tabs.mic_setup"));
            ui.add_space(4.0);
            let ours = if CABLE {
                cable_name(&status, &self.cable_setup).to_string()
            } else {
                t!("mic_setup.name")
            };
            if CABLE {
                ui.label(t!("mic_setup.intro_cable", mic = ours));
            } else {
                ui.label(t!("mic_setup.intro"));
            }
            ui.add_space(GAP);
            if status.cable_missing {
                cable_missing(ui, &self.cable_setup);
            } else {
                if status.cable_untidy {
                    cable_untidy(ui, &self.cable_setup);
                    ui.add_space(8.0);
                }
                match (status.live, status.default) {
                    (true, true) => ui.label(t!("mic_setup.is_default")),
                    (true, false) if CABLE => ui.label(t!("mic_setup.ready_cable", mic = ours)),
                    (true, false) => ui.label(t!("mic_setup.ready")),
                    (false, _) if CABLE => ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t!("mic_setup.not_running_cable"),
                    ),
                    (false, _) => {
                        ui.colored_label(ui.visuals().warn_fg_color, t!("mic_setup.not_running"))
                    }
                };
            }
            if HAS_MIC {
                ui.add_space(8.0);
                self.default_mic_option(ui);
            }
            ui.add_space(GAP);
            steps(
                ui,
                t!("mic_setup.discord"),
                &[
                    t!("mic_setup.discord_1"),
                    t!("mic_setup.discord_2"),
                    if CABLE {
                        t!("mic_setup.discord_3_cable", mic = ours)
                    } else {
                        t!("mic_setup.discord_3", mic = ours)
                    },
                ],
                None,
            );
            ui.add_space(GAP);
            steps(
                ui,
                t!("mic_setup.apps"),
                &[
                    t!("mic_setup.apps_1"),
                    t!("mic_setup.apps_2", mic = ours),
                    if CABLE {
                        t!("mic_setup.apps_3_cable", mic = ours)
                    } else {
                        t!("mic_setup.apps_3")
                    },
                ],
                None,
            );
            ui.add_space(GAP);
            steps(
                ui,
                t!("mic_setup.browsers"),
                &[
                    t!("mic_setup.browsers_1", mic = ours),
                    t!("mic_setup.browsers_2"),
                ],
                None,
            );
            ui.add_space(GAP);
        });
    }
}

/// Whether this system has ez-soundboard mic, whose default-mic option the app manages
/// (PipeWire on Linux; on Windows the cable's recording end, #62).
pub(crate) const HAS_MIC: bool = cfg!(any(target_os = "linux", windows));

/// Whether the virtual mic is VB-CABLE's "CABLE Output" (Windows).
const CABLE: bool = cfg!(windows);

/// VB-CABLE isn't installed: what it is, then the "Set up the mic" button when the exe
/// downloads VB-CABLE (Windows), else where to get it and what to choose in calls.
pub(crate) fn cable_missing(ui: &mut egui::Ui, setup: &CableSetup) {
    ui.colored_label(ui.visuals().warn_fg_color, t!("mic_setup.cable_missing"));
    ui.add_space(8.0);
    let failure = match setup.shows() {
        Shows::Link => return cable_link(ui),
        Shows::Tidied => None,
        Shows::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("mic_setup.cable_setup_running"));
            });
            None
        }
        Shows::Downloading { got, total } => {
            ui.horizontal(|ui| {
                let text = match percent(got, total) {
                    Some(p) => {
                        ui.add(egui::ProgressBar::new(p as f32 / 100.0).desired_width(160.0));
                        t!("mic_setup.cable_downloading_percent", percent = p)
                    }
                    None => {
                        ui.spinner();
                        t!("mic_setup.cable_downloading", mb = megabytes(got))
                    }
                };
                ui.label(text);
            });
            None
        }
        Shows::Restart => {
            ui.label(egui::RichText::new(t!("mic_setup.cable_setup_done")).strong());
            ui.label(t!("mic_setup.cable_setup_then", mic = MIC_NAME));
            None
        }
        Shows::Button(failure) => {
            if ui.button(t!("mic_setup.cable_setup")).clicked() {
                setup.start(ui.ctx());
            }
            failure
        }
    };
    if let Some(failure) = failure {
        let text = match failure {
            Failure::Refused => t!("mic_setup.cable_setup_refused"),
            Failure::Offline => t!("mic_setup.cable_setup_offline"),
            Failure::Changed => t!("mic_setup.cable_setup_changed"),
            Failure::Other(reason) => t!("mic_setup.cable_setup_failed", reason = reason),
        };
        ui.colored_label(ui.visuals().warn_fg_color, text);
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(t!("mic_setup.cable_credit"));
        ui.hyperlink_to("vb-audio.com/Cable", CABLE_URL);
    });
}

/// Where to get VB-CABLE by hand, and what to choose in calls.
fn cable_link(ui: &mut egui::Ui) {
    steps(
        ui,
        t!("mic_setup.cable_get"),
        &[
            t!("mic_setup.cable_get_1"),
            t!("mic_setup.cable_get_2"),
            t!("mic_setup.cable_get_3", mic = MIC_NAME),
        ],
        Some(("vb-audio.com/Cable", CABLE_URL)),
    );
}

/// VB-CABLE is installed but not tidied (#63): the button that renames it "ez-soundboard
/// mic" and hides its 16-channel end, behind one admin prompt.
pub(crate) fn cable_untidy(ui: &mut egui::Ui, setup: &CableSetup) {
    let failure = match setup.tidy_shows() {
        Shows::Tidied => {
            ui.label(egui::RichText::new(t!("mic_setup.cable_tidy_done", mic = MIC_NAME)).strong());
            return;
        }
        Shows::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("mic_setup.cable_tidy_running"));
            });
            return;
        }
        Shows::Button(failure) => failure,
        Shows::Link | Shows::Restart | Shows::Downloading { .. } => None,
    };
    ui.label(t!("mic_setup.cable_untidy", mic = MIC_NAME));
    ui.add_space(8.0);
    if ui.button(t!("mic_setup.cable_tidy")).clicked() {
        setup.start_tidy(ui.ctx());
    }
    if let Some(failure) = failure {
        let text = match failure {
            Failure::Refused => t!("mic_setup.cable_tidy_refused"),
            // The tidy downloads nothing: these come only from the setup.
            Failure::Offline => t!("mic_setup.cable_setup_offline"),
            Failure::Changed => t!("mic_setup.cable_setup_changed"),
            Failure::Other(reason) => t!("mic_setup.cable_tidy_failed", reason = reason),
        };
        ui.colored_label(ui.visuals().warn_fg_color, text);
    }
}

/// The name call apps show for the virtual mic on Windows: the cable's own until tidied.
fn cable_name(status: &MicStatus, setup: &CableSetup) -> &'static str {
    if status.cable_untidy && setup.tidy_shows() != Shows::Tidied {
        CABLE_OUTPUT
    } else {
        MIC_NAME
    }
}

/// Space between the panel's parts.
const GAP: f32 = 20.0;

/// A heading and numbered steps under it, each wrapping beside its number; `link` (text,
/// address) goes under the first step.
fn steps(ui: &mut egui::Ui, title: String, steps: &[String], link: Option<(&str, &str)>) {
    ui.label(egui::RichText::new(title).strong());
    for (i, step) in steps.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.label(format!("{}.", i + 1));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(step).wrap());
                if let Some((text, url)) = link.filter(|_| i == 0) {
                    ui.hyperlink_to(text, url);
                }
            });
        });
    }
}
