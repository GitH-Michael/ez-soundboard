//! Runs the commands that arrive over the socket against the app.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui;

use crate::command::{self, Command};
use crate::ipc;
use crate::tabs::BoardTab;
use crate::{App, Shell};

/// Answers the commands that reach `server` on the socket's own threads, against `app`
/// (the one the window draws), so a command never waits for a frame: a minimised or
/// hidden window may get none for a long time (Wayland). `show` asks the window, through
/// `shell`, to come forward (out of the tray too, opening a new one) when it next runs;
/// `quit` asks it to close (and really quit, not hide to the tray); every command wakes it.
pub fn serve(server: ipc::Server, app: Arc<Mutex<App>>, shell: Shell) -> io::Result<()> {
    server.spawn(move |command| {
        let reply = app
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .handle(command);
        // After `handle`, so a `quit` has marked the app as quitting before the window
        // sees the close (else close-to-tray would only hide it).
        match command {
            Command::Show => shell.show(),
            Command::Quit => shell.close(),
            _ => shell.wake(),
        }
        reply
    })
}

/// Brings the window back: out of the tray or the taskbar, and to the front. Safe from any
/// thread: the window acts on it in its next frame.
pub(crate) fn show_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

impl App {
    /// Runs `command` as if the user did it in the window; returns the reply text, or why
    /// it failed. `show` only answers here: the window side brings it forward.
    pub fn handle(&mut self, command: &Command) -> Result<String, String> {
        self.engine.update();
        match command {
            Command::Play(target) => {
                let (id, sound) = self.find(target)?;
                if let Some(reason) = self.unplayable.get(&sound.path) {
                    return Err(format!("can't play {}: {reason}", sound.name));
                }
                self.play(id.tab, sound.path.clone());
                if let Some(reason) = self.unplayable.get(&sound.path) {
                    return Err(format!("can't play {}: {reason}", sound.name));
                }
                if let Some(e) = &self.output_error {
                    return Err(format!("audio output: {e}"));
                }
                Ok(format!("playing {id} {}", sound.name))
            }
            Command::Stop(target) => {
                let (id, sound) = self.find(target)?;
                self.engine.stop(&sound.path);
                Ok(format!("stopped {id} {}", sound.name))
            }
            Command::StopAll => {
                self.engine.stop_all();
                Ok("stopped everything".into())
            }
            Command::List => Ok(self.list()),
            Command::Show => Ok("shown".into()),
            Command::Quit => {
                self.quitting = true;
                Ok("quitting".into())
            }
            Command::DefaultMic(on) => {
                self.set_default_mic(*on);
                Ok(format!("default mic {}", if *on { "on" } else { "off" }))
            }
            Command::Status => {
                let playing: Vec<String> = command::sounds(self.tabs())
                    .filter(|(_, s)| self.engine.is_playing(&s.path))
                    .map(|(id, s)| format!("{id} {}", s.name))
                    .collect();
                Ok(if playing.is_empty() {
                    "nothing playing".into()
                } else {
                    playing.join("\n")
                })
            }
        }
    }

    /// Every tab on the board, shown or not, in the tab bar's order.
    fn tabs(&self) -> &[BoardTab] {
        &self.tabs
    }

    fn find(&self, target: &str) -> Result<(command::SoundId, ezsb_core::Sound), String> {
        command::find(self.tabs(), target)
            .map(|(id, sound)| (id, sound.clone()))
            .ok_or_else(|| format!("no sound '{target}'"))
    }

    fn list(&self) -> String {
        let mut lines = Vec::new();
        for (t, tab) in self.tabs().iter().enumerate() {
            lines.push(format!("tab {t} {}", tab.tab.name));
            for (id, sound) in command::sounds(std::slice::from_ref(tab)) {
                let id = command::SoundId { tab: t, ..id };
                let note = if self.unplayable.contains_key(&sound.path) {
                    " (can't play)"
                } else {
                    ""
                };
                lines.push(format!("{id} {}{note}", sound.name));
            }
        }
        if lines.is_empty() {
            "no sounds".into()
        } else {
            lines.join("\n")
        }
    }
}
