//! Soundux's 29 locale files: each loads, the app's files are current, and what a language
//! lacks reads in its base language or English.

#[path = "../i18n/convert.rs"]
mod convert;

use std::path::{Path, PathBuf};

use ezsb_core::i18n;

/// Soundux's strings by tag, then by key.
type Soundux = std::collections::BTreeMap<&'static str, std::collections::BTreeMap<String, String>>;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn the_app_s_locale_files_are_current() {
    let files = convert::generate(&crate_dir().join("i18n")).unwrap();
    let dir = crate_dir().join("locales");
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "NOTICE.md")
        .collect();
    on_disk.sort();
    let want: Vec<String> = files.keys().cloned().collect();
    assert_eq!(on_disk, want, "run the import_soundux_locales example");
    for (name, text) in &files {
        let written = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(
            written == *text,
            "locales/{name} is out of date: run `cargo run -p ezsb-core --example \
             import_soundux_locales`"
        );
    }
}

#[test]
fn every_soundux_locale_loads_and_is_a_language_to_choose() {
    let soundux = convert::read_soundux(&crate_dir().join("i18n/soundux")).unwrap();
    assert_eq!(soundux.len(), 29);
    let tags: Vec<&str> = i18n::LANGUAGES.iter().map(|l| l.tag).collect();
    let files: Vec<&str> = convert::FILES.iter().map(|(_, tag)| *tag).collect();
    assert_eq!(tags, files);
    assert!(Path::new(&crate_dir().join("i18n/soundux/NOTICE.md")).is_file());
    let notice = std::fs::read_to_string(crate_dir().join("locales/NOTICE.md"))
        .expect("the converted translations carry a licence notice");
    assert!(notice.contains("GPL-3.0-or-later") && notice.contains("../i18n/soundux/NOTICE.md"));
    let credits = std::fs::read_to_string(crate_dir().join("../../CREDITS.md")).unwrap();
    assert!(credits.contains("crates/ezsb-core/locales/NOTICE.md"));
}

/// What `entry` should read in `tag`: its translation, else the base language's, else English.
fn expected(soundux: &Soundux, tag: &str, entry: &convert::Entry) -> String {
    let lookup = |t: &str| {
        if t == i18n::ENGLISH {
            return Some(entry.en.clone());
        }
        let k = entry.soundux.as_deref()?;
        soundux
            .get(t)?
            .get(k)
            .filter(|s| !s.trim().is_empty())
            .cloned()
    };
    let base = tag.split('-').next().unwrap();
    let text = lookup(tag)
        .or_else(|| (base != tag).then(|| lookup(base)).flatten())
        .unwrap_or_else(|| entry.en.clone());
    convert::placeholders(&text)
}

#[test]
fn missing_keys_are_listed_and_read_in_english() {
    let dir = crate_dir().join("i18n");
    let entries =
        convert::read_strings(&std::fs::read_to_string(dir.join("strings.toml")).unwrap()).unwrap();
    let soundux = convert::read_soundux(&dir.join("soundux")).unwrap();
    let english = &soundux["en"];
    let mapped: Vec<&convert::Entry> = entries.iter().filter(|e| e.soundux.is_some()).collect();
    println!(
        "{} strings, {} with a Soundux translation; Soundux has {} English strings",
        entries.len(),
        mapped.len(),
        english.len()
    );
    println!("locale   missing (of ours with a Soundux key)   missing (of Soundux's)");
    for (_, tag) in convert::FILES {
        let messages = &soundux[tag];
        let missing: Vec<&str> = mapped
            .iter()
            .filter(|e| {
                let k = e.soundux.as_deref().unwrap();
                messages.get(k).is_none_or(|s| s.trim().is_empty())
            })
            .map(|e| e.key.as_str())
            .collect();
        let soundux_missing = english
            .keys()
            .filter(|k| !messages.contains_key(*k))
            .count();
        println!(
            "{tag:8} {:2}/{} {:?}   {soundux_missing}/{}",
            missing.len(),
            mapped.len(),
            missing,
            english.len()
        );
        for e in &entries {
            let got = i18n::tr_in(tag, &e.key);
            let want = expected(&soundux, tag, e);
            assert_eq!(got, want, "{tag} {}", e.key);
        }
    }
}

#[test]
fn the_t_macro_fills_placeholders() {
    // English is the process's language: no test in this binary changes it.
    let text = ezsb_core::t!("board.cant_play", name = "Beep");
    assert_eq!(text, "Beep (can't play)");
    assert_eq!(ezsb_core::t!("common.stop"), "Stop");
}
