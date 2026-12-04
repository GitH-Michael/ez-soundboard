use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::Duration;

pub const VBCABLE_URL: &str =
    "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip";
pub const VBCABLE_SHA256: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";

const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub fn fetch(url: &str, mut progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    let total = response.body().content_length();
    progress(0, total);
    let mut reader = response.body_mut().with_config().limit(MAX_BYTES).reader();
    let mut bytes = Vec::with_capacity(total.unwrap_or(0).min(MAX_BYTES) as usize);
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        progress(bytes.len() as u64, total);
    }
    if total.is_some_and(|t| t != bytes.len() as u64) {
        return Err("the download was cut short".into());
    }
    Ok(bytes)
}

pub fn matches(bytes: &[u8], hex: &str) -> bool {
    let digest = Sha256::digest(bytes);
    let ours: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    ours.eq_ignore_ascii_case(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_the_right_sha256() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches(b"abc", abc));
        assert!(matches(b"abc", &abc.to_uppercase()));
        assert!(!matches(b"abd", abc));
        assert!(!matches(b"abc", ""));
    }

    #[test]
    fn the_pinned_hash_is_a_sha256() {
        assert_eq!(VBCABLE_SHA256.len(), 64);
        assert!(VBCABLE_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(VBCABLE_URL.starts_with("https://download.vb-audio.com/"));
    }
}
