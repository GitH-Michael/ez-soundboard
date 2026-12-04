//! The window's languages: Soundux's 29, the strings in each, and the system's choice.
//!
//! The strings come from `locales/*.json`, built into the program (see `i18n/strings.toml`).
//! A string missing in a language reads in the base language (`pt` for `pt-BR`), else in
//! English. The language is one setting for the whole process, like rust-i18n's.

use std::borrow::Cow;

/// One language the window can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    /// Its tag, as the config saves it (BCP 47: `pt-BR`, `zh-Hans`).
    pub tag: &'static str,
    /// Its name in itself, as its speakers look for it.
    pub native: &'static str,
    /// Its name in English, for when the window can't draw the native one.
    pub english: &'static str,
    /// The language to ask the system's fonts for, when egui's own font lacks its script.
    pub font: Option<&'static str>,
}

const fn lang(tag: &'static str, native: &'static str, english: &'static str) -> Language {
    Language {
        tag,
        native,
        english,
        font: None,
    }
}

const fn needs_font(
    tag: &'static str,
    native: &'static str,
    english: &'static str,
    font: &'static str,
) -> Language {
    Language {
        tag,
        native,
        english,
        font: Some(font),
    }
}

/// English: the source of every string, and what a missing one reads in.
pub const ENGLISH: &str = "en";

/// English's place in [`LANGUAGES`].
const ENGLISH_INDEX: usize = 5;

/// Soundux's 29 languages, by tag.
pub const LANGUAGES: [Language; 29] = [
    needs_font("ar", "العربية", "Arabic", "ar"),
    lang("bar", "Boarisch", "Bavarian"),
    lang("be", "Беларуская", "Belarusian"),
    lang("de", "Deutsch", "German"),
    lang("el", "Ελληνικά", "Greek"),
    lang("en", "English", "English"),
    lang("eo", "Esperanto", "Esperanto"),
    lang("es", "Español", "Spanish"),
    needs_font("fa", "فارسی", "Persian", "fa"),
    lang("fi", "Suomi", "Finnish"),
    lang("fr", "Français", "French"),
    lang("hu", "Magyar", "Hungarian"),
    lang("id", "Bahasa Indonesia", "Indonesian"),
    lang("it", "Italiano", "Italian"),
    needs_font("ja", "日本語", "Japanese", "ja"),
    lang("nb-NO", "Norsk bokmål", "Norwegian Bokmål"),
    lang("nl", "Nederlands", "Dutch"),
    lang("pl", "Polski", "Polish"),
    lang("pt", "Português", "Portuguese"),
    lang("pt-BR", "Português (Brasil)", "Portuguese (Brazil)"),
    lang("ro", "Română", "Romanian"),
    lang("ru", "Русский", "Russian"),
    lang("sv", "Svenska", "Swedish"),
    needs_font("ta", "தமிழ்", "Tamil", "ta"),
    needs_font("th", "ไทย", "Thai", "th"),
    lang("tr", "Türkçe", "Turkish"),
    lang("uk", "Українська", "Ukrainian"),
    needs_font("zh-Hans", "简体中文", "Chinese (Simplified)", "zh-cn"),
    needs_font("zh-Hant", "繁體中文", "Chinese (Traditional)", "zh-tw"),
];

/// The language with this exact tag.
pub fn find(tag: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.tag == tag)
}

/// The language with this tag, else English.
pub fn find_or_english(tag: &str) -> &'static Language {
    find(tag).unwrap_or(&LANGUAGES[ENGLISH_INDEX])
}

/// Shows every string in `tag` from now on (an unknown tag reads in English).
pub fn set_language(tag: &str) {
    if *rust_i18n::locale() != *tag {
        rust_i18n::set_locale(tag);
    }
}

/// The tag of the language the strings read in now.
pub fn language() -> String {
    rust_i18n::locale().to_string()
}

/// The string `key` in the language now in use.
pub fn tr(key: &str) -> Cow<'_, str> {
    crate::_rust_i18n_translate(&rust_i18n::locale(), key)
}

/// The string `key` in the language `tag`.
pub fn tr_in<'a>(tag: &str, key: &'a str) -> Cow<'a, str> {
    crate::_rust_i18n_translate(tag, key)
}

/// `text` with each `%{name}` replaced by its value from `args`.
pub fn fill(text: &str, args: &[(&str, &str)]) -> String {
    // One pass over `text`: a filled-in value is never scanned again.
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("%{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let value = after.find('}').and_then(|end| {
            let name = &after[..end];
            args.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v, end))
        });
        match value {
            Some((v, end)) => {
                out.push_str(v);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str("%{");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A string in the language now in use, as a `String` (what egui's labels take):
/// `t!("key")`, or `t!("key", name = value, …)` to fill its `{name}` placeholders.
#[macro_export]
macro_rules! t {
    ($key:expr) => {
        $crate::i18n::tr($key).into_owned()
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill(
            &$crate::i18n::tr($key),
            &[$((stringify!($name), &$value.to_string())),+],
        )
    };
}

/// The system's language among [`LANGUAGES`]; English when it has none of them.
pub fn system_language() -> &'static str {
    sys_locale::get_locales()
        .find_map(|l| match_language(&l))
        .unwrap_or(ENGLISH)
}

/// The language a system locale (`pt_BR.UTF-8`, `zh-CN`, `de-AT`) asks for: its own tag,
/// else its script or region's Chinese, else its base language. `C` and `POSIX`: none.
pub fn match_language(locale: &str) -> Option<&'static str> {
    let locale = locale.split(['.', '@']).next().unwrap_or_default();
    let parts: Vec<&str> = locale.split(['-', '_']).filter(|p| !p.is_empty()).collect();
    let base = parts.first()?.to_ascii_lowercase();
    if base == "zh" {
        let traditional = parts[1..]
            .iter()
            .any(|p| ["hant", "tw", "hk", "mo"].contains(&p.to_ascii_lowercase().as_str()));
        return Some(if traditional { "zh-Hant" } else { "zh-Hans" });
    }
    if base == "no" || base == "nb" || base == "nn" {
        return Some("nb-NO");
    }
    if let Some(region) = parts.get(1) {
        let tag = format!("{base}-{}", region.to_ascii_uppercase());
        if let Some(found) = find(&tag) {
            return Some(found.tag);
        }
    }
    find(&base).map(|l| l.tag)
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
