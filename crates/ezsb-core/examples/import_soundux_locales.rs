//! Writes `locales/<tag>.json` (what the app loads) from Soundux's locale files and
//! `i18n/strings.toml`. Run after changing either:
//! `cargo run -p ezsb-core --example import_soundux_locales`.

#[path = "../i18n/convert.rs"]
mod convert;

use std::path::Path;

fn main() -> Result<(), String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = convert::generate(&crate_dir.join("i18n"))?;
    let out = crate_dir.join("locales");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    for (name, text) in &files {
        std::fs::write(out.join(name), text).map_err(|e| format!("{name}: {e}"))?;
    }
    println!("wrote {} files to {}", files.len(), out.display());
    Ok(())
}
