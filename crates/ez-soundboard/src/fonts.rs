//! System fonts for the scripts egui's own font lacks (Japanese, Chinese, Arabic, Thai…),
//! found through fontconfig (on Windows: in its font folder) and added to egui's fonts as
//! the last fallback.

use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::Command;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// A font file, and the font's number in it when the file is a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FontFile {
    pub path: PathBuf,
    pub index: u32,
}

/// The name egui knows the system font by.
const SYSTEM_FONT: &str = "system-script";

/// The system font fontconfig picks for the language `lang` (fontconfig's tag: `ja`,
/// `zh-cn`), if one has its letters. Runs `fc-match` once; none when fontconfig is missing.
#[cfg(not(windows))]
pub(crate) fn find(lang: &str) -> Option<FontFile> {
    let out = Command::new("fc-match")
        .args(["-s", "-f", "%{file}\t%{index}\t%{lang}\n"])
        .arg(format!(":lang={lang}:style=Regular"))
        .output()
        .ok()?;
    pick(&String::from_utf8_lossy(&out.stdout), lang)
}

/// The font Windows ships for the language `lang` (fontconfig's tag, as on Linux), from
/// its font folder (`%WINDIR%\Fonts`). Windows has no fontconfig.
#[cfg(windows)]
pub(crate) fn find(lang: &str) -> Option<FontFile> {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    find_in(&PathBuf::from(windir).join("Fonts"), lang)
}

/// The first of [`windows_fonts`] for `lang` that is in the folder `dir`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn find_in(dir: &std::path::Path, lang: &str) -> Option<FontFile> {
    windows_fonts(lang)
        .iter()
        .map(|file| dir.join(file))
        .find(|path| path.is_file())
        .map(|path| FontFile { path, index: 0 })
}

/// The font files of Windows 10 and 11 that have `lang`'s letters, best first: a single
/// font file before a collection (see [`pick`]) where Windows has one as good.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_fonts(lang: &str) -> &'static [&'static str] {
    match lang {
        "ar" | "fa" => &["segoeui.ttf", "tahoma.ttf", "arial.ttf"],
        "ja" => &["YuGothR.ttc", "meiryo.ttc", "msgothic.ttc"],
        "ta" => &["Nirmala.ttf", "Nirmala.ttc", "latha.ttf"],
        "th" => &["LeelawUI.ttf", "leelawad.ttf", "tahoma.ttf"],
        "zh-cn" => &["Deng.ttf", "msyh.ttc", "simsun.ttc"],
        "zh-tw" => &["msjh.ttc", "mingliu.ttc"],
        _ => &[],
    }
}

/// Of `fc-match -s`'s list (file, index and languages per line, best first), the best
/// font that has `lang`'s letters. A single font file comes before a collection (`.ttc`),
/// which holds several fonts and costs several times the memory.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn pick(list: &str, lang: &str) -> Option<FontFile> {
    let mut covering = list.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        let path = parts.next().filter(|p| !p.is_empty())?;
        let index = parts.next()?.parse().ok()?;
        let langs = parts.next()?;
        langs.split('|').any(|l| l == lang).then(|| FontFile {
            path: PathBuf::from(path),
            index,
        })
    });
    let first = covering.next()?;
    if !is_collection(&first) {
        return Some(first);
    }
    Some(covering.find(|f| !is_collection(f)).unwrap_or(first))
}

#[cfg_attr(windows, allow(dead_code))]
fn is_collection(font: &FontFile) -> bool {
    let ext = font.path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ext.eq_ignore_ascii_case("ttc") || ext.eq_ignore_ascii_case("otc")
}

/// egui's own fonts, plus `font` (read from disk) as the last fallback of every family.
/// None when the file can't be read.
pub(crate) fn with_fallback(font: &FontFile) -> Option<FontDefinitions> {
    let bytes = std::fs::read(&font.path).ok()?;
    let mut data = FontData::from_owned(bytes);
    data.index = font.index;
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert(SYSTEM_FONT.to_owned(), std::sync::Arc::new(data));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            list.push(SYSTEM_FONT.to_owned());
        }
    }
    Some(fonts)
}

/// Puts egui's own fonts back (the system font is dropped).
pub(crate) fn reset(ctx: &egui::Context) {
    ctx.set_fonts(FontDefinitions::default());
}

#[cfg(test)]
#[path = "fonts_tests.rs"]
mod tests;
