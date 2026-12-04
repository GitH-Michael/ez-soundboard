//! scripts/ci-windows.sh, run with fake tools on PATH: a fake cargo writes the exe, so the
//! script's own promises are checked without a cross-compile.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Writes a small exe where cargo would and records the target folder it was given.
const CARGO: &str = r#"#!/bin/sh
echo "$CARGO_TARGET_DIR" >> "$FAKE_LOG"
echo "$*" >> "$FAKE_LOG.args"
[ -n "${FAKE_FAIL:-}" ] && exit 7
mkdir -p "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release"
echo exe > "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/ez-soundboard.exe"
"#;

const OBJDUMP: &str = "#!/bin/sh\necho '\tDLL Name: KERNEL32.dll'\n";

const ZIP: &str = "#!/bin/sh\nshift\necho zip > \"$1\"\n";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-ciwin-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    for (tool, body) in [
        ("cargo", CARGO),
        ("x86_64-w64-mingw32-objdump", OBJDUMP),
        ("zip", ZIP),
    ] {
        let path = dir.join("bin").join(tool);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn run(dir: &Path, fail: bool) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(root.join("scripts/ci-windows.sh"))
        .arg(dir.join("dist"))
        .current_dir(dir)
        .env("PATH", path)
        .env("FAKE_LOG", dir.join("calls"))
        .env("CARGO_TARGET_DIR", dir.join("stale-target"));
    if fail {
        cmd.env("FAKE_FAIL", "1");
    }
    cmd.output().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn builds_in_a_fresh_target_and_leaves_exactly_the_exe_the_zip_licence_and_credits() {
    let dir = temp("ok");
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("dist/old.exe"), "stale").unwrap();
    let out = run(&dir, false);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let version =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("version = \""))
            .unwrap()
            .trim_end_matches('"')
            .to_string();
    assert_eq!(
        names(&dir.join("dist")),
        [
            "CREDITS.md".to_string(),
            "LICENSE".to_string(),
            format!("ez-soundboard-{version}-windows-x86_64-portable.exe"),
            format!("ez-soundboard-{version}-windows-x86_64.zip"),
        ]
    );
    let target = fs::read_to_string(dir.join("calls")).unwrap();
    assert!(!target.contains("stale-target"), "used {target}");
    assert!(!Path::new(target.trim()).exists(), "{target} left behind");
    let args = fs::read_to_string(dir.join("calls.args")).unwrap();
    assert!(
        args.split_whitespace().any(|a| a == "--locked"),
        "cargo ran without --locked: {args}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_build_fails_and_leaves_no_output_folder() {
    let dir = temp("fail");
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("dist/old.exe"), "stale").unwrap();
    let out = run(&dir, true);
    assert!(!out.status.success());
    assert!(!dir.join("dist").exists(), "a stale output folder survived");
    fs::remove_dir_all(&dir).unwrap();
}
