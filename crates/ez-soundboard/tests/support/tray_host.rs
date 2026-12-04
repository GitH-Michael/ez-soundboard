//! A stand-in desktop for the tray tests and `scripts/measure.sh`: a private session bus,
//! a tray on it (the StatusNotifierWatcher) that records the icons that register, clicks
//! in an icon and its menu, and the close button a window manager sends on X11.

// The tests and the measure script's helper each use part of it.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use zbus::zvariant::{OwnedValue, Value};

/// A session bus of the test's own, its socket in `dir`; stopped on drop.
pub struct Bus {
    child: Child,
    pub address: String,
}

impl Bus {
    pub fn start(dir: &Path) -> Bus {
        let mut child = Command::new("dbus-daemon")
            .arg("--session")
            .arg(format!("--address=unix:path={}", dir.join("bus").display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon runs (run the tests in the dev container: AGENTS.md)");
        // It writes its address once it accepts clients.
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon gave no address");
        Bus { child, address }
    }

    /// The names on the bus now.
    pub fn names(&self) -> Vec<String> {
        let conn = connect(&self.address);
        zbus::blocking::fdo::DBusProxy::new(&conn)
            .unwrap()
            .list_names()
            .unwrap()
            .into_iter()
            .map(|n| n.to_string())
            .collect()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn connect(address: &str) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::address(address)
        .unwrap()
        .build()
        .unwrap()
}

/// The desktop's tray, as KDE Plasma has it: it shows every icon that registers.
struct Watcher {
    items: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &self,
        service: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) {
        // An icon gives its bus name, or only its path: then it is the sender's.
        let name = match (service.starts_with('/'), header.sender()) {
            (true, Some(sender)) => sender.to_string(),
            _ => service.to_owned(),
        };
        self.items.lock().unwrap().push(name);
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// The tray, up on the bus at `address` until dropped.
pub struct Host {
    conn: zbus::blocking::Connection,
    items: Arc<Mutex<Vec<String>>>,
}

impl Host {
    pub fn start(address: &str) -> Host {
        let items = Arc::new(Mutex::new(Vec::new()));
        let watcher = Watcher {
            items: items.clone(),
        };
        let conn = zbus::blocking::connection::Builder::address(address)
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .serve_at("/StatusNotifierWatcher", watcher)
            .unwrap()
            .build()
            .unwrap();
        Host { conn, items }
    }

    /// The bus name of the first icon that registered, waiting up to `timeout` for one.
    pub fn item(&self, timeout: Duration) -> Option<String> {
        let start = Instant::now();
        loop {
            if let Some(item) = self.items.lock().unwrap().first() {
                return Some(item.clone());
            }
            if start.elapsed() > timeout {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A left click on `item`'s icon.
    pub fn activate(&self, item: &str) {
        let icon = self.proxy(item, "/StatusNotifierItem", "org.kde.StatusNotifierItem");
        let () = icon.call("Activate", &(0i32, 0i32)).unwrap();
    }

    /// The labels of `item`'s menu, in order.
    pub fn menu(&self, item: &str) -> Vec<String> {
        self.menu_items(item).into_iter().map(|(_, l)| l).collect()
    }

    /// A click on the entry labelled `label` in `item`'s menu.
    pub fn click(&self, item: &str, label: &str) {
        let id = self
            .menu_items(item)
            .into_iter()
            .find_map(|(id, l)| (l == label).then_some(id))
            .unwrap_or_else(|| panic!("no menu entry {label:?}"));
        let menu = self.proxy(item, "/MenuBar", "com.canonical.dbusmenu");
        let () = menu
            .call("Event", &(id, "clicked", Value::from(0i32), 0u32))
            .unwrap();
    }

    fn menu_items(&self, item: &str) -> Vec<(i32, String)> {
        type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
        let menu = self.proxy(item, "/MenuBar", "com.canonical.dbusmenu");
        let (_revision, (_root, _props, children)): (u32, Node) = menu
            .call("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .unwrap();
        children
            .into_iter()
            .filter_map(|child| {
                let (id, props, _): Node = child.try_into().ok()?;
                let label = String::try_from(props.get("label")?.try_clone().ok()?).ok()?;
                Some((id, label))
            })
            .collect()
    }

    fn proxy(&self, item: &str, path: &str, interface: &str) -> zbus::blocking::Proxy<'static> {
        zbus::blocking::Proxy::new(
            &self.conn,
            item.to_owned(),
            path.to_owned(),
            interface.to_owned(),
        )
        .unwrap()
    }
}

/// The X server, seen as its window manager would: finds a window, tells whether it is
/// shown and closes it with WM_DELETE_WINDOW, as a window's close button does.
pub struct Desktop {
    conn: x11rb::rust_connection::RustConnection,
    root: xproto::Window,
}

impl Desktop {
    pub fn open(display: &str) -> Desktop {
        let (conn, screen) = x11rb::connect(Some(display)).expect("the X server answers");
        let root = conn.setup().roots[screen].root;
        Desktop { conn, root }
    }

    /// The top-level window titled `title`, shown or hidden.
    pub fn window(&self, title: &str) -> Option<xproto::Window> {
        let names = [self.atom(b"_NET_WM_NAME"), xproto::AtomEnum::WM_NAME.into()];
        let tree = self.conn.query_tree(self.root).ok()?.reply().ok()?;
        tree.children.into_iter().find(|&w| {
            names.iter().any(|&name| {
                self.conn
                    .get_property(false, w, name, xproto::AtomEnum::ANY, 0, 256)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .is_some_and(|p| p.value == title.as_bytes())
            })
        })
    }

    /// Waits up to `timeout` for the window titled `title`.
    pub fn wait_window(&self, title: &str, timeout: Duration) -> Option<xproto::Window> {
        let start = Instant::now();
        loop {
            if let Some(w) = self.window(title) {
                return Some(w);
            }
            if start.elapsed() > timeout {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits up to `timeout` for a window titled `title` on screen: the app opens a new
    /// one when it comes back from the tray.
    pub fn wait_shown_window(&self, title: &str, timeout: Duration) -> Option<xproto::Window> {
        let start = Instant::now();
        loop {
            if let Some(w) = self.window(title).filter(|&w| self.is_shown(w)) {
                return Some(w);
            }
            if start.elapsed() > timeout {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether `window` is on screen (mapped); false once it is gone.
    pub fn is_shown(&self, window: xproto::Window) -> bool {
        self.conn
            .get_window_attributes(window)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|a| a.map_state == xproto::MapState::VIEWABLE)
    }

    /// Waits up to `timeout` until `window` is shown (`shown`) or not; returns whether it got so.
    pub fn wait_shown(&self, window: xproto::Window, shown: bool, timeout: Duration) -> bool {
        let start = Instant::now();
        while self.is_shown(window) != shown {
            if start.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// The window's close button.
    pub fn close(&self, window: xproto::Window) {
        let protocols = self.atom(b"WM_PROTOCOLS");
        let delete = self.atom(b"WM_DELETE_WINDOW");
        let event = xproto::ClientMessageEvent::new(
            32,
            window,
            protocols,
            [delete, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        self.conn
            .send_event(false, window, xproto::EventMask::NO_EVENT, event)
            .unwrap();
        self.conn.flush().unwrap();
    }

    fn atom(&self, name: &[u8]) -> xproto::Atom {
        self.conn
            .intern_atom(false, name)
            .unwrap()
            .reply()
            .unwrap()
            .atom
    }
}
