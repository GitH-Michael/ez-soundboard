//! What symphonia reads a file through: a budget on bytes scanned without finding audio, and
//! a filter that drops damaged Ogg pages.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use symphonia::core::io::MediaSource;

/// Bytes a format reader may scan without the decoder getting audio before the file is given
/// up on. Readers resync over garbage byte by byte, slowly (a valid header followed by 48 MB of
/// garbage once took ~0.9 s to refuse, on the thread that plays); 1 MB stays well under 100 ms.
pub const SCAN_BUDGET: usize = 1024 * 1024;

/// symphonia buffers its reading in blocks of at most this; a longer read is a payload the
/// format asked for by its length (cover art), not a scan, and doesn't count.
const MAX_SCAN_READ: usize = 32 * 1024;

/// Bytes scanned since the decoder last got audio, shared by the source and the decoder.
#[derive(Clone, Default)]
pub struct Budget(Arc<AtomicUsize>);

impl Budget {
    /// The decoder got audio: scanning starts again from nothing.
    pub fn reset(&self) {
        self.0.store(0, Ordering::Relaxed);
    }

    /// Whether reading failed for want of audio.
    pub fn is_spent(&self) -> bool {
        self.0.load(Ordering::Relaxed) > SCAN_BUDGET
    }

    fn spend(&self, bytes: usize) -> io::Result<()> {
        self.settle(bytes, 0)
    }

    /// Spends `bytes` read, and gives back `good` bytes found to be valid file structure
    /// (whole Ogg pages, read now or before).
    fn settle(&self, bytes: usize, good: usize) -> io::Result<()> {
        let mut before = self.0.load(Ordering::Relaxed);
        let spent = loop {
            let spent = before.saturating_add(bytes).saturating_sub(good);
            match self
                .0
                .compare_exchange_weak(before, spent, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break spent,
                Err(now) => before = now,
            }
        };
        if spent > SCAN_BUDGET {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("no audio in {} KB of the file", spent / 1024),
            ));
        }
        Ok(())
    }
}

thread_local! {
    static READ_HERE: Cell<u64> = const { Cell::new(0) };
}

/// Bytes read from files through [`Watched`] on this thread so far: lets tests check how much
/// work giving up on a file took, without timing it.
pub fn bytes_read_here() -> u64 {
    READ_HERE.with(Cell::get)
}

/// A file whose small reads spend the budget. In an Ogg file every read spends it and each
/// whole page with a good checksum gives its bytes back: symphonia reads Ogg in small blocks
/// only, headers too, and a comment header holding cover art can be megabytes of pages.
pub struct Watched {
    file: File,
    budget: Budget,
    pages: Option<PageWatch>,
}

impl Watched {
    pub fn new(file: File, budget: Budget, ogg: bool) -> Watched {
        let pages = ogg.then(PageWatch::default);
        Watched {
            file,
            budget,
            pages,
        }
    }
}

impl Read for Watched {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        READ_HERE.with(|r| r.set(r.get() + n as u64));
        match &mut self.pages {
            Some(pages) => {
                let good = pages.feed(&buf[..n]);
                self.budget.settle(n, good)?;
            }
            None if buf.len() <= MAX_SCAN_READ => self.budget.spend(n)?,
            None => {}
        }
        Ok(n)
    }
}

impl Seek for Watched {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if let Some(pages) = &mut self.pages {
            // A page cut by the seek stays spent.
            *pages = PageWatch::default();
        }
        self.file.seek(pos)
    }
}

/// Follows the Ogg pages in the bytes read in file order, from a page start, to tell good pages
/// from the rest. At the first byte that isn't where a page would be it stops looking until the
/// next seek, so garbage costs nothing to watch.
#[derive(Default)]
struct PageWatch {
    /// The page header read so far.
    head: Vec<u8>,
    /// The body of the page whose header was read.
    body: Option<PageBody>,
    /// Out of step with the pages.
    lost: bool,
}

struct PageBody {
    /// Body bytes still to come.
    left: usize,
    /// Checksum so far, and the one the header claims.
    crc: u32,
    want: u32,
    /// The whole page's length.
    len: usize,
}

impl PageWatch {
    /// Takes the next bytes of the file; returns the length of the good pages they complete.
    fn feed(&mut self, mut data: &[u8]) -> usize {
        let mut good = 0;
        while !data.is_empty() && !self.lost {
            if let Some(body) = &mut self.body {
                let n = body.left.min(data.len());
                body.crc = crc_update(body.crc, &data[..n]);
                body.left -= n;
                data = &data[n..];
                if body.left == 0 {
                    if body.crc == body.want {
                        good += body.len;
                    }
                    self.body = None;
                }
                continue;
            }
            self.head.push(data[0]);
            data = &data[1..];
            good += self.check_head();
        }
        good
    }

    /// Looks at the header read so far: starts the body once it is whole, or gets lost if it
    /// can't start a page. Returns the length of a good page without a body.
    fn check_head(&mut self) -> usize {
        let h = &self.head;
        let at = h.len() - 1;
        if at < 5 && h[at] != b"OggS\0"[at] {
            self.lost = true;
            return 0;
        }
        if h.len() < 27 || h.len() < 27 + usize::from(h[26]) {
            return 0;
        }
        let body: usize = h[27..].iter().map(|&s| usize::from(s)).sum();
        let want = u32::from_le_bytes([h[22], h[23], h[24], h[25]]);
        let crc = crc_update(crc_update(crc_update(0, &h[..22]), &[0; 4]), &h[26..]);
        let len = h.len() + body;
        self.head.clear();
        if body > 0 {
            self.body = Some(PageBody {
                left: body,
                crc,
                want,
                len,
            });
            0
        } else if crc == want {
            len
        } else {
            0
        }
    }
}

impl MediaSource for Watched {
    fn is_seekable(&self) -> bool {
        self.file.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.file.byte_len()
    }
}

/// An Ogg file without its damaged pages (wrong checksum), for when symphonia refuses the
/// whole file over one: its reader skips a damaged page mid-file, but not among the first
/// pages it reads to set up. Not seekable, so the length is unknown.
pub struct OggPages {
    inner: Watched,
    /// Bytes read from the file and not yet looked at, from `pos`.
    buf: Vec<u8>,
    pos: usize,
    /// A good page, handed out from `out_pos`.
    out: Vec<u8>,
    out_pos: usize,
    eof: bool,
}

impl OggPages {
    pub fn new(inner: Watched) -> OggPages {
        OggPages {
            inner,
            buf: Vec::new(),
            pos: 0,
            out: Vec::new(),
            out_pos: 0,
            eof: false,
        }
    }

    /// Makes `n` bytes available from `pos`; false at the end of the file.
    fn fill(&mut self, n: usize) -> io::Result<bool> {
        while self.buf.len() - self.pos < n {
            if self.eof {
                return Ok(false);
            }
            if self.pos > 0 {
                self.buf.drain(..self.pos);
                self.pos = 0;
            }
            let have = self.buf.len();
            self.buf.resize(have + 16 * 1024, 0);
            let got = self.inner.read(&mut self.buf[have..]);
            let got = match got {
                Ok(got) => got,
                Err(e) => {
                    self.buf.truncate(have);
                    return Err(e);
                }
            };
            self.buf.truncate(have + got);
            self.eof = got == 0;
        }
        Ok(true)
    }

    /// Finds the next page with a good checksum and puts it in `out`; false at the end.
    fn next_page(&mut self) -> io::Result<bool> {
        loop {
            if !self.fill(27)? {
                return Ok(false);
            }
            if &self.buf[self.pos..self.pos + 4] != b"OggS" {
                self.pos += 1;
                continue;
            }
            let segments = usize::from(self.buf[self.pos + 26]);
            if !self.fill(27 + segments)? {
                return Ok(false);
            }
            let header = &self.buf[self.pos..self.pos + 27 + segments];
            let body: usize = header[27..].iter().map(|&s| usize::from(s)).sum();
            let len = 27 + segments + body;
            if !self.fill(len)? {
                return Ok(false);
            }
            let page = &self.buf[self.pos..self.pos + len];
            if ogg_crc(page) == u32::from_le_bytes([page[22], page[23], page[24], page[25]]) {
                self.out.clear();
                self.out.extend_from_slice(page);
                self.out_pos = 0;
                self.pos += len;
                return Ok(true);
            }
            self.pos += 1;
        }
    }
}

impl Read for OggPages {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.out_pos == self.out.len() && !self.next_page()? {
            return Ok(0);
        }
        let n = buf.len().min(self.out.len() - self.out_pos);
        buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}

impl Seek for OggPages {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "not seekable"))
    }
}

impl MediaSource for OggPages {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// The Ogg page checksum (CRC-32, polynomial 0x04c11db7, not reflected, starting at 0) of a
/// page, counting its checksum field as zeros.
fn ogg_crc(page: &[u8]) -> u32 {
    crc_update(crc_update(crc_update(0, &page[..22]), &[0; 4]), &page[26..])
}

/// The Ogg checksum `crc` carried on over `bytes`.
fn crc_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc = (crc << 8) ^ CRC_TABLE[usize::from((crc >> 24) as u8 ^ byte)];
    }
    crc
}

/// The checksum of each byte value, eight bits at a time.
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};
