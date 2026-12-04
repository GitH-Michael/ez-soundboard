//! Where the app doesn't take the keys itself: the desktop's GlobalShortcuts portal, which
//! is offered every sound and stop-all and assigns them keys in its own dialog, and the
//! command line, whose commands Settings lists to bind by hand in the desktop's shortcut
//! settings.

use eframe::egui;
use ezsb_core::t;
use ezsb_hotkeys::{Action, Hotkey};

use super::Target;
use crate::{command, App};

/// The action list the portal is offered: stop-all, then every sound of every tab.
pub(super) type Actions = Vec<(Action, Vec<Target>)>;

impl App {
    /// Offers the portal the actions the board has now, when they differ from the offered
    /// ones (a sound added, renamed, a suggested key changed).
    pub(super) fn sync_actions(&mut self) {
        let wanted = self.wanted_actions();
        if wanted == self.hotkeys.actions {
            return;
        }
        let actions: Vec<Action> = wanted.iter().map(|(action, _)| action.clone()).collect();
        self.hotkeys.backend.set_actions(&actions);
        self.hotkeys.actions = wanted;
    }

    /// What the desktop's press of action `id` plays: a file's action stands for its copy in
    /// every tab that shows its folder, but one press plays it once, the open tab's copy if
    /// it is one, else the first. With "only for current tab", only the open tab's copy:
    /// the desktop has every tab's keys, and those of other tabs wait their turn.
    pub(super) fn desktop_targets(&self, id: u32) -> Option<Vec<Target>> {
        let (_, targets) = self.hotkeys.actions.get(id as usize)?;
        let open = |t: &&Target| matches!(t, Target::Sound { tab, .. } if *tab == self.active);
        let one = match targets.iter().find(open) {
            Some(target) => Some(target),
            None if self.settings.hotkeys_tab_only => {
                targets.iter().find(|t| **t == Target::StopAll)
            }
            None => targets.first(),
        };
        Some(one.cloned().into_iter().collect())
    }

    /// Every action, whether or not the config has a key for it: the desktop's dialog may
    /// give any of them one. An action's id is its place in the list.
    fn wanted_actions(&self) -> Actions {
        let key = |text: Option<&str>| text.and_then(|t| t.parse::<Hotkey>().ok());
        let stop_all = Action {
            id: 0,
            name: "stop-all".into(),
            description: t!("board.stop_all"),
            key: key(self.settings.stop_all_key.as_deref()),
        };
        let mut out: Actions = vec![(stop_all, vec![Target::StopAll])];
        for (tab, entry) in self.tabs.iter().enumerate() {
            for sound in &entry.tab.sounds {
                let Some(file) = sound.path.file_name() else {
                    continue;
                };
                let file = file.to_string_lossy().into_owned();
                let target = Target::Sound { tab, file };
                let name = format!(
                    "sound-{:016x}",
                    fnv1a(sound.path.as_os_str().as_encoded_bytes())
                );
                // The same folder open in two tabs: one action plays it in both.
                if let Some((_, targets)) = out.iter_mut().find(|(a, _)| a.name == name) {
                    targets.push(target);
                    continue;
                }
                let config = entry.sound_config(&sound.path);
                let action = Action {
                    id: out.len() as u32,
                    name,
                    description: t!(
                        "hotkeys.portal_play",
                        sound = sound.name,
                        tab = entry.tab.name
                    ),
                    key: key(config.and_then(|c| c.hotkey.as_deref())),
                };
                out.push((action, vec![target]));
            }
        }
        out
    }

    /// The portal's part of the hotkeys section: the button that opens the desktop's dialog.
    pub(super) fn desktop_keys(&mut self, ui: &mut egui::Ui) {
        ui.weak(t!("hotkeys.portal_hint"));
        if ui.button(t!("hotkeys.portal_set")).clicked() {
            self.hotkeys.backend.configure();
        }
    }

    /// The commands to bind by hand, a line per sound with a button that copies it.
    pub(super) fn command_panel(&self, ui: &mut egui::Ui) {
        ui.label(t!("hotkeys.commands"));
        let mut rows = vec![(t!("board.stop_all"), "ez-soundboard stop-all".to_owned())];
        for (tab, entry) in self.tabs.iter().enumerate() {
            for (index, sound) in entry.tab.sounds.iter().enumerate() {
                // A name another sound has first is played by its id instead.
                let by_name = command::find(&self.tabs, &sound.name)
                    .is_some_and(|(id, _)| id == command::SoundId { tab, sound: index });
                let target = match by_name {
                    true => shell_quote(&sound.name),
                    false => format!("{tab}:{index}"),
                };
                rows.push((sound.name.clone(), format!("ez-soundboard play {target}")));
            }
        }
        egui::Grid::new("hotkey-commands")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for (name, line) in rows {
                    ui.label(name);
                    ui.monospace(&line);
                    if ui.small_button(t!("hotkeys.copy")).clicked() {
                        ui.ctx().copy_text(line);
                    }
                    ui.end_row();
                }
            });
    }
}

/// 64-bit FNV-1a: a short name that stays the same for the same file from run to run.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// `text` as one word for a POSIX shell: as it is when it is safe so, else in single quotes.
fn shell_quote(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:,+@%".contains(c);
    if !text.is_empty() && text.chars().all(safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_quoted_only_when_the_shell_needs_it() {
        assert_eq!(shell_quote("airhorn"), "airhorn");
        assert_eq!(shell_quote("air horn"), "'air horn'");
        assert_eq!(shell_quote("don't"), r"'don'\''t'");
        assert_eq!(shell_quote("$HOME"), "'$HOME'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn the_name_of_a_file_stays_the_same() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(fnv1a(b"/s/a.ogg"), fnv1a(b"/s/b.ogg"));
    }
}
