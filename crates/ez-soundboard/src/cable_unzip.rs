//! Unpacks the flat VB-CABLE zip, with no zip crate.

use std::io::Read;
use std::path::Path;

/// Unpacks a flat zip (stored or deflated files, no folders) into `dir`.
pub fn unzip_to(zip: &[u8], dir: &Path) -> Result<(), String> {
    const END: &[u8] = b"PK\x05\x06";
    let end = zip
        .windows(4)
        .rposition(|w| w == END)
        .ok_or("not a zip file")?;
    let u16_at = |i: usize| -> Result<usize, String> {
        zip.get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
            .ok_or_else(|| "the zip is cut short".to_string())
    };
    let u32_at = |i: usize| -> Result<usize, String> {
        zip.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| "the zip is cut short".to_string())
    };
    let count = u16_at(end + 10)?;
    let mut at = u32_at(end + 16)?;
    for _ in 0..count {
        if zip.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err("the zip's index is broken".into());
        }
        let method = u16_at(at + 10)?;
        let packed = u32_at(at + 20)?;
        let size = u32_at(at + 24)?;
        let name_len = u16_at(at + 28)?;
        let skip = name_len + u16_at(at + 30)? + u16_at(at + 32)?;
        let local = u32_at(at + 42)?;
        let name = zip
            .get(at + 46..at + 46 + name_len)
            .ok_or("the zip is cut short")?;
        let name = String::from_utf8_lossy(name).into_owned();
        at += 46 + skip;
        if name.ends_with('/') {
            continue;
        }
        if name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(format!("unexpected file in the zip: {name}"));
        }
        if zip.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err("the zip's index is broken".into());
        }
        let data = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let data = zip.get(data..data + packed).ok_or("the zip is cut short")?;
        let bytes = match method {
            0 => data.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(data)
                    .read_to_end(&mut out)
                    .map_err(|e| format!("{name}: {e}"))?;
                out
            }
            m => return Err(format!("{name}: packed in a way this can't unpack ({m})")),
        };
        if bytes.len() != size {
            return Err(format!("{name}: wrong size"));
        }
        std::fs::write(dir.join(&name), bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A zip as `zip` writes it: one stored file, one deflated.
    fn zip_of(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for &(name, data, deflate) in files {
            let packed = if deflate {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if deflate { 8 } else { 0 };
            let local = out.len() as u32;
            let sizes = [packed.len() as u32, data.len() as u32];
            out.extend(b"PK\x03\x04\x14\x00\x00\x00");
            out.extend(method.to_le_bytes());
            out.extend([0; 8]); // time, date, crc
            out.extend(sizes[0].to_le_bytes());
            out.extend(sizes[1].to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend([0, 0]);
            out.extend(name.as_bytes());
            out.extend(&packed);
            index.extend(b"PK\x01\x02\x14\x00\x14\x00\x00\x00");
            index.extend(method.to_le_bytes());
            index.extend([0; 8]);
            index.extend(sizes[0].to_le_bytes());
            index.extend(sizes[1].to_le_bytes());
            index.extend((name.len() as u16).to_le_bytes());
            index.extend([0; 12]); // extra, comment, disk, attributes
            index.extend(local.to_le_bytes());
            index.extend(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend(&index);
        out.extend(b"PK\x05\x06\x00\x00\x00\x00");
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((index.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ezsb-unzip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unpacks_stored_and_deflated_files() {
        let text = b"VB-CABLE setup, VB-CABLE setup, VB-CABLE setup".as_slice();
        let zip = zip_of(&[("readme.txt", b"hello", false), ("setup.exe", text, true)]);
        let dir = temp("ok");
        unzip_to(&zip, &dir).unwrap();
        assert_eq!(std::fs::read(dir.join("readme.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dir.join("setup.exe")).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_files_outside_the_folder() {
        let zip = zip_of(&[("../evil.exe", b"x", false)]);
        let dir = temp("evil");
        assert!(unzip_to(&zip, &dir).is_err());
        assert!(unzip_to(b"not a zip", &dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
