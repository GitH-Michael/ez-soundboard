//! Soundux's hotkeys in ez-soundboard's words. Soundux keeps a hotkey as the raw codes of
//! the keys held, modifiers included, in the order pressed: X11 keycodes on Linux (from
//! XInput2's raw key events, so the key's place on the keyboard), virtual-key codes on
//! Windows (from the low-level keyboard hook). Mouse buttons come in the same list (X11
//! button numbers, VK_RBUTTON and friends). On Linux it also writes `hotkeySequence`, the
//! keys' X11 keysym names as the user's layout gave them (`Control_L + a`); where that is
//! there it is read instead of the keycode, so a German or French layout gives the letter
//! printed on the key, not the one a US keyboard has there.
//!
//! ez-soundboard writes a hotkey as modifiers and one key (`Ctrl+Shift+A`), the key named as
//! egui names it (`ezsb-hotkeys`' key list). A test checks every name here against it.

/// Which kind of key codes a Soundux config holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCodes {
    /// X11 keycodes (Soundux on Linux).
    X11,
    /// Windows virtual-key codes.
    Windows,
}

/// Why a Soundux hotkey can't be written as an ez-soundboard hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyProblem {
    /// A key ez-soundboard has no name for (keypad keys, media keys, Print…).
    UnknownKey,
    /// A mouse button.
    MouseButton,
    /// More than one key besides the modifiers: ez-soundboard takes one.
    MoreThanOneKey,
    /// Only modifiers, no key.
    OnlyModifiers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Ctrl,
    Alt,
    Shift,
    Super,
    Key(&'static str),
    Mouse,
    Unknown,
}

const MODIFIERS: [(Part, &str); 4] = [
    (Part::Ctrl, "Ctrl"),
    (Part::Alt, "Alt"),
    (Part::Shift, "Shift"),
    (Part::Super, "Super"),
];

const LETTERS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const F_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// X11 keycodes (evdev: the Linux key code plus 8) of a standard keyboard that aren't
/// letters, digits or F-keys, with what they are.
const X11_NAMED: [(i64, Part); 36] = [
    (9, Part::Key("Escape")),
    (20, Part::Key("Minus")),
    (21, Part::Key("Equals")),
    (22, Part::Key("Backspace")),
    (23, Part::Key("Tab")),
    (34, Part::Key("OpenBracket")),
    (35, Part::Key("CloseBracket")),
    (36, Part::Key("Enter")),
    (37, Part::Ctrl),
    (47, Part::Key("Semicolon")),
    (48, Part::Key("Quote")),
    (49, Part::Key("Backtick")),
    (50, Part::Shift),
    (51, Part::Key("Backslash")),
    (59, Part::Key("Comma")),
    (60, Part::Key("Period")),
    (61, Part::Key("Slash")),
    (62, Part::Shift),
    (64, Part::Alt),
    (65, Part::Key("Space")),
    (95, Part::Key("F11")),
    (96, Part::Key("F12")),
    (105, Part::Ctrl),
    (108, Part::Alt),
    (110, Part::Key("Home")),
    (111, Part::Key("Up")),
    (112, Part::Key("PageUp")),
    (113, Part::Key("Left")),
    (114, Part::Key("Right")),
    (115, Part::Key("End")),
    (116, Part::Key("Down")),
    (117, Part::Key("PageDown")),
    (118, Part::Key("Insert")),
    (119, Part::Key("Delete")),
    (133, Part::Super),
    (134, Part::Super),
];

/// The X11 keycodes of the letter keys, A to Z, where a US keyboard has them.
const X11_LETTERS: [i64; 26] = [
    38, 56, 54, 40, 26, 41, 42, 43, 31, 44, 45, 46, 58, 57, 32, 33, 24, 27, 39, 28, 30, 55, 25, 53,
    29, 52,
];

/// X11 keysym names (`XKeysymToString`) of keys that aren't letters, digits or F-keys.
const KEYSYM_NAMED: [(&str, Part); 42] = [
    ("Control_L", Part::Ctrl),
    ("Control_R", Part::Ctrl),
    ("Alt_L", Part::Alt),
    ("Alt_R", Part::Alt),
    ("Meta_L", Part::Alt),
    ("Meta_R", Part::Alt),
    ("Shift_L", Part::Shift),
    ("Shift_R", Part::Shift),
    ("Super_L", Part::Super),
    ("Super_R", Part::Super),
    ("Escape", Part::Key("Escape")),
    ("Tab", Part::Key("Tab")),
    ("BackSpace", Part::Key("Backspace")),
    ("Return", Part::Key("Enter")),
    ("Insert", Part::Key("Insert")),
    ("Delete", Part::Key("Delete")),
    ("Home", Part::Key("Home")),
    ("End", Part::Key("End")),
    ("Prior", Part::Key("PageUp")),
    ("Next", Part::Key("PageDown")),
    ("Up", Part::Key("Up")),
    ("Down", Part::Key("Down")),
    ("Left", Part::Key("Left")),
    ("Right", Part::Key("Right")),
    ("space", Part::Key("Space")),
    ("minus", Part::Key("Minus")),
    ("equal", Part::Key("Equals")),
    ("plus", Part::Key("Plus")),
    ("comma", Part::Key("Comma")),
    ("period", Part::Key("Period")),
    ("slash", Part::Key("Slash")),
    ("backslash", Part::Key("Backslash")),
    ("semicolon", Part::Key("Semicolon")),
    ("colon", Part::Key("Colon")),
    ("apostrophe", Part::Key("Quote")),
    ("grave", Part::Key("Backtick")),
    ("bracketleft", Part::Key("OpenBracket")),
    ("bracketright", Part::Key("CloseBracket")),
    ("braceleft", Part::Key("OpenCurlyBracket")),
    ("braceright", Part::Key("CloseCurlyBracket")),
    ("bar", Part::Key("Pipe")),
    ("question", Part::Key("Questionmark")),
];

/// Windows virtual-key codes that aren't letters, digits or F-keys.
const VK_NAMED: [(i64, Part); 37] = [
    (0x08, Part::Key("Backspace")),
    (0x09, Part::Key("Tab")),
    (0x0d, Part::Key("Enter")),
    (0x10, Part::Shift),
    (0x11, Part::Ctrl),
    (0x12, Part::Alt),
    (0x1b, Part::Key("Escape")),
    (0x20, Part::Key("Space")),
    (0x21, Part::Key("PageUp")),
    (0x22, Part::Key("PageDown")),
    (0x23, Part::Key("End")),
    (0x24, Part::Key("Home")),
    (0x25, Part::Key("Left")),
    (0x26, Part::Key("Up")),
    (0x27, Part::Key("Right")),
    (0x28, Part::Key("Down")),
    (0x2d, Part::Key("Insert")),
    (0x2e, Part::Key("Delete")),
    (0x5b, Part::Super),
    (0x5c, Part::Super),
    (0xa0, Part::Shift),
    (0xa1, Part::Shift),
    (0xa2, Part::Ctrl),
    (0xa3, Part::Ctrl),
    (0xa4, Part::Alt),
    (0xa5, Part::Alt),
    (0xba, Part::Key("Semicolon")),
    (0xbb, Part::Key("Equals")),
    (0xbc, Part::Key("Comma")),
    (0xbd, Part::Key("Minus")),
    (0xbe, Part::Key("Period")),
    (0xbf, Part::Key("Slash")),
    (0xc0, Part::Key("Backtick")),
    (0xdb, Part::Key("OpenBracket")),
    (0xdc, Part::Key("Backslash")),
    (0xdd, Part::Key("CloseBracket")),
    (0xde, Part::Key("Quote")),
];

/// The X11 keycode `code`.
fn x11_code(code: i64) -> Part {
    if (1..8).contains(&code) {
        // X11 keycodes start at 8; below it Soundux puts mouse buttons.
        return Part::Mouse;
    }
    if let Some((_, part)) = X11_NAMED.iter().find(|(c, _)| *c == code) {
        return *part;
    }
    if let Some(i) = X11_LETTERS.iter().position(|c| *c == code) {
        return Part::Key(LETTERS[i]);
    }
    match code {
        // 1 to 9, then 0.
        10..=18 => Part::Key(DIGITS[(code - 9) as usize]),
        19 => Part::Key("0"),
        67..=76 => Part::Key(F_KEYS[(code - 67) as usize]),
        191..=202 => Part::Key(F_KEYS[(code - 191 + 12) as usize]),
        _ => Part::Unknown,
    }
}

/// The X11 keysym called `name`.
fn keysym(name: &str) -> Part {
    if let Some((_, part)) = KEYSYM_NAMED.iter().find(|(n, _)| *n == name) {
        return *part;
    }
    let single =
        |list: &'static [&'static str]| list.iter().copied().find(|k| k.eq_ignore_ascii_case(name));
    if name.len() == 1 {
        if let Some(key) = single(&LETTERS).or_else(|| single(&DIGITS)) {
            return Part::Key(key);
        }
    }
    match F_KEYS.iter().find(|f| **f == name) {
        Some(key) => Part::Key(key),
        None => Part::Unknown,
    }
}

/// The Windows virtual-key code `code`.
fn vk_code(code: i64) -> Part {
    if let Some((_, part)) = VK_NAMED.iter().find(|(c, _)| *c == code) {
        return *part;
    }
    match code {
        // Left, right and middle button, X buttons 1 and 2.
        0x01 | 0x02 | 0x04..=0x06 => Part::Mouse,
        0x30..=0x39 => Part::Key(DIGITS[(code - 0x30) as usize]),
        0x41..=0x5a => Part::Key(LETTERS[(code - 0x41) as usize]),
        0x70..=0x87 => Part::Key(F_KEYS[(code - 0x70) as usize]),
        _ => Part::Unknown,
    }
}

/// Each key of a Soundux hotkey: by its keysym name where `sequence` names it (Linux),
/// else by its code.
fn parts(codes: &[i64], sequence: Option<&str>, kind: KeyCodes) -> Vec<Part> {
    let names: Vec<&str> = match (kind, sequence) {
        (KeyCodes::X11, Some(text)) => text.split(" + ").collect(),
        _ => Vec::new(),
    };
    let names = if names.len() == codes.len() {
        names
    } else {
        Vec::new()
    };
    let by_code = |code: i64| match kind {
        KeyCodes::X11 => x11_code(code),
        KeyCodes::Windows => vk_code(code),
    };
    let part = |(i, code): (usize, &i64)| match names.get(i) {
        // Soundux writes KEY_<code> for a key it found no name for.
        Some(name) if !name.starts_with("KEY_") => keysym(name),
        _ => by_code(*code),
    };
    codes.iter().enumerate().map(part).collect()
}

/// The Soundux hotkey `codes` (with its `hotkeySequence`, if any) as ez-soundboard writes
/// it (`Ctrl+Shift+A`), or why it can't be.
pub(crate) fn translate(
    codes: &[i64],
    sequence: Option<&str>,
    kind: KeyCodes,
) -> Result<String, HotkeyProblem> {
    let parts = parts(codes, sequence, kind);
    if parts.contains(&Part::Mouse) {
        return Err(HotkeyProblem::MouseButton);
    }
    let modifier = |p: &Part| MODIFIERS.iter().any(|(m, _)| m == p);
    let keys: Vec<Part> = parts.iter().filter(|p| !modifier(p)).copied().collect();
    let key = match keys.as_slice() {
        [] => return Err(HotkeyProblem::OnlyModifiers),
        [Part::Key(key)] => key,
        [_] => return Err(HotkeyProblem::UnknownKey),
        _ => return Err(HotkeyProblem::MoreThanOneKey),
    };
    let mut text = String::new();
    for (_, name) in MODIFIERS.iter().filter(|(m, _)| parts.contains(m)) {
        text.push_str(name);
        text.push('+');
    }
    text.push_str(key);
    Ok(text)
}

/// The keys `codes` for the user to read (`Ctrl + KEY_87`), when Soundux gave no names.
pub(crate) fn describe(codes: &[i64], kind: KeyCodes) -> String {
    let name = |(part, code): (Part, &i64)| match part {
        Part::Key(key) => key.to_owned(),
        Part::Mouse | Part::Unknown => format!("KEY_{code}"),
        modifier => MODIFIERS
            .iter()
            .find(|(m, _)| *m == modifier)
            .map_or_else(String::new, |(_, n)| (*n).to_owned()),
    };
    let parts = parts(codes, None, kind);
    let names: Vec<String> = parts.into_iter().zip(codes).map(name).collect();
    names.join(" + ")
}

#[cfg(test)]
#[path = "import_keys_tests.rs"]
mod tests;
