//! The status line for the virtual mic: live or not, and which real mic feeds it.

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::virtual_mic::{MicStatus, SharedMicStatus};

fn harness(status: SharedMicStatus) -> Harness<'static, App> {
    let app = App::default().with_mic_status(status);
    Harness::new_ui_state(|ui: &mut egui::Ui, app: &mut App| app.ui(ui), app)
}

#[test]
fn shows_live_and_the_real_mic_name() {
    let status = SharedMicStatus::new(std::sync::Mutex::new(MicStatus {
        live: true,
        real_mic: Some("Blue Yeti".into()),
        ..MicStatus::default()
    }));
    let mut h = harness(status);
    h.run();
    h.get_by_label("Virtual mic: live");
    h.get_by_label("Real mic: Blue Yeti");
}

#[test]
fn follows_the_status_when_it_changes() {
    let status = SharedMicStatus::default();
    let mut h = harness(status.clone());
    h.run();
    h.get_by_label("Virtual mic: not live");
    h.get_by_label("Real mic: none");
    *status.lock().unwrap() = MicStatus {
        live: true,
        real_mic: Some("Built-in Audio".into()),
        ..MicStatus::default()
    };
    h.run();
    h.get_by_label("Virtual mic: live");
    h.get_by_label("Real mic: Built-in Audio");
}

#[test]
fn an_app_without_a_virtual_mic_says_not_live() {
    let mut h = Harness::new_ui_state(
        |ui: &mut egui::Ui, app: &mut App| app.ui(ui),
        App::default(),
    );
    h.run();
    h.get_by_label("Virtual mic: not live");
}
