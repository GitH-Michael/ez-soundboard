use super::*;

#[test]
fn system_locales_map_onto_soundux_languages() {
    let cases = [
        ("pt_BR.UTF-8", Some("pt-BR")),
        ("pt_PT.UTF-8", Some("pt")),
        ("de_AT.UTF-8@euro", Some("de")),
        ("de-DE", Some("de")),
        ("ja_JP.UTF-8", Some("ja")),
        ("zh_CN.UTF-8", Some("zh-Hans")),
        ("zh-Hans-CN", Some("zh-Hans")),
        ("zh_TW.UTF-8", Some("zh-Hant")),
        ("zh-HK", Some("zh-Hant")),
        ("nb_NO.UTF-8", Some("nb-NO")),
        ("no", Some("nb-NO")),
        ("en_GB.UTF-8", Some("en")),
        ("bar", Some("bar")),
        ("C", None),
        ("POSIX", None),
        ("C.UTF-8", None),
        ("ko_KR.UTF-8", None),
        ("", None),
    ];
    for (locale, want) in cases {
        assert_eq!(match_language(locale), want, "{locale}");
    }
}

#[test]
fn every_language_has_a_distinct_tag_and_names() {
    for (i, l) in LANGUAGES.iter().enumerate() {
        assert!(!l.native.is_empty() && !l.english.is_empty(), "{}", l.tag);
        assert!(LANGUAGES[..i].iter().all(|o| o.tag != l.tag), "{}", l.tag);
        assert_eq!(find(l.tag), Some(l));
    }
    assert_eq!(find_or_english("xx").tag, ENGLISH);
    assert_eq!(find_or_english("ja").tag, "ja");
}

#[test]
fn only_scripts_egui_lacks_ask_for_a_system_font() {
    let need: Vec<&str> = LANGUAGES
        .iter()
        .filter(|l| l.font.is_some())
        .map(|l| l.tag)
        .collect();
    assert_eq!(need, ["ar", "fa", "ja", "ta", "th", "zh-Hans", "zh-Hant"]);
}

#[test]
fn placeholders_are_filled_by_name() {
    assert_eq!(
        fill(
            "%{name} (%{name}) in %{path}",
            &[("name", "Beep"), ("path", "/a")]
        ),
        "Beep (Beep) in /a"
    );
    assert_eq!(fill("no placeholder", &[("name", "x")]), "no placeholder");
}

#[test]
fn a_value_holding_another_placeholder_is_left_as_it_is() {
    assert_eq!(
        fill(
            "%{path} has %{count} sounds, %{bad",
            &[("path", "/home/x/%{count}"), ("count", "3")]
        ),
        "/home/x/%{count} has 3 sounds, %{bad"
    );
    assert_eq!(fill("%{unknown} %{a}", &[("a", "1")]), "%{unknown} 1");
}

#[test]
fn a_string_reads_in_the_language_asked_for() {
    // Explicit locales only: the process-wide language is the GUI tests' to change.
    assert_eq!(tr_in("en", "common.refresh"), "Refresh");
    assert_eq!(tr_in("de", "common.refresh"), "Aktualisieren");
    assert_eq!(tr_in("ja", "tabs.rename"), "Rename");
    assert_eq!(tr_in("xx", "common.refresh"), "Refresh");
}
