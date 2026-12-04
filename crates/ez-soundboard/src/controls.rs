//! The sound controls above the board: both volumes and their sync, the output device and
//! overlap. They change [`App`]'s settings and pass them to the engine.

use eframe::egui;
use ezsb_audio::Gains;
use ezsb_core::settings::MAX_VOLUME;
use ezsb_core::{t, AudioSettings};

use crate::App;

/// Width of the device list's button, about a slider and its value.
const DEVICE_WIDTH: f32 = 180.0;

impl App {
    /// Draws the controls and applies what changed.
    pub(crate) fn audio_controls(&mut self, ui: &mut egui::Ui) {
        let mut s = self.settings.clone();
        let mut device_choice = None;
        let mut sliding = false;
        egui::Grid::new("audio-controls")
            .num_columns(3)
            .show(ui, |ui| {
                let you = ui.label(t!("controls.you_hear"));
                let local = ui
                    .add(volume_slider(&mut s.local_volume))
                    .labelled_by(you.id);
                let sync = ui
                    .checkbox(&mut s.sync_volumes, t!("controls.keep_in_sync"))
                    .on_hover_text(t!("controls.keep_in_sync_hover"));
                ui.end_row();

                let others = ui.label(t!("controls.others_hear"));
                let mic = ui
                    .add(volume_slider(&mut s.mic_volume))
                    .labelled_by(others.id);
                ui.end_row();
                sliding = local.dragged() || mic.dragged();
                if s.sync_volumes {
                    // Ticking the box makes them equal at once: "others hear" follows "you hear".
                    if local.changed() || sync.changed() {
                        s.mic_volume = s.local_volume;
                    } else if mic.changed() {
                        s.local_volume = s.mic_volume;
                    }
                }

                let label = ui.label(t!("controls.output_device"));
                device_choice = self.device_list(ui, s.output_device.as_deref(), label.id);
                ui.checkbox(&mut s.overlap, t!("controls.overlap"))
                    .on_hover_text(t!("controls.overlap_hover"));
                ui.end_row();
            });
        if let Some(choice) = device_choice {
            s.output_device = choice;
        }
        if s != self.settings {
            self.apply_settings(s);
        }
        // Saved once a slider is let go, not on every frame of the drag.
        if !sliding && self.unsaved_settings() {
            self.save();
        }
    }

    /// The settings differ from the ones last written to the config.
    fn unsaved_settings(&self) -> bool {
        let saved = self.store.as_ref().map(|s| &s.config().settings);
        saved.is_some_and(|saved| *saved != self.settings)
    }

    /// Hands `settings` to the engine and keeps them.
    pub(crate) fn apply_settings(&mut self, settings: AudioSettings) {
        self.engine.set_gains(Gains {
            local: AudioSettings::gain(settings.local_volume),
            mic: AudioSettings::gain(settings.mic_volume),
        });
        self.engine.set_overlap(settings.overlap);
        self.engine.set_mute_voice(settings.mute_voice);
        if settings.output_device.as_deref() != self.engine.output_device() {
            self.engine
                .set_output_device(settings.output_device.clone());
            self.output_error = None;
        }
        self.settings = settings;
    }

    /// The output device list. Devices are looked up when it opens, not every frame.
    /// Returns the device picked this frame, if one was.
    fn device_list(
        &mut self,
        ui: &mut egui::Ui,
        current: Option<&str>,
        label: egui::Id,
    ) -> Option<Option<String>> {
        let devices = &mut self.devices;
        let engine = &self.engine;
        let system_default = t!("controls.system_default");
        let shown = egui::ComboBox::from_id_salt("output-device")
            .selected_text(current.unwrap_or(&system_default))
            .width(DEVICE_WIDTH)
            .truncate()
            .show_ui(ui, |ui| {
                let list = devices.get_or_insert_with(|| engine.output_devices());
                let mut picked = None;
                if ui
                    .selectable_label(current.is_none(), &system_default)
                    .clicked()
                {
                    picked = Some(None);
                }
                for name in list.iter() {
                    if ui
                        .selectable_label(current == Some(name.as_str()), name)
                        .clicked()
                    {
                        picked = Some(Some(name.clone()));
                    }
                }
                if list.is_empty() {
                    ui.weak(t!("controls.no_devices"));
                }
                picked
            });
        shown.response.labelled_by(label);
        match shown.inner {
            Some(picked) => picked,
            None => {
                *devices = None; // closed: look again next time it opens
                None
            }
        }
    }
}

fn volume_slider(volume: &mut u8) -> egui::Slider<'_> {
    egui::Slider::new(volume, 0..=MAX_VOLUME).suffix(" %")
}
