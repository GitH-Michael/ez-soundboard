//! The tray icon and closing to it, against the real binary under its own Xvfb with
//! `--output null`, a private session bus and a stand-in tray (`support/tray_host.rs`).
//! Needs Xvfb and dbus-daemon on PATH (the dev container has both).
#![cfg(target_os = "linux")]

mod common;
#[path = "support/tray_host.rs"]
mod tray_host;

use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use common::{write_tone, Xvfb};
use tray_host::{Bus, Desktop, Host};

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");
const WAIT: Duration = Duration::from_secs(10);

/// A test's folder (runtime folder with the socket and the bus, sounds, config), its X
/// server and its session bus.
struct Place {
    dir: PathBuf,
    x: Xvfb,
    bus: Bus,
}

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("ezsb-tray-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        write_tone(&dir.join("sounds/long.wav"), 440.0, 10);
        let bus = Bus::start(&dir.join("run"));
        Place {
            dir,
            x: Xvfb::start(),
            bus,
        }
    }

    fn runtime(&self) -> PathBuf {
        self.dir.join("run")
    }

    fn socket(&self) -> PathBuf {
        self.runtime().join("ez-soundboard.sock")
    }

    fn config(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("XDG_RUNTIME_DIR", self.runtime())
            .output()
            .expect("binary runs")
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cli(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Starts the app in an X11 session and waits until it answers on its socket and its
    /// window is up.
    fn start(&self) -> App {
        self.start_in(Session::X11)
    }

    /// Starts the app without waiting for it; stderr is piped in a Wayland session.
    fn spawn(&self, session: Session) -> App {
        self.spawn_with(session, &[])
    }

    /// As [`Place::spawn`], with `extra` flags before the others.
    fn spawn_with(&self, session: Session, extra: &[&str]) -> App {
        let mut command = Command::new(BIN);
        command
            .args(extra)
            .args(["--output", "null", "--folder"])
            .arg(self.dir.join("sounds"))
            .arg("--config")
            .arg(self.config())
            .env("DISPLAY", &self.x.display)
            .env("XDG_RUNTIME_DIR", self.runtime())
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus.address)
            .env_remove("WAYLAND_SOCKET")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match session {
            Session::X11 => command.env_remove("WAYLAND_DISPLAY"),
            // No compositor listens there: a window that opens is on Xvfb, through
            // "XWayland".
            Session::Wayland => command
                .env("WAYLAND_DISPLAY", "ezsb-no-compositor")
                .stderr(Stdio::piped()),
        };
        App {
            child: command.spawn().expect("binary runs"),
        }
    }

    fn start_in(&self, session: Session) -> App {
        self.start_with(session, &[])
    }

    /// Starts the app with `extra` flags and waits until it answers on its socket.
    fn start_with(&self, session: Session, extra: &[&str]) -> App {
        let mut app = self.spawn_with(session, extra);
        let start = Instant::now();
        while !self.cli(&["status"]).status.success() {
            assert!(app.exit().is_none(), "the app exited");
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "no answer in 30 s"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        app
    }

    fn desktop(&self) -> (Desktop, u32) {
        let desktop = Desktop::open(&self.x.display);
        let window = desktop
            .wait_window("ez-soundboard", WAIT)
            .expect("the window opens");
        assert!(desktop.wait_shown(window, true, WAIT), "the window shows");
        (desktop, window)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The session the app starts in: X11, or Wayland with XWayland beside it (`DISPLAY` set).
#[derive(Clone, Copy)]
enum Session {
    X11,
    Wayland,
}

/// The running app; killed on drop.
struct App {
    child: Child,
}

impl App {
    fn exit(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().unwrap()
    }

    /// How the app ended, waiting up to `WAIT`; none if it keeps running.
    fn wait_exit(&mut self) -> Option<ExitStatus> {
        let start = Instant::now();
        while start.elapsed() < WAIT {
            if let Some(status) = self.exit() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits up to `WAIT` for `status` to answer `want`.
fn wait_status(place: &Place, want: &str) {
    let start = Instant::now();
    loop {
        let got = place.ok(&["status"]);
        if got == want {
            return;
        }
        assert!(
            start.elapsed() < WAIT,
            "status stayed {got:?}, not {want:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until the icon is up on the bus, then a little more: time for it to find there is
/// no tray to show it.
fn wait_icon_without_tray(place: &Place) {
    let start = Instant::now();
    while !place
        .bus
        .names()
        .iter()
        .any(|n| n.starts_with("org.kde.StatusNotifierItem-"))
    {
        assert!(start.elapsed() < WAIT, "the icon never came up");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
}

#[test]
fn the_icon_shows_closing_hides_and_its_menu_shows_stops_and_quits() {
    let place = Place::new("menu");
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let (desktop, window) = place.desktop();
    let item = host.item(WAIT).expect("the icon registers with the tray");
    assert_eq!(host.menu(&item), ["Show", "Stop all", "Quit"]);

    // Closing hides the window; the app keeps running and answering.
    desktop.close(window);
    assert!(desktop.wait_shown(window, false, WAIT), "closing hides");
    assert!(app.exit().is_none(), "the app keeps running");
    assert_eq!(place.ok(&["play", "long"]), "playing 0:0 long\n");
    assert_eq!(place.ok(&["status"]), "0:0 long\n");

    host.click(&item, "Stop all");
    wait_status(&place, "nothing playing\n");

    host.click(&item, "Show");
    // Hiding closed the window: Show opens a new one.
    let window = desktop
        .wait_shown_window("ez-soundboard", WAIT)
        .expect("Show brings it back");

    // A left click on the icon brings it back too.
    desktop.close(window);
    assert!(
        desktop.wait_shown(window, false, WAIT),
        "closing hides again"
    );
    host.activate(&item);
    let window = desktop
        .wait_shown_window("ez-soundboard", WAIT)
        .expect("a click brings it back");

    // So does `show` on the socket, answered off the window's thread.
    desktop.close(window);
    assert!(desktop.wait_shown(window, false, WAIT), "hidden once more");
    assert_eq!(place.ok(&["show"]), "shown\n");
    assert!(
        desktop.wait_shown_window("ez-soundboard", WAIT).is_some(),
        "the socket's show brings it back"
    );

    host.click(&item, "Quit");
    let status = app.wait_exit().expect("Quit ends the app");
    assert!(status.success(), "{status}");
    assert!(!place.socket().exists(), "the socket is gone");
}

#[test]
fn quit_from_the_tray_ends_the_app_while_hidden() {
    let place = Place::new("quit-hidden");
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let (desktop, window) = place.desktop();
    let item = host.item(WAIT).expect("the icon registers with the tray");
    desktop.close(window);
    assert!(desktop.wait_shown(window, false, WAIT), "closing hides");

    host.click(&item, "Quit");
    let status = app.wait_exit().expect("Quit ends the app");
    assert!(status.success(), "{status}");
}

#[test]
fn quit_on_the_socket_ends_the_app_instead_of_hiding_it() {
    let place = Place::new("quit-socket");
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let _shown = place.desktop();
    host.item(WAIT).expect("the icon registers with the tray");

    assert_eq!(place.ok(&["quit"]), "quitting\n");
    let status = app.wait_exit().expect("`quit` ends the app");
    assert!(status.success(), "{status}");
}

#[test]
fn sigterm_ends_the_app_instead_of_hiding_it() {
    let place = Place::new("quit-signal");
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let _shown = place.desktop();
    host.item(WAIT).expect("the icon registers with the tray");

    let pid = app.child.id().to_string();
    let sent = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("kill runs");
    assert!(sent.success(), "kill -TERM failed");
    let status = app.wait_exit().expect("SIGTERM ends the app");
    // The window closed itself (status 0), not the signal's 10 s grace time (143) after
    // close-to-tray only hid it.
    assert!(status.success(), "{status}");
    assert!(!place.socket().exists(), "the socket is gone");
}

#[test]
fn without_a_tray_closing_quits() {
    let place = Place::new("no-tray");
    let mut app = place.start();
    let (desktop, window) = place.desktop();
    wait_icon_without_tray(&place);

    desktop.close(window);
    let status = app.wait_exit().expect("closing ends the app");
    assert!(status.success(), "{status}");
}

#[test]
fn a_tray_that_comes_later_shows_the_icon_and_closing_hides_again() {
    let place = Place::new("late-tray");
    let mut app = place.start();
    let (desktop, window) = place.desktop();
    wait_icon_without_tray(&place);

    // The desktop's panel starts (or restarts) after the app.
    let host = Host::start(&place.bus.address);
    host.item(WAIT)
        .expect("the icon registers with the late tray");
    desktop.close(window);
    assert!(desktop.wait_shown(window, false, WAIT), "closing hides");
    assert!(app.exit().is_none(), "the app keeps running");
}

#[test]
fn with_close_to_tray_off_closing_quits() {
    let place = Place::new("setting-off");
    std::fs::write(place.config(), "[settings]\nclose_to_tray = false\n").unwrap();
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let (desktop, window) = place.desktop();
    host.item(WAIT).expect("the icon registers with the tray");

    desktop.close(window);
    let status = app.wait_exit().expect("closing ends the app");
    assert!(status.success(), "{status}");
}

#[test]
fn the_menu_reads_in_the_saved_language() {
    let place = Place::new("menu-language");
    std::fs::write(place.config(), "[settings]\nlanguage = \"de\"\n").unwrap();
    let host = Host::start(&place.bus.address);
    let mut app = place.start();
    let item = host.item(WAIT).expect("the icon registers with the tray");
    // Soundux's German for "Show window" and "Exit"; "Stop all" has none yet.
    assert_eq!(
        host.menu(&item),
        ["Fenster anzeigen", "Stop all", "Beenden"]
    );
    host.click(&item, "Beenden");
    let status = app.wait_exit().expect("Quit ends the app");
    assert!(status.success(), "{status}");
}

#[test]
fn on_wayland_close_to_tray_opens_the_window_through_xwayland_where_closing_hides() {
    let place = Place::new("xwayland");
    let host = Host::start(&place.bus.address);
    let mut app = place.start_in(Session::Wayland);
    let (desktop, window) = place.desktop();
    let item = host.item(WAIT).expect("the icon registers with the tray");

    desktop.close(window);
    assert!(desktop.wait_shown(window, false, WAIT), "closing hides");
    assert!(app.exit().is_none(), "the app keeps running");
    host.click(&item, "Show");
    assert!(
        desktop.wait_shown_window("ez-soundboard", WAIT).is_some(),
        "Show brings it back"
    );
}

#[test]
fn on_wayland_with_close_to_tray_off_the_window_stays_on_wayland() {
    let place = Place::new("wayland-off");
    std::fs::write(place.config(), "[settings]\nclose_to_tray = false\n").unwrap();
    let mut app = place.spawn(Session::Wayland);
    // winit's default on a Wayland session is Wayland, where no compositor answers here.
    let status = app
        .wait_exit()
        .expect("no Wayland compositor: the app ends");
    assert!(!status.success(), "{status}");
    let mut stderr = String::new();
    std::io::Read::read_to_string(app.child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
    assert!(stderr.to_lowercase().contains("wayland"), "{stderr}");
    let desktop = Desktop::open(&place.x.display);
    assert!(desktop.window("ez-soundboard").is_none(), "no X11 window");
}

/// Whether a window titled ez-soundboard is on screen now.
fn window_shown(desktop: &Desktop) -> bool {
    desktop
        .window("ez-soundboard")
        .is_some_and(|w| desktop.is_shown(w))
}

#[test]
fn a_start_to_the_tray_goes_to_the_tray_and_a_second_one_shows_nothing() {
    let place = Place::new("start-tray");
    let host = Host::start(&place.bus.address);
    let mut app = place.start_with(Session::X11, &["--tray"]);
    let item = host.item(WAIT).expect("the icon registers with the tray");
    let desktop = Desktop::open(&place.x.display);
    // The first window closes to the tray as soon as the icon is up.
    let start = Instant::now();
    while window_shown(&desktop) {
        assert!(start.elapsed() < WAIT, "the window stays on screen");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(!window_shown(&desktop), "the window stays in the tray");
    assert!(app.exit().is_none(), "the app keeps running");
    assert_eq!(place.ok(&["play", "long"]), "playing 0:0 long\n");

    // The next sign-in start finds it running: it ends at once and shows nothing.
    let again = place.cli(&["--tray"]);
    assert!(again.status.success(), "{again:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!window_shown(&desktop), "a second start shows nothing");

    host.click(&item, "Show");
    assert!(
        desktop.wait_shown_window("ez-soundboard", WAIT).is_some(),
        "Show brings the window"
    );
}

#[test]
fn a_start_to_the_tray_with_close_to_tray_off_keeps_the_window() {
    let place = Place::new("start-tray-off");
    std::fs::write(place.config(), "[settings]\nclose_to_tray = false\n").unwrap();
    let host = Host::start(&place.bus.address);
    let mut app = place.start_with(Session::X11, &["--tray"]);
    let (desktop, window) = place.desktop();
    host.item(WAIT).expect("the icon registers with the tray");
    std::thread::sleep(Duration::from_millis(1000));
    assert!(desktop.is_shown(window), "the window stays");
    assert!(app.exit().is_none(), "the app keeps running");
}
