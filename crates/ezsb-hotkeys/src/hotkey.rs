//! A key combination as the config writes it: modifiers and one key joined by `+`, like
//! `Ctrl+Alt+F1`. Reading is forgiving (any case, any modifier order, `Control` for
//! `Ctrl`); writing gives one spelling, so the same combination always reads the same.

use std::fmt;
use std::str::FromStr;

use crate::keys;

/// The modifiers held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows or Super key.
    pub super_key: bool,
}

/// A key combination: modifiers and one key that isn't a modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub mods: Mods,
    /// The key's name as [`Hotkey::key`] gives it.
    key: &'static str,
}

impl Hotkey {
    /// `key` (a name like `F1`, `A`, `Space`, any case) with `mods`; an error says why
    /// the name isn't a key this crate knows.
    pub fn new(mods: Mods, key: &str) -> Result<Hotkey, String> {
        let key = keys::canonical(key).ok_or_else(|| format!("'{key}' is not a key name"))?;
        Ok(Hotkey { mods, key })
    }

    /// The key's name, as egui's `Key::name` gives it (`F1`, `A`, `Space`, `PageUp`).
    pub fn key(&self) -> &'static str {
        self.key
    }
}

impl FromStr for Hotkey {
    type Err = String;

    fn from_str(text: &str) -> Result<Hotkey, String> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().filter(|k| !k.is_empty());
        let key = key.ok_or_else(|| format!("'{text}' has no key"))?;
        let mut mods = Mods::default();
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut mods.ctrl,
                "alt" => &mut mods.alt,
                "shift" => &mut mods.shift,
                "super" | "win" | "meta" => &mut mods.super_key,
                _ => return Err(format!("'{part}' in '{text}' is not a modifier")),
            };
            *flag = true;
        }
        Hotkey::new(mods, key)
    }
}

impl fmt::Display for Hotkey {
    /// `Ctrl+Alt+Shift+Super+<key>`, the modifiers held in that order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (self.mods.ctrl, "Ctrl"),
            (self.mods.alt, "Alt"),
            (self.mods.shift, "Shift"),
            (self.mods.super_key, "Super"),
        ];
        for (_, name) in names.iter().filter(|(held, _)| *held) {
            write!(f, "{name}+")?;
        }
        f.write_str(self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Hotkey {
        text.parse().unwrap()
    }

    #[test]
    fn reads_any_case_and_order_and_writes_one_spelling() {
        assert_eq!(key("ctrl+alt+f1").to_string(), "Ctrl+Alt+F1");
        assert_eq!(key("Alt + Control + F1"), key("Ctrl+Alt+F1"));
        assert_eq!(key("shift+super+pageup").to_string(), "Shift+Super+PageUp");
        assert_eq!(key("a").to_string(), "A");
        assert_eq!(key("Ctrl+Plus").to_string(), "Ctrl+Plus");
        assert_ne!(key("Ctrl+F1"), key("Ctrl+Shift+F1"));
    }

    #[test]
    fn refuses_what_is_not_a_key() {
        for text in [
            "",
            "Ctrl+",
            "Ctrl",
            "Hyper+F1",
            "Ctrl+NoSuchKey",
            "Ctrl+Alt",
        ] {
            assert!(text.parse::<Hotkey>().is_err(), "{text:?} read as a key");
        }
    }

    #[test]
    fn every_key_name_reads_back() {
        for name in keys::NAMES {
            let hotkey = Hotkey::new(Mods::default(), name).unwrap();
            assert_eq!(hotkey.to_string().parse::<Hotkey>(), Ok(hotkey));
        }
    }
}
