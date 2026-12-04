#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn patterns_file() -> PathBuf {
    root().join("scripts/public-export-patterns.txt")
}
pub fn no_patterns(ticket: u32) -> bool {
    let missing = !patterns_file().exists();
    if missing {
        eprintln!("skipped: no patterns file (the public copy, #{ticket})");
    }
    missing
}
pub fn email() -> String {
    let text = fs::read_to_string(patterns_file()).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("deny email "))
        .expect("email pattern");
    line["deny email ".len()..].replace('\\', "")
}
