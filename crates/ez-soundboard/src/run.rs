//! Running the app: its windows, the time between them in the tray, and its end.

use super::*;

impl App {
    /// The app ends: the virtual mic and the tray icon go.
    pub(crate) fn end(&mut self) {
        self.end_virtual_mic();
        // Windows leaves an ended app's icon in the notification area until the mouse
        // passes over it: take it down here.
        #[cfg(windows)]
        {
            self.tray = None;
        }
    }
}

impl App {
    /// Takes the virtual mic down, putting the user's default microphone back; returns
    /// once that is done. Closing the window and the quit signals (see [`signals`]) end
    /// here.
    pub(crate) fn end_virtual_mic(&mut self) {
        self.virtual_mic = None;
    }
}

/// How long a start to the tray waits for the tray icon to come up.
const TRAY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// What a start to the tray (`--tray`, the sign-in start) does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartToTray {
    /// The tray is still starting: look again at the next frame.
    Wait,
    /// Close the window to the tray.
    Hide,
    /// Keep the window: closing it would quit (no tray icon, "Close to tray" off, or a
    /// window that can't hide), and the app is never left running with no way back.
    Show,
}

/// What a start to the tray does, with the tray `starting` or not, the wait `timed_out` or
/// not, and what closing would do now ([`tray::close_action`]).
pub fn start_to_tray(starting: bool, timed_out: bool, close: tray::CloseAction) -> StartToTray {
    match close {
        tray::CloseAction::Hide => StartToTray::Hide,
        tray::CloseAction::Quit if starting && !timed_out => StartToTray::Wait,
        tray::CloseAction::Quit => StartToTray::Show,
    }
}

impl App {
    /// Starts straight to the tray, as the sign-in start does (`--tray`): the first window
    /// closes to it once the tray icon is up.
    pub fn start_to_tray(&mut self, on: bool) {
        self.to_tray_at_start = on.then(|| std::time::Instant::now() + TRAY_WAIT);
    }

    /// A start to the tray closes the first window to it as soon as the tray icon is up;
    /// when closing would quit instead, the window stays.
    pub(crate) fn hide_to_tray_at_start(&mut self, ctx: &egui::Context) {
        let Some(until) = self.to_tray_at_start else {
            return;
        };
        let starting = self.tray.as_ref().is_some_and(tray::Tray::starting);
        let icon_shown = self.tray.as_ref().is_some_and(tray::Tray::icon_shown);
        let close = tray::close_action(self.settings.close_to_tray, icon_shown, self.can_hide);
        match start_to_tray(starting, std::time::Instant::now() >= until, close) {
            StartToTray::Wait => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            StartToTray::Hide => {
                self.to_tray_at_start = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            StartToTray::Show => self.to_tray_at_start = None,
        }
    }
}

/// The app as the window draws it, shared with the socket's threads (see [`serve`]).
struct Window(Arc<Mutex<App>>);

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if timing::on() {
            let pressed = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::PointerButton { .. } | egui::Event::Key { .. }
                    )
                })
            });
            timing::mark(if pressed { "input" } else { "frame" });
        }
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .update(ctx, frame);
        timing::mark("updated");
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on_exit(gl);
    }
}

/// Opens the window on the tabs saved in `store` plus `tab` (for this run only) and runs
/// until it quits, taking commands from `server`. eframe repaints only on input events and
/// when the audio engine, the folder dialog or an arriving command wakes it: no timer
/// runs. Closed to the tray, the window itself goes and the app waits for a wake without
/// one (see [`shell`]); a Show opens a new window on the same app. With `to_tray`, the
/// first window closes to the tray as soon as it can (see [`App::start_to_tray`]).
pub fn run(
    tab: Option<Tab>,
    store: Option<ConfigStore>,
    output: Box<dyn Output>,
    server: Option<ipc::Server>,
    to_tray: bool,
) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id(TITLE)
            .with_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        // The window can close to the tray and open again in the same process.
        run_and_return: true,
        ..Default::default()
    };
    let close_to_tray = store
        .as_ref()
        .map_or(AudioSettings::default().close_to_tray, |s| {
            s.config().settings.close_to_tray
        });
    let options = move || {
        // eframe's clone of the options leaves the window system out: set it each time.
        let mut options = options.clone();
        tray::choose_window_system(&mut options, close_to_tray);
        options
    };
    let (shell, wakes) = Shell::new();
    let mut start = Some((tab, store, output, server));
    let mut running: Option<Arc<Mutex<App>>> = None;
    loop {
        let opened = eframe::run_native(
            TITLE,
            options(),
            Box::new(|cc| {
                shell.attach(cc.egui_ctx.clone());
                let app = match (running.clone(), start.take()) {
                    (Some(app), _) => app,
                    (None, Some((tab, store, output, server))) => {
                        let app = start_app(cc, &shell, tab, store, output, server)?;
                        app.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .start_to_tray(to_tray);
                        running = Some(app.clone());
                        app
                    }
                    (None, None) => unreachable!("the app starts with the first window"),
                };
                app.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .open_window(cc);
                Ok(Box::new(Window(app)))
            }),
        );
        shell.detach();
        opened?;
        let Some(app) = running.clone() else {
            return Ok(());
        };
        if app.lock().unwrap_or_else(PoisonError::into_inner).quitting {
            return Ok(());
        }
        // Closed to the tray: the window's memory is gone, give the heap's back too.
        tray::give_memory_back();
        if shell::while_closed(&app, &shell, &wakes) == shell::Next::Quit {
            app.lock().unwrap_or_else(PoisonError::into_inner).end();
            return Ok(());
        }
        app.lock().unwrap_or_else(PoisonError::into_inner).hidden = false;
    }
}

/// The app behind the first window: the engine, the virtual mic, the tray, the hotkeys, the
/// socket and the quit signals, all waking it through `shell`.
fn start_app(
    cc: &eframe::CreationContext<'_>,
    shell: &Shell,
    tab: Option<Tab>,
    store: Option<ConfigStore>,
    output: Box<dyn Output>,
    server: Option<ipc::Server>,
) -> Result<Arc<Mutex<App>>, Box<dyn std::error::Error + Send + Sync>> {
    let mut engine = Engine::new(output);
    engine.set_waker(shell.waker());
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    // Warm, so a click or hotkey after a quiet minute still plays within 50 ms (owner,
    // #17: a little idle CPU is accepted for it).
    engine.set_keep_open(true);
    // Without PipeWire the board still plays; the status line says "not live".
    let setup = mic_setup::default_mic_setup(store.as_ref());
    let virtual_mic = VirtualMic::start(tap, shell.waker(), setup)
        .inspect_err(|e| eprintln!("ez-soundboard: {e}"))
        .ok();
    let mut app = App::new(tab, engine)
        .follow_system_language()
        .with_close_to_tray_at_next_start(tray::wayland_with_xwayland(|name| {
            std::env::var(name).ok()
        }));
    if let Some(mic) = virtual_mic {
        app = app.with_mic_status(mic.status());
        app.virtual_mic = Some(mic);
    }
    if let Some(store) = store {
        app = app.with_config(store);
    }
    app.set_soundux_config(ezsb_core::import::find());
    app.set_system_theme(SystemTheme::listen(cc.egui_ctx.clone()));
    // The tray's menu reads in the saved language from the start.
    ezsb_core::i18n::set_language(app.language().tag);
    app.tray = Some(tray::Tray::start(shell.waker()));
    let (presses, pressed) = std::sync::mpsc::channel();
    let wake = shell.clone();
    let started = ezsb_hotkeys::start(Arc::new(move |id| {
        let _ = presses.send(id);
        wake.wake();
    }));
    if let Some(why) = started.why {
        eprintln!("ez-soundboard: {why}");
    }
    app.set_hotkeys(started.backend, Some(pressed));
    let app = Arc::new(Mutex::new(app));
    on_quit_from_outside(app.clone(), shell.clone());
    if let Some(server) = server {
        serve(server, app.clone(), shell.clone())?;
    }
    Ok(app)
}

impl App {
    /// A window opened on the app (the first, or a new one after the tray): its folder
    /// dialog, theme, fonts and whether it can hide.
    fn open_window(&mut self, cc: &eframe::CreationContext<'_>) {
        self.hidden = false;
        self.set_folder_picker(tabs::dialog_picker(cc.egui_ctx.clone()));
        self.apply_theme(&cc.egui_ctx);
        // A new window has egui's own fonts: the language's are put on it again. The
        // tray already has the language: this sets it on the window.
        self.language.new_window();
        self.sync_language(&cc.egui_ctx);
        // winit can't hide a window on Wayland: there, closing quits (through XWayland it
        // can: see `tray::through_xwayland`).
        self.can_hide = cc
            .window_handle()
            .is_ok_and(|h| !matches!(h.as_raw(), raw_window_handle::RawWindowHandle::Wayland(_)));
    }
}

/// Quits from outside the window (Linux: SIGTERM, SIGINT and SIGHUP; Windows: logoff,
/// shutdown, Ctrl+C) close the window and quit, as the tray's Quit does (never only hiding
/// it to the tray). The user's microphone goes back first, from the caller's thread, so it
/// is back even when the window never gets to close (the desktop gone at log-out, a window
/// that gets no frames).
fn on_quit_from_outside(app: Arc<Mutex<App>>, shell: Shell) {
    let quit = move || {
        let mut app = app.lock().unwrap_or_else(PoisonError::into_inner);
        app.end_virtual_mic();
        app.quitting = true;
        drop(app);
        shell.close();
    };
    #[cfg(target_os = "linux")]
    let caught = signals::on_quit(quit);
    #[cfg(windows)]
    let caught = session_end::on_quit(quit);
    #[cfg(not(any(target_os = "linux", windows)))]
    let caught: std::io::Result<()> = {
        drop(quit);
        Ok(())
    };
    if let Err(e) = caught {
        eprintln!("ez-soundboard: can't catch the quit from outside: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{start_to_tray, StartToTray};
    use crate::tray::CloseAction::{Hide, Quit};

    #[test]
    fn a_start_to_the_tray_hides_once_closing_would_hide() {
        assert_eq!(start_to_tray(false, false, Hide), StartToTray::Hide);
    }

    #[test]
    fn a_start_to_the_tray_waits_for_a_starting_tray_then_keeps_the_window() {
        assert_eq!(start_to_tray(true, false, Quit), StartToTray::Wait);
        assert_eq!(start_to_tray(true, true, Quit), StartToTray::Show);
        // No tray icon, "Close to tray" off or a window that can't hide: never vanish.
        assert_eq!(start_to_tray(false, false, Quit), StartToTray::Show);
    }
}
