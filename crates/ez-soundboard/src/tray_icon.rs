//! The tray's icon drawn in pixels: the fallback when the icon theme lacks the installed
//! `ez-soundboard` icon, and Windows' tray icon.

/// The icon's name in the icon theme: the .deb installs `packaging/<name>.svg` into
/// hicolor, and the .desktop file's `Icon=` names it (a test ties the three together).
#[cfg_attr(windows, allow(dead_code))]
pub(super) const ICON_NAME: &str = "ez-soundboard";

/// The Flatpak's app ID: a Flatpak exports its icon only under this name (the manifest
/// installs `packaging/ez-soundboard.svg` as `<app ID>.svg`; a test ties them together).
#[cfg_attr(windows, allow(dead_code))]
pub(super) const FLATPAK_APP_ID: &str = "io.github.ez_soundboard.EzSoundboard";

/// Whether the app runs in a Flatpak: `info` is the file Flatpak puts there
/// (`/.flatpak-info`).
#[cfg_attr(windows, allow(dead_code))]
pub(super) fn in_flatpak(info: &std::path::Path) -> bool {
    info.exists()
}

/// The icon name the tray asks the desktop for: the app ID in a Flatpak, else [`ICON_NAME`].
#[cfg_attr(windows, allow(dead_code))]
pub(super) fn icon_name(in_flatpak: bool) -> &'static str {
    if in_flatpak {
        FLATPAK_APP_ID
    } else {
        ICON_NAME
    }
}

/// The icon's shape in the units of `packaging/ez-soundboard.svg` (256 square): the
/// built-in drawing below and the installed SVG share these (a test checks the SVG).
const ICON_CENTRE: u32 = 128;
const ICON_DISC_RADIUS: u32 = 120;
const ICON_BLUE: [u8; 3] = [0x2f, 0x6f, 0xd6];
/// The play sign: back top, tip, back bottom.
const ICON_PLAY: [(u32, u32); 3] = [(100, 76), (188, 128), (100, 180)];
/// The play sign's rounded white outline, full width.
const ICON_PLAY_STROKE: u32 = 12;

/// The fallback icon (Windows: the icon), `size` pixels square: a white play sign on a
/// blue disc, ARGB32 in network byte order.
pub(super) fn icon_argb(size: u32) -> Vec<u8> {
    let scale = size as f32 / (2 * ICON_CENTRE) as f32;
    let centre = ICON_CENTRE as f32 * scale;
    let radius = ICON_DISC_RADIUS as f32 * scale;
    let play = ICON_PLAY.map(|(x, y)| (x as f32 * scale, y as f32 * scale));
    let [(left, top), (right, _), _] = play;
    let back_half = centre - top;
    let outline = ICON_PLAY_STROKE as f32 * scale / 2.0;
    let [r, g, b] = ICON_BLUE;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (px - centre, py - centre);
            let in_disc = dx * dx + dy * dy <= radius * radius;
            // A triangle pointing right, narrowing from its back towards the tip.
            let half = (right - px) / (right - left) * back_half;
            let in_triangle = px >= left && px <= right && dy.abs() <= half;
            // The round outline: within its half width of an edge.
            let in_play = in_triangle
                || (0..3)
                    .any(|i| distance_to_edge((px, py), play[i], play[(i + 1) % 3]) <= outline);
            let argb = match (in_disc, in_play) {
                (true, true) => [0xff, 0xff, 0xff, 0xff],
                (true, false) => [0xff, r, g, b],
                (false, _) => [0, 0, 0, 0],
            };
            data.extend_from_slice(&argb);
        }
    }
    data
}

/// How far `p` lies from the line segment from `a` to `b`.
fn distance_to_edge(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * ex + (p.1 - a.1) * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
    let (cx, cy) = (a.0 + t * ex - p.0, a.1 + t * ey - p.1);
    (cx * cx + cy * cy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installed SVG and the built-in drawing share one shape: a change to one side
    /// alone fails here.
    #[test]
    fn the_installed_svg_matches_the_built_in_drawing() {
        let svg = include_str!("../packaging/ez-soundboard.svg");
        let [r, g, b] = ICON_BLUE;
        let c = ICON_CENTRE;
        let circle = format!(
            r##"<circle cx="{c}" cy="{c}" r="{}" fill="#{r:02x}{g:02x}{b:02x}"/>"##,
            ICON_DISC_RADIUS
        );
        assert!(svg.contains(&circle), "the SVG lacks {circle}");
        let [(x0, y0), (x1, y1), (x2, y2)] = ICON_PLAY;
        let play = format!(r##"d="M{x0} {y0} L{x1} {y1} L{x2} {y2} Z" fill="#ffffff""##);
        assert!(svg.contains(&play), "the SVG lacks {play}");
        let outline = format!(
            r##"stroke="#ffffff" stroke-width="{ICON_PLAY_STROKE}"
        stroke-linejoin="round""##
        );
        assert!(svg.contains(&outline), "the SVG lacks {outline}");
        assert!(svg.contains(&format!(r#"viewBox="0 0 {0} {0}""#, 2 * c)));
    }

    /// The name the tray asks the icon theme for is the icon the .deb installs and the
    /// launcher entry shows.
    #[test]
    fn the_tray_names_the_installed_icon() {
        let cargo = include_str!("../Cargo.toml");
        let asset = format!(
            r#"["packaging/{ICON_NAME}.svg", "usr/share/icons/hicolor/scalable/apps/", "644"]"#
        );
        assert!(cargo.contains(&asset), "Cargo.toml doesn't install {asset}");
        let desktop = include_str!("../packaging/ez-soundboard.desktop");
        let line = format!("Icon={ICON_NAME}");
        assert!(
            desktop.lines().any(|l| l == line),
            "the .desktop file lacks {line}"
        );
    }

    /// In a Flatpak the tray names the icon the Flatpak exports: its app ID, which is the
    /// manifest's and the metainfo's ID and the installed SVG's name.
    #[test]
    fn in_a_flatpak_the_tray_names_the_exported_icon() {
        let dir = std::env::temp_dir().join(format!("ezsb-flatpak-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let info = dir.join(".flatpak-info");
        assert!(!in_flatpak(&info));
        assert_eq!(icon_name(false), ICON_NAME);
        std::fs::write(&info, "[Application]\n").unwrap();
        assert!(in_flatpak(&info));
        assert_eq!(icon_name(true), FLATPAK_APP_ID);
        std::fs::remove_dir_all(&dir).unwrap();

        let manifest = include_str!("../packaging/io.github.ez_soundboard.EzSoundboard.yml");
        assert!(manifest
            .lines()
            .any(|l| l == format!("id: {FLATPAK_APP_ID}")));
        let svg = format!(
            "packaging/{ICON_NAME}.svg /app/share/icons/hicolor/scalable/apps/{FLATPAK_APP_ID}.svg"
        );
        assert!(
            manifest.contains(&svg),
            "the manifest doesn't install {svg}"
        );
        assert!(manifest.contains(&format!("--set-icon={FLATPAK_APP_ID} ")));
        let metainfo =
            include_str!("../packaging/io.github.ez_soundboard.EzSoundboard.metainfo.xml");
        assert!(metainfo.contains(&format!("<id>{FLATPAK_APP_ID}</id>")));
    }

    /// The SVG's rounded outline widens the play sign: the drawing widens it too.
    #[test]
    fn the_play_sign_includes_its_outline() {
        // 256 pixels: one pixel per SVG unit. Just left of the back edge (x 100), mid
        // height, lies inside the outline's half width (6) but outside the bare triangle.
        let data = icon_argb(256);
        let at = |x: usize, y: usize| &data[(y * 256 + x) * 4..(y * 256 + x) * 4 + 4];
        assert_eq!(at(96, 128), &[0xff, 0xff, 0xff, 0xff], "outline is white");
        assert_eq!(at(92, 128), &[0xff, 0x2f, 0x6f, 0xd6], "beyond it is blue");
    }

    #[test]
    fn the_fallback_icon_is_square_argb() {
        let data = icon_argb(32);
        assert_eq!(data.len(), 32 * 32 * 4);
        assert_eq!(&data[..4], &[0, 0, 0, 0], "the corner is clear");
        let middle = (16 * 32 + 8) * 4;
        assert_eq!(
            &data[middle..middle + 4],
            &[0xff, 0x2f, 0x6f, 0xd6],
            "blue disc"
        );
    }
}
