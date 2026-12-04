//! The About screen: version, licence and credit to Soundux.

use eframe::egui;
use ezsb_core::t;

/// Who is thanked: a name (a string key when it is a description), a link and what they did.
const CREDITS: [(&str, &str, &str); 4] = [
    (
        "Soundux",
        "https://github.com/Soundux/Soundux",
        "about.continues",
    ),
    ("Curve", "https://github.com/Curve", "about.author"),
    ("D3SOX", "https://github.com/D3SOX", "about.author"),
    (
        "about.translators",
        "https://hosted.weblate.org/projects/soundux/",
        "about.translations",
    ),
];

pub fn show(ui: &mut egui::Ui) {
    ui.heading(format!("ez-soundboard {}", env!("CARGO_PKG_VERSION")));
    ui.label(t!("about.tagline"));
    ui.label(t!("about.licence"));
    ui.add_space(8.0);
    ui.label(t!("about.thanks"));
    for (name, url, what) in CREDITS {
        let name = if name.starts_with("about.") {
            t!(name)
        } else {
            name.to_owned()
        };
        ui.horizontal(|ui| {
            ui.hyperlink_to(name, url);
            ui.label(format!("({})", t!(what)));
        });
    }
    ui.add_space(8.0);
    ui.label(t!("about.not_affiliated"));
}
