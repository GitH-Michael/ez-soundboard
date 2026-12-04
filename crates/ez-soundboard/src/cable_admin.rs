//! The cable's admin step (#63): one Windows admin prompt that installs VB-CABLE when it is
//! missing, then tidies it (its ends renamed "ez-soundboard mic" and "ez-soundboard mic
//! feed", its 16-channel end hidden). The app starts its own exe elevated with [`FLAG`]
//! (`cable_setup`); that run does the work in [`main`] and ends without opening a window.
//!
//! The command line ([`args`], [`parse`]) is plain code, tested anywhere.

use std::path::{Path, PathBuf};

/// The hidden argument that makes a run the admin step.
pub const FLAG: &str = "--elevated-cable-setup";
/// The admin step's exit code when the tidy didn't finish.
pub const TIDY_FAILED: i32 = 3;

/// The arguments for the admin step: install from `installer` first, if given. One string,
/// as Windows' admin prompt takes it (the path quoted).
pub fn args(installer: Option<&Path>) -> String {
    match installer {
        Some(p) => format!("{FLAG} \"{}\"", p.display()),
        None => FLAG.to_string(),
    }
}

/// What the command line `argv` (without the program) asks of the admin step: `None`, not
/// the admin step; `Some(None)`, only the tidy; `Some(Some(installer))`, install, then tidy.
pub fn parse(argv: &[String]) -> Option<Option<PathBuf>> {
    match argv {
        [flag] if flag == FLAG => Some(None),
        [flag, path] if flag == FLAG => Some(Some(PathBuf::from(path))),
        _ => None,
    }
}

/// Runs the admin step the command line asks for, if any, and gives its exit code.
pub fn main(argv: &[String]) -> Option<i32> {
    let installer = parse(argv)?;
    Some(run(installer.as_deref()))
}

#[cfg(windows)]
fn run(installer: Option<&Path>) -> i32 {
    use std::time::{Duration, Instant};
    if let Some(exe) = installer {
        // Already admin: the installer inherits it, no second prompt.
        let folder = exe.parent().unwrap_or(exe);
        match std::process::Command::new(exe)
            .args(["-i", "-h"])
            .current_dir(folder)
            .status()
        {
            Ok(s) if s.success() => {}
            Ok(s) => return s.code().unwrap_or(1),
            Err(e) => {
                eprintln!("ez-soundboard: the VB-CABLE setup didn't start: {e}");
                return 1;
            }
        }
    }
    // A fresh cable's devices may take a moment to show up (or only after a restart:
    // then the app offers the tidy on its own later).
    let wait = if installer.is_some() { 15 } else { 0 };
    let until = Instant::now() + Duration::from_secs(wait);
    loop {
        match tidy() {
            Ok(true) => return 0,
            Ok(false) if Instant::now() < until => std::thread::sleep(Duration::from_millis(500)),
            // Installed, the devices not there yet: the restart comes first.
            Ok(false) if installer.is_some() => return 0,
            Ok(false) => return TIDY_FAILED,
            Err(e) => {
                eprintln!("ez-soundboard: the cable's tidy: {e}");
                return if installer.is_some() { 0 } else { TIDY_FAILED };
            }
        }
    }
}

/// Tidies the cable; `false`: no cable devices to tidy (yet).
#[cfg(windows)]
fn tidy() -> Result<bool, String> {
    use ezsb_audio::virtual_mic::cable::{cable_end, tidy_steps};
    let endpoints = crate::endpoints::Endpoints::open()?;
    let all = endpoints.list()?;
    if !all.iter().any(|e| cable_end(&e.name).is_some()) {
        return Ok(false);
    }
    endpoints.apply(&tidy_steps(&all))?;
    Ok(true)
}

#[cfg(not(windows))]
fn run(_installer: Option<&Path>) -> i32 {
    eprintln!("ez-soundboard: the cable's admin step is only on Windows");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn the_tidy_alone_is_the_flag() {
        assert_eq!(args(None), FLAG);
        assert_eq!(parse(&argv(&[FLAG])), Some(None));
    }

    #[test]
    fn the_installer_path_goes_quoted_and_comes_back_whole() {
        let path = Path::new(r"C:\Users\A B\Temp\VBCABLE_Setup_x64.exe");
        assert_eq!(
            args(Some(path)),
            format!(r#"{FLAG} "C:\Users\A B\Temp\VBCABLE_Setup_x64.exe""#)
        );
        // Windows hands the quoted path over as one argument, without its quotes.
        assert_eq!(
            parse(&argv(&[FLAG, r"C:\Users\A B\Temp\VBCABLE_Setup_x64.exe"])),
            Some(Some(path.to_path_buf()))
        );
    }

    #[test]
    fn any_other_command_line_is_not_the_admin_step() {
        assert_eq!(parse(&argv(&[])), None);
        assert_eq!(parse(&argv(&["play", "x"])), None);
        assert_eq!(parse(&argv(&["x", FLAG])), None);
        assert_eq!(main(&argv(&["--version"])), None);
    }
}
