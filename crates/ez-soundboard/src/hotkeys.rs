//! Global hotkeys in the window: a key per sound and a stop-all key, kept in the config,
//! registered with the session's backend (`ezsb-hotkeys`), and the dialog that records a
//! combination. With "only for current tab" on, only the open tab's keys are registered
//! (the stop-all key always is), and a key may then be used again in another tab.
//!
//! Where the desktop assigns the keys (the portal) every sound is offered instead, with
//! the config's key as a suggestion, and "only for current tab" leaves other tabs' presses
//! unplayed (see [`desktop`]).

mod desktop;

use std::path::Path;
use std::sync::mpsc::Receiver;

use eframe::egui;
use ezsb_core::t;
use ezsb_hotkeys::{BackendKind, CommandLineOnly, Hotkey, HotkeyBackend, Mods};

use crate::App;

/// What a hotkey does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    StopAll,
    /// Plays the sound with this file name in tab `tab`.
    Sound {
        tab: usize,
        file: String,
    },
}

/// The hotkey state of the window.
pub(crate) struct Hotkeys {
    backend: Box<dyn HotkeyBackend>,
    /// Ids of the keys pressed, from the backend's thread.
    presses: Option<Receiver<u32>>,
    /// What the backend listens for now: a key's id is its place here.
    registered: Vec<(Hotkey, Vec<Target>)>,
    /// The desktop assigns the keys (the backend started on the portal): the actions are
    /// offered to it instead of keys registered.
    desktop: bool,
    /// What the desktop is offered now: an action's id is its place here.
    actions: desktop::Actions,
    /// The keys in the config that can't be read, as the notice words them.
    unreadable: Vec<String>,
    /// The keys the backend refused when they were registered, as the notice words them.
    refused: Vec<String>,
    /// The trouble the notice last showed, so the same trouble isn't shown again after
    /// it was dismissed (when the keys are registered again on closing the dialog).
    shown: Vec<String>,
    /// The dialog recording a key, while it is open.
    capture: Option<Capture>,
}

impl Default for Hotkeys {
    fn default() -> Hotkeys {
        Hotkeys {
            backend: Box::new(CommandLineOnly),
            presses: None,
            registered: Vec::new(),
            desktop: false,
            actions: Vec::new(),
            unreadable: Vec::new(),
            refused: Vec::new(),
            shown: Vec::new(),
            capture: None,
        }
    }
}

/// The open "Set hotkey" dialog.
struct Capture {
    target: Target,
    /// Why the last key pressed wasn't taken.
    warning: Option<String>,
}

/// A wanted key list, and the keys in the config that can't be read.
type Wanted = (Vec<(Hotkey, Vec<Target>)>, Vec<String>);

impl App {
    /// Takes global keys from `backend` from now on; its presses arrive on `presses`.
    pub fn set_hotkeys(&mut self, backend: Box<dyn HotkeyBackend>, presses: Option<Receiver<u32>>) {
        self.hotkeys = Hotkeys {
            desktop: backend.kind() == BackendKind::Portal,
            backend,
            presses,
            ..Hotkeys::default()
        };
    }

    /// Which way global keys reach the app.
    pub fn hotkey_backend(&self) -> BackendKind {
        self.hotkeys.backend.kind()
    }

    /// Plays or stops what the keys pressed since the last frame are for.
    pub(crate) fn take_presses(&mut self) {
        let Some(presses) = &self.hotkeys.presses else {
            return;
        };
        let ids: Vec<u32> = presses.try_iter().collect();
        for id in ids {
            let targets = match self.hotkeys.desktop {
                true => self.desktop_targets(id),
                false => self
                    .hotkeys
                    .registered
                    .get(id as usize)
                    .map(|(_, t)| t.clone()),
            };
            for target in targets.unwrap_or_default() {
                self.fire(target);
            }
        }
    }

    fn fire(&mut self, target: Target) {
        let (tab, file) = match target {
            Target::StopAll => return self.engine.stop_all(),
            Target::Sound { tab, file } => (tab, file),
        };
        let Some(entry) = self.tabs.get(tab) else {
            return;
        };
        let mut sounds = entry.tab.sounds.iter();
        let Some(sound) = sounds.find(|s| s.path.file_name().is_some_and(|n| *n == *file)) else {
            return;
        };
        if !self.unplayable.contains_key(&sound.path) {
            self.play(tab, sound.path.clone());
        }
    }

    /// Registers the keys the config wants now, when they differ from the registered ones.
    /// Keys that can't be read or taken show in the notice, each time that list changes.
    pub(crate) fn sync_hotkeys(&mut self) {
        if self.hotkeys.desktop {
            return self.sync_actions();
        }
        let (wanted, unreadable) = match self.hotkeys.capture {
            // The dialog must see every key, so none is taken while it is open.
            Some(_) => (Vec::new(), self.hotkeys.unreadable.clone()),
            None => self.wanted_hotkeys(),
        };
        if wanted == self.hotkeys.registered && unreadable == self.hotkeys.unreadable {
            return;
        }
        if wanted != self.hotkeys.registered {
            let keys: Vec<(u32, Hotkey)> = (0u32..).zip(wanted.iter().map(|(k, _)| *k)).collect();
            let problems = self.hotkeys.backend.set_keys(&keys);
            let refused = problems.into_iter().map(|problem| {
                let key = wanted[problem.id as usize].0;
                t!("hotkeys.cant_take", key = key, reason = problem.reason)
            });
            let refused: Vec<String> = refused.collect();
            // While the dialog is open nothing is registered, so nothing is refused: the
            // keys refused before stay in the notice.
            if self.hotkeys.capture.is_none() {
                self.hotkeys.refused = refused;
            }
            self.hotkeys.registered = wanted;
        }
        self.hotkeys.unreadable = unreadable;
        let trouble = [
            self.hotkeys.unreadable.clone(),
            self.hotkeys.refused.clone(),
        ]
        .concat();
        if trouble != self.hotkeys.shown && !trouble.is_empty() {
            self.notice = Some(trouble.join("\n"));
        }
        self.hotkeys.shown = trouble;
    }

    fn wanted_hotkeys(&self) -> Wanted {
        let mut keys: Vec<(Hotkey, Vec<Target>)> = Vec::new();
        let mut unreadable = Vec::new();
        for (text, target) in self.assigned() {
            match text.parse::<Hotkey>() {
                Ok(key) => match keys.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, targets)) => targets.push(target),
                    None => keys.push((key, vec![target])),
                },
                Err(reason) => {
                    unreadable.push(t!("hotkeys.unreadable", key = text, reason = reason))
                }
            }
        }
        (keys, unreadable)
    }

    /// Every hotkey that should work now, as written in the config, with what it does.
    fn assigned(&self) -> Vec<(&str, Target)> {
        let mut out = Vec::new();
        if let Some(key) = &self.settings.stop_all_key {
            out.push((key.as_str(), Target::StopAll));
        }
        for (i, entry) in self.tabs.iter().enumerate() {
            if self.settings.hotkeys_tab_only && i != self.active {
                continue;
            }
            for sound in &entry.sound_settings {
                if let Some(key) = &sound.hotkey {
                    let file = sound.file.clone();
                    out.push((key.as_str(), Target::Sound { tab: i, file }));
                }
            }
        }
        out
    }

    /// What else already has `key`, by name, if anything does. With "only for current tab"
    /// on, sounds of other tabs may share a key; the stop-all key never shares.
    fn hotkey_owner(&self, key: &Hotkey, target: &Target) -> Option<String> {
        let same =
            |text: &Option<String>| text.as_deref().and_then(|t| t.parse().ok()) == Some(*key);
        if *target != Target::StopAll && same(&self.settings.stop_all_key) {
            return Some(t!("board.stop_all"));
        }
        for (i, entry) in self.tabs.iter().enumerate() {
            if let Target::Sound { tab, .. } = target {
                if self.settings.hotkeys_tab_only && i != *tab {
                    continue;
                }
            }
            for sound in entry.sound_settings.iter().filter(|s| same(&s.hotkey)) {
                let this = Target::Sound {
                    tab: i,
                    file: sound.file.clone(),
                };
                if this != *target {
                    return Some(self.sound_name(i, &sound.file));
                }
            }
        }
        None
    }

    /// The sound's name as its button shows it; the file name if it is gone.
    fn sound_name(&self, tab: usize, file: &str) -> String {
        let sounds = self
            .tabs
            .get(tab)
            .map(|t| t.tab.sounds.as_slice())
            .unwrap_or_default();
        let sound = sounds
            .iter()
            .find(|s| s.path.file_name().is_some_and(|n| *n == *file));
        sound.map_or_else(|| file.to_owned(), |s| s.name.clone())
    }

    /// The hotkey `target` has now, as written.
    pub(crate) fn hotkey_of(&self, target: &Target) -> Option<&str> {
        match target {
            Target::StopAll => self.settings.stop_all_key.as_deref(),
            Target::Sound { tab, file } => {
                let entry = self.tabs.get(*tab)?;
                let sound = entry.sound_config(Path::new(file))?;
                sound.hotkey.as_deref()
            }
        }
    }

    /// Opens the dialog that records a key for `target`; where the desktop assigns the
    /// keys, the desktop's own dialog instead.
    pub(crate) fn start_capture(&mut self, target: Target) {
        if self.hotkeys.desktop {
            return self.hotkeys.backend.configure();
        }
        self.hotkeys.capture = Some(Capture {
            target,
            warning: None,
        });
    }

    /// Gives `target` the hotkey `key` (`None`: none) and saves it.
    pub(crate) fn set_hotkey(&mut self, target: &Target, key: Option<Hotkey>) {
        let text = key.map(|k| k.to_string());
        match target {
            Target::StopAll => self.settings.stop_all_key = text,
            Target::Sound { tab, file } => {
                let Some(entry) = self.tabs.get_mut(*tab) else {
                    return;
                };
                if let Some(sound) = entry.sound_config_mut(Path::new(file)) {
                    sound.hotkey = text;
                }
                if !entry.saved {
                    return;
                }
            }
        }
        self.save();
    }

    /// The "Set hotkey" dialog, while it is open: the first key pressed with its modifiers
    /// becomes the hotkey unless something else has it; Escape or a click outside cancels.
    pub(crate) fn capture_dialog(&mut self, ctx: &egui::Context) {
        let Some(capture) = &self.hotkeys.capture else {
            return;
        };
        let target = capture.target.clone();
        let pressed = ctx.input_mut(|input| {
            let mut first = None;
            input.events.retain(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => {
                    first = first.or(Some((*key, *modifiers)));
                    false
                }
                egui::Event::Key { .. } => false,
                _ => true,
            });
            first
        });
        let mut done = false;
        if let Some((key, modifiers)) = pressed {
            if key == egui::Key::Escape {
                done = true;
            } else {
                done = self.take_pressed(&target, key, modifiers);
            }
        }
        let title = match &target {
            Target::StopAll => t!("hotkeys.stop_all"),
            Target::Sound { tab, file } => {
                t!("hotkeys.set_for", soundName = self.sound_name(*tab, file))
            }
        };
        let warning = self
            .hotkeys
            .capture
            .as_ref()
            .and_then(|c| c.warning.clone());
        let modal = egui::Modal::new(egui::Id::new("set-hotkey")).show(ctx, |ui| {
            ui.heading(title);
            ui.label(t!("hotkeys.press"));
            if let Some(warning) = warning {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
        });
        if done || modal.should_close() {
            self.hotkeys.capture = None;
        }
    }

    /// Takes the pressed key for `target`, or says in the dialog why not. True: taken.
    fn take_pressed(
        &mut self,
        target: &Target,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> bool {
        // The window doesn't see Super on Linux (egui has no flag for it there), so the
        // backend says. A backend that takes global keys and can't tell refuses the key:
        // Super+B saved as B would take the letter from every app. The command line takes
        // no key, so there the key is kept as the window saw it.
        let super_key = match self.hotkeys.backend.held_super() {
            Some(held) => Some(held),
            None if self.hotkey_backend() == BackendKind::CommandLine => Some(modifiers.mac_cmd),
            None => None,
        };
        let mods = super_key.map(|super_key| Mods {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            super_key,
        });
        let warning = match mods.map(|mods| Hotkey::new(mods, key.name())) {
            None => t!("hotkeys.super_unknown"),
            Some(Err(_)) => t!("hotkeys.not_a_key", key = key.name()),
            Some(Ok(hotkey)) => match self.hotkey_owner(&hotkey, target) {
                Some(owner) => t!("hotkeys.in_use", key = hotkey, owner = owner),
                None => {
                    self.set_hotkey(target, Some(hotkey));
                    return true;
                }
            },
        };
        if let Some(capture) = &mut self.hotkeys.capture {
            capture.warning = Some(warning);
        }
        false
    }

    /// The hotkeys part of the Settings screen: the way keys arrive (with the desktop's
    /// dialog, or the commands to bind by hand), the stop-all key and "only for current
    /// tab".
    pub(crate) fn hotkeys_section(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(t!("hotkeys.section")).strong());
        let kind = self.hotkey_backend();
        let trouble = self.hotkeys.backend.trouble();
        let (method, hint) = match kind {
            BackendKind::X11 => (t!("hotkeys.method_x11"), t!("hotkeys.x11_hint")),
            BackendKind::Windows => (t!("hotkeys.method_windows"), t!("hotkeys.x11_hint")),
            BackendKind::Portal => (t!("hotkeys.method_portal"), String::new()),
            BackendKind::CommandLine => match &trouble {
                Some(reason) => (
                    t!("hotkeys.method_cli"),
                    t!("hotkeys.no_global_keys", reason = reason),
                ),
                None => (t!("hotkeys.method_cli"), t!("hotkeys.cli_hint")),
            },
        };
        ui.label(t!("hotkeys.method", method = method));
        if !hint.is_empty() {
            ui.weak(hint);
        }
        // The desktop's dialog also tries the portal again after it failed.
        if self.hotkeys.desktop {
            self.desktop_keys(ui);
        }
        if kind == BackendKind::CommandLine {
            self.command_panel(ui);
        }
        let current = self.hotkey_of(&Target::StopAll).map(str::to_owned);
        ui.horizontal(|ui| {
            ui.label(format!("{}:", t!("hotkeys.stop_all")));
            ui.monospace(current.clone().unwrap_or_else(|| t!("hotkeys.none")));
            if ui.button(t!("hotkeys.set")).clicked() {
                self.start_capture(Target::StopAll);
            }
            if ui
                .add_enabled(current.is_some(), egui::Button::new(t!("hotkeys.clear")))
                .clicked()
            {
                self.set_hotkey(&Target::StopAll, None);
            }
        });
        let mut tab_only = self.settings.hotkeys_tab_only;
        if ui.checkbox(&mut tab_only, t!("hotkeys.tab_only")).changed() {
            self.settings.hotkeys_tab_only = tab_only;
            self.save();
        }
    }
}
