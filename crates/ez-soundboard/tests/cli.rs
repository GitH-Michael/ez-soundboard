use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn version_flag_prints_name_and_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_ez-soundboard"))
        .arg("--version")
        .output()
        .expect("binary runs");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "ez-soundboard 0.1.2\n"
    );
}

/// Runs the binary with a runtime folder of its own (one per run: tests run side by side),
/// so it never meets a running instance.
fn run(args: &[&str]) -> std::process::Output {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, Ordering::Relaxed);
    let runtime = std::env::temp_dir().join(format!("ezsb-cli-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ez-soundboard"))
        .args(args)
        .env("XDG_RUNTIME_DIR", &runtime)
        .output()
        .expect("binary runs");
    std::fs::remove_dir_all(&runtime).unwrap();
    out
}

#[test]
fn a_missing_folder_fails_with_a_message() {
    let out = run(&["--folder", "/no/such/folder"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("can't read the folder /no/such/folder"));
}

#[test]
fn bad_folder_and_output_flags_fail_with_usage() {
    for args in [
        &["--folder"][..],
        &["--config"],
        &["--output"],
        &["--output", "speakers"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: ez-soundboard"));
    }
}

#[test]
fn help_names_the_folder_and_output_flags() {
    let out = run(&["--help"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("--folder <folder>") && text.contains("--output default|null"));
    assert!(text.contains("--config <file>") && text.contains("not saved"));
}

#[test]
fn unknown_flag_fails_with_usage() {
    let out = Command::new(env!("CARGO_BIN_EXE_ez-soundboard"))
        .arg("--no-such-flag")
        .output()
        .expect("binary runs");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: ez-soundboard"));
}

#[test]
fn bad_commands_fail_with_usage() {
    for args in [
        &["dance"][..],
        &["play"],
        &["list", "all"],
        &["--folder", "x", "stop"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: ez-soundboard"));
    }
}

#[test]
fn commands_without_a_running_instance_say_so() {
    for args in [
        &["status"][..],
        &["play", "air", "horn"],
        &["stop-all"],
        &["list"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("isn't running"));
    }
}

#[test]
fn the_tray_flag_is_accepted_and_named_in_help() {
    let out = run(&["--tray", "status"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("isn't running"));
    let help = run(&["--help"]);
    assert!(String::from_utf8_lossy(&help.stdout).contains("--tray"));
}

#[test]
fn help_names_the_commands() {
    let out = run(&["--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    for command in [
        "play <name|id>",
        "stop <name|id>",
        "stop-all",
        "list",
        "status",
        "show",
        "quit",
        "default-mic on|off",
    ] {
        assert!(text.contains(command), "{command}");
    }
}
