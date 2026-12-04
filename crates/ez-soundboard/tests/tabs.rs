//! Tabs: added with the folder dialog (stubbed here), renamed, sorted, refreshed and
//! removed, all kept in the config file across a restart.

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use eframe::egui::{self, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_core::{ConfigStore, SortMode, TabConfig};

mod support;
use support::wait_for_probe;

/// A fresh temp folder for one test.
fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("tabs-{name}"));
    dir
}

/// Writes a copy of the test tone as `dir/<file>`, last changed `secs_ago` seconds ago.
fn sound(dir: &Path, file: &str, secs_ago: u64) {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let path = dir.join(file);
    std::fs::copy(tone, &path).unwrap();
    let when = SystemTime::now() - Duration::from_secs(secs_ago);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(when).unwrap();
}

/// A sound folder `root/<name>` with the given files.
fn folder(root: &Path, name: &str, files: &[(&str, u64)]) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, age) in files {
        sound(&dir, file, *age);
    }
    dir
}

/// The app on the config at `config`, with a folder dialog that answers `picks` in turn.
fn harness(config: &Path, picks: &[&Path]) -> Harness<'static, App> {
    let app = App::default()
        .with_config(ConfigStore::open(config.to_path_buf()))
        .without_first_run();
    harness_with(app, picks)
}

/// `app` with a folder dialog that answers `picks` in turn.
fn harness_with(mut app: App, picks: &[&Path]) -> Harness<'static, App> {
    let mut picks: VecDeque<PathBuf> = picks.iter().map(|p| p.to_path_buf()).collect();
    app.set_folder_picker(Box::new(move || {
        let (send, receive) = mpsc::channel();
        send.send(picks.pop_front()).unwrap();
        receive
    }));
    // Frames 1/60 s apart, as on screen, so two clicks can make a double click.
    let mut harness = Harness::builder()
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // Saved tabs' sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    harness
}

fn add_folder(harness: &mut Harness<App>) {
    harness.get_by_label("Add folder…").click();
    // The new tab's sounds are checked in the background: wait for that to settle.
    wait_for_probe(harness);
}

/// Opens the right-click menu of tab `tab` and picks `item`.
fn tab_menu(harness: &mut Harness<App>, tab: &str, item: &str) {
    harness.get_by_label(tab).click_secondary();
    harness.run();
    harness.get_by_label(item).click();
    harness.run();
}

/// The field that renames a tab: a text field that isn't the search box.
fn rename_field<'a>() -> By<'a> {
    By::new()
        .role(Role::TextInput)
        .predicate(|node| node.placeholder() != Some("Search all tabs"))
}

/// The sort menu (the list showing a sort order; the device list is the other one):
/// checks it shows `from`, then picks `to`.
fn sort(harness: &mut Harness<App>, from: &str, to: &str) {
    harness
        .get(By::new().role(Role::ComboBox).value(from))
        .click();
    harness.run();
    harness.get_by_label(to).click();
    harness.run();
    harness.get(By::new().role(Role::ComboBox).value(to));
}

/// The sound buttons named in `names`, left to right as drawn.
fn order<'a>(harness: &Harness<App>, names: &[&'a str]) -> Vec<&'a str> {
    let mut placed: Vec<_> = names
        .iter()
        .map(|n| (harness.get_by_label(n).rect().left(), *n))
        .collect();
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    placed.into_iter().map(|(_, n)| n).collect()
}

fn saved_tabs(config: &Path) -> Vec<TabConfig> {
    ConfigStore::open(config.to_path_buf())
        .config()
        .tabs
        .clone()
}

#[test]
fn add_folder_opens_the_dialog_and_shows_and_saves_the_tab() {
    let root = temp("add");
    let memes = folder(&root, "memes", &[("airhorn.wav", 10)]);
    let config = root.join("conf/config.toml");
    let mut harness = harness(&config, &[&memes]);
    harness.get_by_label_contains("No sounds yet");

    add_folder(&mut harness);
    harness.get_by_label("memes");
    harness.get_by_label("airhorn");
    let saved = saved_tabs(&config);
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].name.as_str(), &saved[0].path), ("memes", &memes));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn adding_removing_renaming_and_sorting_survive_a_restart() {
    let root = temp("restart");
    let a = folder(&root, "a", &[("one.wav", 10)]);
    let b = folder(&root, "b", &[("old.wav", 100), ("new.wav", 1)]);
    let c = folder(&root, "c", &[("three.wav", 10)]);
    let config = root.join("config.toml");
    {
        let mut harness = harness(&config, &[&a, &b, &c]);
        for _ in 0..3 {
            add_folder(&mut harness);
        }
        tab_menu(&mut harness, "a", "Rename");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.get(rename_field()).type_text("Memes");
        harness.key_press(egui::Key::Enter);
        harness.run();
        harness.get_by_label("Memes");

        harness.get_by_label("b").click();
        harness.run();
        sort(&mut harness, "Name, A to Z", "Date, newest first");
        assert_eq!(order(&harness, &["old", "new"]), ["new", "old"]);

        tab_menu(&mut harness, "c", "Remove tab");
        assert!(harness.query_by_label("c").is_none());
    }

    let mut harness = harness(&config, &[]);
    harness.get_by_label("Memes");
    assert!(harness.query_by_label("c").is_none());
    harness.get_by_label("b").click();
    harness.run();
    harness.get(By::new().role(Role::ComboBox).value("Date, newest first"));
    assert_eq!(order(&harness, &["old", "new"]), ["new", "old"]);

    let named = |name: &str, path: &Path, sort| TabConfig {
        name: name.into(),
        path: path.to_path_buf(),
        sort,
        ..TabConfig::default()
    };
    let expected = [
        named("Memes", &a, SortMode::NameAsc),
        named("b", &b, SortMode::DateDesc),
    ];
    assert_eq!(saved_tabs(&config), expected);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn sort_menu_orders_by_name_or_date_both_ways() {
    let root = temp("sort");
    let dir = folder(
        &root,
        "s",
        &[("b.wav", 100), ("a.wav", 10), ("c.wav", 1000)],
    );
    let mut harness = harness(&root.join("config.toml"), &[&dir]);
    add_folder(&mut harness);
    let names = ["a", "b", "c"];
    assert_eq!(order(&harness, &names), ["a", "b", "c"]);
    sort(&mut harness, "Name, A to Z", "Name, Z to A");
    assert_eq!(order(&harness, &names), ["c", "b", "a"]);
    sort(&mut harness, "Name, Z to A", "Date, oldest first");
    assert_eq!(order(&harness, &names), ["c", "b", "a"]);
    sort(&mut harness, "Date, oldest first", "Date, newest first");
    assert_eq!(order(&harness, &names), ["a", "b", "c"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn refresh_shows_added_files_and_hides_removed_ones() {
    let root = temp("refresh");
    // Name order is the opposite of date order, so a refresh that loses the sort shows.
    let dir = folder(&root, "r", &[("keep.wav", 100), ("gone.wav", 10)]);
    let mut harness = harness(&root.join("config.toml"), &[&dir]);
    add_folder(&mut harness);
    harness.get_by_label("gone");
    sort(&mut harness, "Name, A to Z", "Date, oldest first");
    assert_eq!(order(&harness, &["gone", "keep"]), ["keep", "gone"]);

    sound(&dir, "fresh.wav", 1);
    std::fs::remove_file(dir.join("gone.wav")).unwrap();
    harness.run();
    harness.get_by_label("gone");
    assert!(harness.query_by_label("fresh").is_none(), "no polling");

    harness.get_by_label("Refresh").click();
    wait_for_probe(&mut harness);
    assert_eq!(
        order(&harness, &["fresh", "keep"]),
        ["keep", "fresh"],
        "still oldest first"
    );
    assert!(harness.query_by_label("gone").is_none());
    harness.get(By::new().role(Role::ComboBox).value("Date, oldest first"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn double_clicking_a_tab_renames_it_in_place() {
    let root = temp("rename-dbl");
    let dir = folder(&root, "plain", &[("x.wav", 1)]);
    let config = root.join("config.toml");
    let mut harness = harness(&config, &[&dir]);
    add_folder(&mut harness);
    // Let the "Add folder…" click age, or the next two make a triple click.
    harness.run_steps(60);
    let tab = harness.get_by_label("plain");
    tab.click();
    tab.click();
    harness.run();
    let field = harness.get(rename_field());
    assert!(field.is_focused());
    assert_eq!(field.value().as_deref(), Some("plain"));
    field.type_text(" sounds");
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label("plain sounds");
    assert_eq!(saved_tabs(&config)[0].name, "plain sounds");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn escape_cancels_a_rename() {
    let root = temp("rename-esc");
    let dir = folder(&root, "keepname", &[("x.wav", 1)]);
    let config = root.join("config.toml");
    let mut harness = harness(&config, &[&dir]);
    add_folder(&mut harness);
    tab_menu(&mut harness, "keepname", "Rename");
    harness.get(rename_field()).type_text("other");
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("keepname");
    assert!(harness.query(rename_field()).is_none());
    assert_eq!(saved_tabs(&config)[0].name, "keepname");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_newer_config_is_not_overwritten_and_the_user_is_told() {
    let root = temp("newer");
    let dir = folder(&root, "n", &[("x.wav", 1)]);
    let config = root.join("config.toml");
    let text = "version = 99\n";
    std::fs::write(&config, text).unwrap();
    let mut harness = harness(&config, &[&dir]);
    harness.get_by_label_contains("from a newer ez-soundboard");

    add_folder(&mut harness);
    harness.get_by_label("x");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text);
    harness.get_by_label_contains("changes made now are not saved");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_saved_folder_that_is_gone_stays_as_a_tab_that_says_so() {
    let root = temp("gone");
    let config = root.join("config.toml");
    let missing = root.join("nowhere");
    let mut store = ConfigStore::open(config.clone());
    store.config_mut().tabs.push(TabConfig {
        name: "Lost".into(),
        path: missing.clone(),
        sort: SortMode::NameAsc,
        ..TabConfig::default()
    });
    store.save().unwrap();

    let mut harness = harness(&config, &[]);
    harness.get_by_label("Lost");
    harness.get_by_label_contains("Can't read the folder");

    std::fs::create_dir_all(&missing).unwrap();
    sound(&missing, "back.wav", 1);
    harness.get_by_label("Refresh").click();
    wait_for_probe(&mut harness);
    harness.get_by_label("back");
    assert!(harness
        .query_by_label_contains("Can't read the folder")
        .is_none());
    assert_eq!(saved_tabs(&config).len(), 1);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_folder_given_at_start_is_shown_but_not_saved() {
    let root = temp("cli-folder");
    let given = folder(&root, "given", &[("g.wav", 1)]);
    let added = folder(&root, "added", &[("d.wav", 1)]);
    let config = root.join("config.toml");
    let tab = ezsb_core::scan_folder(&given).unwrap();
    let app = App::new(Some(tab), null_engine())
        .with_config(ConfigStore::open(config.clone()))
        .without_first_run();
    let mut harness = harness_with(app, &[&added, &given]);
    harness.get_by_label("g");

    add_folder(&mut harness);
    let paths: Vec<_> = saved_tabs(&config).into_iter().map(|t| t.path).collect();
    assert_eq!(paths, std::slice::from_ref(&added));
    // Adding the given folder in the app keeps it.
    add_folder(&mut harness);
    let paths: Vec<_> = saved_tabs(&config).into_iter().map(|t| t.path).collect();
    assert_eq!(paths, [given, added]);
    std::fs::remove_dir_all(&root).unwrap();
}

/// Copies the audio crate's corrupt fixture into `dir` as `file`.
fn broken(dir: &Path, file: &str) {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/corrupt.mp3");
    std::fs::copy(fixture, dir.join(file)).unwrap();
}

#[test]
fn a_tab_added_or_refreshed_marks_its_broken_sounds_without_a_click() {
    let root = temp("probe-tabs");
    let first = folder(&root, "first", &[("one.wav", 1)]);
    let second = folder(&root, "second", &[("two.wav", 1)]);
    broken(&second, "bad.mp3");
    let tab = ezsb_core::scan_folder(&first).unwrap();
    let mut harness = harness_with(App::new(Some(tab), null_engine()), &[&second]);
    wait_for_probe(&mut harness);
    harness.get_by_label("one");

    add_folder(&mut harness);
    wait_for_probe(&mut harness);
    harness.get_by_label("bad (can't play)");
    harness.get_by_label("two");

    broken(&second, "worse.mp3");
    harness.get_by_label("Refresh").click();
    wait_for_probe(&mut harness);
    harness.get_by_label("worse (can't play)");
    harness.get_by_label("bad (can't play)");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn saved_tabs_not_shown_are_checked_too() {
    let root = temp("probe-saved");
    let config = root.join("config.toml");
    let shown = folder(&root, "shown", &[("fine.wav", 1)]);
    let hidden = folder(&root, "hidden", &[("ok.wav", 1)]);
    broken(&hidden, "bad.mp3");
    {
        let mut harness = harness(&config, &[&shown, &hidden]);
        add_folder(&mut harness);
        add_folder(&mut harness);
    }

    // After a restart the first tab is shown; the other one is checked all the same.
    let mut harness = harness(&config, &[]);
    wait_for_probe(&mut harness);
    harness.get_by_label("fine");
    harness.get_by_label("hidden").click();
    harness.run();
    harness.get_by_label("bad (can't play)");
    std::fs::remove_dir_all(&root).unwrap();
}

fn null_engine() -> ezsb_audio::Engine {
    ezsb_audio::Engine::new(Box::new(ezsb_audio::NullOutput::new(
        ez_soundboard::NULL_RATE,
    )))
}
