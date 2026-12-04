//! Files whose header claims an absurd sample rate or channel count are unplayable, and
//! trying to play them allocates nothing big (a WAV claiming 1 Hz once cost ~390 MB).
//!
//! One test in its own binary: the allocator below watches every thread of the process.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{fixture, offline_engine, sine, temp_dir, write_wav};
use ezsb_audio::decode::probe;
use ezsb_audio::output::BUFFER_FRAMES;
use ezsb_audio::PlayError;

/// Records the largest single allocation.
struct Largest;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Largest {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Largest = Largest;

/// Far below the ~390 MB a 1 Hz header cost, far above what a tiny file needs.
const BIG: usize = 16 * 1024 * 1024;

#[test]
fn absurd_headers_are_unplayable_and_allocate_no_large_buffer() {
    let dir = temp_dir("bad-headers");
    let mut files = vec![fixture("bad-rate.wav"), fixture("bad-channels.wav")];
    for rate in [0, 1, 999, 768_001] {
        let path = dir.join(format!("{rate}.wav"));
        write_wav(&path, rate, 2, &sine(8_000, 100, 100.0, 0.5));
        files.push(path);
    }
    LARGEST.store(0, Ordering::Relaxed);

    let (mut engine, out) = offline_engine();
    for path in &files {
        let probed = probe(path);
        let played = engine.play(path);
        // A sound that did start would be decoding now.
        out.render(BUFFER_FRAMES);
        std::thread::sleep(std::time::Duration::from_millis(200));
        engine.update();
        let largest = LARGEST.load(Ordering::Relaxed);
        let name = path.display();
        assert!(largest < BIG, "{name}: an allocation of {largest} bytes");
        assert_eq!(&probed.expect_err("probe").path, path);
        match played {
            Err(PlayError::Decode(e)) => assert_eq!(&e.path, path),
            other => panic!("{name}: expected a decode error, got {other:?}"),
        }
    }
    assert_eq!(out.times_opened(), 0, "a bad file opened the output");
    std::fs::remove_dir_all(&dir).unwrap();
}
