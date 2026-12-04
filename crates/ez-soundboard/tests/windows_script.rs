//! scripts/windows.sh, run with fake tools on PATH: no network, no Wine.
//!
//! `build` fetches nothing (#78): the exe no longer carries VB-CABLE, the app downloads it
//! at the "Set up the mic" click.

// A shell script with fake tools on PATH: not for the Windows build.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Records each call in $FAKE_LOG.
const NETWORK: &str = r#"#!/bin/sh
echo "$0 $*" >> "$FAKE_LOG"
exit 6
"#;

/// Stops the build where cargo would start.
const CARGO: &str = r#"#!/bin/sh
echo cargo >> "$FAKE_LOG"
exit 7
"#;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-winsh-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    for (tool, body) in [("curl", NETWORK), ("wget", NETWORK), ("cargo", CARGO)] {
        let path = dir.join("bin").join(tool);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

#[test]
fn build_makes_no_network_request() {
    let dir = temp("build");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let log = dir.join("calls");
    let out = Command::new("bash")
        .arg(root.join("scripts/windows.sh"))
        .arg("build")
        .current_dir(&root)
        .env("PATH", path)
        .env("FAKE_LOG", &log)
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env("CARGO_HOME", dir.join("cargo-home"))
        .output()
        .unwrap();
    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(!out.status.success(), "the fake cargo stops the build");
    assert_eq!(calls, "cargo\n", "{}", String::from_utf8_lossy(&out.stderr));
    fs::remove_dir_all(&dir).unwrap();
}

// portable-check's install check (#67): after the first start under Wine, the exe must sit in
// %LOCALAPPDATA%\Programs\ez-soundboard, with its Start Menu shortcut and Apps list entry,
// and the window must be the installed copy's. A fake `wine` answers `reg query`.

/// `wine reg query <key>` succeeds when $FAKE_REG is set.
const WINE: &str = r#"#!/bin/sh
[ "$1" = reg ] && [ "$2" = query ] && [ -n "${FAKE_REG:-}" ]
"#;

const INSTALLED: &str = r"C:\users\root\AppData\Local\Programs\ez-soundboard\ez-soundboard.exe";
const PORTABLE: &str = r"Z:\tmp\x\ez-soundboard-0.1.1-windows-x86_64-portable.exe";

fn prefix(name: &str, exe: bool, shortcut: bool) -> PathBuf {
    let dir = temp(name);
    let wine = dir.join("bin/wine");
    fs::write(&wine, WINE).unwrap();
    fs::set_permissions(&wine, fs::Permissions::from_mode(0o755)).unwrap();
    let user = dir.join("prefix/drive_c/users/root/AppData");
    let programs = user.join("Local/Programs/ez-soundboard");
    let start_menu = user.join("Roaming/Microsoft/Windows/Start Menu/Programs");
    fs::create_dir_all(&programs).unwrap();
    fs::create_dir_all(&start_menu).unwrap();
    if exe {
        fs::write(programs.join("ez-soundboard.exe"), "exe").unwrap();
    }
    if shortcut {
        fs::write(start_menu.join("ez-soundboard.lnk"), "lnk").unwrap();
    }
    dir
}

fn install_check(dir: &Path, reg: bool, window: &str) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(root.join("scripts/windows.sh"))
        .arg("install-check")
        .arg(window)
        .current_dir(&root)
        .env("PATH", path)
        .env("WINEPREFIX", dir.join("prefix"))
        .env("EZSB_INSTALL_WAIT", "0")
        .env_remove("FAKE_REG");
    if reg {
        cmd.env("FAKE_REG", "1");
    }
    cmd.output().unwrap()
}

#[test]
fn a_full_install_passes() {
    let dir = prefix("full", true, true);
    let out = install_check(&dir, true, INSTALLED);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_skipped_install_names_everything_missing() {
    let dir = prefix("skipped", false, false);
    let out = install_check(&dir, false, PORTABLE);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.contains(r"no exe in %LOCALAPPDATA%\Programs\ez-soundboard"),
        "{err}"
    );
    assert!(err.contains("no Start Menu shortcut"), "{err}");
    assert!(err.contains("no Apps list entry"), "{err}");
    assert!(
        err.contains("the window is not the installed copy's"),
        "{err}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_shortcut_alone_fails() {
    let dir = prefix("noshortcut", true, false);
    let out = install_check(&dir, true, INSTALLED);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains("no Start Menu shortcut"), "{err}");
    assert!(!err.contains("no Apps list entry"), "{err}");
    fs::remove_dir_all(&dir).unwrap();
}
