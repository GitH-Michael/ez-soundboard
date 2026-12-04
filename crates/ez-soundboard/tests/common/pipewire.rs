//! Helpers for the tests that need the headless PipeWire of `scripts/pipewire-session.sh`.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Whether the test runs under `scripts/pipewire-session.sh` (else it is skipped).
pub fn in_session() -> bool {
    std::env::var_os("EZSB_PIPEWIRE").is_some()
}

/// The PipeWire session's folder (the app gets a runtime folder of its own for its socket).
pub fn pipewire_dir() -> String {
    std::env::var("XDG_RUNTIME_DIR").expect("the session sets XDG_RUNTIME_DIR")
}

/// How long [`pw`] lets a PipeWire tool run. They answer in well under a second; one that
/// stops answering (PipeWire stuck under load, a disk stuck on I/O) would otherwise hang the
/// test for good, since `cargo test` has no limit per test.
pub const TOOL_LIMIT: Duration = Duration::from_secs(15);

/// Runs a PipeWire tool; its standard output. A tool still running after [`TOOL_LIMIT`] is
/// killed and fails the test, named with its arguments.
pub fn pw(cmd: &str, args: &[&str]) -> String {
    let named = std::iter::once(cmd)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ");
    let deadline = Instant::now() + TOOL_LIMIT;
    let mut child = Command::new(cmd)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("`{named}` does not start: {e}"));
    // Read the output beside the wait: a big `pw-dump` fills the pipe, and the tool
    // blocks until it is read.
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let (sent, output) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        let _ = sent.send(bytes);
    });
    fn gave_up(child: &mut Child, named: &str) -> ! {
        let _ = child.kill();
        let _ = child.wait();
        panic!(
            "`{named}` did not end in {:.0} s; killed",
            TOOL_LIMIT.as_secs_f32()
        );
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let Ok(bytes) = output.recv_timeout(left) else {
        gave_up(&mut child, &named)
    };
    // The output is closed; the tool is ending, or stuck past its output.
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => gave_up(&mut child, &named),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// How strong `hz` is in `samples` at `rate` (Goertzel), relative to the clip's length.
pub fn strength(samples: &[f32], rate: f32, hz: f32) -> f32 {
    let w = std::f32::consts::TAU * hz / rate;
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in samples {
        let s = x + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt() / samples.len() as f32
}

/// The 16-bit mono samples after the "data" mark of a WAV (its sizes may be unset while
/// the recorder runs or once it was stopped); none while the file has no data yet.
pub fn wav_samples(path: &Path) -> Vec<f32> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Some(at) = bytes.windows(4).position(|w| w == b"data") else {
        return Vec::new();
    };
    bytes
        .get(at + 8..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
        .collect()
}

/// A child process killed (hard) on drop.
pub struct Killed(pub Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
