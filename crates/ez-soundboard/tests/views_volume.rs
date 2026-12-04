//! The list and grid views, the theme and the per-sound volume: what they do on the board,
//! and that they come back after a restart.

mod common;

use common::peak;
use std::path::{Path, PathBuf};

use eframe::egui;
use egui::accesskit::{Action, ActionData, ActionRequest};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::{App, Command};
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::{ConfigStore, SoundConfig, TabConfig, ThemeChoice, ViewMode};

mod support;
use support::wait_for_probe;

const FRAMES: usize = 1024;

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("views-{name}"));
    dir
}

/// `root/sounds` with a playable "Beep", a playable "chime" and a "broken" one.
fn sound_folder(root: &Path) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    let dir = root.join("sounds");
    std::fs::create_dir_all(&dir).unwrap();
    for (from, to) in [
        ("tone.wav", "Beep.wav"),
        ("tone.ogg", "chime.ogg"),
        ("corrupt.mp3", "broken.mp3"),
    ] {
        std::fs::copy(fixtures.join(from), dir.join(to)).unwrap();
    }
    dir
}

/// A config at `root/config.toml` with one saved tab on `folder`.
fn config_with_tab(root: &Path, folder: &Path) -> PathBuf {
    let path = root.join("config.toml");
    let mut store = ConfigStore::open(path.clone());
    store.config_mut().tabs.push(TabConfig {
        name: "Sounds".into(),
        path: folder.to_path_buf(),
        ..TabConfig::default()
    });
    store.save().unwrap();
    path
}

fn harness(app: App) -> Harness<'static, App> {
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // The board's sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    harness
}

/// The app on the config at `path`, playing to an offline output.
fn with_config(path: &Path) -> (Harness<'static, App>, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let app = App::new(None, Engine::new(Box::new(output)));
    let app = app
        .with_config(ConfigStore::open(path.to_path_buf()))
        .without_first_run();
    (harness(app), handle)
}

/// The app on `folder` alone (for this run), playing to an offline output.
fn on_folder(folder: &Path) -> (Harness<'static, App>, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let tab = ezsb_core::scan_folder(folder).unwrap();
    (
        harness(App::new(Some(tab), Engine::new(Box::new(output)))),
        handle,
    )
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

/// Clicks `label` and renders what plays: (local, mic).
fn play(harness: &mut Harness<'static, App>, out: &OfflineHandle, label: &str) -> (f32, f32) {
    harness.get_by_label(label).click();
    harness.run();
    let rendered = out.render(FRAMES);
    (peak(&rendered.local), peak(&rendered.mic))
}

fn saved(path: &Path) -> ConfigStore {
    ConfigStore::open(path.to_path_buf())
}

#[test]
fn view_theme_and_a_sound_volume_come_back_after_a_restart() {
    let root = temp("restart");
    let folder = sound_folder(&root);
    let config = config_with_tab(&root, &folder);
    let (mut harness, _out) = with_config(&config);
    assert_eq!(harness.state().settings().view, ViewMode::Grid);
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark, "dark first");

    harness.get_by_label("List").click();
    harness.run();
    assert_eq!(saved(&config).config().settings.view, ViewMode::List);

    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Light").click();
    harness.run();
    assert_eq!(harness.ctx.theme(), egui::Theme::Light);
    assert_eq!(saved(&config).config().settings.theme, ThemeChoice::Light);

    harness.get_by_label("Sounds").click();
    harness.run();
    harness.get_by_label("Beep").click_secondary();
    harness.run();
    set_slider(&mut harness, "Volume", 50.0);
    let expected = vec![SoundConfig {
        file: "Beep.wav".into(),
        volume: 50,
        ..SoundConfig::default()
    }];
    assert_eq!(saved(&config).config().tabs[0].sounds, expected);
    drop(harness);

    // A new window on the same file: all three are back, and Beep plays at half.
    let (mut harness, out) = with_config(&config);
    assert_eq!(harness.state().settings().view, ViewMode::List);
    assert_eq!(harness.state().settings().theme, ThemeChoice::Light);
    assert_eq!(harness.ctx.theme(), egui::Theme::Light);
    let (half_local, half_mic) = play(&mut harness, &out, "Beep");

    let (mut fresh, fresh_out) = on_folder(&folder);
    let (full_local, full_mic) = play(&mut fresh, &fresh_out, "Beep");
    assert!(
        full_local > 0.1 && full_mic > 0.1,
        "the sound is not silent"
    );
    assert!(
        (half_local - full_local * 0.5).abs() < 1e-3,
        "{half_local} vs {full_local}"
    );
    assert!(
        (half_mic - full_mic * 0.5).abs() < 1e-3,
        "{half_mic} vs {full_mic}"
    );
    // Only Beep: chime still plays at full volume.
    let (chime, _) = play(&mut harness, &out, "chime");
    let (chime_full, _) = play(&mut fresh, &fresh_out, "chime");
    assert!(
        chime > 0.05 && (chime - chime_full).abs() < 1e-3,
        "{chime} vs {chime_full}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_grid_puts_sounds_side_by_side_and_the_list_one_per_full_row() {
    let root = temp("layout");
    let (mut harness, _out) = on_folder(&sound_folder(&root));
    let (beep, chime) = (
        harness.get_by_label("Beep").rect(),
        harness.get_by_label("chime").rect(),
    );
    assert!(
        beep.width() < 300.0 && beep.height() >= 60.0,
        "big grid button: {beep:?}"
    );
    assert_eq!(beep.top(), chime.top(), "side by side");

    harness.get_by_label("List").click();
    harness.run();
    let (beep, chime) = (
        harness.get_by_label("Beep").rect(),
        harness.get_by_label("chime").rect(),
    );
    assert!(beep.width() > 700.0, "full width: {beep:?}");
    assert!(chime.top() > beep.bottom(), "one per row");
    assert_eq!(harness.state().settings().view, ViewMode::List);

    // A playing sound still has its Stop button in the list.
    harness.get_by_label("Beep").click();
    harness.run();
    harness.get_by_label("Stop").click();
    harness.run();
    assert!(harness.query_by_label("Stop").is_none());
    std::fs::remove_dir_all(&root).unwrap();
}

/// Stops everything, then plays `target` over the socket and renders it: (local, mic).
fn play_over_socket(
    harness: &mut Harness<'static, App>,
    out: &OfflineHandle,
    target: &str,
) -> (f32, f32) {
    harness.state_mut().handle(&Command::StopAll).unwrap();
    out.render(FRAMES);
    harness
        .state_mut()
        .handle(&Command::Play(target.into()))
        .unwrap();
    let rendered = out.render(FRAMES);
    (peak(&rendered.local), peak(&rendered.mic))
}

#[test]
fn two_tabs_on_one_folder_each_keep_their_own_volumes() {
    let root = temp("same-folder");
    let folder = sound_folder(&root);
    let config = root.join("config.toml");
    let mut store = ConfigStore::open(config.clone());
    let beep_at = |volume| SoundConfig {
        file: "Beep.wav".into(),
        volume,
        ..SoundConfig::default()
    };
    store.config_mut().tabs = vec![
        TabConfig {
            name: "One".into(),
            path: folder.clone(),
            sounds: vec![beep_at(50)],
            ..TabConfig::default()
        },
        TabConfig {
            name: "Two".into(),
            path: folder.clone(),
            ..TabConfig::default()
        },
    ];
    store.save().unwrap();
    let (mut fresh, fresh_out) = on_folder(&folder);
    let (full, _) = play(&mut fresh, &fresh_out, "Beep");
    assert!(full > 0.1, "the sound is not silent");
    let (mut harness, out) = with_config(&config);

    // Clicked: "One" plays Beep at its half, "Two" at its own full volume.
    let (one, _) = play(&mut harness, &out, "Beep");
    assert!((one - full * 0.5).abs() < 1e-3, "{one} vs {full}");
    harness.state_mut().handle(&Command::StopAll).unwrap();
    out.render(FRAMES);
    harness.get_by_label("Two").click();
    harness.run();
    let (two, _) = play(&mut harness, &out, "Beep");
    assert!((two - full).abs() < 1e-3, "{two} vs {full}");

    // A volume set in "Two" is Two's: saved under it, and "One" keeps its own.
    harness.get_by_label("Beep").click_secondary();
    harness.run();
    set_slider(&mut harness, "Volume", 20.0);
    let tabs = saved(&config).config().tabs.clone();
    assert_eq!(tabs[0].sounds, vec![beep_at(50)]);
    assert_eq!(tabs[1].sounds, vec![beep_at(20)]);

    // Over the socket, a sound's id names its tab, and that tab's volume applies.
    let (one_local, one_mic) = play_over_socket(&mut harness, &out, "0:0");
    let (two_local, two_mic) = play_over_socket(&mut harness, &out, "1:0");
    assert!(
        (one_local - full * 0.5).abs() < 1e-3,
        "{one_local} vs {full}"
    );
    assert!((one_mic - full * 0.5).abs() < 1e-3, "{one_mic} vs {full}");
    assert!(
        (two_local - full * 0.2).abs() < 1e-3,
        "{two_local} vs {full}"
    );
    assert!((two_mic - full * 0.2).abs() < 1e-3, "{two_mic} vs {full}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_volume_menu_resets_to_full_and_broken_sounds_have_none() {
    let root = temp("menu");
    let folder = sound_folder(&root);
    let config = config_with_tab(&root, &folder);
    let (mut harness, _out) = with_config(&config);

    harness.get_by_label("chime").click_secondary();
    harness.run();
    set_slider(&mut harness, "Volume", 30.0);
    assert_eq!(saved(&config).config().tabs[0].sounds[0].volume, 30);
    harness.get_by_label("Reset volume").click();
    harness.run();
    assert!(
        saved(&config).config().tabs[0].sounds.is_empty(),
        "back at 100 %: no entry"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness.query_by_label("Volume").is_none(),
        "the menu closed"
    );

    // The check `with_config` waited for has marked it.
    harness
        .get_by_label("broken (can't play)")
        .click_secondary();
    harness.run();
    assert!(harness.query_by_label("Volume").is_none());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_system_theme_without_a_desktop_setting_is_dark_with_nothing_shown() {
    let root = temp("system");
    let config = root.join("config.toml");
    let mut store = ConfigStore::open(config.clone());
    store.config_mut().settings.theme = ThemeChoice::Dark;
    store.save().unwrap();
    let (harness, _out) = with_config(&config);
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark);

    store.config_mut().settings.theme = ThemeChoice::System;
    store.save().unwrap();
    let (mut harness, _out) = with_config(&config);
    harness.ctx.set_theme(egui::Theme::Light);
    harness.run();
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark);
    assert!(harness.query_by_label("Dismiss").is_none(), "no notice");
    std::fs::remove_dir_all(&root).unwrap();
}
