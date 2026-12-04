//! Installing itself on Windows (#65): the portable exe started from anywhere copies itself
//! to `%LOCALAPPDATA%\Programs\ez-soundboard\ez-soundboard.exe` and runs from there; the
//! installed copy keeps its Start Menu shortcut, its entry in Settings > Apps and (with
//! "Start with Windows" on) its sign-in start in place. `--uninstall` takes it all away
//! again, leaving the settings and VB-CABLE.
//!
//! What runs when ([`start_steps`], [`register_steps`], [`uninstall_steps`]), the paths
//! ([`Paths`]), the version compare ([`newer`]) and the shortcut file ([`shell_link`]) are
//! plain code, tested anywhere; the steps themselves run only on Windows.

use std::path::{Path, PathBuf};

/// The hidden argument that makes a run the uninstall (Settings > Apps runs it).
pub const UNINSTALL: &str = "--uninstall";
/// The argument that starts the app straight to the tray, as the sign-in start does.
pub const TRAY: &str = "--tray";
/// The name of the shortcut, the uninstall entry and the sign-in entry.
pub const NAME: &str = "ez-soundboard";
/// Set in the environment of the installed copy a download starts: that copy skips the
/// install step whatever its path looks like.
pub const LAUNCHED: &str = "EZSB_INSTALLED_START";
/// The publisher Settings > Apps shows.
pub const PUBLISHER: &str = "ez-soundboard";
/// This exe's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where Windows keeps the user's uninstall entries (under HKCU).
pub const UNINSTALL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ez-soundboard";
/// Where Windows keeps the user's sign-in starts (under HKCU).
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Where the installed copy and its shortcut go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The installed exe.
    pub exe: PathBuf,
    /// The Start Menu shortcut.
    pub shortcut: PathBuf,
}

impl Paths {
    /// The paths for the user whose environment `var` looks up (`LOCALAPPDATA`, `APPDATA`);
    /// `None` when either is missing.
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<Paths> {
        // A trailing slash (`C:\Users\me\AppData\Local\`) would give a doubled one, a path
        // the running copy then wouldn't match.
        let trim = |v: String| v.trim_end_matches(['\\', '/']).to_owned();
        let local = var("LOCALAPPDATA").map(trim).filter(|v| !v.is_empty())?;
        let roaming = var("APPDATA").map(trim).filter(|v| !v.is_empty())?;
        Some(Paths {
            exe: PathBuf::from(format!(r"{local}\Programs\ez-soundboard\ez-soundboard.exe")),
            shortcut: PathBuf::from(format!(
                r"{roaming}\Microsoft\Windows\Start Menu\Programs\ez-soundboard.lnk"
            )),
        })
    }

    /// The installed copy's folder.
    pub fn folder(&self) -> PathBuf {
        let exe = self.exe.to_string_lossy();
        PathBuf::from(
            exe.rsplit_once(['\\', '/'])
                .map_or(&*exe, |(folder, _)| folder),
        )
    }
}

/// What is installed already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No installed exe.
    Nothing,
    /// The exe is there, with no uninstall entry (put there by hand).
    Unregistered,
    /// The exe is there with its uninstall entry, at this version.
    Version(String),
}

/// One thing the install, the installed copy's start or the uninstall does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Ask the running installed copy to quit, and wait until it has.
    StopInstalled,
    /// Copy this exe over the installed one.
    CopyExe,
    /// Start the installed copy with this run's arguments; this run ends.
    Launch,
    /// Write the Start Menu shortcut.
    Shortcut,
    /// Write the uninstall entry Settings > Apps lists.
    UninstallEntry,
    /// Write the sign-in start.
    RunEntry,
    /// Remove the sign-in start.
    RemoveRunEntry,
    /// Remove the Start Menu shortcut.
    RemoveShortcut,
    /// Remove the uninstall entry.
    RemoveUninstallEntry,
    /// Remove the installed exe and its folder, once this run has ended.
    RemoveExe,
}

/// Whether the version `ours` is newer than `theirs` (dotted numbers, `0.1.10` after
/// `0.1.9`). A version that isn't one (nothing to compare) counts as older.
pub fn newer(ours: &str, theirs: &str) -> bool {
    fn parts(v: &str) -> Option<Vec<u64>> {
        v.trim().split('.').map(|p| p.parse().ok()).collect()
    }
    match (parts(ours), parts(theirs)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Whether two Windows paths name the same file (Windows ignores letter case).
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// What a plain start of the exe at `here` does, with `installed` the installed exe's path
/// and `found` what is there. Nothing, when this is the installed copy (it registers itself
/// at start, see [`register_steps`]); otherwise it ends by starting the installed copy,
/// first putting itself there when nothing is, or when it is newer. Nothing either when
/// `launched`: this copy was started by such a step ([`LAUNCHED`] set), so a path that
/// matches in no way can't start copies in a loop.
pub fn start_steps(
    here: &Path,
    installed: &Path,
    found: &Found,
    ours: &str,
    launched: bool,
) -> Vec<Step> {
    if launched || same_path(here, installed) {
        return Vec::new();
    }
    match found {
        Found::Nothing => vec![Step::CopyExe, Step::Launch],
        Found::Version(theirs) if newer(ours, theirs) => {
            vec![Step::StopInstalled, Step::CopyExe, Step::Launch]
        }
        // Older, the same, or put there by hand (adopted: it adds its entries itself).
        Found::Version(_) | Found::Unregistered => vec![Step::Launch],
    }
}

/// What the installed copy writes at each start, so a missing entry comes back and the
/// uninstall entry carries this version: the sign-in start follows the setting.
pub fn register_steps(start_with_windows: bool) -> Vec<Step> {
    let run = if start_with_windows {
        Step::RunEntry
    } else {
        Step::RemoveRunEntry
    };
    vec![Step::Shortcut, Step::UninstallEntry, run]
}

/// What the uninstall does: the running copy goes first, the exe last.
pub fn uninstall_steps() -> Vec<Step> {
    vec![
        Step::StopInstalled,
        Step::RemoveRunEntry,
        Step::RemoveShortcut,
        Step::RemoveUninstallEntry,
        Step::RemoveExe,
    ]
}

/// The sign-in start's command line for the installed exe.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\" {TRAY}", exe.display())
}

/// The uninstall entry's command line for the installed exe.
pub fn uninstall_command(exe: &Path) -> String {
    format!("\"{}\" {UNINSTALL}", exe.display())
}

/// A Windows shortcut (`.lnk`, the Shell Link format) to the local file `target`, started in
/// `folder`, with its icon from the target.
pub fn shell_link(target: &Path, folder: &Path) -> Vec<u8> {
    const HAS_LINK_INFO: u32 = 0x02;
    const HAS_WORKING_DIR: u32 = 0x10;
    const IS_UNICODE: u32 = 0x80;
    const SW_SHOWNORMAL: u32 = 1;
    const LINK_INFO_HEADER: u32 = 0x24;
    const DRIVE_FIXED: u32 = 3;
    let target = target.to_string_lossy();
    let folder = folder.to_string_lossy();
    let u32le = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    let mut out = Vec::new();
    // The header: its size, the class id 00021401-0000-0000-C000-000000000046, the flags,
    // then attributes, times, size, icon, show command and hotkey all left plain.
    u32le(&mut out, 0x4C);
    out.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ]);
    u32le(&mut out, HAS_LINK_INFO | HAS_WORKING_DIR | IS_UNICODE);
    out.extend_from_slice(&[0; 4 + 24 + 4 + 4]);
    u32le(&mut out, SW_SHOWNORMAL);
    out.extend_from_slice(&[0; 2 + 2 + 4 + 4]);
    // The link info: a fixed volume and the target as the local path, in the system's
    // code page (a letter outside ASCII as `?`) and in UTF-16.
    let ansi: Vec<u8> = target
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .chain([0])
        .collect();
    let wide: Vec<u8> = target
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let volume: [u32; 4] = [0x11, DRIVE_FIXED, 0, 0x10];
    let volume_at = LINK_INFO_HEADER;
    let base_at = volume_at + 0x11;
    let suffix_at = base_at + ansi.len() as u32;
    let wide_at = suffix_at + 1;
    let wide_suffix_at = wide_at + wide.len() as u32;
    let size = wide_suffix_at + 2;
    for v in [
        size,
        LINK_INFO_HEADER,
        1,
        volume_at,
        base_at,
        0,
        suffix_at,
        wide_at,
    ] {
        u32le(&mut out, v);
    }
    u32le(&mut out, wide_suffix_at);
    for v in volume {
        u32le(&mut out, v);
    }
    out.push(0);
    out.extend_from_slice(&ansi);
    out.push(0);
    out.extend_from_slice(&wide);
    out.extend_from_slice(&[0, 0]);
    // The working folder: a count of UTF-16 units, then the units.
    let units: Vec<u16> = folder.encode_utf16().collect();
    out.extend_from_slice(&(units.len() as u16).to_le_bytes());
    out.extend(units.into_iter().flat_map(u16::to_le_bytes));
    // No extra data.
    u32le(&mut out, 0);
    out
}

/// Runs the uninstall when the command line `argv` (without the program) asks for it, and
/// gives its exit code.
pub fn main(argv: &[String]) -> Option<i32> {
    match argv {
        [flag] if flag == UNINSTALL => Some(windows::uninstall()),
        _ => None,
    }
}

/// A plain start of a release build from anywhere but the installed path puts itself in
/// place (when needed) and starts the installed copy with `argv`: `true`, this run is done.
/// A debug build (the tests, `cargo run`) never installs.
pub fn start(argv: &[String]) -> bool {
    !cfg!(debug_assertions) && windows::start(argv)
}

/// The installed copy, at each start, writes its shortcut and entries again, the sign-in
/// start following `start_with_windows`. Any other copy does nothing.
pub fn register(start_with_windows: bool) {
    windows::register(start_with_windows);
}

/// Turns the sign-in start of the installed copy on or off ("Start with Windows").
pub fn set_start_with_windows(on: bool) {
    windows::set_start_with_windows(on);
}

/// Whether "Start with Windows" applies here: only Windows has it.
pub const HAS_START_WITH_WINDOWS: bool = cfg!(windows);

impl crate::App {
    /// The "Start with Windows" box (Windows only); a change is saved and applied at once.
    pub(crate) fn start_with_windows_setting(&mut self, ui: &mut eframe::egui::Ui) {
        if !HAS_START_WITH_WINDOWS {
            return;
        }
        let mut on = self.settings.start_with_windows;
        ui.checkbox(&mut on, ezsb_core::t!("settings.start_with_windows"))
            .on_hover_text(ezsb_core::t!("settings.start_with_windows_hover"));
        if on != self.settings.start_with_windows {
            self.settings.start_with_windows = on;
            self.save();
            set_start_with_windows(on);
        }
    }
}

#[cfg(not(windows))]
mod windows {
    pub fn uninstall() -> i32 {
        eprintln!("ez-soundboard: --uninstall is for Windows");
        2
    }
    pub fn start(_argv: &[String]) -> bool {
        false
    }
    pub fn register(_start_with_windows: bool) {}
    pub fn set_start_with_windows(_on: bool) {}
}

#[cfg(windows)]
#[path = "install_windows.rs"]
mod windows;

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
