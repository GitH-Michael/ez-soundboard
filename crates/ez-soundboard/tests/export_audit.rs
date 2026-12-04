//! scripts/public-export.sh --audit names each private line in a folder.
//!
//! Builds fixture folders and runs the script against them with the real patterns file.
//! The private words are put together at run time (and the email read from the patterns
//! file), so this test file itself passes the audit and can go out in the public copy.

// A bash script: not for the Windows build.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "support/export.rs"]
mod export;
use export::{email, no_patterns, patterns_file, root};

fn audit(dir: &Path, patterns: Option<&Path>) -> Output {
    let mut cmd = Command::new("bash");
    cmd.arg(root().join("scripts/public-export.sh"))
        .arg("--audit")
        .arg(dir);
    if let Some(p) = patterns {
        cmd.env("EZSB_EXPORT_PATTERNS", p);
    }
    cmd.output().unwrap()
}

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-audit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("README.md"), "A soundboard.\nVersion 1.2.3\n").unwrap();
    dir
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn clean_folder_passes() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("clean");
    // Numbers that are not private addresses.
    fs::write(
        dir.join("docs/a.md"),
        "ip 8.8.8.8, 172.15.0.1, 1.10.1.1.2\n",
    )
    .unwrap();
    let out = audit(&dir, None);
    assert!(out.status.success(), "{}", stdout(&out));
}

#[test]
fn each_pattern_is_named_with_file_and_line() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("dirty");
    let lines = [
        format!("mail {}", email()),
        format!("host {}{}.uk", "mu", "rim"),
        format!("on {}{}", "Mint", "Sect"),
        format!("on {}{}", "tiny-", "world"),
        format!("on {}{}", "pop-", "os"),
        format!("in {}mnt/fast", "/"),
        format!("in {}{}", "claude_", "workspaces"),
        format!("lan {}.0.0.5", 10),
        format!("lan {}.168.1.20", 192),
        format!("lan {}.20.3.4", 172),
        format!("run `{} heavy -- x`", "wf"),
        format!("see `.{}/notes/x.md`", "workflow"),
    ];
    let text = format!("fine\n{}\n", lines.join("\n"));
    fs::write(dir.join("docs/notes.md"), text).unwrap();
    let out = audit(&dir, None);
    assert_eq!(out.status.code(), Some(1));
    let got = stdout(&out);
    let labels: [&str; 12] = [
        "email",
        &format!("{}{}", "mu", "rim"),
        &format!("{}{}", "Mint", "Sect"),
        &format!("{}{}", "Tiny-", "world"),
        &format!("{}{}", "pop-", "os"),
        &format!("{}mnt/", "/"),
        &format!("{}{}", "claude_", "workspaces"),
        "LAN-10",
        "LAN-192.168",
        "LAN-172",
        "wf",
        "workflow",
    ];
    for (i, label) in labels.iter().enumerate() {
        let want = format!("docs/notes.md:{}: {label}\n", i + 2);
        assert!(got.contains(&want), "missing {want:?} in:\n{got}");
    }
    assert_eq!(got.lines().count(), labels.len(), "{got}");
}

#[test]
fn allow_listed_line_is_not_reported() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("allow");
    let patterns = dir.join("patterns.txt");
    let real = fs::read_to_string(patterns_file()).unwrap();
    fs::write(&patterns, format!("{real}\nallow LAN-10 sdk-version = \n")).unwrap();
    fs::write(
        dir.join("docs/a.md"),
        format!("sdk-version = {}.0.0.1\nhost {}.0.0.1\n", 10, 10),
    )
    .unwrap();
    let outside = dir.join("audited");
    fs::create_dir_all(&outside).unwrap();
    fs::rename(dir.join("docs"), outside.join("docs")).unwrap();
    let out = audit(&outside, Some(&patterns));
    assert_eq!(stdout(&out), "docs/a.md:2: LAN-10\n");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn address_at_the_end_of_a_sentence_is_reported() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("fullstop");
    fs::write(
        dir.join("docs/a.md"),
        format!("My server is at {}.168.1.20.\n", 192),
    )
    .unwrap();
    let out = audit(&dir, None);
    assert_eq!(stdout(&out), "docs/a.md:1: LAN-192.168\n");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn line_with_a_non_utf8_byte_is_checked_under_a_utf8_locale() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("latin1");
    let mut bytes = b"caf\xe9 on ".to_vec();
    bytes.extend_from_slice(format!("{}{}\n", "pop-", "os").as_bytes());
    fs::write(dir.join("docs/latin1.txt"), bytes).unwrap();
    let out = Command::new("bash")
        .arg(root().join("scripts/public-export.sh"))
        .arg("--audit")
        .arg(&dir)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert_eq!(
        stdout(&out),
        format!("docs/latin1.txt:1: {}{}\n", "pop-", "os")
    );
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn allow_entry_with_a_trailing_reason_comment_works() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("allowcomment");
    let patterns = dir.join("patterns.txt");
    let real = fs::read_to_string(patterns_file()).unwrap();
    fs::write(
        &patterns,
        format!(
            "{real}\nallow LAN-10 windows-sdk = \"10\\.0\\.[0-9.]+\"   # a version number that looks like an address\n"
        ),
    )
    .unwrap();
    let audited = dir.join("audited");
    fs::create_dir_all(&audited).unwrap();
    fs::write(
        audited.join("v.md"),
        format!("windows-sdk = \"{}.0.200.1\"\n", 10),
    )
    .unwrap();
    let out = audit(&audited, Some(&patterns));
    assert!(out.status.success(), "{}", stdout(&out));
}

#[test]
fn allow_entry_excuses_only_its_own_pattern() {
    if no_patterns(95) {
        return;
    }
    let dir = fixture("allowonelabel");
    fs::write(
        dir.join("docs/a.sh"),
        format!("left_out=('.workflow/*')   # host {}.168.1.20\n", 192),
    )
    .unwrap();
    let out = audit(&dir, None);
    assert_eq!(stdout(&out), "docs/a.sh:1: LAN-192.168\n");
    assert_eq!(out.status.code(), Some(1));
}

fn audit_with_extra_entry(name: &str, entry: &str) -> Output {
    let dir = fixture(name);
    let patterns = dir.join("patterns.txt");
    let real = fs::read_to_string(patterns_file()).unwrap();
    fs::write(&patterns, format!("{real}\n{entry}\n")).unwrap();
    let audited = dir.join("audited");
    fs::create_dir_all(&audited).unwrap();
    fs::write(audited.join("a.md"), "fine\n").unwrap();
    audit(&audited, Some(&patterns))
}

#[test]
fn allow_entry_without_a_regex_is_a_usage_error() {
    if no_patterns(96) {
        return;
    }
    let out = audit_with_extra_entry("allownore", "allow workflow   # reason");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("allow workflow"), "{err}");
}

#[test]
fn allow_entry_with_an_unknown_label_is_a_usage_error() {
    if no_patterns(96) {
        return;
    }
    let out = audit_with_extra_entry("allownolabel", "allow nosuchlabel x");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("allow nosuchlabel x"), "{err}");
}

#[test]
fn allow_regex_containing_space_hash_is_read_whole() {
    if no_patterns(97) {
        return;
    }
    let dir = fixture("allowhash");
    let patterns = dir.join("patterns.txt");
    let real = fs::read_to_string(patterns_file()).unwrap();
    fs::write(
        &patterns,
        format!("{real}\nallow LAN-10 ^host #lab   # a reason\n"),
    )
    .unwrap();
    let audited = dir.join("audited");
    fs::create_dir_all(&audited).unwrap();
    fs::write(
        audited.join("v.md"),
        format!("host #lab {}.0.0.1\nhost {}.0.0.2\n", 10, 10),
    )
    .unwrap();
    let out = audit(&audited, Some(&patterns));
    assert_eq!(stdout(&out), "v.md:2: LAN-10\n");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn binary_file_is_checked_for_the_email_only() {
    if no_patterns(76) {
        return;
    }
    let dir = fixture("binary");
    let mut bytes = vec![0u8, 1, 2, 0];
    bytes.extend_from_slice(format!("{}{} ", "mu", "rim").as_bytes());
    fs::write(dir.join("clean.bin"), &bytes).unwrap();
    let out = audit(&dir, None);
    assert!(out.status.success(), "{}", stdout(&out));

    bytes.extend_from_slice(email().as_bytes());
    bytes.push(0);
    fs::write(dir.join("dirty.bin"), &bytes).unwrap();
    let out = audit(&dir, None);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "dirty.bin: email\n");
}
