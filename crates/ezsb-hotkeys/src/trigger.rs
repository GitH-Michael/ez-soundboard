//! A key combination as the desktop portal's `preferred_trigger` writes it (the XDG
//! "shortcuts" format): `CTRL`, `ALT`, `SHIFT`, `LOGO` and the key's xkb keysym name, joined
//! by `+`, like `CTRL+ALT+F1` or `LOGO+a`.

use crate::Hotkey;

/// xkb names of the keys whose egui name differs (letters are small, digits and F-keys
/// keep theirs).
const XKB: [(&str, &str); 36] = [
    ("Down", "Down"),
    ("Left", "Left"),
    ("Right", "Right"),
    ("Up", "Up"),
    ("Escape", "Escape"),
    ("Tab", "Tab"),
    ("Backspace", "BackSpace"),
    ("Enter", "Return"),
    ("Insert", "Insert"),
    ("Delete", "Delete"),
    ("Home", "Home"),
    ("End", "End"),
    ("PageUp", "Page_Up"),
    ("PageDown", "Page_Down"),
    ("Copy", "XF86Copy"),
    ("Cut", "XF86Cut"),
    ("Paste", "XF86Paste"),
    ("Space", "space"),
    ("Colon", "colon"),
    ("Comma", "comma"),
    ("Minus", "minus"),
    ("Period", "period"),
    ("Plus", "plus"),
    ("Equals", "equal"),
    ("Semicolon", "semicolon"),
    ("Backslash", "backslash"),
    ("Slash", "slash"),
    ("Pipe", "bar"),
    ("Questionmark", "question"),
    ("Exclamationmark", "exclam"),
    ("OpenBracket", "bracketleft"),
    ("CloseBracket", "bracketright"),
    ("OpenCurlyBracket", "braceleft"),
    ("CloseCurlyBracket", "braceright"),
    ("Backtick", "grave"),
    ("Quote", "apostrophe"),
];

/// `hotkey` as a portal trigger.
pub(crate) fn trigger(hotkey: &Hotkey) -> String {
    let mods = hotkey.mods;
    let mut parts: Vec<String> = [
        (mods.ctrl, "CTRL"),
        (mods.alt, "ALT"),
        (mods.shift, "SHIFT"),
        (mods.super_key, "LOGO"),
    ]
    .iter()
    .filter(|(held, _)| *held)
    .map(|(_, name)| (*name).to_owned())
    .collect();
    let key = hotkey.key();
    let name = match XKB.iter().find(|(egui, _)| *egui == key) {
        Some((_, xkb)) => (*xkb).to_owned(),
        None if key.len() == 1 => key.to_ascii_lowercase(),
        None => key.to_owned(),
    };
    parts.push(name);
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> String {
        trigger(&text.parse().unwrap())
    }

    #[test]
    fn combinations_read_as_the_portal_writes_them() {
        assert_eq!(of("Ctrl+Alt+F1"), "CTRL+ALT+F1");
        assert_eq!(of("Super+A"), "LOGO+a");
        assert_eq!(of("Shift+Ctrl+7"), "CTRL+SHIFT+7");
        assert_eq!(of("Super+Alt+Enter"), "ALT+LOGO+Return");
        assert_eq!(of("PageUp"), "Page_Up");
        assert_eq!(of("Ctrl+Space"), "CTRL+space");
    }

    #[test]
    fn every_named_key_has_an_xkb_name() {
        for name in crate::KEY_NAMES {
            let one = name.len() == 1 || name.starts_with('F') && name.len() > 1;
            let named = XKB.iter().any(|(egui, _)| *egui == name);
            assert!(one || named, "{name} has no xkb name");
        }
    }
}
