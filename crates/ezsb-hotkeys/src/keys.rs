//! The keys a hotkey can use, by the names egui gives them (`Key::name`), with their X11
//! keysyms. The window records a key under egui's name, so every key it can record has a
//! name here.

/// Named keys that are neither letters, digits nor F-keys, with their X11 keysyms.
const NAMED: [(&str, u32); 36] = [
    ("Down", 0xff54),
    ("Left", 0xff51),
    ("Right", 0xff53),
    ("Up", 0xff52),
    ("Escape", 0xff1b),
    ("Tab", 0xff09),
    ("Backspace", 0xff08),
    ("Enter", 0xff0d),
    ("Insert", 0xff63),
    ("Delete", 0xffff),
    ("Home", 0xff50),
    ("End", 0xff57),
    ("PageUp", 0xff55),
    ("PageDown", 0xff56),
    ("Copy", 0x1008_ff57),
    ("Cut", 0x1008_ff58),
    ("Paste", 0x1008_ff6d),
    ("Space", 0x20),
    ("Colon", 0x3a),
    ("Comma", 0x2c),
    ("Minus", 0x2d),
    ("Period", 0x2e),
    ("Plus", 0x2b),
    ("Equals", 0x3d),
    ("Semicolon", 0x3b),
    ("Backslash", 0x5c),
    ("Slash", 0x2f),
    ("Pipe", 0x7c),
    ("Questionmark", 0x3f),
    ("Exclamationmark", 0x21),
    ("OpenBracket", 0x5b),
    ("CloseBracket", 0x5d),
    ("OpenCurlyBracket", 0x7b),
    ("CloseCurlyBracket", 0x7d),
    ("Backtick", 0x60),
    ("Quote", 0x27),
];

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

const LETTERS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];

const F_KEYS: [&str; 35] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24", "F25", "F26", "F27", "F28",
    "F29", "F30", "F31", "F32", "F33", "F34", "F35",
];

/// Every key name, as written.
pub const NAMES: [&str; 107] = names();

const fn names() -> [&'static str; 107] {
    let mut out = [""; 107];
    let mut n = 0;
    let mut i = 0;
    while i < NAMED.len() {
        out[n] = NAMED[i].0;
        n += 1;
        i += 1;
    }
    let groups: [&[&str]; 3] = [&DIGITS, &LETTERS, &F_KEYS];
    let mut g = 0;
    while g < groups.len() {
        let mut i = 0;
        while i < groups[g].len() {
            out[n] = groups[g][i];
            n += 1;
            i += 1;
        }
        g += 1;
    }
    out
}

/// The written name of the key called `name` (any case), if it is a key.
pub fn canonical(name: &str) -> Option<&'static str> {
    NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(name))
}

/// The X11 keysym of the key `name` (as [`canonical`] writes it). Letters give their small
/// letter, which is what a keyboard's key carries first.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(crate) fn keysym(name: &str) -> Option<u32> {
    if let Some((_, sym)) = NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*sym);
    }
    if let Some(i) = DIGITS.iter().position(|d| *d == name) {
        return Some(0x30 + i as u32);
    }
    if let Some(i) = LETTERS.iter().position(|l| *l == name) {
        return Some(0x61 + i as u32);
    }
    // XK_F1 is 0xffbe and the F-keys follow it in order up to XK_F35.
    let i = F_KEYS.iter().position(|f| *f == name)?;
    Some(0xffbe + i as u32)
}

/// How Windows names a key for `RegisterHotKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) enum WinKey {
    /// A virtual-key code, the same on every layout.
    Vk(u16),
    /// Punctuation: the key that types this character on the keyboard's layout, which
    /// moves from layout to layout (looked up with `VkKeyScanW`, as X11 looks up the keycode
    /// of a keysym).
    Char(char),
}

/// The Windows key of `name` (as [`canonical`] writes it); `None` for the keys Windows has
/// no virtual-key code for (F25 to F35, Copy, Cut, Paste).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn win_key(name: &str) -> Option<WinKey> {
    const VK: [(&str, u16); 15] = [
        ("Down", 0x28),
        ("Left", 0x25),
        ("Right", 0x27),
        ("Up", 0x26),
        ("Escape", 0x1b),
        ("Tab", 0x09),
        ("Backspace", 0x08),
        ("Enter", 0x0d),
        ("Insert", 0x2d),
        ("Delete", 0x2e),
        ("Home", 0x24),
        ("End", 0x23),
        ("PageUp", 0x21),
        ("PageDown", 0x22),
        ("Space", 0x20),
    ];
    if let Some((_, vk)) = VK.iter().find(|(n, _)| *n == name) {
        return Some(WinKey::Vk(*vk));
    }
    if let Some(i) = DIGITS.iter().position(|d| *d == name) {
        return Some(WinKey::Vk(0x30 + i as u16));
    }
    if let Some(i) = LETTERS.iter().position(|l| *l == name) {
        return Some(WinKey::Vk(0x41 + i as u16));
    }
    if let Some(i) = F_KEYS.iter().position(|f| *f == name) {
        // VK_F1 is 0x70 and the F-keys follow it in order up to VK_F24.
        return (i < 24).then_some(WinKey::Vk(0x70 + i as u16));
    }
    // The other named keys are punctuation, whose keysym is the character it types.
    let (_, sym) = NAMED.iter().find(|(n, _)| *n == name)?;
    char::from_u32(*sym)
        .filter(char::is_ascii_punctuation)
        .map(WinKey::Char)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_has_a_keysym_and_no_two_share_one() {
        let mut syms: Vec<u32> = NAMES.iter().map(|n| keysym(n).unwrap()).collect();
        syms.sort_unstable();
        syms.dedup();
        assert_eq!(syms.len(), NAMES.len());
        assert_eq!(keysym("F35"), Some(0xffe0));
        assert_eq!(keysym("Z"), Some(u32::from(b'z')));
        assert_eq!(keysym("9"), Some(u32::from(b'9')));
        assert_eq!(canonical("pageup"), Some("PageUp"));
        assert_eq!(canonical("ctrl"), None);
    }

    #[test]
    fn windows_keys_by_virtual_key_or_by_the_character_they_type() {
        // Virtual-key codes from the Win32 docs (winuser.h).
        assert_eq!(win_key("A"), Some(WinKey::Vk(0x41)));
        assert_eq!(win_key("Z"), Some(WinKey::Vk(0x5a)));
        assert_eq!(win_key("0"), Some(WinKey::Vk(0x30)));
        assert_eq!(win_key("F1"), Some(WinKey::Vk(0x70)));
        assert_eq!(win_key("F24"), Some(WinKey::Vk(0x87)));
        assert_eq!(win_key("Space"), Some(WinKey::Vk(0x20)));
        assert_eq!(win_key("Escape"), Some(WinKey::Vk(0x1b)));
        assert_eq!(win_key("Delete"), Some(WinKey::Vk(0x2e)));
        assert_eq!(win_key("PageDown"), Some(WinKey::Vk(0x22)));
        assert_eq!(win_key("Down"), Some(WinKey::Vk(0x28)));
        // Punctuation sits on different keys per layout: looked up by what it types.
        assert_eq!(win_key("Plus"), Some(WinKey::Char('+')));
        assert_eq!(win_key("Backtick"), Some(WinKey::Char('`')));
        // Keys Windows has no virtual-key code for.
        assert_eq!(win_key("F25"), None);
        assert_eq!(win_key("F35"), None);
        assert_eq!(win_key("Copy"), None);
        // Every other name has one.
        let missing = NAMES.iter().filter(|n| win_key(n).is_none()).count();
        assert_eq!(missing, 11 + 3);
    }
}
