//! The tab bar and what changes the tabs: add a folder, remove, rename, refresh, sort.
//! Every change to a saved tab is written to the config straight away.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use ezsb_core::folder::same_folder;
use ezsb_core::{scan_folder, t, SortMode, SoundConfig, Tab, TabConfig};

use crate::{App, Screen};

/// Opens a "choose a folder" dialog. The answer (none: cancelled) comes through the
/// returned channel when the user is done; the window keeps drawing meanwhile.
pub type FolderPicker = Box<dyn FnMut() -> Receiver<Option<PathBuf>> + Send>;

/// The system's folder dialog (through the desktop portal), run on its own thread. It
/// wakes the window when it closes, so nothing polls while it is open.
pub(crate) fn dialog_picker(ctx: egui::Context) -> FolderPicker {
    Box::new(move || {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let folder = rfd::FileDialog::new()
                .set_title(t!("tabs.add_hover"))
                .pick_folder();
            let _ = send.send(folder);
            ctx.request_repaint();
        });
        receive
    })
}

/// A tab on the board.
pub(crate) struct BoardTab {
    pub tab: Tab,
    /// Why the folder couldn't be read (the tab stays, and Refresh tries again).
    pub error: Option<String>,
    /// Kept in the config; false for a tab opened with `--folder`.
    pub saved: bool,
    /// Per-sound settings by file name, as saved (see [`TabConfig::sounds`]).
    pub sound_settings: Vec<SoundConfig>,
}

/// Lets the socket commands look sounds up in the board's tabs.
impl std::borrow::Borrow<Tab> for BoardTab {
    fn borrow(&self) -> &Tab {
        &self.tab
    }
}

impl BoardTab {
    pub fn unsaved(tab: Tab) -> BoardTab {
        BoardTab {
            tab,
            error: None,
            saved: false,
            sound_settings: Vec::new(),
        }
    }

    /// A saved tab: its folder read now, or an empty tab saying why it couldn't be.
    pub fn load(conf: &TabConfig) -> BoardTab {
        let (mut tab, error) = match scan_folder(&conf.path) {
            Ok(tab) => (tab, None),
            Err(e) => {
                let tab = Tab {
                    name: String::new(),
                    path: conf.path.clone(),
                    sort: conf.sort,
                    sounds: Vec::new(),
                };
                (tab, Some(cant_read(&conf.path, &e)))
            }
        };
        tab.name = conf.name.clone();
        tab.set_sort(conf.sort);
        BoardTab {
            tab,
            error,
            saved: true,
            sound_settings: conf.sounds.clone(),
        }
    }

    pub fn is_folder(&self, path: &Path) -> bool {
        same_folder(&self.tab.path, path)
    }

    pub(crate) fn config(&self) -> TabConfig {
        TabConfig {
            name: self.tab.name.clone(),
            path: self.tab.path.clone(),
            sort: self.tab.sort,
            sounds: self.sounds_to_save(),
        }
    }
}

/// A tab name being edited in place.
pub(crate) struct Rename {
    index: usize,
    text: String,
    /// Focus is asked for once, on the first frame.
    started: bool,
}

fn cant_read(path: &Path, e: &std::io::Error) -> String {
    t!("tabs.cant_read", path = path.display(), error = e)
}

enum TabAction {
    Show(usize),
    StartRename(usize),
    Refresh(usize),
    Remove(usize),
}

impl App {
    pub(crate) fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            self.favourites_tab(ui);
            ui.separator();
            for (i, entry) in self.tabs.iter().enumerate() {
                if let Some(rename) = self.renaming.as_mut().filter(|r| r.index == i) {
                    rename_field(ui, rename);
                    continue;
                }
                let selected = self.screen == Screen::Board && self.active == i;
                let mut response = ui.selectable_label(selected, &entry.tab.name);
                if !entry.saved {
                    response = response.on_hover_text(t!("tabs.unsaved"));
                }
                if response.double_clicked() {
                    action = Some(TabAction::StartRename(i));
                } else if response.clicked() {
                    action = Some(TabAction::Show(i));
                }
                response.context_menu(|ui| {
                    if ui.button(t!("tabs.rename")).clicked() {
                        action = Some(TabAction::StartRename(i));
                    }
                    if ui.button(t!("common.refresh")).clicked() {
                        action = Some(TabAction::Refresh(i));
                    }
                    if ui.button(t!("tabs.remove")).clicked() {
                        action = Some(TabAction::Remove(i));
                    }
                });
            }
            add = self.add_folder_button(ui);
            ui.separator();
            ui.selectable_value(&mut self.screen, Screen::Settings, t!("tabs.settings"));
            ui.selectable_value(&mut self.screen, Screen::MicSetup, t!("tabs.mic_setup"));
            ui.selectable_value(&mut self.screen, Screen::About, t!("tabs.about"));
        });
        self.finish_rename(ui);
        match action {
            Some(TabAction::Show(i)) => {
                self.active = i;
                self.screen = Screen::Board;
            }
            Some(TabAction::StartRename(i)) => {
                self.renaming = Some(Rename {
                    index: i,
                    text: self.tabs[i].tab.name.clone(),
                    started: false,
                });
            }
            Some(TabAction::Refresh(i)) => self.refresh(i),
            Some(TabAction::Remove(i)) => self.remove_tab(i),
            None => {}
        }
        if add {
            self.pick_folder();
        }
    }

    /// "Add folder…": off while there is no folder dialog or one is already open. True
    /// when clicked (then call [`App::pick_folder`]).
    pub(crate) fn add_folder_button(&self, ui: &mut egui::Ui) -> bool {
        let can_pick = self.picker.is_some() && self.picking.is_none();
        ui.add_enabled(can_pick, egui::Button::new(t!("tabs.add")))
            .on_hover_text(t!("tabs.add_hover"))
            .clicked()
    }

    /// Opens the folder dialog; the folder chosen becomes a tab (see [`App::poll_picker`]).
    pub(crate) fn pick_folder(&mut self) {
        if let Some(picker) = &mut self.picker {
            self.picking = Some(picker());
            self.poll_picker();
        }
    }

    /// Takes the folder dialog's answer, if it has one.
    pub(crate) fn poll_picker(&mut self) {
        let Some(receive) = &self.picking else {
            return;
        };
        match receive.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) | Ok(None) => self.picking = None,
            Ok(Some(folder)) => {
                self.picking = None;
                self.add_folder(folder);
            }
        }
    }

    /// Adds `folder` as a saved tab and shows it. A folder that already has a tab shows
    /// that tab instead (and saves it, if it was opened for this run only).
    pub(crate) fn add_folder(&mut self, folder: PathBuf) {
        self.screen = Screen::Board;
        if let Some(i) = self.tabs.iter().position(|t| t.is_folder(&folder)) {
            self.active = i;
            if !self.tabs[i].saved {
                self.tabs[i].saved = true;
                self.save();
            }
            return;
        }
        match scan_folder(&folder) {
            Ok(tab) => {
                self.tabs.push(BoardTab {
                    saved: true,
                    ..BoardTab::unsaved(tab)
                });
                self.active = self.tabs.len() - 1;
                // A mark from when this folder was shown before must not stick.
                self.forget_marks(self.active);
                self.queue_probe(self.active);
                self.save();
            }
            Err(e) => self.notice = Some(cant_read(&folder, &e)),
        }
    }

    fn remove_tab(&mut self, i: usize) {
        let entry = self.tabs.remove(i);
        for sound in &entry.tab.sounds {
            self.unplayable.remove(&sound.path);
        }
        if self.active > i || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.renaming = None;
        if entry.saved {
            self.save();
        }
    }

    /// Reads tab `i`'s folder again and checks its sounds again in the background.
    /// Sounds marked unplayable get another chance.
    pub(crate) fn refresh(&mut self, i: usize) {
        // A check still running could mark this tab's sounds with what they were before.
        self.probe.restart();
        self.forget_marks(i);
        let entry = &mut self.tabs[i];
        match entry.tab.refresh() {
            Ok(()) => entry.error = None,
            Err(e) => {
                entry.tab.sounds.clear();
                entry.error = Some(cant_read(&entry.tab.path, &e));
            }
        }
        // Sounds new to the tab may carry a mark from before they left it.
        self.forget_marks(i);
        self.queue_probe(i);
    }

    /// Drops the "can't play" marks of tab `i`'s sounds, before they are checked again.
    pub(crate) fn forget_marks(&mut self, i: usize) {
        for sound in &self.tabs[i].tab.sounds {
            self.unplayable.remove(&sound.path);
        }
    }

    pub(crate) fn set_sort(&mut self, i: usize, sort: SortMode) {
        self.tabs[i].tab.set_sort(sort);
        if self.tabs[i].saved {
            self.save();
        }
    }

    /// Ends an edit of a tab name: Escape cancels; Enter or clicking elsewhere keeps it.
    fn finish_rename(&mut self, ui: &egui::Ui) {
        let Some(rename) = &self.renaming else {
            return;
        };
        let id = rename_id(rename.index);
        if !rename.started || ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let Some(rename) = self.renaming.take() else {
            return;
        };
        let name = rename.text.trim();
        // Taken, so the search box doesn't clear on the same Escape.
        let escape = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape || name.is_empty() {
            return;
        }
        let Some(entry) = self.tabs.get_mut(rename.index) else {
            return;
        };
        if entry.tab.name != name {
            entry.tab.name = name.to_owned();
            if entry.saved {
                self.save();
            }
        }
    }

    /// Writes the saved tabs and the sound settings to the config; a failure shows as the
    /// notice.
    pub(crate) fn save(&mut self) {
        let Some(store) = &mut self.store else {
            return;
        };
        let tabs = self.tabs.iter().filter(|t| t.saved).map(BoardTab::config);
        store.config_mut().tabs = tabs.collect();
        store.config_mut().settings = self.settings.clone();
        if let Err(e) = store.save() {
            self.notice = Some(e);
        }
    }
}

fn rename_id(index: usize) -> egui::Id {
    egui::Id::new(("rename-tab", index))
}

fn rename_field(ui: &mut egui::Ui, rename: &mut Rename) {
    let field = egui::TextEdit::singleline(&mut rename.text)
        .id(rename_id(rename.index))
        .desired_width(140.0);
    let response = ui.add(field);
    if !rename.started {
        response.request_focus();
        rename.started = true;
    }
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
