//! A valid file with a big header (cover art, padding) still plays: the scan budget counts
//! bytes searched for audio, not the file's own header data.

mod common;

use std::path::Path;

use common::{fixture, peak, temp_dir};
use ezsb_audio::decode::{probe, Decoder};

/// More than the scan budget (1 MB).
const BIG: usize = 1536 * 1024;

fn plays(path: &Path, what: &str) {
    probe(path).unwrap_or_else(|e| panic!("{what}: {e}"));
    let samples = Decoder::open(path)
        .and_then(|d| d.decode_all(48_000))
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(peak(&samples) > 0.1, "{what}: no sound");
}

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

/// (start, len) of each page.
fn pages(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        assert_eq!(&bytes[at..at + 4], b"OggS");
        let segs = usize::from(bytes[at + 26]);
        let body: usize = bytes[at + 27..at + 27 + segs]
            .iter()
            .map(|&s| usize::from(s))
            .sum();
        out.push((at, 27 + segs + body));
        at += 27 + segs + body;
    }
    out
}

/// Packets in the given pages (all packets end inside them).
fn packets(bytes: &[u8], pgs: &[(usize, usize)]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for &(start, _) in pgs {
        let segs = usize::from(bytes[start + 26]);
        let mut at = start + 27 + segs;
        for &lace in &bytes[start + 27..start + 27 + segs] {
            let lace = usize::from(lace);
            cur.extend_from_slice(&bytes[at..at + lace]);
            at += lace;
            if lace < 255 {
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    out
}

fn page(serial: [u8; 4], seq: u32, flags: u8, granule: u64, laces: &[u8], body: &[u8]) -> Vec<u8> {
    let mut p = b"OggS\0".to_vec();
    p.push(flags);
    p.extend_from_slice(&granule.to_le_bytes());
    p.extend_from_slice(&serial);
    p.extend_from_slice(&seq.to_le_bytes());
    p.extend_from_slice(&[0; 4]);
    p.push(laces.len() as u8);
    p.extend_from_slice(laces);
    p.extend_from_slice(body);
    let crc = ogg_crc(&p);
    p[22..26].copy_from_slice(&crc.to_le_bytes());
    p
}

/// tone.ogg with `extra` bytes of one more comment in its comment header (where Ogg Vorbis
/// keeps cover art, as METADATA_BLOCK_PICTURE).
fn ogg_with_big_comment(extra: usize) -> Vec<u8> {
    let tone = std::fs::read(fixture("tone.ogg")).unwrap();
    let pgs = pages(&tone);
    let serial: [u8; 4] = tone[14..18].try_into().unwrap();
    let (audio_start, _) = *pgs.last().unwrap();
    let hdr = packets(&tone, &pgs[1..pgs.len() - 1]);
    assert_eq!(hdr.len(), 2, "comment + setup");
    let mut comment = hdr[0].clone();
    assert_eq!(&comment[..7], b"\x03vorbis");
    let vlen = u32::from_le_bytes(comment[7..11].try_into().unwrap()) as usize;
    let count_at = 11 + vlen;
    let count = u32::from_le_bytes(comment[count_at..count_at + 4].try_into().unwrap());
    comment[count_at..count_at + 4].copy_from_slice(&(count + 1).to_le_bytes());
    let framing = comment.pop().unwrap();
    let mut field = b"DESCRIPTION=".to_vec();
    field.resize(12 + extra, b'a');
    comment.extend_from_slice(&(field.len() as u32).to_le_bytes());
    comment.extend_from_slice(&field);
    comment.push(framing);

    // Lace comment + setup into pages of at most 255 segments.
    let mut laces = Vec::new();
    let mut ends = Vec::new(); // whether each lace ends a packet
    let mut data = Vec::new();
    for p in [&comment, &hdr[1]] {
        let mut left = p.len();
        loop {
            let l = left.min(255);
            laces.push(l as u8);
            left -= l;
            ends.push(l < 255);
            if l < 255 {
                break;
            }
        }
        data.extend_from_slice(p);
    }
    let mut out = tone[pgs[0].0..pgs[0].0 + pgs[0].1].to_vec();
    let mut seq = 1u32;
    let (mut li, mut di) = (0usize, 0usize);
    let mut continued = false;
    while li < laces.len() {
        let n = (laces.len() - li).min(255);
        let chunk = &laces[li..li + n];
        let body_len: usize = chunk.iter().map(|&l| usize::from(l)).sum();
        let ends_packet = ends[li..li + n].iter().any(|&e| e);
        let granule = if ends_packet { 0 } else { u64::MAX };
        out.extend(page(
            serial,
            seq,
            u8::from(continued),
            granule,
            chunk,
            &data[di..di + body_len],
        ));
        continued = !ends[li + n - 1];
        seq += 1;
        li += n;
        di += body_len;
    }
    // The audio page, renumbered.
    let mut audio = tone[audio_start..].to_vec();
    audio[18..22].copy_from_slice(&seq.to_le_bytes());
    audio[22..26].fill(0);
    let crc = ogg_crc(&audio);
    audio[22..26].copy_from_slice(&crc.to_le_bytes());
    out.extend(audio);
    out
}

#[test]
fn an_ogg_with_a_big_comment_header_still_plays() {
    let dir = temp_dir("big-comment");
    for extra in [100 * 1024, BIG] {
        let path = dir.join(format!("comment-{extra}.ogg"));
        std::fs::write(&path, ogg_with_big_comment(extra)).unwrap();
        plays(&path, &format!("{extra} B comment"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// tone.flac with one more metadata block of `kind` (1 padding, 6 picture) after STREAMINFO.
fn flac_with_block(kind: u8, body: &[u8]) -> Vec<u8> {
    let tone = std::fs::read(fixture("tone.flac")).unwrap();
    assert_eq!(&tone[..4], b"fLaC");
    assert_eq!(tone[4] & 0x7f, 0, "STREAMINFO first");
    assert_eq!(tone[4] & 0x80, 0, "more blocks follow");
    let streaminfo_end = 8 + 34;
    let mut out = tone[..streaminfo_end].to_vec();
    out.push(kind);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out.extend_from_slice(&tone[streaminfo_end..]);
    out
}

/// A PICTURE block's body holding `image` as a front cover PNG.
fn flac_picture(image: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&3u32.to_be_bytes()); // front cover
    b.extend_from_slice(&9u32.to_be_bytes());
    b.extend_from_slice(b"image/png");
    b.extend_from_slice(&0u32.to_be_bytes()); // no description
    for n in [1500u32, 1500, 24, 0] {
        b.extend_from_slice(&n.to_be_bytes()); // width, height, depth, colours
    }
    b.extend_from_slice(&(image.len() as u32).to_be_bytes());
    b.extend_from_slice(image);
    b
}

#[test]
fn a_flac_with_big_cover_art_or_padding_still_plays() {
    let dir = temp_dir("big-flac");
    let image = vec![0x5a; BIG];
    for (name, bytes) in [
        ("picture", flac_with_block(6, &flac_picture(&image))),
        ("padding", flac_with_block(1, &vec![0; BIG])),
    ] {
        let path = dir.join(format!("{name}.flac"));
        std::fs::write(&path, bytes).unwrap();
        plays(&path, &format!("FLAC with a big {name} block"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A syncsafe integer (7 bits a byte), as ID3v2 sizes are.
fn syncsafe(n: usize) -> [u8; 4] {
    assert!(n < 1 << 28);
    [
        (n >> 21) as u8 & 0x7f,
        (n >> 14) as u8 & 0x7f,
        (n >> 7) as u8 & 0x7f,
        n as u8 & 0x7f,
    ]
}

#[test]
fn an_mp3_with_big_cover_art_still_plays() {
    let tone = std::fs::read(fixture("tone.mp3")).unwrap();
    // Drop the fixture's own ID3v2 tag.
    assert_eq!(&tone[..3], b"ID3");
    let s = &tone[6..10];
    let old_len = 10
        + ((usize::from(s[0]) << 21)
            | (usize::from(s[1]) << 14)
            | (usize::from(s[2]) << 7)
            | usize::from(s[3]));
    // An ID3v2.3 tag with one APIC frame (cover art).
    let mut apic = vec![0u8]; // Latin-1 text
    apic.extend_from_slice(b"image/png\0");
    apic.push(3); // front cover
    apic.push(0); // no description
    apic.resize(apic.len() + BIG, 0x5a);
    let mut frame = b"APIC".to_vec();
    frame.extend_from_slice(&(apic.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&apic);
    let mut bytes = b"ID3\x03\x00\x00".to_vec();
    bytes.extend_from_slice(&syncsafe(frame.len()));
    bytes.extend_from_slice(&frame);
    bytes.extend_from_slice(&tone[old_len..]);

    let dir = temp_dir("big-mp3");
    let path = dir.join("cover.mp3");
    std::fs::write(&path, bytes).unwrap();
    plays(&path, "MP3 with big cover art");
    std::fs::remove_dir_all(&dir).unwrap();
}
