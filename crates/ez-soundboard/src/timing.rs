//! Time marks for `scripts/measure.sh`: with `EZSB_TIMING` naming a file, the app appends
//! one line `<mark> <wall clock ns>` per mark, so the script can split a click's time to
//! sound into its parts (input to frame, the frame's own work, play call to first sample).
//! Without it, a mark costs one check of a value read once.

use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

fn sink() -> &'static Option<Mutex<std::fs::File>> {
    static SINK: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    SINK.get_or_init(|| {
        let path = std::env::var_os("EZSB_TIMING")?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        Some(Mutex::new(file))
    })
}

/// Writes `<name> <ns since 1970>` when `EZSB_TIMING` is set.
pub(crate) fn mark(name: &str) {
    if let Some(file) = sink() {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        if let Ok(mut file) = file.lock() {
            let _ = writeln!(file, "{name} {ns}");
        }
    }
}

/// True when marks are written (the window then marks its frames).
pub(crate) fn on() -> bool {
    sink().is_some()
}
