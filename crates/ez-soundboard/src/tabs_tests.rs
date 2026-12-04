use super::*;
use ezsb_audio::{Engine, NullOutput};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tone(dir: &Path, file: &str) -> PathBuf {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let path = dir.join(file);
    std::fs::copy(tone, &path).unwrap();
    path
}

fn app(tab: Option<Tab>) -> App {
    App::new(
        tab,
        Engine::new(Box::new(NullOutput::new(crate::NULL_RATE))),
    )
}

/// A mark left from before (a check that ended after its sound left the tab) on a file
/// that is back and fine.
fn stale_mark(app: &mut App, path: &Path) {
    app.unplayable
        .insert(path.to_path_buf(), "was broken".into());
}

#[test]
fn a_refresh_clears_old_marks_on_sounds_that_came_back() {
    let dir = temp("refresh-marks");
    tone(&dir, "keep.wav");
    let mut app = app(Some(scan_folder(&dir).unwrap()));
    let back = dir.join("back.wav");
    stale_mark(&mut app, &back);

    tone(&dir, "back.wav");
    app.refresh(0);
    assert!(app.tabs[0].tab.sounds.iter().any(|s| s.path == back));
    assert!(!app.unplayable.contains_key(&back), "playable again");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn adding_a_folder_clears_old_marks_on_its_sounds() {
    let dir = temp("add-marks");
    let back = tone(&dir, "back.wav");
    let mut app = app(None);
    stale_mark(&mut app, &back);

    app.add_folder(dir.clone());
    assert!(app.tabs.iter().any(|t| t.is_folder(&dir)));
    assert!(!app.unplayable.contains_key(&back), "playable again");
    std::fs::remove_dir_all(&dir).unwrap();
}
