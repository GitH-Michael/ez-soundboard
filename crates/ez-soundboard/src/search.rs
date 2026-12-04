//! Search over every tab, the favourites, and the sound button they share with the board.

use std::path::Path;

use eframe::egui::{self, text::LayoutJob};
use ezsb_audio::Engine;
use ezsb_core::{search::search, Sound};

use crate::tabs::BoardTab;
use crate::views::SoundAction;
use crate::{App, Screen};

/// Every text this file shows, in the language now in use (keys in `i18n/strings.toml`).
pub(crate) mod text {
    use ezsb_core::t;

    /// Before the name of a starred sound.
    pub const STAR: &str = "★";

    pub fn search_hint() -> String {
        t!("search.hint")
    }

    pub fn search_tip() -> String {
        t!("search.hover")
    }

    pub fn clear() -> String {
        t!("search.clear")
    }

    pub fn favourites_tab() -> String {
        t!("favourites.tab", star = STAR)
    }

    pub fn favourites_tip() -> String {
        t!("favourites.hover")
    }

    pub fn no_favourites() -> String {
        t!("favourites.none", add = add_favourite())
    }

    pub fn add_favourite() -> String {
        t!("favourites.add")
    }

    pub fn remove_favourite() -> String {
        t!("favourites.remove")
    }

    pub fn stop() -> String {
        t!("common.stop")
    }

    pub fn stop_all() -> String {
        t!("board.stop_all")
    }

    /// `name` marked as a sound that failed to decode.
    pub fn cant_play(name: &str) -> String {
        t!("board.cant_play", name = name)
    }

    pub fn no_match(query: &str) -> String {
        t!("search.no_match", query = query.trim())
    }

    pub fn matches(n: usize) -> String {
        match n {
            1 => t!("search.match_one"),
            n => t!("search.matches", count = n),
        }
    }

    pub fn favourites(n: usize) -> String {
        match n {
            1 => t!("favourites.count_one"),
            n => t!("favourites.count", count = n),
        }
    }

    pub fn output_error(e: &str) -> String {
        t!("board.audio_output", error = e)
    }
}

impl BoardTab {
    pub fn is_favourite(&self, path: &Path) -> bool {
        self.sound_config(path).is_some_and(|s| s.favourite)
    }

    /// Stars or unstars a sound. An entry left with only defaults is dropped.
    pub fn set_favourite(&mut self, path: &Path, on: bool) {
        if let Some(sound) = self.sound_config_mut(path) {
            sound.favourite = on;
        }
        self.sound_settings.retain(|s| !s.is_default());
    }
}

fn search_id() -> egui::Id {
    egui::Id::new("search-sounds")
}

/// "Stop all" and why the audio output failed, if it did.
pub(crate) fn playback_controls(ui: &mut egui::Ui, engine: &mut Engine, error: Option<&str>) {
    let any = engine.any_playing();
    if ui
        .add_enabled(any, egui::Button::new(text::stop_all()))
        .clicked()
    {
        engine.stop_all();
    }
    if let Some(e) = error {
        ui.colored_label(ui.visuals().error_fg_color, text::output_error(e));
    }
}

impl App {
    /// The search box and, under it, what the board shows: the matches from every tab
    /// while it has text, else the favourites or the active tab.
    pub(crate) fn sounds(&mut self, ui: &mut egui::Ui) {
        self.search_box(ui);
        ui.add_space(4.0);
        if !self.query.trim().is_empty() {
            self.search_results(ui);
        } else if self.screen == Screen::Favourites {
            self.favourites(ui);
        } else {
            self.board(ui);
        }
    }

    /// The "★ Favourites" entry of the tab bar.
    pub(crate) fn favourites_tab(&mut self, ui: &mut egui::Ui) {
        ui.selectable_value(&mut self.screen, Screen::Favourites, text::favourites_tab())
            .on_hover_text(text::favourites_tip());
    }

    fn search_box(&mut self, ui: &mut egui::Ui) {
        let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);
        if ui.input_mut(|i| i.consume_shortcut(&shortcut)) {
            ui.memory_mut(|m| m.request_focus(search_id()));
        }
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.query)
                .id(search_id())
                .hint_text(text::search_hint())
                .desired_width(280.0);
            let response = ui.add(field).on_hover_text(text::search_tip());
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let free = ui.memory(|m| m.focused().is_none()) && !egui::Popup::is_any_open(ui.ctx());
            if escape && (response.has_focus() || response.lost_focus() || free) {
                self.query.clear();
            }
            if !self.query.is_empty() && ui.small_button(text::clear()).clicked() {
                self.query.clear();
            }
        });
    }

    /// Every sound of every tab as (tab, sound) indices, tab by tab in each tab's order.
    fn all_sounds(&self) -> Vec<(usize, usize)> {
        let tabs = self.tabs.iter().enumerate();
        tabs.flat_map(|(t, e)| (0..e.tab.sounds.len()).map(move |s| (t, s)))
            .collect()
    }

    fn search_results(&mut self, ui: &mut egui::Ui) {
        let all = self.all_sounds();
        let names = all
            .iter()
            .map(|&(t, s)| self.tabs[t].tab.sounds[s].name.as_str());
        let found: Vec<_> = search(&self.query, names)
            .into_iter()
            .map(|i| all[i])
            .collect();
        self.list_header(ui, &text::matches(found.len()));
        if found.is_empty() {
            ui.label(text::no_match(&self.query));
        }
        self.sound_list(ui, &found);
    }

    fn favourites(&mut self, ui: &mut egui::Ui) {
        let starred: Vec<_> = self
            .all_sounds()
            .into_iter()
            .filter(|&(t, s)| self.tabs[t].is_favourite(&self.tabs[t].tab.sounds[s].path))
            .collect();
        self.list_header(ui, &text::favourites(starred.len()));
        if starred.is_empty() {
            ui.label(text::no_favourites());
        }
        self.sound_list(ui, &starred);
    }

    /// "Stop all" on the left, `count` on the right.
    fn list_header(&mut self, ui: &mut egui::Ui, count: &str) {
        ui.horizontal(|ui| {
            playback_controls(ui, &mut self.engine, self.output_error.as_deref());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(count);
            });
        });
        ui.add_space(4.0);
    }

    /// The buttons of `sounds` ((tab, sound) indices), each naming its tab.
    fn sound_list(&mut self, ui: &mut egui::Ui, sounds: &[(usize, usize)]) {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for &(t, s) in sounds {
                let sound = &self.tabs[t].tab.sounds[s];
                action = self.sound_button(ui, t, sound, true).or(action.take());
            }
        });
        if let Some(action) = action {
            self.sound_action(action);
        }
    }

    /// One sound's button: plays on click, a "Stop" beside it while playing, the
    /// favourite in its right-click menu. A sound that can't play is greyed out and says
    /// why on hover. `with_tab` adds the tab's name, for lists across tabs.
    pub(crate) fn sound_button(
        &self,
        ui: &mut egui::Ui,
        tab: usize,
        sound: &Sound,
        with_tab: bool,
    ) -> Option<SoundAction> {
        let entry = &self.tabs[tab];
        let favourite = entry.is_favourite(&sound.path);
        let mut name = sound.name.clone();
        if favourite {
            name = format!("{} {name}", text::STAR);
        }
        let reason = self.unplayable.get(&sound.path);
        if reason.is_some() {
            name = text::cant_play(&name);
        }
        let label = button_text(ui, name, with_tab.then_some(entry.tab.name.as_str()));
        let playing = self.engine.is_playing(&sound.path);
        // A sound that can't play is drawn greyed but stays enabled, so its right-click
        // menu still opens (a broken favourite can be unstarred); a click plays nothing.
        let response = match reason {
            Some(reason) => ui
                .scope(|ui| {
                    let weak = ui.visuals().weak_text_color();
                    ui.visuals_mut().override_text_color = Some(weak);
                    ui.add(egui::Button::new(label))
                })
                .inner
                .on_hover_text(reason),
            None => ui.add(egui::Button::new(label).selected(playing)),
        };
        let mut action = (response.clicked() && reason.is_none()).then(|| SoundAction::Play {
            tab,
            path: sound.path.clone(),
        });
        response.context_menu(|ui| {
            let item = match favourite {
                true => text::remove_favourite(),
                false => text::add_favourite(),
            };
            if ui.button(item).clicked() {
                action = Some(SoundAction::Favourite {
                    tab,
                    path: sound.path.clone(),
                    on: !favourite,
                });
            }
        });
        if playing && ui.small_button(text::stop()).clicked() {
            action = Some(SoundAction::Stop(sound.path.clone()));
        }
        action
    }
}

/// `name`, then `tab` in the weak colour after a dot.
fn button_text(ui: &egui::Ui, name: String, tab: Option<&str>) -> egui::WidgetText {
    let Some(tab) = tab else {
        return name.into();
    };
    let style = ui.style();
    let mut job = LayoutJob::default();
    let font = egui::FontSelection::Default;
    egui::RichText::new(name).append_to(&mut job, style, font.clone(), egui::Align::Center);
    egui::RichText::new(format!(" · {tab}"))
        .color(ui.visuals().weak_text_color())
        .append_to(&mut job, style, font, egui::Align::Center);
    job.into()
}
