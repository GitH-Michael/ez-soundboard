//! The sound settings in the saved config: read at start, written when they change.

mod common;

use std::path::PathBuf;

use eframe::egui;
use egui::accesskit::{Action, ActionData, ActionRequest};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineOutput};
use ezsb_core::{AudioSettings, ConfigStore, SortMode, TabConfig};

mod support;
use support::wait_for_probe;

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("saved-{name}"));
    dir
}

/// The app on `config`, playing to an offline output that has a "Headphones" device.
fn harness(config: &std::path::Path) -> Harness<'static, App> {
    let (output, _handle) = OfflineOutput::new(48_000);
    let engine = Engine::new(Box::new(output.with_devices(&["Headphones"])));
    let app = App::new(None, engine)
        .with_config(ConfigStore::open(config.to_path_buf()))
        .without_first_run();
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // Saved tabs' sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    harness
}

fn set_slider(harness: &mut Harness<'static, App>, label: &str, value: f64) {
    let target = harness.get_by_label(label).accesskit_node().id();
    harness.event(egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::SetValue,
        target,
        data: Some(ActionData::NumericValue(value)),
    }));
    harness.run();
}

#[test]
fn volumes_sync_overlap_and_device_come_back_and_changes_are_saved() {
    let dir = temp("round-trip");
    let config = dir.join("config.toml");
    let a = dir.join("a");
    std::fs::create_dir_all(&a).unwrap();
    let text = format!(
        "version = 1\n\n[[tabs]]\nname = \"A\"\npath = {a:?}\n\n[[tabs]]\nname = \"Gone\"\n\
         path = \"/no/such/folder\"\nsort = \"date-desc\"\n\n[settings]\nlocal_volume = 60\n\
         mic_volume = 40\nsync_volumes = false\noverlap = false\noutput_device = \"Headphones\"\n"
    );
    std::fs::write(&config, text).unwrap();
    let tabs_before = ConfigStore::open(config.clone()).config().tabs.clone();
    assert_eq!(
        tabs_before.len(),
        2,
        "the test's config must read: {tabs_before:?}"
    );

    let mut harness = harness(&config);
    let loaded = AudioSettings {
        local_volume: 60,
        mic_volume: 40,
        sync_volumes: false,
        overlap: false,
        output_device: Some("Headphones".into()),
        ..AudioSettings::default()
    };
    assert_eq!(harness.state().settings(), &loaded);

    set_slider(&mut harness, "Others hear", 30.0);
    let saved = ConfigStore::open(config.clone());
    assert_eq!(
        saved.config().settings,
        AudioSettings {
            mic_volume: 30,
            ..loaded
        }
    );
    assert_eq!(saved.config().tabs, tabs_before, "the tabs are kept");
    assert_eq!(
        saved.config().tabs[1],
        TabConfig {
            name: "Gone".into(),
            path: "/no/such/folder".into(),
            sort: SortMode::DateDesc,
            ..TabConfig::default()
        }
    );

    // A restart shows what was saved.
    let harness = self::harness(&config);
    assert_eq!(harness.state().settings().mic_volume, 30);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_close_to_tray_box_on_settings_is_saved_at_once_and_comes_back() {
    let dir = temp("close-to-tray");
    let config = dir.join("config.toml");
    let mut harness = harness(&config);
    assert!(harness.state().settings().close_to_tray, "on by default");
    harness.get_by_label("About").click();
    harness.run();
    assert!(
        harness.query_by_label("Close to tray").is_none(),
        "not on About"
    );
    harness.get_by_label("Settings").click();
    harness.run();

    harness.get_by_label("Close to tray").click();
    harness.run();
    assert!(!harness.state().settings().close_to_tray);
    let saved = ConfigStore::open(config.clone());
    assert!(!saved.config().settings.close_to_tray, "saved at once");

    // A restart shows what was saved.
    let harness = self::harness(&config);
    assert!(!harness.state().settings().close_to_tray);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn where_the_window_system_follows_close_to_tray_its_box_says_a_change_waits_for_a_restart() {
    const NOTE: &str = "A change takes effect at the next start.";
    for at_next_start in [true, false] {
        let app = App::default()
            .without_first_run()
            .with_close_to_tray_at_next_start(at_next_start);
        let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
        harness.get_by_label("Settings").click();
        harness.run();
        harness.get_by_label("Close to tray");
        assert_eq!(
            harness.query_by_label(NOTE).is_some(),
            at_next_start,
            "a Wayland session with XWayland: {at_next_start}"
        );
    }
}

#[test]
fn mute_voice_is_off_at_first_set_in_settings_and_survives_a_restart() {
    let dir = temp("mute-voice");
    let config = dir.join("config.toml");

    let mut harness = harness(&config);
    harness.run();
    assert!(!harness.state().settings().mute_voice);
    harness.get_by_label("Settings").click();
    harness.run();
    harness
        .get_by_label("Mute my mic while a sound plays")
        .click();
    harness.run();
    assert!(harness.state().settings().mute_voice);
    let saved = ConfigStore::open(config.clone());
    assert!(saved.config().settings.mute_voice, "saved at once");
    drop(harness);

    // A restart: the option is on again.
    let mut harness = self::harness(&config);
    harness.run();
    assert!(harness.state().settings().mute_voice);
    harness.get_by_label("Settings").click();
    harness.run();
    let checkbox = harness.get_by_label("Mute my mic while a sound plays");
    assert_eq!(
        checkbox.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    checkbox.click();
    harness.run();
    assert!(!ConfigStore::open(config).config().settings.mute_voice);
    std::fs::remove_dir_all(&dir).unwrap();
}
