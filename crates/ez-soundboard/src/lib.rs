//! The ez-soundboard window: a thin egui front end over the library crates.

mod about;
pub mod cable_admin;
pub mod cable_setup;
pub mod cable_unzip;
pub mod command;
mod controls;
pub mod download;
#[cfg(windows)]
pub use ezsb_audio::virtual_mic::endpoints;
mod first_run;
mod fonts;
mod hotkeys;
mod import;
pub mod install;
pub mod ipc;
mod language;
mod mic_setup;
mod probe;
mod remote;
mod run;
mod search;
mod session_end;
mod settings;
mod shell;
#[cfg(target_os = "linux")]
mod signals;
mod sound_settings;
mod strings;
mod tabs;
mod theme;
mod timing;
mod tray;
mod views;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};

pub use command::Command;
pub use remote::serve;
pub use run::run;
pub use shell::Shell;

use eframe::egui;
use ezsb_audio::virtual_mic::{SharedMicStatus, VirtualMic};
use ezsb_audio::{Engine, MicTap, NullOutput, Output, PlayError};
use ezsb_core::{t, AudioSettings, ConfigStore, SortMode, Tab};
use raw_window_handle::HasWindowHandle;

use probe::Probe;
pub use tabs::FolderPicker;
use tabs::{BoardTab, Rename};
use theme::SystemTheme;

/// Window title, also used by the measure and screenshot scripts to find the window.
pub const TITLE: &str = "ez-soundboard";

/// Sample rate of the output used when none is given (tests, `--output null`).
pub const NULL_RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Screen {
    #[default]
    Board,
    /// The starred sounds of every tab.
    Favourites,
    About,
    Settings,
    /// How to use ez-soundboard mic in other apps.
    MicSetup,
}

/// The app state behind the window.
pub struct App {
    screen: Screen,
    tabs: Vec<BoardTab>,
    /// Index into `tabs` of the tab shown on the board.
    active: usize,
    /// Where saved tabs go; none: nothing is saved (tests, or no home folder).
    store: Option<ConfigStore>,
    /// Shown under the tabs until dismissed: config trouble, a folder that couldn't be added.
    notice: Option<String>,
    picker: Option<FolderPicker>,
    /// The folder dialog's answer, while it is open.
    picking: Option<Receiver<Option<PathBuf>>>,
    renaming: Option<Rename>,
    engine: Engine,
    /// Sounds that failed to decode, with the reason.
    unplayable: HashMap<PathBuf, String>,
    /// Why the audio output couldn't open, until a sound plays again.
    output_error: Option<String>,
    /// Volumes, sync, overlap and output device, as the engine has them.
    settings: AudioSettings,
    /// The output devices, looked up while their list is open.
    devices: Option<Vec<String>>,
    /// The background check that marks broken sounds before anyone clicks them.
    probe: Probe,
    /// The desktop's light or dark setting, for the System theme.
    system_theme: SystemTheme,
    /// What the search box holds; while it holds a word, the board shows the matches.
    query: String,
    /// The tray icon, when the window has one.
    tray: Option<tray::Tray>,
    /// The window system lets the window hide (X11, Windows; not Wayland).
    can_hide: bool,
    /// A change of "Close to tray" takes effect at the next start: the window system the
    /// window opened on followed it (see [`tray::through_xwayland`]).
    close_to_tray_at_next_start: bool,
    /// The window is closing for good: the next close isn't turned into hiding.
    quitting: bool,
    /// The window closed to the tray: the app runs on without one (see [`shell`]).
    hidden: bool,
    /// A start to the tray (`--tray`) waits for the tray icon until then.
    to_tray_at_start: Option<std::time::Instant>,
    /// The virtual mic's status, for the status line (default: not live).
    mic_status: SharedMicStatus,
    /// The running virtual mic; dropping it puts the user's default microphone back and
    /// removes it.
    virtual_mic: Option<VirtualMic>,
    /// "Set up the mic" (Windows without VB-CABLE).
    cable_setup: cable_setup::CableSetup,
    /// The first-run screen was opened again after it was finished.
    first_run_reopened: bool,
    /// The first-run screen is not shown by itself in this run (see [`App::without_first_run`]).
    first_run_waived: bool,
    /// The language the window shows, and its font.
    language: language::LanguageState,
    /// The global keys: the backend, what is registered, the "Set hotkey" dialog.
    hotkeys: hotkeys::Hotkeys,
    /// Soundux's config, for "Import from Soundux"; none: no Soundux config was found.
    soundux: Option<PathBuf>,
    /// What the last import from Soundux did.
    imported: Option<import::Outcome>,
    /// What the virtual mic was last told about being the default (tests have no mic).
    #[cfg(test)]
    told_default_mic: std::cell::Cell<Option<bool>>,
}

impl Default for App {
    /// No folder, and an output that plays to nowhere.
    fn default() -> App {
        App::new(None, Engine::new(Box::new(NullOutput::new(NULL_RATE))))
    }
}

impl App {
    /// The board for `tab` (none: the empty board), playing through `engine`. The tab is
    /// shown for this run only: it is not saved (see [`App::with_config`]).
    pub fn new(tab: Option<Tab>, engine: Engine) -> App {
        App {
            screen: Screen::Board,
            tabs: tab.map(BoardTab::unsaved).into_iter().collect(),
            active: 0,
            store: None,
            notice: None,
            picker: None,
            picking: None,
            renaming: None,
            engine,
            unplayable: HashMap::new(),
            output_error: None,
            settings: AudioSettings::default(),
            devices: None,
            probe: Probe::default(),
            system_theme: SystemTheme::default(),
            query: String::new(),
            tray: None,
            can_hide: false,
            close_to_tray_at_next_start: false,
            quitting: false,
            hidden: false,
            to_tray_at_start: None,
            mic_status: SharedMicStatus::default(),
            virtual_mic: None,
            cable_setup: cable_setup::CableSetup::default(),
            first_run_reopened: false,
            first_run_waived: false,
            language: language::LanguageState::default(),
            hotkeys: hotkeys::Hotkeys::default(),
            soundux: None,
            imported: None,
            #[cfg(test)]
            told_default_mic: std::cell::Cell::new(None),
        }
        .queue_probe_all()
    }

    /// Shows the tabs saved in `store` (before the tab given to [`App::new`]), takes its
    /// sound settings and saves every change to either there. If the config can't be
    /// written, the board says why.
    pub fn with_config(mut self, store: ConfigStore) -> App {
        self.apply_settings(store.config().settings.clone());
        let extra = self.tabs.pop();
        self.tabs = store.config().tabs.iter().map(BoardTab::load).collect();
        if let Some(extra) = extra {
            match self.tabs.iter().position(|t| t.is_folder(&extra.tab.path)) {
                Some(i) => self.active = i,
                None => {
                    self.tabs.push(extra);
                    self.active = self.tabs.len() - 1;
                }
            }
        }
        self.notice = store.problem().map(str::to_owned);
        self.store = Some(store);
        self.probe = Probe::default();
        self.queue_probe_all()
    }

    /// Queues every tab's sounds for the background check.
    fn queue_probe_all(mut self) -> App {
        for i in 0..self.tabs.len() {
            self.queue_probe(i);
        }
        self
    }

    /// Queues tab `i`'s sounds for the background check.
    pub(crate) fn queue_probe(&mut self, i: usize) {
        let sounds = &self.tabs[i].tab.sounds;
        self.probe.queue(sounds.iter().map(|s| s.path.clone()));
    }

    /// Sets what "Add folder…" opens. Without one the button is off.
    pub fn set_folder_picker(&mut self, picker: FolderPicker) {
        self.picker = Some(picker);
    }

    /// The same app with `settings` (saved ones, say) in place of the defaults.
    pub fn with_settings(mut self, settings: AudioSettings) -> App {
        self.apply_settings(settings);
        self
    }

    /// The same app showing `status` in its status line (the virtual mic's, or a test's).
    pub fn with_mic_status(mut self, status: SharedMicStatus) -> App {
        self.mic_status = status;
        self
    }

    /// The same app downloading VB-CABLE's pack from another place (its URL and SHA256 in
    /// hex) and setting it up with another runner, in place of VB-Audio's and the admin step
    /// (tests).
    pub fn with_cable_setup(mut self, url: &str, sha256: &str, runner: cable_setup::Runner) -> App {
        let pack = cable_setup::Pack {
            url: url.into(),
            sha256: sha256.into(),
        };
        self.cable_setup = cable_setup::CableSetup::with(Some(pack), runner);
        self
    }

    /// The same app with another way to tidy the cable in place of the admin step (tests).
    pub fn with_cable_tidy(mut self, tidier: cable_setup::Tidier) -> App {
        self.cable_setup.set_tidier(tidier);
        self
    }

    /// The volumes, sync, overlap and output device as they are now (for saving).
    pub fn settings(&self) -> &AudioSettings {
        &self.settings
    }

    /// Draws the whole window into `ui`.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.apply_theme(ui.ctx());
        self.sync_language(ui.ctx());
        self.engine.update();
        self.take_presses();
        // Before any widget, so the dialog takes the keys pressed this frame.
        self.capture_dialog(ui.ctx());
        self.poll_picker();
        if self.show_first_run() {
            self.first_run_screen(ui);
        } else {
            self.window(ui);
        }
        // Last, so a tab added or refreshed in this frame is checked straight away, and a
        // key set or a tab switched to in this frame is registered.
        self.probe.poll(ui.ctx(), &mut self.unplayable);
        self.sync_hotkeys();
    }

    /// The tab bar, the notice, the screen chosen and the status line.
    fn window(&mut self, ui: &mut egui::Ui) {
        self.tab_bar(ui);
        if let Some(notice) = &self.notice {
            let mut dismiss = false;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
                dismiss = ui.small_button(t!("common.dismiss")).clicked();
            });
            if dismiss {
                self.notice = None;
            }
        }
        ui.separator();
        match self.screen {
            Screen::Board | Screen::Favourites => {
                self.audio_controls(ui);
                ui.separator();
                self.sounds(ui);
            }
            Screen::About => about::show(ui),
            Screen::Settings => self.settings_screen(ui),
            Screen::MicSetup => self.mic_setup_screen(ui),
        }
        self.mic_status_line(ui);
    }

    /// Whether any tab's sounds are still being checked in the background.
    pub fn is_probing(&self) -> bool {
        self.probe.is_busy()
    }

    /// "Virtual mic: live / not live" and the real mic that feeds it.
    fn mic_status_line(&self, ui: &mut egui::Ui) {
        let status = self
            .mic_status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        ui.separator();
        ui.horizontal(|ui| {
            if status.live {
                ui.label(t!("mic.live"));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, t!("mic.not_live"));
            }
            ui.separator();
            ui.label(match &status.real_mic {
                Some(name) => t!("mic.real", name = name),
                None => t!("mic.no_real"),
            });
        });
    }

    fn board(&mut self, ui: &mut egui::Ui) {
        let Some(entry) = self.tabs.get(self.active) else {
            ui.label(t!("board.no_tabs", add = t!("tabs.add")));
            return;
        };
        let mut refresh = false;
        let mut sort = entry.tab.sort;
        let mut view = self.settings.view;
        ui.horizontal(|ui| {
            search::playback_controls(ui, &mut self.engine, self.output_error.as_deref());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                refresh = ui
                    .button(t!("common.refresh"))
                    .on_hover_text(t!("board.refresh_hover"))
                    .clicked();
                egui::ComboBox::from_id_salt("sort")
                    .selected_text(sort_label(sort))
                    .show_ui(ui, |ui| {
                        for mode in SortMode::ALL {
                            ui.selectable_value(&mut sort, mode, sort_label(mode));
                        }
                    });
                ui.label(format!("{}:", t!("board.sort")));
                ui.separator();
                views::view_toggle(ui, &mut view);
            });
        });
        ui.add_space(4.0);
        let tab = &entry.tab;
        if let Some(error) = &entry.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if tab.sounds.is_empty() {
            ui.label(t!("board.empty_folder", path = tab.path.display()));
        }
        let sound_action = self.sound_view(ui);
        if sort != entry.tab.sort {
            self.set_sort(self.active, sort);
        }
        if view != self.settings.view {
            self.settings.view = view;
            self.save();
        }
        if refresh {
            self.refresh(self.active);
        }
        if let Some(action) = sound_action {
            self.sound_action(action);
        }
    }

    /// Plays the sound at `path` at its own volume in tab `tab`, the tab it was played from.
    fn play(&mut self, tab: usize, path: PathBuf) {
        let gain = AudioSettings::gain(self.sound_volume(tab, &path));
        timing::mark("play");
        match self.engine.play_with_gain(&path, gain) {
            Ok(_) => self.output_error = None,
            Err(PlayError::Decode(e)) => {
                self.unplayable.insert(path, e.reason);
            }
            Err(PlayError::Output(e)) => self.output_error = Some(e.to_string()),
        }
        timing::mark("played");
    }
}

/// How a sort mode reads in the menu.
fn sort_label(mode: SortMode) -> String {
    t!(match mode {
        SortMode::NameAsc => "sort.name_asc",
        SortMode::NameDesc => "sort.name_desc",
        SortMode::DateAsc => "sort.date_asc",
        SortMode::DateDesc => "sort.date_desc",
    })
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Before anything is drawn, so a theme the desktop just changed shows whole.
        self.apply_theme(ctx);
        self.hide_to_tray_at_start(ctx);
        self.tray_and_close(ctx);
        egui::CentralPanel::default().show(ctx, |ui| self.ui(ui));
    }

    /// The window closes: the virtual mic goes now, putting the user's default microphone
    /// back (eframe may not drop the app before the process ends).
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.hidden && !self.quitting {
            // Closed to the tray: the app runs on.
            return;
        }
        self.end();
    }
}
