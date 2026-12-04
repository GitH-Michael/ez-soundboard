//! Decoded short clips kept in memory, up to a size cap; the least recently played go first.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Entry {
    path: PathBuf,
    rate: u32,
    samples: Arc<[f32]>,
}

/// Clips by file and output rate, most recently used last.
pub(crate) struct ClipCache {
    entries: VecDeque<Entry>,
    bytes: usize,
    cap: usize,
}

fn size(samples: &[f32]) -> usize {
    std::mem::size_of_val(samples)
}

impl ClipCache {
    pub fn new(cap: usize) -> ClipCache {
        ClipCache {
            entries: VecDeque::new(),
            bytes: 0,
            cap,
        }
    }

    /// The clip of `path` at `rate`, if cached; marks it as just used.
    pub fn get(&mut self, path: &Path, rate: u32) -> Option<Arc<[f32]>> {
        let i = self
            .entries
            .iter()
            .position(|e| e.rate == rate && e.path == path)?;
        let entry = self.entries.remove(i)?;
        let samples = entry.samples.clone();
        self.entries.push_back(entry);
        Some(samples)
    }

    /// Whether `path` is cached at `rate` (it decoded fine before).
    pub fn contains(&self, path: &Path, rate: u32) -> bool {
        self.entries
            .iter()
            .any(|e| e.rate == rate && e.path == path)
    }

    /// Keeps `samples` if they fit under the cap, dropping the least recently used.
    pub fn insert(&mut self, path: &Path, rate: u32, samples: Arc<[f32]>) {
        let n = size(&samples);
        if n > self.cap {
            return;
        }
        while self.bytes + n > self.cap {
            match self.entries.pop_front() {
                Some(old) => self.bytes -= size(&old.samples),
                None => break,
            }
        }
        self.bytes += n;
        self.entries.push_back(Entry {
            path: path.to_path_buf(),
            rate,
            samples,
        });
    }

    /// Forgets every clip (the window hid: give the memory back).
    pub fn clear(&mut self) {
        self.entries = VecDeque::new();
        self.bytes = 0;
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(n: usize) -> Arc<[f32]> {
        vec![0.0; n].into()
    }

    #[test]
    fn keeps_clips_under_the_cap_and_drops_the_least_recently_used() {
        let mut c = ClipCache::new(40); // ten samples
        c.insert(Path::new("a"), 48_000, clip(4));
        c.insert(Path::new("b"), 48_000, clip(4));
        assert!(c.get(Path::new("a"), 48_000).is_some()); // a is now the newest
        c.insert(Path::new("c"), 48_000, clip(4));
        assert!(c.get(Path::new("b"), 48_000).is_none());
        assert!(c.get(Path::new("a"), 48_000).is_some());
        assert!(c.get(Path::new("c"), 48_000).is_some());
        assert_eq!(c.bytes(), 32);
    }

    #[test]
    fn clear_forgets_every_clip() {
        let mut c = ClipCache::new(40);
        c.insert(Path::new("a"), 48_000, clip(4));
        c.insert(Path::new("b"), 48_000, clip(4));
        c.clear();
        assert!(!c.contains(Path::new("a"), 48_000));
        assert!(!c.contains(Path::new("b"), 48_000));
        assert_eq!(c.bytes(), 0);
        c.insert(Path::new("c"), 48_000, clip(10)); // the whole cap is free again
        assert!(c.contains(Path::new("c"), 48_000));
    }

    #[test]
    fn skips_a_clip_bigger_than_the_cap_and_tells_rates_apart() {
        let mut c = ClipCache::new(40);
        c.insert(Path::new("big"), 48_000, clip(11));
        assert!(c.get(Path::new("big"), 48_000).is_none());
        c.insert(Path::new("a"), 44_100, clip(2));
        assert!(c.get(Path::new("a"), 48_000).is_none());
        assert!(c.get(Path::new("a"), 44_100).is_some());
    }
}
