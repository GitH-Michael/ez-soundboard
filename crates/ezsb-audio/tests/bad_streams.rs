//! Damage in a container: a damaged Ogg page is skipped, not the whole file; and a valid
//! header followed by megabytes of garbage is given up on quickly by the thread that plays.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{fixture, offline_engine, peak, sine, temp_dir, write_wav};
use ezsb_audio::decode::{bytes_read_here, probe, Decoder};
use ezsb_audio::PlayError;

/// One Ogg page: where it starts in the file and how long it is.
struct Page {
    start: usize,
    len: usize,
}

fn ogg_pages(bytes: &[u8]) -> Vec<Page> {
    let mut pages = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        assert_eq!(&bytes[at..at + 4], b"OggS", "not a page at {at}");
        let segments = usize::from(bytes[at + 26]);
        let body: usize = bytes[at + 27..at + 27 + segments]
            .iter()
            .map(|&s| usize::from(s))
            .sum();
        let len = 27 + segments + body;
        pages.push(Page { start: at, len });
        at += len;
    }
    pages
}

/// The Ogg page checksum (CRC-32, polynomial 0x04c11db7, not reflected, starting at 0).
fn ogg_crc(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in page {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Sets a page's sequence number, granule position and flags, and fixes its checksum.
fn renumber(page: &mut [u8], sequence: u32, granule: u64, last: bool) {
    page[5] = if last { 0x04 } else { 0x00 };
    page[6..14].copy_from_slice(&granule.to_le_bytes());
    page[18..22].copy_from_slice(&sequence.to_le_bytes());
    page[22..26].fill(0);
    let crc = ogg_crc(page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
}

/// The OGG fixture with its one audio page repeated `copies` times: a longer Vorbis file of
/// many pages. Returns the file and where each audio page starts.
fn long_ogg(copies: usize) -> (Vec<u8>, Vec<Page>) {
    let tone = std::fs::read(fixture("tone.ogg")).unwrap();
    let pages = ogg_pages(&tone);
    let audio = pages.last().unwrap();
    let granule_step =
        u64::from_le_bytes(tone[audio.start + 6..audio.start + 14].try_into().unwrap());
    let headers = &tone[..audio.start];
    let mut out = headers.to_vec();
    let mut audio_pages = Vec::new();
    for i in 0..copies {
        let mut page = tone[audio.start..audio.start + audio.len].to_vec();
        let sequence = (pages.len() - 1 + i) as u32;
        renumber(
            &mut page,
            sequence,
            granule_step * (i as u64 + 1),
            i + 1 == copies,
        );
        audio_pages.push(Page {
            start: out.len(),
            len: page.len(),
        });
        out.extend_from_slice(&page);
    }
    (out, audio_pages)
}

/// Flips bytes in the middle of a page's body, leaving its checksum wrong.
fn damage(bytes: &mut [u8], page: &Page) {
    let mid = page.start + page.len / 2;
    for b in &mut bytes[mid..mid + 16] {
        *b ^= 0xA5;
    }
}

fn decodes_with_sound(path: &Path) -> usize {
    let samples = Decoder::open(path)
        .and_then(|d| d.decode_all(48_000))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(peak(&samples) > 0.1, "no sound");
    samples.len()
}

#[test]
fn an_ogg_file_with_one_damaged_page_still_plays() {
    let dir = temp_dir("ogg-damaged-page");
    let (good, pages) = long_ogg(10);
    let good_path = dir.join("good.ogg");
    std::fs::write(&good_path, &good).unwrap();
    let whole = decodes_with_sound(&good_path);

    for (name, page) in [("middle", &pages[5]), ("first", &pages[0])] {
        let mut bytes = good.clone();
        damage(&mut bytes, page);
        let path = dir.join(format!("damaged-{name}.ogg"));
        std::fs::write(&path, &bytes).unwrap();
        probe(&path).unwrap_or_else(|e| panic!("{name} page damaged: {e}"));
        let len = decodes_with_sound(&path);
        assert!(len < whole, "{name}: the damaged page wasn't dropped");
        assert!(len > whole / 2, "{name}: only {len} of {whole} samples");
        let (mut engine, _out) = offline_engine();
        engine
            .play(&path)
            .unwrap_or_else(|e| panic!("{name} page damaged: {e:?}"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_far_bigger_than_the_scan_budget_decodes_whole() {
    let dir = temp_dir("big-good-file");
    let path = dir.join("big.wav");
    // 12 s of 48 kHz stereo 16-bit: about 4.6 MB, all of it audio.
    let frames = 48_000 * 12;
    write_wav(&path, 48_000, 2, &sine(48_000, frames, 440.0, 0.5));
    let samples = Decoder::open(&path)
        .and_then(|d| d.decode_all(48_000))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(samples.len(), frames * 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Bytes that look like nothing in particular (xorshift), the same on every run.
fn garbage(len: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// The FLAC fixture up to its first audio frame: the marker and all metadata blocks.
fn flac_header() -> Vec<u8> {
    let tone = std::fs::read(fixture("tone.flac")).unwrap();
    assert_eq!(&tone[..4], b"fLaC");
    let mut at = 4;
    loop {
        let last = tone[at] & 0x80 != 0;
        let len = u32::from_be_bytes([0, tone[at + 1], tone[at + 2], tone[at + 3]]) as usize;
        at += 4 + len;
        if last {
            return tone[..at].to_vec();
        }
    }
}

/// The OGG fixture's header pages (identification, comments, setup), without audio.
fn ogg_header() -> Vec<u8> {
    let tone = std::fs::read(fixture("tone.ogg")).unwrap();
    let pages = ogg_pages(&tone);
    tone[..pages.last().unwrap().start].to_vec()
}

/// Bytes a file with a valid header and garbage after it may be read for before it is given
/// up on: the scan budget (1 MB) for the first try and again for the Ogg retry without damaged
/// pages, and the header. A reader that scans the whole garbage reads 48 MB.
const GIVE_UP_READ: u64 = 3 * 1024 * 1024;

#[test]
fn a_valid_header_followed_by_garbage_is_given_up_on_quickly() {
    let dir = temp_dir("header-garbage");
    let tail = garbage(48 * 1024 * 1024);
    // Only a backstop: the work is bounded by bytes read; time depends on the machine's load.
    let backstop = Duration::from_secs(10);
    for (name, header) in [("ogg", ogg_header()), ("flac", flac_header())] {
        let path = dir.join(format!("garbage.{name}"));
        let mut bytes = header;
        bytes.extend_from_slice(&tail);
        std::fs::write(&path, &bytes).unwrap();

        let before = bytes_read_here();
        let start = Instant::now();
        let probed = probe(&path);
        let took = start.elapsed();
        let read = bytes_read_here() - before;
        assert_eq!(probed.expect_err(name).path, path);
        assert!(read < GIVE_UP_READ, "{name}: probe read {read} bytes");
        assert!(took < backstop, "{name}: probe took {took:?}");

        let (mut engine, out) = offline_engine();
        let before = bytes_read_here();
        let start = Instant::now();
        let played = engine.play(&path);
        let took = start.elapsed();
        let read = bytes_read_here() - before;
        match played {
            Err(PlayError::Decode(e)) => assert_eq!(e.path, path),
            other => panic!("{name}: expected a decode error, got {other:?}"),
        }
        assert!(read < GIVE_UP_READ, "{name}: play read {read} bytes");
        assert!(took < backstop, "{name}: play took {took:?}");
        assert_eq!(out.times_opened(), 0);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
