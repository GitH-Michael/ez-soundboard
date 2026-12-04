//! A folder of sound files, shown as one tab of buttons.

use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// File extensions read as sounds (lower case). The audio engine decodes all of them.
pub const SOUND_EXTENSIONS: &[&str] = &["mp3", "wav", "flac", "ogg", "oga", "m4a", "aac"];

/// One sound file in a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// Shown on the button: the file name without its extension.
    pub name: String,
    /// The file.
    pub path: PathBuf,
    /// When the file was last changed (the date sorts use it), if the system says.
    pub modified: Option<SystemTime>,
}

/// The order of the sounds in a tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortMode {
    /// By name, A to Z (case-insensitive).
    #[default]
    NameAsc,
    /// By name, Z to A.
    NameDesc,
    /// By the file's modification time, oldest first.
    DateAsc,
    /// By the file's modification time, newest first.
    DateDesc,
}

impl SortMode {
    /// Every mode, in the order a menu lists them.
    pub const ALL: [SortMode; 4] = [
        SortMode::NameAsc,
        SortMode::NameDesc,
        SortMode::DateAsc,
        SortMode::DateDesc,
    ];

    fn compare(self, a: &Sound, b: &Sound) -> Ordering {
        let by_name = |a: &Sound, b: &Sound| {
            (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path))
        };
        match self {
            SortMode::NameAsc => by_name(a, b),
            SortMode::NameDesc => by_name(b, a),
            SortMode::DateAsc => a.modified.cmp(&b.modified).then_with(|| by_name(a, b)),
            SortMode::DateDesc => b.modified.cmp(&a.modified).then_with(|| by_name(a, b)),
        }
    }
}

/// A tab: one folder and the sounds in it, in the tab's sort order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    /// Shown on the tab: the folder's name, or the name the user gave it.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
    /// The order of `sounds`.
    pub sort: SortMode,
    /// The sound files directly in the folder (not in subfolders).
    pub sounds: Vec<Sound>,
}

impl Tab {
    /// Sorts the sounds by `sort` and keeps it for later refreshes.
    pub fn set_sort(&mut self, sort: SortMode) {
        self.sort = sort;
        self.sounds.sort_by(|a, b| sort.compare(a, b));
    }

    /// Reads the folder again: files added on disk show up, removed ones go. The name and
    /// the sort order stay. On an error the sounds are left as they were.
    pub fn refresh(&mut self) -> io::Result<()> {
        self.sounds = scan_sounds(&self.path)?;
        self.set_sort(self.sort);
        Ok(())
    }
}

/// The name a tab for `dir` gets: the folder's own name.
pub fn folder_name(dir: &Path) -> String {
    dir.canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dir.display().to_string())
}

/// Whether `a` and `b` are the same folder: the same path, or both lead to one folder.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Reads `dir` as a tab: every file in it with a sound extension, sorted by name
/// (case-insensitive). Subfolders and other files are skipped.
pub fn scan_folder(dir: &Path) -> io::Result<Tab> {
    let mut tab = Tab {
        name: folder_name(dir),
        path: dir.to_path_buf(),
        sort: SortMode::default(),
        sounds: scan_sounds(dir)?,
    };
    tab.set_sort(SortMode::default());
    Ok(tab)
}

fn scan_sounds(dir: &Path) -> io::Result<Vec<Sound>> {
    let mut sounds = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if !is_sound_file(&path) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let modified = meta.modified().ok();
        sounds.push(Sound {
            name,
            path,
            modified,
        });
    }
    Ok(sounds)
}

fn is_sound_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SOUND_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ezsb-core-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scan_lists_sound_files_sorted_and_skips_the_rest() {
        let dir = temp_dir("scan");
        for f in ["b.mp3", "A.WAV", "c.flac", "notes.txt", "d.ogg", "e.m4a"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        std::fs::create_dir(dir.join("sub.mp3")).unwrap();

        let tab = scan_folder(&dir).unwrap();
        let names: Vec<_> = tab.sounds.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["A", "b", "c", "d", "e"]);
        assert_eq!(tab.sounds[1].path, dir.join("b.mp3"));
        assert_eq!(tab.name, dir.file_name().unwrap().to_string_lossy());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn write_aged(dir: &Path, file: &str, secs_ago: u64) {
        let path = dir.join(file);
        std::fs::write(&path, b"x").unwrap();
        let when = SystemTime::now() - std::time::Duration::from_secs(secs_ago);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    fn names(tab: &Tab) -> Vec<&str> {
        tab.sounds.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn sort_by_name_or_date_both_ways() {
        let dir = temp_dir("sort");
        write_aged(&dir, "b.wav", 100);
        write_aged(&dir, "a.wav", 10);
        write_aged(&dir, "C.wav", 1000);
        let mut tab = scan_folder(&dir).unwrap();
        assert_eq!(tab.sort, SortMode::NameAsc);
        assert_eq!(names(&tab), ["a", "b", "C"]);
        tab.set_sort(SortMode::NameDesc);
        assert_eq!(names(&tab), ["C", "b", "a"]);
        tab.set_sort(SortMode::DateAsc);
        assert_eq!(names(&tab), ["C", "b", "a"], "oldest first");
        tab.set_sort(SortMode::DateDesc);
        assert_eq!(names(&tab), ["a", "b", "C"], "newest first");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_picks_up_added_and_removed_files_and_keeps_name_and_sort() {
        let dir = temp_dir("refresh");
        // Name order is the opposite of date order, so a refresh that loses the sort shows.
        write_aged(&dir, "z-old.wav", 100);
        write_aged(&dir, "gone.wav", 50);
        let mut tab = scan_folder(&dir).unwrap();
        tab.name = "Renamed".into();
        tab.set_sort(SortMode::DateAsc);
        assert_eq!(names(&tab), ["z-old", "gone"]);

        std::fs::remove_file(dir.join("gone.wav")).unwrap();
        write_aged(&dir, "a-new.wav", 1);
        tab.refresh().unwrap();
        assert_eq!(names(&tab), ["z-old", "a-new"], "oldest first, as before");
        assert_eq!(tab.name, "Renamed");
        assert_eq!(tab.sort, SortMode::DateAsc);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn scan_of_a_missing_folder_is_an_error() {
        let dir = temp_dir("missing").join("nope");
        assert!(scan_folder(&dir).is_err());
    }
}
