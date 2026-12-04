//! How the board looks: the view of the sounds and the colour theme. Both are app-wide and
//! saved in the config's `[settings]`.

use serde::{Deserialize, Serialize};

/// How a tab's sounds are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewMode {
    /// One sound per row, full width.
    List,
    /// Big buttons side by side, wrapping into rows.
    #[default]
    Grid,
}

impl ViewMode {
    /// Every view, in the order the toggle shows them.
    pub const ALL: [ViewMode; 2] = [ViewMode::List, ViewMode::Grid];
}

/// The colour theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeChoice {
    /// Follow the desktop's light or dark setting (dark when it has none).
    #[default]
    System,
    /// Always dark.
    Dark,
    /// Always light.
    Light,
}

impl ThemeChoice {
    /// Every theme, in the order the settings show them.
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Dark, ThemeChoice::Light];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_grid_and_system() {
        assert_eq!(ViewMode::default(), ViewMode::Grid);
        assert_eq!(ThemeChoice::default(), ThemeChoice::System);
    }
}
