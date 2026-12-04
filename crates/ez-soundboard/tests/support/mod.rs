//! Helpers for the tests that drive the window in this process (egui_kittest).

#![allow(dead_code)]

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use ez_soundboard::App;

/// Steps the window until the background check of the sounds is done and no more
/// redraws are asked for. The check starts when the window opens with sounds, when a
/// folder is added and on Refresh. Its thread asks for redraws while it runs, at moments
/// set by how busy the machine is, so a plain `harness.run()` there can use up its step
/// budget. Call this after any of those before the next `harness.run()`.
pub fn wait_for_probe(harness: &mut Harness<App>) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        harness.step();
        if !harness.state().is_probing() {
            // The thread asks for its last redraw before it hangs up, so that redraw is
            // already asked for here and its frames fall in this run.
            if harness.try_run().is_ok() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the sounds were still being checked after 60 s");
}
