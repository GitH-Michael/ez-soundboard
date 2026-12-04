//! Turns Soundux's locale files (`i18n/soundux/`) and ez-soundboard's own strings
//! (`i18n/strings.toml`) into the files rust-i18n loads (`locales/<tag>.json`).
//!
//! Shared by the `import_soundux_locales` example (which writes them) and the locale tests
//! (which check the written ones are current).

use std::collections::BTreeMap;
use std::path::Path;

/// Soundux's file names and the tags ez-soundboard gives them.
pub const FILES: [(&str, &str); 29] = [
    ("ar", "ar"),
    ("bar", "bar"),
    ("be", "be"),
    ("de", "de"),
    ("el", "el"),
    ("en", "en"),
    ("eo", "eo"),
    ("es", "es"),
    ("fa", "fa"),
    ("fi", "fi"),
    ("fr", "fr"),
    ("hu", "hu"),
    ("id", "id"),
    ("it", "it"),
    ("ja", "ja"),
    ("nb_NO", "nb-NO"),
    ("nl", "nl"),
    ("pl", "pl"),
    ("pt", "pt"),
    ("pt_BR", "pt-BR"),
    ("ro", "ro"),
    ("ru", "ru"),
    ("sv", "sv"),
    ("ta", "ta"),
    ("th", "th"),
    ("tr", "tr"),
    ("uk", "uk"),
    ("zh_Hans", "zh-Hans"),
    ("zh_Hant", "zh-Hant"),
];

/// One of ez-soundboard's strings.
#[derive(Debug)]
pub struct Entry {
    /// Its key, as `t!` asks for it (`board.stop_all`).
    pub key: String,
    /// ez-soundboard's English, with `{name}` placeholders.
    pub en: String,
    /// The Soundux key whose translations fill the other languages.
    pub soundux: Option<String>,
}

/// The entries of `strings.toml`, by key. A table with an `en` string is an entry; other
/// tables group entries (`[board.stop_all]`).
pub fn read_strings(text: &str) -> Result<Vec<Entry>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    collect(&table, "", &mut entries)?;
    Ok(entries)
}

fn collect(table: &toml::Table, prefix: &str, out: &mut Vec<Entry>) -> Result<(), String> {
    if let Some(en) = table.get("en") {
        let en = en.as_str().ok_or(format!("{prefix}.en is not a string"))?;
        let soundux = match table.get("soundux") {
            Some(v) => Some(v.as_str().ok_or(format!("{prefix}.soundux"))?.to_owned()),
            None => None,
        };
        out.push(Entry {
            key: prefix.to_owned(),
            en: en.to_owned(),
            soundux,
        });
        return Ok(());
    }
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        let inner = value.as_table().ok_or(format!("{key} is not a table"))?;
        collect(inner, &key, out)?;
    }
    Ok(())
}

/// A Soundux file's strings by dotted key (`actions.refresh`).
pub fn flatten(json: &serde_json::Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    flatten_into(json, "", &mut out);
    out
}

fn flatten_into(json: &serde_json::Value, prefix: &str, out: &mut BTreeMap<String, String>) {
    match json {
        serde_json::Value::Object(map) => {
            for (name, value) in map {
                let key = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                flatten_into(value, &key, out);
            }
        }
        serde_json::Value::String(s) => {
            out.insert(prefix.to_owned(), s.clone());
        }
        _ => {}
    }
}

/// `{name}` placeholders (Soundux's and ours) as rust-i18n writes them: `%{name}`.
pub fn placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let is_name = rest[start + 1..].find('}').is_some_and(|end| {
            let name = &rest[start + 1..start + 1 + end];
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        out.push_str(&rest[..start]);
        if is_name && !out.ends_with('%') {
            out.push('%');
        }
        out.push('{');
        rest = &rest[start + 1..];
    }
    out.push_str(rest);
    out
}

/// Every Soundux file in `soundux_dir`, parsed and flattened, by tag.
pub fn read_soundux(
    soundux_dir: &Path,
) -> Result<BTreeMap<&'static str, BTreeMap<String, String>>, String> {
    let mut out = BTreeMap::new();
    for (file, tag) in FILES {
        let path = soundux_dir.join(format!("{file}.json"));
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let json: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        out.insert(tag, flatten(&json));
    }
    Ok(out)
}

/// The contents of `locales/<tag>.json` for every tag, from the `i18n/` folder `dir`:
/// English is ours, the others hold the Soundux translations of the keys mapped to one.
pub fn generate(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let strings = std::fs::read_to_string(dir.join("strings.toml")).map_err(|e| e.to_string())?;
    let entries = read_strings(&strings)?;
    let soundux = read_soundux(&dir.join("soundux"))?;
    let mut out = BTreeMap::new();
    for (tag, messages) in &soundux {
        let mut file = serde_json::Map::new();
        file.insert("_version".into(), 1.into());
        for entry in &entries {
            let text = if *tag == "en" {
                Some(&entry.en)
            } else {
                entry.soundux.as_ref().and_then(|k| messages.get(k))
            };
            if let Some(text) = text.filter(|t| !t.trim().is_empty()) {
                file.insert(entry.key.clone(), placeholders(text).into());
            }
        }
        let json = serde_json::to_string_pretty(&serde_json::Value::Object(file))
            .map_err(|e| e.to_string())?;
        out.insert(format!("{tag}.json"), json + "\n");
    }
    Ok(out)
}
