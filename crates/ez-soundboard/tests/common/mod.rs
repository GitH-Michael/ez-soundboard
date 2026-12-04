//! Helpers for the tests that run the real binary: an X server of their own and tone files.

#![allow(dead_code)]

pub mod pipewire;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A fresh, empty folder `ezsb-<name>-<pid>` in the system's temp folder.
pub fn fresh_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The loudest sample's level.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// How long [`wait_until`] waits for the app to start, PipeWire to switch the default or a
/// hotkey to reach the app. Unloaded all take well under a second; on a machine busy with
/// other builds a start once took over 20 s, so this leaves a wide margin. A real hang still
/// fails, only later.
pub const WAIT: Duration = Duration::from_secs(90);

/// Waits up to [`WAIT`] for `ready`; fails the test with `what` and the time waited after
/// that. A wait over 5 s is logged, so a slow machine shows in the test's output.
pub fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        let waited = start.elapsed();
        assert!(
            waited < WAIT,
            "{what}: not in {:.1} s",
            waited.as_secs_f32()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let waited = start.elapsed();
    if waited > Duration::from_secs(5) {
        eprintln!("slow: {what} took {:.1} s", waited.as_secs_f32());
    }
}

/// An X server of the test's own; killed on drop.
pub struct Xvfb {
    child: Child,
    pub display: String,
}

impl Xvfb {
    pub fn start() -> Xvfb {
        Xvfb::with_screen("640x480x24")
    }

    /// An X server whose screen is `screen` (width x height x depth).
    pub fn with_screen(screen: &str) -> Xvfb {
        let mut child = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                screen,
                "-nolisten",
                "tcp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb runs (run the tests in the dev container: AGENTS.md)");
        // Xvfb writes its display number once it accepts clients.
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let display = format!(":{}", line.trim());
        assert_ne!(display, ":", "Xvfb gave no display");
        Xvfb { child, display }
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A 16-bit mono WAV of a `hz` tone, `seconds` long.
pub fn write_tone(path: &Path, hz: f32, seconds: u32) {
    let rate = 16_000u32;
    let samples: Vec<u8> = (0..rate * seconds)
        .flat_map(|i| {
            let t = i as f32 / rate as f32;
            (((t * hz * std::f32::consts::TAU).sin() * 8000.0) as i16).to_le_bytes()
        })
        .collect();
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    std::fs::write(path, wav).unwrap();
}
