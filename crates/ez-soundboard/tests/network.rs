//! The app opens a network connection in one place only: the VB-CABLE download at the "Set
//! up the mic" click (`src/download.rs`, #75). This reads every crate's source for the ways
//! Rust opens one and fails on any other place.

use std::path::{Path, PathBuf};

/// What opening a connection looks like in the source.
const NETWORK: &[&str] = &["ureq", "std::net", "TcpStream", "UdpSocket", "TcpListener"];

/// The one file allowed to.
const DOWNLOAD: &str = "ez-soundboard/src/download.rs";

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_the_download_opens_a_connection() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    assert!(files.len() > 20, "found too few sources: {files:?}");
    let mut found = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let name = file.strip_prefix(crates).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        for word in NETWORK {
            if text.contains(word) {
                found.push(format!("{name}: {word}"));
            }
        }
    }
    assert!(found.iter().any(|f| f.starts_with(DOWNLOAD)));
    found.retain(|f| !f.starts_with(DOWNLOAD));
    assert!(
        found.is_empty(),
        "network use outside {DOWNLOAD}: {found:?}"
    );
}
