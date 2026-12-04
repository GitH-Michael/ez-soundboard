//! The volume sliders, sync, overlap and output device controls, through the offline output.

mod common;

use common::peak;
use std::path::{Path, PathBuf};

use eframe::egui;
use egui::accesskit::{Action, ActionData, ActionRequest};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::AudioSettings;

mod support;
use support::wait_for_probe;

const FRAMES: usize = 1024;

/// A folder with two of the audio crate's fixtures.
fn sound_folder(name: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    let dir = common::fresh_dir(&format!("controls-{name}"));
    for (from, to) in [("tone.wav", "Beep.wav"), ("tone.ogg", "chime.ogg")] {
        std::fs::copy(fixtures.join(from), dir.join(to)).unwrap();
    }
    dir
}

fn harness(app: App) -> Harness<'static, App> {
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // The board's sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    harness
}

/// The board for `dir` on an offline output with `devices` to choose from.
fn board(dir: &Path, devices: &[&str]) -> (Harness<'static, App>, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let tab = ezsb_core::scan_folder(dir).unwrap();
    let app = App::new(
        Some(tab),
        Engine::new(Box::new(output.with_devices(devices))),
    );
    (harness(app), handle)
}

/// Sets the slider labelled `label` to `value`, as a screen reader or a drag would.
fn set_slider(harness: &mut Harness<'static, App>, label: &str, value: f64) {
    let target = harness.get_by_label(label).accesskit_node().id();
    harness.event(egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::SetValue,
        target,
        data: Some(ActionData::NumericValue(value)),
    }));
    harness.run();
}

fn volumes(harness: &Harness<'static, App>) -> (u8, u8) {
    let s = harness.state().settings();
    (s.local_volume, s.mic_volume)
}

#[test]
fn the_sliders_start_full_and_set_each_bus() {
    let dir = sound_folder("sliders");
    let (mut harness, out) = board(&dir, &[]);
    assert_eq!(volumes(&harness), (100, 100));

    set_slider(&mut harness, "You hear", 0.0);
    assert_eq!(volumes(&harness), (0, 100));
    harness.get_by_label("Beep").click();
    harness.run();
    let r = out.render(FRAMES);
    assert_eq!(peak(&r.local), 0.0, "you hear nothing");
    assert!(peak(&r.mic) > 0.1, "the others still hear it");

    set_slider(&mut harness, "You hear", 100.0);
    set_slider(&mut harness, "Others hear", 0.0);
    out.render(FRAMES); // the change ramps over one buffer
    let r = out.render(FRAMES);
    assert!(peak(&r.local) > 0.1);
    assert_eq!(peak(&r.mic), 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn with_sync_on_one_slider_moves_the_other_and_off_they_are_independent() {
    let dir = sound_folder("sync");
    let (mut harness, _out) = board(&dir, &[]);
    harness.get_by_label("Keep in sync").click();
    harness.run();
    assert!(harness.state().settings().sync_volumes);

    set_slider(&mut harness, "You hear", 40.0);
    assert_eq!(volumes(&harness), (40, 40));
    set_slider(&mut harness, "Others hear", 70.0);
    assert_eq!(volumes(&harness), (70, 70));

    harness.get_by_label("Keep in sync").click();
    harness.run();
    set_slider(&mut harness, "Others hear", 20.0);
    assert_eq!(volumes(&harness), (70, 20));
    set_slider(&mut harness, "You hear", 90.0);
    assert_eq!(volumes(&harness), (90, 20));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ticking_sync_while_they_differ_gives_others_hear_the_you_hear_value() {
    let dir = sound_folder("sync-tick");
    let (mut harness, _out) = board(&dir, &[]);
    set_slider(&mut harness, "You hear", 70.0);
    set_slider(&mut harness, "Others hear", 20.0);
    assert_eq!(volumes(&harness), (70, 20));

    harness.get_by_label("Keep in sync").click();
    harness.run();
    assert!(harness.state().settings().sync_volumes);
    assert_eq!(volumes(&harness), (70, 70));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn with_overlap_off_starting_a_sound_stops_the_one_playing() {
    let dir = sound_folder("overlap");
    let (mut harness, _out) = board(&dir, &[]);
    assert!(harness.state().settings().overlap, "on by default");
    harness.get_by_label("Beep").click();
    harness.run();
    harness.get_by_label("chime").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Stop").count(), 2);
    harness.get_by_label("Stop all").click();
    harness.run();

    harness.get_by_label("Overlap sounds").click();
    harness.run();
    assert!(!harness.state().settings().overlap);
    harness.get_by_label("Beep").click();
    harness.run();
    harness.get_by_label("chime").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Stop").count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_device_list_comes_from_the_output_and_a_choice_moves_playback() {
    let dir = sound_folder("device");
    let (mut harness, out) = board(&dir, &["Speakers", "USB headset"]);
    harness.get_by_label("Output device").click();
    harness.run();
    harness.get_by_label("Speakers");
    harness.get_by_label("USB headset").click();
    harness.run();
    assert_eq!(
        harness.state().settings().output_device.as_deref(),
        Some("USB headset")
    );

    harness.get_by_label("Beep").click();
    harness.run();
    assert_eq!(out.opened_on().as_deref(), Some("USB headset"));
    assert!(peak(&out.render(FRAMES).local) > 0.1);

    let combo = harness.get_by_label("Output device");
    assert_eq!(combo.value().as_deref(), Some("USB headset"));
    combo.click();
    harness.run();
    harness.get_by_label("System default").click();
    harness.run();
    assert_eq!(harness.state().settings().output_device, None);
    assert!(!out.is_open(), "the headset closed");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saved_settings_given_to_the_app_reach_the_engine() {
    let dir = sound_folder("saved");
    let (output, out) = OfflineOutput::new(48_000);
    let tab = ezsb_core::scan_folder(&dir).unwrap();
    let saved = AudioSettings {
        local_volume: 0,
        mic_volume: 50,
        sync_volumes: false,
        overlap: false,
        output_device: Some("USB headset".into()),
        ..AudioSettings::default()
    };
    let app = App::new(
        Some(tab),
        Engine::new(Box::new(output.with_devices(&["USB headset"]))),
    )
    .with_settings(saved.clone());
    let mut harness = harness(app);
    assert_eq!(harness.state().settings(), &saved);

    harness.get_by_label("Beep").click();
    harness.run();
    let r = out.render(FRAMES);
    assert_eq!(peak(&r.local), 0.0);
    assert!(peak(&r.mic) > 0.05);
    assert_eq!(out.opened_on().as_deref(), Some("USB headset"));
    harness.get_by_label("chime").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Stop").count(), 1, "overlap off");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_controls_show_on_an_empty_board_too() {
    let harness = harness(App::default());
    harness.get_by_label("You hear");
    harness.get_by_label("Others hear");
    harness.get_by_label("Keep in sync");
    harness.get_by_label("Overlap sounds");
    harness.get_by_label("Output device");
}
