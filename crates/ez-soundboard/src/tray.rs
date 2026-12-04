//! The tray icon with Show, Stop all and Quit, and what closing the window does.
//!
//! On Linux the icon is a StatusNotifierItem on the session D-Bus (`ksni`, no GTK): the
//! desktop's tray (the StatusNotifierWatcher) shows it. On Windows it is a `tray-icon` in
//! the notification area (see `tray_windows.rs`). Its menu only sends a [`TrayEvent`] and
//! wakes the window, which acts on it in its next frame.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui;
use ezsb_core::t;

use crate::App;

#[cfg(windows)]
#[path = "tray_windows.rs"]
mod windows;

#[cfg(any(target_os = "linux", windows))]
#[path = "tray_icon.rs"]
mod icon;
#[cfg(any(target_os = "linux", windows))]
use icon::icon_argb;

/// What a click in the tray asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Bring the window back.
    Show,
    /// Stop every sound.
    StopAll,
    /// Close the window and end the app.
    Quit,
}

/// What closing the window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Hide the window; the app keeps running behind the tray icon.
    Hide,
    /// End the app.
    Quit,
}

/// Hands freed heap pages back to the system (glibc keeps them otherwise), so hiding lowers
/// the memory the desktop shows.
pub(crate) fn give_memory_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory of the allocator; no pointer is touched.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Closing hides only when the setting is on, a tray shows the icon (so the window can be
/// brought back from it) and the window system lets a window hide. Otherwise it quits, so
/// the app is never left running with no way back to it.
pub fn close_action(close_to_tray: bool, icon_shown: bool, can_hide: bool) -> CloseAction {
    if close_to_tray && icon_shown && can_hide {
        CloseAction::Hide
    } else {
        CloseAction::Quit
    }
}

/// A Wayland session with XWayland (`DISPLAY` set beside it), as winit tells a Wayland
/// session: there the window system the window opens on follows "Close to tray" (see
/// [`through_xwayland`]), so a change of it takes effect at the next start. `var` looks an
/// environment variable up.
pub fn wayland_with_xwayland(var: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name| var(name).is_some_and(|v| !v.is_empty());
    (set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET")) && set("DISPLAY")
}

/// Whether the window opens through XWayland instead of on Wayland: winit can't hide and
/// show a window on Wayland, so with "Close to tray" on a Wayland session runs the window
/// through XWayland, where closing hides it to the tray (owner, 2026-11-18, #12: "a").
/// With the setting off, or no XWayland, the window stays native (closing quits).
#[cfg(target_os = "linux")]
pub fn through_xwayland(close_to_tray: bool, var: impl Fn(&str) -> Option<String>) -> bool {
    close_to_tray && wayland_with_xwayland(var)
}

/// Has `options` open the window through XWayland when [`through_xwayland`] says so for
/// this session; otherwise winit picks as it does by itself.
pub(crate) fn choose_window_system(options: &mut eframe::NativeOptions, close_to_tray: bool) {
    #[cfg(target_os = "linux")]
    if through_xwayland(close_to_tray, |name| std::env::var(name).ok()) {
        use winit::platform::x11::EventLoopBuilderExtX11;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (options, close_to_tray);
}

/// Wakes the window so it reads the event.
pub use ezsb_audio::Waker;

/// The tray's state, as the icon's thread last saw it.
const STARTING: u8 = 0;
const SHOWN: u8 = 1;
const NO_TRAY: u8 = 2;

/// The running tray icon: the window's end.
pub struct Tray {
    events: Receiver<TrayEvent>,
    state: Arc<AtomicU8>,
    /// The D-Bus service's handle, kept for as long as the window runs: the service stops
    /// listening to it once it is dropped.
    service: Arc<Mutex<Option<Service>>>,
}

/// Keeps the icon's D-Bus service going; called, has the tray read the menu again.
type Service = Box<dyn Fn() + Send>;

impl Tray {
    /// Puts the icon up from a thread of its own, so the window doesn't wait for D-Bus.
    /// Without a session bus or a tray the app runs on, without the icon.
    pub fn start(wake: Waker) -> Tray {
        let (tx, events) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(STARTING));
        let service = Arc::new(Mutex::new(None));
        let item = Item {
            events: tx,
            wake,
            state: state.clone(),
        };
        let keep = service.clone();
        let spawned = std::thread::Builder::new()
            .name("tray-start".into())
            .spawn(move || {
                let handle = item.spawn();
                *keep.lock().unwrap_or_else(|e| e.into_inner()) = handle;
            });
        if spawned.is_err() {
            state.store(NO_TRAY, Ordering::Release);
        }
        Tray {
            events,
            state,
            service,
        }
    }

    /// Has the tray read the menu again, in the language now in use. Never blocks.
    pub fn relabel(&self) {
        if let Some(relabel) = &*self.service.lock().unwrap_or_else(|e| e.into_inner()) {
            relabel();
        }
    }

    /// Whether the icon is still starting (no tray has answered yet).
    pub fn starting(&self) -> bool {
        self.state.load(Ordering::Acquire) == STARTING
    }

    /// Whether a tray shows the icon now.
    pub fn icon_shown(&self) -> bool {
        self.state.load(Ordering::Acquire) == SHOWN
    }

    /// A tray showing the icon, and what clicks it.
    #[cfg(test)]
    pub(crate) fn fake() -> (Tray, Sender<TrayEvent>) {
        let (tx, events) = mpsc::channel();
        let tray = Tray {
            events,
            state: Arc::new(AtomicU8::new(SHOWN)),
            service: Arc::new(Mutex::new(None)),
        };
        (tray, tx)
    }

    /// The clicks since the last call. Never blocks.
    pub fn events(&self) -> impl Iterator<Item = TrayEvent> + '_ {
        self.events.try_iter()
    }
}

/// The icon itself: lives on the D-Bus service's thread.
struct Item {
    events: Sender<TrayEvent>,
    wake: Waker,
    state: Arc<AtomicU8>,
}

impl Item {
    fn send(&self, event: TrayEvent) {
        // The window is gone when nobody receives: the app is ending.
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }

    /// Registers the icon; returns what keeps its service going, none without a tray.
    #[cfg(target_os = "linux")]
    fn spawn(self) -> Option<Service> {
        use ksni::TrayMethods;
        let state = self.state.clone();
        // Waits for a tray that comes later (a desktop restarting its panel) instead of
        // failing; `watcher_offline` marks it missing meanwhile.
        // A Flatpak may not own the item's well-known D-Bus name: register without it there
        // (the manifest only lets it talk to the watcher).
        let in_flatpak = icon::in_flatpak(std::path::Path::new("/.flatpak-info"));
        let builder = self
            .disable_dbus_name(in_flatpak)
            .assume_sni_available(true);
        match async_io::block_on(builder.spawn()) {
            Ok(handle) => {
                // Unless `watcher_offline` already said there is no tray.
                let _ =
                    state.compare_exchange(STARTING, SHOWN, Ordering::AcqRel, Ordering::Acquire);
                Some(Box::new(move || {
                    let handle = handle.clone();
                    // On a thread of its own: the service answers between D-Bus calls.
                    let _ = std::thread::Builder::new()
                        .name("tray-relabel".into())
                        .spawn(move || async_io::block_on(handle.update(|_| ())));
                }))
            }
            Err(e) => {
                state.store(NO_TRAY, Ordering::Release);
                eprintln!("ez-soundboard: no tray icon: {e}");
                None
            }
        }
    }

    #[cfg(windows)]
    fn spawn(self) -> Option<Service> {
        windows::spawn(self)
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn spawn(self) -> Option<Service> {
        self.state.store(NO_TRAY, Ordering::Release);
        None
    }
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Item {
    fn id(&self) -> String {
        crate::TITLE.into()
    }

    fn title(&self) -> String {
        crate::TITLE.into()
    }

    fn icon_name(&self) -> String {
        // A Flatpak exports the icon under its app ID only.
        icon::icon_name(icon::in_flatpak(std::path::Path::new("/.flatpak-info"))).into()
    }

    /// For trays whose icon theme lacks [`Self::icon_name`]: a run from the zip or a
    /// plain `cargo run`, where nothing installed the icon.
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data: icon_argb(32),
        }]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: crate::TITLE.into(),
            ..Default::default()
        }
    }

    /// A left click on the icon.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayEvent::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        [
            (t!("tray.show"), TrayEvent::Show),
            (crate::search::text::stop_all(), TrayEvent::StopAll),
            (t!("tray.quit"), TrayEvent::Quit),
        ]
        .into_iter()
        .map(|(label, event)| {
            ksni::menu::StandardItem {
                label,
                activate: Box::new(move |item: &mut Item| item.send(event)),
                ..Default::default()
            }
            .into()
        })
        .collect()
    }

    fn watcher_online(&self) {
        self.state.store(SHOWN, Ordering::Release);
    }

    /// Keeps the service running: a tray that comes back gets the icon again.
    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        self.state.store(NO_TRAY, Ordering::Release);
        true
    }
}

impl App {
    /// Acts on the tray's clicks and on the window's close button. Called once per frame;
    /// never blocks.
    pub(crate) fn tray_and_close(&mut self, ctx: &egui::Context) {
        let events: Vec<TrayEvent> = self.tray.iter().flat_map(Tray::events).collect();
        for event in events {
            match event {
                TrayEvent::Show => {
                    // Should this frame close the window to the tray, it opens again.
                    self.hidden = false;
                    crate::remote::show_window(ctx);
                }
                TrayEvent::StopAll => self.engine.stop_all(),
                TrayEvent::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if self.quitting {
            // A quit that reached no window (a `quit` on the socket while a new window
            // was opening, #54) closes this one; one already closing closes anyway.
            if !ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let icon_shown = self.tray.as_ref().is_some_and(Tray::icon_shown);
        match close_action(self.settings.close_to_tray, icon_shown, self.can_hide) {
            CloseAction::Hide => {
                // The window itself closes, giving back the graphics driver's memory; the
                // app runs on without it (see `crate::shell`) and opens a new one on Show.
                self.hidden = true;
                // Hidden, the decoded clips only hold memory: they decode again on a play.
                self.engine.clear_cache();
            }
            CloseAction::Quit => self.quitting = true,
        }
    }

    /// The same app saying, next to "Close to tray", that a change of it takes effect at
    /// the next start: true where the window system follows it ([`wayland_with_xwayland`]).
    pub fn with_close_to_tray_at_next_start(mut self, at_next_start: bool) -> App {
        self.close_to_tray_at_next_start = at_next_start;
        self
    }

    /// The "Close to tray" box; a change is saved at once.
    pub(crate) fn close_to_tray_setting(&mut self, ui: &mut egui::Ui) {
        let mut on = self.settings.close_to_tray;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut on, t!("settings.close_to_tray"))
                .on_hover_text(t!("settings.close_to_tray_hover"));
            if self.close_to_tray_at_next_start {
                ui.weak(t!("settings.close_to_tray_next_start"));
            }
        });
        if on != self.settings.close_to_tray {
            self.settings.close_to_tray = on;
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strings' language is one for the whole process: tests that read or change it
    /// take turns.
    #[cfg(target_os = "linux")]
    static LANGUAGE: Mutex<()> = Mutex::new(());

    #[test]
    fn closing_hides_only_with_the_setting_a_tray_and_a_window_that_can_hide() {
        assert_eq!(close_action(true, true, true), CloseAction::Hide);
        assert_eq!(close_action(false, true, true), CloseAction::Quit);
        assert_eq!(close_action(true, false, true), CloseAction::Quit);
        assert_eq!(close_action(true, true, false), CloseAction::Quit);
    }

    /// A session's environment for `var`, from `pairs`.
    #[cfg(target_os = "linux")]
    fn env(pairs: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn close_to_tray_on_a_wayland_session_opens_the_window_through_xwayland() {
        let wayland = env(&[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")]);
        assert!(through_xwayland(true, &wayland));
        assert!(!through_xwayland(false, &wayland), "off: native Wayland");
        assert!(wayland_with_xwayland(&wayland));

        let socket = env(&[("WAYLAND_SOCKET", "3"), ("DISPLAY", ":1")]);
        assert!(
            through_xwayland(true, &socket),
            "a Wayland socket counts too"
        );

        // No XWayland: the native Wayland window (closing quits).
        let no_x = env(&[("WAYLAND_DISPLAY", "wayland-0")]);
        assert!(!through_xwayland(true, &no_x));
        assert!(!wayland_with_xwayland(&no_x));
        let empty_x = env(&[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", "")]);
        assert!(!through_xwayland(true, &empty_x));

        // An X11 session is X11 already; nothing to choose.
        for x11 in [
            env(&[("DISPLAY", ":0")]),
            env(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")]),
        ] {
            assert!(!through_xwayland(true, &x11));
            assert!(!wayland_with_xwayland(&x11));
        }
        assert!(!through_xwayland(true, env(&[])));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_menu_sends_show_stop_all_and_quit_and_wakes_the_window() {
        use ksni::Tray as _;
        use std::sync::atomic::AtomicUsize;
        let _language = LANGUAGE.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = mpsc::channel();
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let mut item = Item {
            events: tx,
            wake: Arc::new(move || {
                w.fetch_add(1, Ordering::Relaxed);
            }),
            state: Arc::new(AtomicU8::new(STARTING)),
        };
        let mut labels = Vec::new();
        for entry in item.menu() {
            let ksni::MenuItem::Standard(entry) = entry else {
                panic!("only plain items: {entry:?}");
            };
            labels.push(entry.label.clone());
            (entry.activate)(&mut item);
        }
        assert_eq!(labels, ["Show", "Stop all", "Quit"]);
        let sent: Vec<TrayEvent> = rx.try_iter().collect();
        assert_eq!(sent, [TrayEvent::Show, TrayEvent::StopAll, TrayEvent::Quit]);
        assert_eq!(woken.load(Ordering::Relaxed), 3);

        item.activate(0, 0);
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Show));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_language_change_has_the_tray_read_its_menu_again_once() {
        use ksni::Tray as _;
        use std::sync::atomic::AtomicUsize;
        let _language = LANGUAGE.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let mut app = App::default();
        app.sync_language(&ctx); // the start, before the icon is up (as in `run`)

        let relabels = Arc::new(AtomicUsize::new(0));
        let counted = relabels.clone();
        let service: Service = Box::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        app.tray = Some(Tray {
            events: mpsc::channel().1,
            state: Arc::new(AtomicU8::new(SHOWN)),
            service: Arc::new(Mutex::new(Some(service))),
        });
        app.settings.language = Some("de".into());
        app.sync_language(&ctx);
        app.sync_language(&ctx); // the next frame: nothing changed
        assert_eq!(relabels.load(Ordering::Relaxed), 1);

        let (tx, _rx) = mpsc::channel();
        let item = Item {
            events: tx,
            wake: Arc::new(|| {}),
            state: Arc::new(AtomicU8::new(SHOWN)),
        };
        let labels: Vec<String> = item
            .menu()
            .into_iter()
            .map(|entry| match entry {
                ksni::MenuItem::Standard(entry) => entry.label,
                other => panic!("only plain items: {other:?}"),
            })
            .collect();
        ezsb_core::i18n::set_language("en");
        assert_eq!(labels[0], "Fenster anzeigen");
        assert_eq!(labels[2], "Beenden");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tray_going_away_and_coming_back_is_tracked() {
        use ksni::Tray as _;
        let (tx, _rx) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(SHOWN));
        let item = Item {
            events: tx,
            wake: Arc::new(|| {}),
            state: state.clone(),
        };
        let tray = Tray {
            events: mpsc::channel().1,
            state,
            service: Arc::default(),
        };
        assert!(tray.icon_shown());
        assert!(
            item.watcher_offline(ksni::OfflineReason::No),
            "keeps running"
        );
        assert!(!tray.icon_shown());
        item.watcher_online();
        assert!(tray.icon_shown());
    }
}
