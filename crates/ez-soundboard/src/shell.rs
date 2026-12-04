//! The window's life. Closed to the tray, the window itself goes (and with it the
//! graphics driver's memory); the app keeps playing hotkeys and answering the tray and the
//! socket without it, and a Show opens a new window on the same app.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui;

use crate::tray::{Tray, TrayEvent};
use crate::App;

/// How the app reaches its window from any thread, whether one is open or not. Cheap to
/// clone: every clone is the same shell.
#[derive(Clone)]
pub struct Shell(Arc<Inner>);

struct Inner {
    /// The open window's context; none while closed to the tray.
    ctx: Mutex<Option<egui::Context>>,
    /// A Show came while no window could take it.
    show: AtomicBool,
    /// Wakes the app while no window is open; holds at most one wake.
    woken: SyncSender<()>,
}

/// What the app does next while closed to the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Stay,
    Show,
    Quit,
}

impl Shell {
    /// A shell with no window yet, and what wakes the app while none is open.
    pub fn new() -> (Shell, Receiver<()>) {
        let (woken, wakes) = mpsc::sync_channel(1);
        let inner = Inner {
            ctx: Mutex::new(None),
            show: AtomicBool::new(false),
            woken,
        };
        (Shell(Arc::new(inner)), wakes)
    }

    /// The window that opened on `ctx` takes the wakes and commands from now on.
    pub fn attach(&self, ctx: egui::Context) {
        self.0.show.store(false, Ordering::Release);
        *self.ctx() = Some(ctx);
    }

    /// The window closed: the app wakes through the shell's receiver.
    pub(crate) fn detach(&self) {
        *self.ctx() = None;
    }

    /// Has the app look at its news (a sound ended, a key pressed, a tray click).
    pub fn wake(&self) {
        if let Some(ctx) = &*self.ctx() {
            ctx.request_repaint();
        }
        let _ = self.0.woken.try_send(());
    }

    /// A waker for the threads that bring news.
    pub(crate) fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let shell = self.clone();
        Arc::new(move || shell.wake())
    }

    /// Brings the window back: out of the tray (opening a new one), the taskbar, and to
    /// the front.
    pub fn show(&self) {
        self.0.show.store(true, Ordering::Release);
        if let Some(ctx) = &*self.ctx() {
            crate::remote::show_window(ctx);
        }
        self.wake();
    }

    /// Closes the window, if one is open; the app quits if it was marked as quitting.
    pub fn close(&self) {
        if let Some(ctx) = &*self.ctx() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.wake();
    }

    /// Whether a Show came since the last call (or since a window opened).
    pub(crate) fn take_show(&self) -> bool {
        self.0.show.swap(false, Ordering::AcqRel)
    }

    fn ctx(&self) -> std::sync::MutexGuard<'_, Option<egui::Context>> {
        self.0.ctx.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs `app` with its window closed to the tray until a Show (open a new window) or a
/// quit. Sleeps between wakes: no timer runs.
pub(crate) fn while_closed(app: &Mutex<App>, shell: &Shell, wakes: &Receiver<()>) -> Next {
    loop {
        let next = app
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed_tick(shell.take_show());
        if next != Next::Stay {
            return next;
        }
        if wakes.recv().is_err() {
            return Next::Quit;
        }
    }
}

impl App {
    /// One look at the news while the window is closed to the tray: the tray's clicks,
    /// ended sounds, pressed hotkeys. `show`: a Show came through the shell.
    pub(crate) fn closed_tick(&mut self, mut show: bool) -> Next {
        let events: Vec<TrayEvent> = self.tray.iter().flat_map(Tray::events).collect();
        for event in events {
            match event {
                TrayEvent::Show => show = true,
                TrayEvent::StopAll => self.engine.stop_all(),
                TrayEvent::Quit => self.quitting = true,
            }
        }
        self.engine.update();
        self.take_presses();
        if self.quitting {
            Next::Quit
        } else if show || !self.hidden {
            Next::Show
        } else {
            Next::Stay
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_window_a_show_is_kept_and_wakes_the_app() {
        let (shell, wakes) = Shell::new();
        shell.show();
        shell.wake();
        assert_eq!(wakes.try_recv(), Ok(()));
        assert!(wakes.try_recv().is_err(), "at most one wake waits");
        assert!(shell.take_show());
        assert!(!shell.take_show());
    }

    #[test]
    fn a_window_opening_drops_an_old_show() {
        let (shell, _wakes) = Shell::new();
        shell.show();
        shell.attach(egui::Context::default());
        assert!(!shell.take_show());
    }

    fn hidden_app() -> (App, std::sync::mpsc::Sender<TrayEvent>) {
        let (tray, clicks) = Tray::fake();
        let app = App {
            tray: Some(tray),
            hidden: true,
            ..App::default()
        };
        (app, clicks)
    }

    #[test]
    fn closed_the_app_stays_until_the_trays_show_or_quit() {
        let (mut app, clicks) = hidden_app();
        assert_eq!(app.closed_tick(false), Next::Stay);
        clicks.send(TrayEvent::StopAll).unwrap();
        assert_eq!(app.closed_tick(false), Next::Stay);
        clicks.send(TrayEvent::Show).unwrap();
        assert_eq!(app.closed_tick(false), Next::Show);
        clicks.send(TrayEvent::Quit).unwrap();
        assert_eq!(app.closed_tick(false), Next::Quit);
        assert!(app.quitting);
    }

    #[test]
    fn closed_the_app_opens_again_on_a_show_from_the_socket() {
        let (mut app, _clicks) = hidden_app();
        assert_eq!(app.closed_tick(true), Next::Show);
        // A Show taken by the closing window's last frame.
        app.hidden = false;
        assert_eq!(app.closed_tick(false), Next::Show);
    }

    #[test]
    fn a_quit_signal_while_closed_ends_the_wait() {
        let (app, _clicks) = hidden_app();
        let app = Arc::new(Mutex::new(app));
        let (shell, wakes) = Shell::new();
        let (a, s) = (app.clone(), shell.clone());
        let quitter = std::thread::spawn(move || {
            a.lock().unwrap().quitting = true;
            s.close();
        });
        assert_eq!(while_closed(&app, &shell, &wakes), Next::Quit);
        quitter.join().unwrap();
    }

    #[test]
    fn closing_to_the_tray_closes_the_window_itself() {
        let (mut app, _clicks) = hidden_app();
        app.hidden = false;
        app.can_hide = true;
        app.settings.close_to_tray = true;
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        let out = ctx.run(input, |ctx| app.tray_and_close(ctx));
        let commands = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        assert!(
            !commands.contains(&egui::ViewportCommand::CancelClose),
            "the close goes ahead: {commands:?}"
        );
        assert!(app.hidden);
        assert!(!app.quitting);
    }

    #[test]
    fn a_quit_that_came_before_the_window_could_hear_it_closes_the_window() {
        // A `quit` on the socket while a new window opens (show, then quit at once) finds
        // no window to close: it only marks the app. The window's next frame closes it.
        let (mut app, _clicks) = hidden_app();
        app.hidden = false;
        app.quitting = true;
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| app.tray_and_close(ctx));
        let commands = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        assert!(
            commands.contains(&egui::ViewportCommand::Close),
            "the window closes: {commands:?}"
        );
    }
}
