//! ez-soundboard's global hotkeys: key combinations that work while another app has the
//! keyboard, behind one [`HotkeyBackend`] trait.
//!
//! The backend is chosen at start from the session ([`session_backend`]): X11 grabs the keys
//! itself and Windows registers them (`RegisterHotKey`);
//! a Wayland session gets the desktop's GlobalShortcuts portal, which assigns the
//! keys in its own dialog; anywhere else, or when the portal is missing, only the command
//! line works (`ez-soundboard play <sound>`, bound in the desktop's own shortcut settings).
//! The crate knows nothing of sounds or windows: a key (or a portal action) is registered
//! under an id, and a press calls back with that id.

mod hotkey;
mod keys;
#[cfg(all(unix, not(target_os = "macos")))]
mod portal;
#[cfg(all(unix, not(target_os = "macos")))]
mod trigger;
#[cfg(windows)]
mod windows;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;

use std::sync::Arc;

pub use hotkey::{Hotkey, Mods};
pub use keys::NAMES as KEY_NAMES;
#[cfg(all(unix, not(target_os = "macos")))]
pub use portal::PortalBackend;
#[cfg(windows)]
pub use windows::WindowsBackend;
#[cfg(all(unix, not(target_os = "macos")))]
pub use x11::X11Backend;

/// Called with a key's id when it is pressed (once per press: holding a key down doesn't
/// repeat it). Called on the backend's own thread.
pub type OnPress = Arc<dyn Fn(u32) + Send + Sync>;

/// Which way hotkeys reach the app, for the settings to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    /// The app grabs the keys from the X server.
    X11,
    /// The desktop's GlobalShortcuts portal assigns the keys (Wayland).
    Portal,
    /// The app registers the keys with Windows (`RegisterHotKey`).
    Windows,
    /// No global keys: the desktop's own shortcut settings run `ez-soundboard play …`.
    CommandLine,
}

/// A key the backend couldn't take, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyProblem {
    pub id: u32,
    pub reason: String,
}

/// Something the desktop assigns a key to, for a backend where the desktop does (the
/// portal): the app names it, the desktop's dialog shows the description and takes the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// What a press calls back with.
    pub id: u32,
    /// Stays the same from run to run: the desktop keeps the key under it.
    pub name: String,
    /// What the desktop's dialog shows.
    pub description: String,
    /// The key the app's config has for it, suggested to the desktop.
    pub key: Option<Hotkey>,
}

/// A way of getting global key presses. `Send`: the window shares the app with the
/// command socket's threads.
pub trait HotkeyBackend: Send {
    /// Which way this is.
    fn kind(&self) -> BackendKind;

    /// Listens for exactly `keys` (id, combination) from now on, dropping the keys it had.
    /// The keys it can't take are returned with the reason; the others work.
    fn set_keys(&mut self, keys: &[(u32, Hotkey)]) -> Vec<KeyProblem>;

    /// Whether the Super (Windows) key is held down now; `None`: this backend can't tell.
    /// The window can't see Super on Linux, so the dialog that records a key asks here.
    fn held_super(&self) -> Option<bool> {
        None
    }

    /// Where the desktop assigns the keys (the portal): offers exactly `actions` from now
    /// on, each with the key the config suggests. Other backends take keys with
    /// [`HotkeyBackend::set_keys`] and ignore this.
    fn set_actions(&mut self, _actions: &[Action]) {}

    /// Where the desktop assigns the keys: opens its dialog for them.
    fn configure(&mut self) {}

    /// Why global keys don't work, once they stopped or never started: the settings show
    /// it above the commands to bind by hand.
    fn trouble(&self) -> Option<String> {
        None
    }
}

/// No global keys: the command line is the only way in. Takes no key.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandLineOnly;

impl HotkeyBackend for CommandLineOnly {
    fn kind(&self) -> BackendKind {
        BackendKind::CommandLine
    }

    fn set_keys(&mut self, _keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        Vec::new()
    }
}

/// The backend a session should use, from its environment (`var` looks a variable up). A
/// Wayland session gets the portal even with `DISPLAY` set (XWayland): grabs there only
/// see keys while one of its own windows has focus.
pub fn session_backend(var: impl Fn(&str) -> Option<String>) -> BackendKind {
    if cfg!(windows) {
        return BackendKind::Windows;
    }
    let set = |name| var(name).is_some_and(|v| !v.is_empty());
    let wayland = set("WAYLAND_DISPLAY")
        || var("XDG_SESSION_TYPE").is_some_and(|t| t.eq_ignore_ascii_case("wayland"));
    if wayland {
        BackendKind::Portal
    } else if cfg!(all(unix, not(target_os = "macos"))) && set("DISPLAY") {
        BackendKind::X11
    } else {
        BackendKind::CommandLine
    }
}

/// Command line only because the session's own way failed: says why.
struct FellBack(String);

impl HotkeyBackend for FellBack {
    fn kind(&self) -> BackendKind {
        BackendKind::CommandLine
    }

    fn set_keys(&mut self, _keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        Vec::new()
    }

    fn trouble(&self) -> Option<String> {
        Some(self.0.clone())
    }
}

/// Starts the backend for this session, calling `on_press` with the id of each key pressed.
/// Falls back to the command line where the chosen one can't start (the X server refuses,
/// the desktop has no portal with global shortcuts); `why` then says what happened.
pub fn start(on_press: OnPress) -> Started {
    match session_backend(|name| std::env::var(name).ok()) {
        #[cfg(all(unix, not(target_os = "macos")))]
        BackendKind::X11 => match X11Backend::connect(None, on_press) {
            Ok(backend) => Started::ok(Box::new(backend)),
            Err(e) => Started::fallback(format!("X11 hotkeys can't start: {e}")),
        },
        #[cfg(all(unix, not(target_os = "macos")))]
        BackendKind::Portal => start_portal(None, on_press),
        #[cfg(windows)]
        BackendKind::Windows => match WindowsBackend::new(on_press) {
            Ok(backend) => Started::ok(Box::new(backend)),
            Err(e) => Started::fallback(format!("Windows hotkeys can't start: {e}")),
        },
        _ => {
            let _ = on_press;
            Started::ok(Box::new(CommandLineOnly))
        }
    }
}

/// Starts the portal backend on the session bus (or the bus at `address`); without a portal
/// that has global shortcuts (none, too old, no answer), the command line with the reason.
/// Whether it works is asked of the portal itself, not guessed from the environment.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn start_portal(address: Option<&str>, on_press: OnPress) -> Started {
    if address.is_none() && !session_bus_exists() {
        return Started::fallback("no session bus for the desktop portal".into());
    }
    let connected = match address {
        Some(address) => PortalBackend::connect_to(address, on_press),
        None => PortalBackend::connect(on_press),
    };
    match connected {
        Ok(backend) => Started::ok(Box::new(backend)),
        Err(why) => Started::fallback(format!("Wayland hotkeys can't start: {why}")),
    }
}

/// Whether a session bus is there to connect to; without one zbus's attempt would only
/// fail slower.
#[cfg(all(unix, not(target_os = "macos")))]
fn session_bus_exists() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|dir| std::path::Path::new(&dir).join("bus").exists())
}

/// What [`start`] gives: the backend, and why it isn't the session's own, if it isn't.
pub struct Started {
    pub backend: Box<dyn HotkeyBackend>,
    pub why: Option<String>,
}

impl Started {
    fn ok(backend: Box<dyn HotkeyBackend>) -> Started {
        Started { backend, why: None }
    }

    #[cfg_attr(
        not(any(windows, all(unix, not(target_os = "macos")))),
        allow(dead_code)
    )]
    fn fallback(why: String) -> Started {
        Started {
            backend: Box::new(FellBack(why.clone())),
            why: Some(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(unix, not(target_os = "macos")))]
    fn pick(vars: &[(&str, &str)]) -> BackendKind {
        session_backend(|name| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.to_string())
        })
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_session_picks_the_backend() {
        assert_eq!(pick(&[("DISPLAY", ":0")]), BackendKind::X11);
        assert_eq!(
            pick(&[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "x11")]),
            BackendKind::X11
        );
        assert_eq!(
            pick(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")]),
            BackendKind::Portal
        );
        assert_eq!(
            pick(&[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "wayland")]),
            BackendKind::Portal
        );
        assert_eq!(pick(&[]), BackendKind::CommandLine);
        assert_eq!(pick(&[("DISPLAY", "")]), BackendKind::CommandLine);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_wayland_session_gets_the_portal_however_it_says_so() {
        // KDE Plasma on Wayland, as the owner's desktop sets it.
        let plasma = [
            ("XDG_SESSION_TYPE", "wayland"),
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("DISPLAY", ":1"),
            ("XDG_CURRENT_DESKTOP", "KDE"),
        ];
        assert_eq!(pick(&plasma), BackendKind::Portal);
        // Only the socket, or only the session type (any case), still counts.
        assert_eq!(
            pick(&[("WAYLAND_DISPLAY", "wayland-1")]),
            BackendKind::Portal
        );
        assert_eq!(
            pick(&[("XDG_SESSION_TYPE", "Wayland")]),
            BackendKind::Portal
        );
        // An empty socket name with an X session is X11.
        assert_eq!(
            pick(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")]),
            BackendKind::X11
        );
        // A text console or an ssh shell: nothing to grab, no portal.
        assert_eq!(
            pick(&[("XDG_SESSION_TYPE", "tty")]),
            BackendKind::CommandLine
        );
        assert_eq!(
            pick(&[("XDG_SESSION_TYPE", "x11"), ("WAYLAND_DISPLAY", "")]),
            BackendKind::CommandLine
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_registers_its_own_keys_whatever_the_environment() {
        let pick = |vars: &'static [(&str, &str)]| {
            session_backend(|name| {
                vars.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| v.to_string())
            })
        };
        assert_eq!(pick(&[]), BackendKind::Windows);
        assert_eq!(pick(&[("DISPLAY", ":0")]), BackendKind::Windows);
    }

    #[test]
    fn falling_back_keeps_the_reason() {
        let started = Started::fallback("no portal".into());
        assert_eq!(started.backend.kind(), BackendKind::CommandLine);
        assert_eq!(started.backend.trouble().as_deref(), Some("no portal"));
        assert_eq!(started.why.as_deref(), Some("no portal"));
    }

    #[test]
    fn the_command_line_takes_no_key() {
        let mut backend = CommandLineOnly;
        let keys = [(1, "Ctrl+F1".parse().unwrap())];
        assert!(backend.set_keys(&keys).is_empty());
        assert_eq!(backend.kind(), BackendKind::CommandLine);
    }
}
