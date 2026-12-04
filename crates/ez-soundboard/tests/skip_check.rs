//! scripts/skip-check.sh: the Checks run fails when a test prints `skipped:` without
//! naming a ticket. The script reads the output of `cargo test -- --show-output`; here a
//! `cat` of a made-up output stands in for cargo.

#![cfg(unix)]

use std::path::Path;
use std::process::{Command, Output};

fn check(cargo_output: &str, name: &str) -> Output {
    let file = std::env::temp_dir().join(format!("ezsb-skip-check-{}-{name}", std::process::id()));
    std::fs::write(&file, cargo_output).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/skip-check.sh");
    let out = Command::new("bash")
        .arg(script)
        .arg("cat")
        .arg(&file)
        .output()
        .expect("bash runs");
    let _ = std::fs::remove_file(&file);
    out
}

fn passed_run(test_output: &str) -> String {
    format!(
        "     Running tests/virtual_mic.rs (target/debug/deps/virtual_mic-abc)\n\
         running 2 tests\ntest plays ... ok\ntest records ... ok\n\n\
         successes:\n\n---- records stdout ----\n{test_output}\n\n\
         successes:\n    plays\n    records\n\n\
         test result: ok. 2 passed; 0 failed\n"
    )
}

#[test]
fn a_bare_skip_fails_the_run_naming_the_test() {
    let out = check(
        &passed_run("skipped: run under scripts/pipewire-session.sh"),
        "bare",
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("tests/virtual_mic.rs"), "{err}");
    assert!(err.contains("records"), "{err}");
}

#[test]
fn a_skip_naming_a_ticket_passes() {
    let out = check(&passed_run("skipped (#83): needs a sound card"), "ticket");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_run_with_no_skip_passes_and_shows_cargo_output() {
    let out = check(&passed_run("played 3 sounds"), "none");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("test result: ok"));
}

#[test]
fn output_without_a_successes_section_fails_asking_for_show_output() {
    let out = check(
        "     Running tests/virtual_mic.rs (target/debug/deps/virtual_mic-abc)\n\
         running 1 test\ntest plays ... ok\n\n\
         test result: ok. 1 passed; 0 failed\n",
        "noshow",
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--show-output"), "{err}");
    assert!(err.contains("tests/virtual_mic.rs"), "{err}");
}

#[test]
fn a_unit_test_binary_without_successes_names_the_crate() {
    let out = check(
        "     Running unittests src/lib.rs (/target/debug/build/ezsb-core/71c8/out/ezsb_core-71c89468e58e39ea)\n\
         \nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed\n",
        "unitnoshow",
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("ezsb_core"), "{err}");
}

#[test]
fn skipping_and_capitalised_skips_fail_too() {
    for (line, name) in [
        ("Skipped: no sound card", "cap"),
        ("skipping: no PipeWire", "ing"),
    ] {
        let out = check(&passed_run(line), name);
        assert!(!out.status.success(), "{line} passed");
    }
}

#[test]
fn a_unit_test_skip_names_the_crate() {
    let output = passed_run("skipped: no PipeWire").replace(
        "Running tests/virtual_mic.rs (target/debug/deps/virtual_mic-abc)",
        "Running unittests src/lib.rs (target/debug/deps/ezsb_audio-0123abcd)",
    );
    let out = check(&output, "unit");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("ezsb_audio"), "{err}");
}

#[test]
fn a_failing_command_keeps_its_exit_code() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/skip-check.sh");
    let out = Command::new("bash")
        .arg(script)
        .args(["sh", "-c", "exit 7"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
}
