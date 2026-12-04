use super::*;

fn font(path: &str, index: u32) -> FontFile {
    FontFile {
        path: PathBuf::from(path),
        index,
    }
}

#[test]
fn the_first_font_with_the_letters_is_picked() {
    let list = "/f/DejaVuSans.ttf\t0\taa|en|ru\n\
                /f/ipag.ttf\t0\taa|ja|en\n\
                /f/droid.ttf\t0\tja|zh-cn\n";
    assert_eq!(pick(list, "ja"), Some(font("/f/ipag.ttf", 0)));
    assert_eq!(pick(list, "zh-cn"), Some(font("/f/droid.ttf", 0)));
}

#[test]
fn a_single_font_file_comes_before_a_collection() {
    let list = "/f/NotoSansCJK-Regular.ttc\t1\tja|zh-cn\n\
                /f/ipag.ttf\t0\tja\n";
    assert_eq!(pick(list, "ja"), Some(font("/f/ipag.ttf", 0)));
    let only_collection = "/f/NotoSansCJK-Regular.ttc\t1\tja|zh-cn\n";
    assert_eq!(
        pick(only_collection, "ja"),
        Some(font("/f/NotoSansCJK-Regular.ttc", 1))
    );
}

#[test]
fn no_font_with_the_letters_finds_none() {
    assert_eq!(pick("/f/DejaVuSans.ttf\t0\taa|en\n", "ja"), None);
    assert_eq!(pick("", "ja"), None);
    // A language tag is matched whole: `zh-cn` is not `zh`.
    assert_eq!(pick("/f/x.ttf\t0\tzh-cn\n", "zh"), None);
    assert_eq!(pick("garbage\n\t\t\n", "ja"), None);
}

/// A folder of the test's own standing in for Windows' font folder, removed on drop.
struct FontDir(PathBuf);

impl FontDir {
    fn with(name: &str, files: &[&str]) -> FontDir {
        let dir = std::env::temp_dir().join(format!("ezsb-fonts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"font").unwrap();
        }
        FontDir(dir)
    }
}

impl Drop for FontDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_language_that_needs_a_font_has_windows_fonts_to_look_for() {
    for language in ezsb_core::i18n::LANGUAGES {
        if let Some(lang) = language.font {
            assert!(
                !windows_fonts(lang).is_empty(),
                "no Windows font for {lang}"
            );
        }
    }
    assert!(windows_fonts("xx").is_empty());
}

#[test]
fn the_best_windows_font_that_is_there_is_picked() {
    let dir = FontDir::with("best", &["msgothic.ttc", "meiryo.ttc", "tahoma.ttf"]);
    // Yu Gothic (the first choice) isn't there: Meiryo comes before MS Gothic.
    let found = find_in(&dir.0, "ja").unwrap();
    assert_eq!(
        found,
        FontFile {
            path: dir.0.join("meiryo.ttc"),
            index: 0
        }
    );
    assert_eq!(
        find_in(&dir.0, "th").unwrap().path,
        dir.0.join("tahoma.ttf")
    );
    assert_eq!(find_in(&dir.0, "zh-cn"), None);
    assert_eq!(find_in(&dir.0, "xx"), None);
}
