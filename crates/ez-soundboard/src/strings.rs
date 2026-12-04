//! The words the views, the theme setting and the per-sound volume show, in the language
//! now in use (keys in `i18n/strings.toml`).

use ezsb_core::{t, ThemeChoice, ViewMode};

/// The theme section of the settings screen.
pub(crate) fn theme() -> String {
    t!("settings.theme")
}

/// Under the theme choices.
pub(crate) fn theme_hint() -> String {
    t!("settings.theme_hint")
}

/// The per-sound volume slider in a sound's menu.
pub(crate) fn volume() -> String {
    t!("sound.volume")
}

/// On hover over the slider: what the volume does.
pub(crate) fn volume_hint() -> String {
    t!("sound.volume_hover")
}

/// Sets a sound's volume back to 100 %.
pub(crate) fn reset_volume() -> String {
    t!("sound.reset_volume")
}

/// A volume in percent, as the sound's button shows it.
pub(crate) fn percent(volume: u8) -> String {
    t!("sound.percent", volume = volume)
}

/// A view on the board's toggle.
pub(crate) fn view_label(view: ViewMode) -> String {
    match view {
        ViewMode::List => t!("views.list"),
        ViewMode::Grid => t!("views.grid"),
    }
}

/// What a view on the toggle does, on hover.
pub(crate) fn view_hint(view: ViewMode) -> String {
    match view {
        ViewMode::List => t!("views.list_hover"),
        ViewMode::Grid => t!("views.grid_hover"),
    }
}

/// A theme on the settings screen.
pub(crate) fn theme_label(theme: ThemeChoice) -> String {
    match theme {
        ThemeChoice::System => t!("settings.theme_system"),
        ThemeChoice::Dark => t!("settings.theme_dark"),
        ThemeChoice::Light => t!("settings.theme_light"),
    }
}
