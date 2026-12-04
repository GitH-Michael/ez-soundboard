//! The record kept while "ez-soundboard mic" is the system's default microphone: which
//! microphone was the default before, so it can be put back. It is a small TOML file next
//! to the config (`mic-state.toml`), there from the moment ez-soundboard changes the
//! default until it puts the old one back, so a crash or a power cut never loses it.
//!
//! It is written like the config (temp file, then rename), so it is either the old record
//! or the new one, never half of one. A file that can't be read is an error, never a
//! record: nothing is restored from it.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The state file's name, in the config's folder.
pub const STATE_FILE: &str = "mic-state.toml";

/// The format version this build writes and reads.
const STATE_VERSION: u32 = 1;

/// What ez-soundboard changed: it made its mic the default in place of `previous`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MicState {
    /// The default microphone before, by node name; `None`: none was chosen (the system
    /// picked one by itself), so putting it back means choosing none.
    /// On Windows, which keeps one default recording device per role, this is the console
    /// role's, by endpoint id.
    pub previous: Option<String>,
    /// Windows: the multimedia role's default before, by endpoint id. Unused on Linux.
    pub multimedia: Option<String>,
    /// Windows: the communications role's default before (what call apps set to
    /// "Default" use), by endpoint id. Unused on Linux.
    pub communications: Option<String>,
}

/// The file as written. The Windows roles are optional, so files of earlier builds read.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    multimedia: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    communications: Option<String>,
}

/// The state file for the config at `config`: `mic-state.toml` in the same folder.
pub fn state_path(config: &Path) -> PathBuf {
    config.with_file_name(STATE_FILE)
}

/// Reads the state at `path`: `None` if there is no file (the default is the user's own),
/// an error if it can't be read or isn't a state file of this version.
pub fn read(path: &Path) -> Result<Option<MicState>, String> {
    let text = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("can't read {}: {e}", path.display())),
        Ok(text) => text,
    };
    let file: File = toml::from_str(&text)
        .map_err(|e| format!("can't read {}: {}", path.display(), e.to_string().trim()))?;
    if file.version != STATE_VERSION {
        return Err(format!(
            "{} has version {}; this ez-soundboard reads version {STATE_VERSION}",
            path.display(),
            file.version
        ));
    }
    Ok(Some(MicState {
        previous: file.previous,
        multimedia: file.multimedia,
        communications: file.communications,
    }))
}

/// Writes `state` to `path` atomically (temp file, then rename), flushed to disk.
pub fn write(path: &Path, state: &MicState) -> io::Result<()> {
    let file = File {
        version: STATE_VERSION,
        previous: state.previous.clone(),
        multimedia: state.multimedia.clone(),
        communications: state.communications.clone(),
    };
    let text = toml::to_string(&file).map_err(io::Error::other)?;
    crate::config::save_text(path, &text)
}

/// Takes the state file away (the old default is back). No file is fine.
pub fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
#[path = "mic_state_tests.rs"]
mod tests;
