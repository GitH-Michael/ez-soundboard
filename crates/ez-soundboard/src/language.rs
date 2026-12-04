//! The window's language: the one the settings name, else the system's. Every label is
//! looked up when it is drawn, so a new choice relabels the window on the next frame; a
//! script egui's font lacks gets a system font, loaded only while its language is shown.

use eframe::egui;
use ezsb_core::i18n::{self, Language};

use crate::fonts::{self, FontFile};
use crate::App;

/// What the window shows its strings in, and the font it loaded for them.
pub(crate) struct LanguageState {
    /// The system's language, followed when the settings name none. English until
    /// [`App::follow_system_language`] looks (tests start in English on any machine).
    system: &'static str,
    /// The language the strings and fonts are set up for; none before the first frame.
    shown: Option<&'static str>,
    /// The font language (fontconfig's tag) the window's fonts are set up for, and the
    /// system font found for it (none: no font on the system has its letters).
    font: Option<(&'static str, Option<FontFile>)>,
}

impl Default for LanguageState {
    fn default() -> LanguageState {
        LanguageState {
            system: i18n::ENGLISH,
            shown: None,
            font: None,
        }
    }
}

impl LanguageState {
    /// A new window opened, with egui's own fonts: the next sync sets everything up again.
    pub(crate) fn new_window(&mut self) {
        self.shown = None;
        self.font = None;
    }

    /// The system's language.
    pub fn system(&self) -> &'static Language {
        i18n::find_or_english(self.system)
    }

    /// Whether the window can draw `language`'s letters now: egui's font has them, or the
    /// system font loaded for it does.
    pub fn can_draw(&self, language: &Language) -> bool {
        match language.font {
            None => true,
            Some(lang) => matches!(&self.font, Some((loaded, Some(_))) if *loaded == lang),
        }
    }

    /// Whether the shown language needs a system font and none was found.
    pub fn font_missing(&self) -> bool {
        matches!(&self.font, Some((_, None)))
    }
}

impl App {
    /// The same app, following the system's language when the settings name none.
    pub fn follow_system_language(mut self) -> App {
        self.language.system = i18n::system_language();
        self
    }

    /// The language the window shows: the one chosen, else the system's.
    pub fn language(&self) -> &'static Language {
        let chosen = self.settings.language.as_deref().and_then(i18n::find);
        chosen.unwrap_or_else(|| self.language.system())
    }

    /// Sets the strings and fonts up for the language to show, when it changed.
    pub(crate) fn sync_language(&mut self, ctx: &egui::Context) {
        let language = self.language();
        if self.language.shown == Some(language.tag) {
            return;
        }
        i18n::set_language(language.tag);
        self.language.shown = Some(language.tag);
        if let Some(tray) = &self.tray {
            tray.relabel();
        }
        let loaded = self.language.font.as_ref().map(|(lang, _)| *lang);
        if language.font != loaded {
            self.language.font = match language.font {
                Some(lang) => {
                    let found = fonts::find(lang)
                        .and_then(|font| fonts::with_fallback(&font).map(|defs| (font, defs)));
                    let font = match found {
                        Some((font, defs)) => {
                            ctx.set_fonts(defs);
                            Some(font)
                        }
                        None => {
                            if loaded.is_some() {
                                fonts::reset(ctx);
                            }
                            None
                        }
                    };
                    Some((lang, font))
                }
                None => {
                    fonts::reset(ctx);
                    None
                }
            };
        }
        // Whatever this frame drew before the change is drawn again in the new language.
        ctx.request_repaint();
    }
}
