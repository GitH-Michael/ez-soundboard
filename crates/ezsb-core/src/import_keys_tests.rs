use super::*;
use ezsb_hotkeys::Hotkey;

const X11: KeyCodes = KeyCodes::X11;
const WIN: KeyCodes = KeyCodes::Windows;

/// Every key a table gives.
fn every_key() -> Vec<&'static str> {
    let mut parts: Vec<Part> = Vec::new();
    parts.extend(X11_NAMED.iter().map(|(_, p)| *p));
    parts.extend(KEYSYM_NAMED.iter().map(|(_, p)| *p));
    parts.extend(VK_NAMED.iter().map(|(_, p)| *p));
    parts.extend((0..300).map(x11_code));
    parts.extend((0..300).map(vk_code));
    let keys = parts.into_iter().filter_map(|p| match p {
        Part::Key(key) => Some(key),
        _ => None,
    });
    keys.collect()
}

#[test]
fn every_key_is_one_ez_soundboard_can_bind() {
    for key in every_key() {
        let hotkey: Hotkey = format!("Ctrl+{key}").parse().unwrap();
        assert_eq!(hotkey.key(), key, "written as the hotkey crate writes it");
    }
}

#[test]
fn no_code_or_name_is_in_a_table_twice() {
    let mut x11: Vec<i64> = X11_NAMED.iter().map(|(c, _)| *c).collect();
    x11.extend(X11_LETTERS);
    let mut vk: Vec<i64> = VK_NAMED.iter().map(|(c, _)| *c).collect();
    let mut names: Vec<&str> = KEYSYM_NAMED.iter().map(|(n, _)| *n).collect();
    for (len, list) in [(x11.len(), &mut x11), (vk.len(), &mut vk)] {
        list.sort_unstable();
        list.dedup();
        assert_eq!(list.len(), len);
    }
    let len = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), len);
}

#[test]
fn x11_keycodes_name_the_keys_of_a_us_keyboard() {
    // What `xmodmap -pke` gives for a US layout, for the letters, digits and F-keys.
    for (i, letter) in LETTERS.iter().enumerate() {
        let name = letter.to_ascii_lowercase();
        assert!(keysym(&name) == x11_code(X11_LETTERS[i]), "{letter}");
    }
    assert!(x11_code(10) == Part::Key("1") && x11_code(18) == Part::Key("9"));
    assert!(x11_code(19) == Part::Key("0"));
    assert!(x11_code(67) == Part::Key("F1") && x11_code(76) == Part::Key("F10"));
    assert!(x11_code(95) == Part::Key("F11") && x11_code(96) == Part::Key("F12"));
    assert!(x11_code(191) == Part::Key("F13") && x11_code(202) == Part::Key("F24"));
    assert!(x11_code(3) == Part::Mouse && x11_code(87) == Part::Unknown);
}

#[test]
fn soundux_linux_hotkeys_translate() {
    let ok = |codes: &[i64], seq: Option<&str>| translate(codes, seq, X11);
    assert_eq!(ok(&[37, 50, 38], None).as_deref(), Ok("Ctrl+Shift+A"));
    // Modifiers are written in one order, whatever order they were pressed in.
    assert_eq!(ok(&[133, 64, 67], None).as_deref(), Ok("Alt+Super+F1"));
    assert_eq!(ok(&[38, 37], None).as_deref(), Ok("Ctrl+A"));
    // The keysym name wins over the keycode; KEY_<n> and a short list fall back to it.
    assert_eq!(ok(&[52], Some("y")).as_deref(), Ok("Y"));
    assert_eq!(ok(&[52], Some("KEY_52")).as_deref(), Ok("Z"));
    assert_eq!(ok(&[37, 52], Some("y")).as_deref(), Ok("Ctrl+Z"));
    assert_eq!(ok(&[20], Some("ssharp")), Err(HotkeyProblem::UnknownKey));
    assert_eq!(ok(&[37, 50], None), Err(HotkeyProblem::OnlyModifiers));
    assert_eq!(ok(&[38, 39], None), Err(HotkeyProblem::MoreThanOneKey));
    assert_eq!(ok(&[2, 38], None), Err(HotkeyProblem::MouseButton));
}

#[test]
fn soundux_windows_hotkeys_translate() {
    let ok = |codes: &[i64]| translate(codes, Some("Strg + A"), WIN);
    assert_eq!(ok(&[0xa2, 0x41]).as_deref(), Ok("Ctrl+A"));
    assert_eq!(ok(&[0x5b, 0x87]).as_deref(), Ok("Super+F24"));
    assert_eq!(ok(&[0xa5, 0xde]).as_deref(), Ok("Alt+Quote"));
    assert_eq!(ok(&[0x60]), Err(HotkeyProblem::UnknownKey));
    assert_eq!(ok(&[0x04]), Err(HotkeyProblem::MouseButton));
}

#[test]
fn codes_without_names_are_described() {
    assert_eq!(describe(&[37, 87], X11), "Ctrl + KEY_87");
    assert_eq!(describe(&[0xa4, 0x41], WIN), "Alt + A");
}
