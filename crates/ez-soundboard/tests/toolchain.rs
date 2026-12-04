//! The Rust version is pinned once, in rust-toolchain.toml; the dev container installs the same one.

use std::fs;
use std::path::Path;

fn root_file(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(name),
    )
    .unwrap()
}

fn pinned_channel() -> String {
    root_file("rust-toolchain.toml")
        .lines()
        .find_map(|l| l.strip_prefix("channel = \""))
        .expect("a channel = \"...\" line")
        .trim_end_matches('"')
        .to_string()
}

#[test]
fn the_toolchain_is_an_exact_version() {
    let channel = pinned_channel();
    let parts: Vec<&str> = channel.split('.').collect();
    assert_eq!(parts.len(), 3, "channel {channel} is not x.y.z");
    assert!(
        parts.iter().all(|p| p.parse::<u32>().is_ok()),
        "channel {channel} is not x.y.z"
    );
}

#[test]
fn the_dev_container_installs_the_pinned_toolchain() {
    let channel = pinned_channel();
    let dockerfile = root_file("container/Dockerfile");
    let arg = dockerfile
        .lines()
        .find_map(|l| l.strip_prefix("ARG RUST_TOOLCHAIN="))
        .expect("an ARG RUST_TOOLCHAIN= line");
    assert_eq!(arg, channel);
}
