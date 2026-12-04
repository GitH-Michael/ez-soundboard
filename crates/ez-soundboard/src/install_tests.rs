use super::*;

fn paths() -> Paths {
    Paths::from_env(|name| match name {
        "LOCALAPPDATA" => Some(r"C:\Users\ana\AppData\Local".into()),
        "APPDATA" => Some(r"C:\Users\ana\AppData\Roaming".into()),
        _ => None,
    })
    .unwrap()
}

#[test]
fn the_installed_copy_and_its_shortcut_live_in_the_users_own_folders() {
    let p = paths();
    assert_eq!(
        p.exe,
        PathBuf::from(r"C:\Users\ana\AppData\Local\Programs\ez-soundboard\ez-soundboard.exe")
    );
    assert_eq!(
        p.shortcut,
        PathBuf::from(
            r"C:\Users\ana\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\ez-soundboard.lnk"
        )
    );
    assert_eq!(
        &p.folder(),
        Path::new(r"C:\Users\ana\AppData\Local\Programs\ez-soundboard")
    );
}

#[test]
fn a_trailing_backslash_in_the_users_folders_gives_the_same_paths() {
    let slashed = Paths::from_env(|name| match name {
        "LOCALAPPDATA" => Some(r"C:\Users\ana\AppData\Local\".into()),
        "APPDATA" => Some(r"C:\Users\ana\AppData\Roaming\".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(slashed, paths());
    // The installed copy, started from the path it was given, still knows itself.
    let here = paths().exe;
    assert_eq!(
        start_steps(&here, &slashed.exe, &Found::Nothing, "0.1.1", false),
        []
    );
}

#[test]
fn a_copy_started_by_the_install_step_never_starts_another() {
    // Even where its path matches in no way (a short 8.3 name, a link), no loop.
    let here = Path::new(r"C:\Users\ANA~1\AppData\Local\Programs\EZ-SOU~1\ez-soundboard.exe");
    for found in [
        Found::Nothing,
        Found::Unregistered,
        Found::Version("0.0.1".into()),
    ] {
        assert_eq!(start_steps(here, &paths().exe, &found, "0.1.1", true), []);
    }
}

#[test]
fn no_paths_without_the_users_folders() {
    assert_eq!(Paths::from_env(|_| None), None);
    assert_eq!(
        Paths::from_env(|n| (n == "LOCALAPPDATA").then(|| r"C:\x".to_string())),
        None
    );
}

#[test]
fn versions_compare_by_number() {
    assert!(newer("0.1.2", "0.1.1"));
    assert!(newer("0.1.10", "0.1.9"));
    assert!(newer("1.0.0", "0.9.9"));
    assert!(!newer("0.1.1", "0.1.1"));
    assert!(!newer("0.1.0", "0.1.1"));
    assert!(newer("0.1.1", "garbled"));
    assert!(!newer("garbled", "0.1.1"));
}

#[test]
fn paths_match_whatever_their_letter_case() {
    assert!(same_path(
        Path::new(r"C:\Users\Ana\AppData\Local\Programs\ez-soundboard\ez-soundboard.exe"),
        Path::new(r"c:\users\ana\appdata\local\programs\EZ-SOUNDBOARD\ez-soundboard.EXE")
    ));
    assert!(!same_path(
        Path::new(r"C:\Downloads\ez-soundboard.exe"),
        Path::new(r"C:\Programs\ez-soundboard.exe")
    ));
}

const DOWNLOAD: &str = r"C:\Users\ana\Downloads\ez-soundboard-0.1.1-windows-x86_64-portable.exe";

#[test]
fn a_first_start_copies_itself_and_starts_the_copy() {
    let steps = start_steps(
        Path::new(DOWNLOAD),
        &paths().exe,
        &Found::Nothing,
        "0.1.1",
        false,
    );
    assert_eq!(steps, [Step::CopyExe, Step::Launch]);
}

#[test]
fn a_copy_put_there_by_hand_is_adopted_not_doubled() {
    let steps = start_steps(
        Path::new(DOWNLOAD),
        &paths().exe,
        &Found::Unregistered,
        "0.1.1",
        false,
    );
    assert_eq!(steps, [Step::Launch]);
}

#[test]
fn a_newer_exe_replaces_the_installed_one_after_it_quits() {
    let found = Found::Version("0.1.0".into());
    let steps = start_steps(Path::new(DOWNLOAD), &paths().exe, &found, "0.1.1", false);
    assert_eq!(steps, [Step::StopInstalled, Step::CopyExe, Step::Launch]);
}

#[test]
fn an_older_or_equal_exe_only_starts_the_installed_one() {
    for theirs in ["0.1.1", "0.2.0"] {
        let found = Found::Version(theirs.into());
        let steps = start_steps(Path::new(DOWNLOAD), &paths().exe, &found, "0.1.1", false);
        assert_eq!(steps, [Step::Launch], "installed {theirs}");
    }
}

#[test]
fn the_installed_copy_installs_nothing() {
    let here = Path::new(r"C:\USERS\ana\AppData\Local\Programs\ez-soundboard\ez-soundboard.exe");
    for found in [
        Found::Nothing,
        Found::Unregistered,
        Found::Version("0.0.1".into()),
    ] {
        assert_eq!(start_steps(here, &paths().exe, &found, "0.1.1", false), []);
    }
}

#[test]
fn the_installed_copy_writes_its_entries_and_follows_the_setting() {
    assert_eq!(
        register_steps(true),
        [Step::Shortcut, Step::UninstallEntry, Step::RunEntry]
    );
    assert_eq!(
        register_steps(false),
        [Step::Shortcut, Step::UninstallEntry, Step::RemoveRunEntry]
    );
}

#[test]
fn the_uninstall_stops_the_app_removes_every_entry_and_the_exe_last() {
    assert_eq!(
        uninstall_steps(),
        [
            Step::StopInstalled,
            Step::RemoveRunEntry,
            Step::RemoveShortcut,
            Step::RemoveUninstallEntry,
            Step::RemoveExe
        ]
    );
}

#[test]
fn the_command_lines_quote_the_exe() {
    let exe = Path::new(r"C:\Users\ana b\ez-soundboard.exe");
    assert_eq!(
        run_command(exe),
        r#""C:\Users\ana b\ez-soundboard.exe" --tray"#
    );
    assert_eq!(
        uninstall_command(exe),
        r#""C:\Users\ana b\ez-soundboard.exe" --uninstall"#
    );
}

#[test]
fn only_the_uninstall_flag_alone_is_the_uninstall() {
    assert_eq!(main(&["play".into()]), None);
    assert_eq!(main(&[UNINSTALL.into(), "x".into()]), None);
    assert_eq!(main(&[]), None);
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn wide_at(b: &[u8], at: usize) -> String {
    let units: Vec<u16> = b[at..]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16(&units).unwrap()
}

#[test]
fn the_shortcut_is_a_shell_link_to_the_exe_in_its_folder() {
    let target = r"C:\Users\Zoë\AppData\Local\Programs\ez-soundboard\ez-soundboard.exe";
    let folder = r"C:\Users\Zoë\AppData\Local\Programs\ez-soundboard";
    let b = shell_link(Path::new(target), Path::new(folder));
    // The header, as the Shell Link format (MS-SHLLINK 2.1) spells it.
    assert_eq!(u32_at(&b, 0), 0x4C);
    assert_eq!(
        &b[4..20],
        &[1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]
    );
    assert_eq!(
        u32_at(&b, 20),
        0x02 | 0x10 | 0x80,
        "link info, working dir, unicode"
    );
    assert_eq!(u32_at(&b, 60), 1, "shown normally");
    // The link info (2.3): a local path, in UTF-16 and as `?` for what isn't ASCII.
    let info = 0x4C;
    let size = u32_at(&b, info) as usize;
    assert_eq!(u32_at(&b, info + 4), 0x24);
    assert_eq!(u32_at(&b, info + 8), 1, "a volume and a local path");
    let volume = info + u32_at(&b, info + 12) as usize;
    assert_eq!(u32_at(&b, volume + 4), 3, "a fixed drive");
    let ansi = info + u32_at(&b, info + 16) as usize;
    let end = b[ansi..].iter().position(|&c| c == 0).unwrap();
    assert_eq!(
        std::str::from_utf8(&b[ansi..ansi + end]).unwrap(),
        target.replace('ë', "?")
    );
    assert_eq!(wide_at(&b, info + u32_at(&b, info + 28) as usize), target);
    assert_eq!(wide_at(&b, info + u32_at(&b, info + 32) as usize), "");
    // The working folder (2.4) right after it, then the end of the extra data (2.5).
    let dir = info + size;
    let count = u16::from_le_bytes([b[dir], b[dir + 1]]) as usize;
    let units: Vec<u16> = b[dir + 2..dir + 2 + 2 * count]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(String::from_utf16(&units).unwrap(), folder);
    assert_eq!(&b[dir + 2 + 2 * count..], &[0, 0, 0, 0]);
}
