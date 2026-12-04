//! A tab's sounds as a list (one per row, full width, name on the left) or a grid (big
//! buttons side by side that wrap into rows), both drawn by one sound button, and the
//! toggle between the two. A sound's right-click menu sets its own volume and its hotkey.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Align2, Atom, Layout, PopupCloseBehavior, Rect, Vec2};
use ezsb_core::settings::MAX_VOLUME;
use ezsb_core::{t, Sound, ViewMode};

use crate::hotkeys::Target;
use crate::{search, strings, App};

/// The smallest grid button; the row's buttons stretch to fill its width.
const GRID_CELL: Vec2 = Vec2::new(150.0, 64.0);
/// The height of a row in the list.
const LIST_ROW_HEIGHT: f32 = 28.0;
/// The volume mark's text size, and its distance from the button's edge.
const MARK_SIZE: f32 = 11.0;
const MARK_INSET: f32 = 6.0;

/// What a sound button asks for this frame; done after the buttons are drawn.
pub(crate) enum SoundAction {
    /// Play the sound at `path` as tab `tab` shows it (at that tab's volume for it).
    Play {
        tab: usize,
        path: PathBuf,
    },
    Stop(PathBuf),
    /// A new volume for the sound at `path` in tab `tab`, and whether to save it (the
    /// slider is let go).
    Volume {
        tab: usize,
        path: PathBuf,
        volume: u8,
        done: bool,
    },
    /// Star (`on`) or unstar the sound at `path` in tab `tab`.
    Favourite {
        tab: usize,
        path: PathBuf,
        on: bool,
    },
    /// Opens the "Set hotkey" dialog for the sound at `path` in tab `tab`.
    SetHotkey {
        tab: usize,
        path: PathBuf,
    },
    /// Takes the sound's hotkey away.
    ClearHotkey {
        tab: usize,
        path: PathBuf,
    },
}

/// How a sound is doing, for its button.
struct SoundState<'a> {
    /// Why it can't play, if it can't.
    unplayable: Option<&'a str>,
    playing: bool,
    volume: u8,
    favourite: bool,
    /// Its hotkey, as written.
    hotkey: Option<&'a str>,
    /// The tab that shows it.
    tab: usize,
}

/// The view toggle, for a right-to-left row: picks into `view`.
pub(crate) fn view_toggle(ui: &mut egui::Ui, view: &mut ViewMode) {
    for mode in ViewMode::ALL.into_iter().rev() {
        ui.selectable_value(view, mode, strings::view_label(mode))
            .on_hover_text(strings::view_hint(mode));
    }
}

impl App {
    /// The active tab's sounds in the chosen view, scrolling when they don't fit.
    pub(crate) fn sound_view(&self, ui: &mut egui::Ui) -> Option<SoundAction> {
        let entry = self.tabs.get(self.active)?;
        let view = self.settings.view;
        let mut action = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (size, per_row) = cell(ui, view);
                for row in entry.tab.sounds.chunks(per_row) {
                    ui.horizontal(|ui| {
                        for sound in row {
                            let state = SoundState {
                                unplayable: self.unplayable.get(&sound.path).map(String::as_str),
                                playing: self.engine.is_playing(&sound.path),
                                volume: entry.volume(&sound.path),
                                favourite: entry.is_favourite(&sound.path),
                                hotkey: entry
                                    .sound_config(&sound.path)
                                    .and_then(|s| s.hotkey.as_deref()),
                                tab: self.active,
                            };
                            if let Some(a) = sound_button(ui, sound, &state, view, size) {
                                action = Some(a);
                            }
                        }
                    });
                }
            });
        action
    }

    /// Does what a sound button asked for.
    pub(crate) fn sound_action(&mut self, action: SoundAction) {
        match action {
            SoundAction::Play { tab, path } => self.play(tab, path),
            SoundAction::Stop(path) => self.engine.stop(&path),
            SoundAction::Volume {
                tab,
                path,
                volume,
                done,
            } => self.set_sound_volume(tab, &path, volume, done),
            SoundAction::Favourite { tab, path, on } => {
                self.tabs[tab].set_favourite(&path, on);
                if self.tabs[tab].saved {
                    self.save();
                }
            }
            SoundAction::SetHotkey { tab, path } => {
                if let Some(target) = hotkey_target(tab, &path) {
                    self.start_capture(target);
                }
            }
            SoundAction::ClearHotkey { tab, path } => {
                if let Some(target) = hotkey_target(tab, &path) {
                    self.set_hotkey(&target, None);
                }
            }
        }
    }
}

/// The hotkey of the sound at `path` in tab `tab`.
fn hotkey_target(tab: usize, path: &Path) -> Option<Target> {
    let file = path.file_name()?.to_string_lossy().into_owned();
    Some(Target::Sound { tab, file })
}

/// The size of one sound button and how many go in a row.
fn cell(ui: &egui::Ui, view: ViewMode) -> (Vec2, usize) {
    let width = ui.available_width();
    match view {
        ViewMode::List => (Vec2::new(width, LIST_ROW_HEIGHT), 1),
        ViewMode::Grid => {
            let gap = ui.spacing().item_spacing.x;
            let fit = ((width + gap) / (GRID_CELL.x + gap)).floor();
            let per_row = (fit as usize).max(1);
            let gaps = gap * (per_row - 1) as f32;
            let w = ((width - gaps) / per_row as f32).max(GRID_CELL.x).floor();
            (Vec2::new(w, GRID_CELL.y), per_row)
        }
    }
}

/// One sound: its button (greyed out with the reason on hover when it can't play), its
/// volume when not 100 %, a Stop button while it plays and the volume menu.
fn sound_button(
    ui: &mut egui::Ui,
    sound: &Sound,
    state: &SoundState<'_>,
    view: ViewMode,
    size: Vec2,
) -> Option<SoundAction> {
    let path = &sound.path;
    let mut text = sound.name.clone();
    if state.favourite {
        text = format!("{} {text}", search::text::STAR);
    }
    if state.unplayable.is_some() {
        text = search::text::cant_play(&text);
    }
    let mark = (state.unplayable.is_none() && state.volume != MAX_VOLUME).then(|| {
        let font = egui::FontId::proportional(MARK_SIZE);
        let colour = ui.visuals().weak_text_color();
        ui.painter()
            .layout_no_wrap(strings::percent(state.volume), font, colour)
    });
    let stop = state.playing.then(|| stop_size(ui));

    // The list keeps room on the right for the volume and Stop; the grid puts them in the
    // corners.
    let extras = egui::Id::new(("sound-extras", path));
    let button = match view {
        ViewMode::List => {
            let mark_w = mark.as_ref().map_or(0.0, |g| g.size().x);
            let stop_w = stop.map_or(0.0, |s| s.x + ui.spacing().item_spacing.x);
            egui::Button::new(text)
                .truncate()
                .right_text(Atom::custom(extras, Vec2::new(mark_w + stop_w, 0.0)))
        }
        ViewMode::Grid => egui::Button::new(text).wrap(),
    };
    let shown = ui
        .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            if state.unplayable.is_some() {
                ui.disable();
            }
            button.min_size(size).selected(state.playing).atom_ui(ui)
        })
        .inner;
    let response = &shown.response;
    if let Some(reason) = state.unplayable {
        response.clone().on_disabled_hover_text(reason);
        return None;
    }
    let mut action = response.clicked().then(|| SoundAction::Play {
        tab: state.tab,
        path: path.clone(),
    });

    let rect = response.rect;
    let (mark_at, stop_rect) = match (view, shown.rect(extras)) {
        (ViewMode::List, Some(extra)) => (
            extra.left_center(),
            Rect::from_min_max(extra.left_top(), rect.right_bottom()),
        ),
        _ => (
            rect.right_top() + Vec2::new(-MARK_INSET, MARK_INSET),
            rect.shrink(MARK_INSET / 2.0),
        ),
    };
    if let Some(mark) = mark {
        let anchor = match view {
            ViewMode::List => Align2::LEFT_CENTER,
            ViewMode::Grid => Align2::RIGHT_TOP,
        };
        let at = anchor.anchor_size(mark_at, mark.size()).min;
        ui.painter()
            .galley(at, mark, ui.visuals().weak_text_color());
    }
    if stop.is_some() {
        // Over the button, in its own Ui so the row's layout doesn't move.
        let layout = Layout::right_to_left(match view {
            ViewMode::List => Align::Center,
            ViewMode::Grid => Align::Max,
        });
        let builder = egui::UiBuilder::new().max_rect(stop_rect).layout(layout);
        let mut over = ui.new_child(builder);
        if over.small_button(search::text::stop()).clicked() {
            action = Some(SoundAction::Stop(path.clone()));
        }
    }
    sound_menu(response, path, state).or(action)
}

/// The size of the small Stop button.
fn stop_size(ui: &egui::Ui) -> Vec2 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let colour = ui.visuals().text_color();
    let text = ui
        .painter()
        .layout_no_wrap(search::text::stop(), font, colour);
    text.size() + Vec2::new(2.0 * ui.spacing().button_padding.x, 0.0)
}

/// The right-click menu: the favourite, the sound's volume (from its next play) and a reset
/// to 100 %.
fn sound_menu(
    response: &egui::Response,
    path: &Path,
    state: &SoundState<'_>,
) -> Option<SoundAction> {
    let mut action = None;
    let mut volume = state.volume;
    egui::Popup::context_menu(response)
        // A tap on the slider must not close it.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let item = match state.favourite {
                true => search::text::remove_favourite(),
                false => search::text::add_favourite(),
            };
            if ui.button(item).clicked() {
                action = Some(SoundAction::Favourite {
                    tab: state.tab,
                    path: path.to_owned(),
                    on: !state.favourite,
                });
                ui.close();
            }
            ui.horizontal(|ui| {
                let label = ui.label(strings::volume());
                let slider = egui::Slider::new(&mut volume, 0..=MAX_VOLUME).suffix(" %");
                let slider = ui
                    .add(slider)
                    .labelled_by(label.id)
                    .on_hover_text(strings::volume_hint());
                if slider.changed() || slider.drag_stopped() {
                    let done = !slider.dragged() || slider.drag_stopped();
                    action = Some(SoundAction::Volume {
                        tab: state.tab,
                        path: path.to_owned(),
                        volume,
                        done,
                    });
                }
            });
            let reset = egui::Button::new(strings::reset_volume());
            if ui.add_enabled(volume != MAX_VOLUME, reset).clicked() {
                action = Some(SoundAction::Volume {
                    tab: state.tab,
                    path: path.to_owned(),
                    volume: MAX_VOLUME,
                    done: true,
                });
            }
            ui.separator();
            let none = t!("hotkeys.none");
            ui.label(format!(
                "{}: {}",
                t!("hotkeys.hotkey"),
                state.hotkey.unwrap_or(&none)
            ));
            let (tab, path) = (state.tab, path.to_owned());
            if ui.button(t!("hotkeys.set")).clicked() {
                action = Some(SoundAction::SetHotkey {
                    tab,
                    path: path.clone(),
                });
                ui.close();
            }
            let clear = egui::Button::new(t!("hotkeys.clear"));
            if ui.add_enabled(state.hotkey.is_some(), clear).clicked() {
                action = Some(SoundAction::ClearHotkey { tab, path });
                ui.close();
            }
        });
    action
}
