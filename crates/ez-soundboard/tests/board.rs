//! The sound board: clicking buttons plays through the engine to the offline output.

mod common;

use common::peak;
use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};

mod support;
use support::wait_for_probe;

const FRAMES: usize = 1024;

/// A folder with copies of the audio crate's fixtures under distinct names.
fn sound_folder(name: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    let dir = common::fresh_dir(&format!("board-{name}"));
    for (from, to) in [
        ("tone.wav", "Beep.wav"),
        ("tone.ogg", "chime.ogg"),
        ("corrupt.mp3", "broken.mp3"),
        ("bad-rate.wav", "bad-rate.wav"),
        ("bad-channels.wav", "bad-channels.wav"),
    ] {
        std::fs::copy(fixtures.join(from), dir.join(to)).unwrap();
    }
    dir
}

fn board(dir: &Path) -> (Harness<'static, App>, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let tab = ezsb_core::scan_folder(dir).unwrap();
    let app = App::new(Some(tab), Engine::new(Box::new(output)));
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // The folder's sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    (harness, handle)
}

#[test]
fn clicking_a_sound_plays_it_and_stop_silences_it() {
    let dir = sound_folder("click");
    let (mut harness, out) = board(&dir);
    harness.get_by_label(dir.file_name().unwrap().to_str().unwrap());
    assert!(!out.is_open(), "nothing opens the output before a play");

    harness.get_by_label("Beep").click();
    harness.run();
    assert!(peak(&out.render(FRAMES).local) > 0.1);

    harness.get_by_label("Stop").click();
    harness.run();
    assert_eq!(peak(&out.render(FRAMES).local), 0.0);
    assert!(harness.query_by_label("Stop").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stop_all_silences_every_sound() {
    let dir = sound_folder("stop-all");
    let (mut harness, out) = board(&dir);
    harness.get_by_label("Beep").click();
    harness.run();
    harness.get_by_label("chime").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Stop").count(), 2);
    assert!(peak(&out.render(FRAMES).local) > 0.1);

    harness.get_by_label("Stop all").click();
    harness.run();
    assert_eq!(peak(&out.render(FRAMES).local), 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_corrupt_sound_is_marked_unplayable_and_others_still_play() {
    let dir = sound_folder("corrupt");
    let (mut harness, out) = board(&dir);
    harness.get_by_label("broken (can't play)").click();
    harness.run();
    assert!(!out.is_open(), "clicking a broken sound opened the output");

    harness.get_by_label("chime").click();
    harness.run();
    assert!(peak(&out.render(FRAMES).local) > 0.1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_empty_folder_says_so() {
    let dir = std::env::temp_dir().join(format!("ezsb-board-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (harness, _out) = board(&dir);
    harness.get_by_label_contains("No sounds yet in");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn after_a_folder_loads_broken_sounds_are_marked_without_a_click() {
    let dir = sound_folder("probe");
    // `board` waits for the check: the marks are there without a click.
    let (harness, out) = board(&dir);
    harness.get_by_label("broken (can't play)");
    harness.get_by_label("bad-rate (can't play)");
    harness.get_by_label("bad-channels (can't play)");
    harness.get_by_label("Beep");
    harness.get_by_label("chime");
    assert_eq!(
        out.times_opened(),
        0,
        "checking the sounds opened the output"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_sound_broken_after_loading_is_marked_on_click_and_never_opens_the_output() {
    let dir = sound_folder("broken-later");
    std::fs::copy(dir.join("Beep.wav"), dir.join("later.wav")).unwrap();
    let (mut harness, out) = board(&dir);
    std::fs::write(dir.join("later.wav"), b"not audio any more").unwrap();

    harness.get_by_label("later").click();
    harness.run();
    harness.get_by_label("later (can't play)");
    assert_eq!(out.times_opened(), 0);
    assert!(harness.query_by_label("Stop").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
