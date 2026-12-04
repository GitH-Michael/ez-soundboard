//! A stand-in desktop for the tests that drive the real window as a person does: a private
//! session bus (`tray_host::Bus`, so the test includes `support/tray_host.rs` as
//! `tray_host`) on which
//! - the accessibility bus is on, as a screen reader turns it on: the window lists its
//!   widgets there (AT-SPI, through AccessKit), each with its label and where it is on the
//!   screen, so a test finds "the Start button" and clicks its middle with xdotool;
//! - the desktop portal's folder dialog answers with the folder the test chose, as a person
//!   picking it would.
//!
//! Needs dbus-daemon, Xvfb and xdotool on PATH (the dev container has them).

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use zbus::blocking::Connection;
use zbus::message::Header;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::common::wait_until;
use crate::tray_host::Bus;

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
/// AT-SPI's coordinate type for "on the screen".
const SCREEN: u32 = 0;

/// The session bus with the accessibility bus and the folder dialog on it; stopped on drop.
pub struct Desktop {
    pub bus: Bus,
    /// The test's own connection: it serves the stand-ins and reads the window's widgets.
    conn: Connection,
    /// The apps that put their widgets on the accessibility bus: (bus name, root path).
    apps: Arc<Mutex<Vec<(String, OwnedObjectPath)>>>,
    /// What the folder dialog answers next (none: the dialog is cancelled).
    folder: Arc<Mutex<Option<PathBuf>>>,
    display: String,
}

/// A widget the window shows: its label, its other properties (the text box's placeholder:
/// `placeholder-text`), and where it is on the screen as x, y, width, height.
#[derive(Clone, Debug)]
pub struct Widget {
    pub name: String,
    pub attributes: HashMap<String, String>,
    pub rect: (i32, i32, i32, i32),
}

impl Desktop {
    /// Starts the bus (its socket in `dir`) for the X server `display`.
    pub fn start(dir: &Path, display: &str) -> Desktop {
        let bus = Bus::start(dir);
        let apps = Arc::new(Mutex::new(Vec::new()));
        let folder = Arc::new(Mutex::new(None));
        let conn = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            // The accessibility bus is this one: the window's widgets come here too.
            .serve_at(
                "/org/a11y/bus",
                A11yBus {
                    address: bus.address.clone(),
                },
            )
            .unwrap()
            .serve_at("/org/a11y/bus", Status)
            .unwrap()
            .serve_at(ROOT, Registry { apps: apps.clone() })
            .unwrap()
            .serve_at(
                "/org/freedesktop/portal/desktop",
                FileChooser {
                    folder: folder.clone(),
                },
            )
            .unwrap()
            .name("org.a11y.Bus")
            .unwrap()
            .name(REGISTRY)
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .build()
            .expect("the stand-in desktop starts on the private bus");
        Desktop {
            bus,
            conn,
            apps,
            folder,
            display: display.to_owned(),
        }
    }

    /// The environment an app on this desktop needs.
    pub fn env(&self, cmd: &mut Command) {
        cmd.env("DISPLAY", &self.display)
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus.address)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_SESSION_TYPE")
            .env_remove("AT_SPI_BUS_ADDRESS");
    }

    /// The folder the next folder dialog answers with.
    pub fn answer_folder_dialog(&self, folder: &Path) {
        *self.folder.lock().unwrap() = Some(folder.to_path_buf());
    }

    /// Every widget the window shows now, in tree order.
    pub fn widgets(&self) -> Vec<Widget> {
        let apps = self.apps.lock().unwrap().clone();
        let mut found = Vec::new();
        let mut todo: Vec<(String, OwnedObjectPath)> = apps;
        while let Some((name, path)) = todo.pop() {
            // The tree changes from frame to frame: a widget gone by now is skipped.
            let Ok(children) = self.call::<Vec<(String, OwnedObjectPath)>>(
                &name,
                &path,
                ACCESSIBLE,
                "GetChildren",
                &(),
            ) else {
                continue;
            };
            if let Some(widget) = self.widget(&name, &path) {
                found.push(widget);
            }
            todo.extend(children.into_iter().rev());
        }
        found
    }

    fn widget(&self, bus: &str, path: &OwnedObjectPath) -> Option<Widget> {
        let name: OwnedValue = self
            .call(
                bus,
                path,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(ACCESSIBLE, "Name"),
            )
            .ok()?;
        let name = String::try_from(name).ok()?;
        // The app's own root has none.
        let attributes = self
            .call(bus, path, ACCESSIBLE, "GetAttributes", &())
            .unwrap_or_default();
        // Widgets with no place on the screen (the app, the window's root) have no extents.
        let rect = self
            .call(
                bus,
                path,
                "org.a11y.atspi.Component",
                "GetExtents",
                &(SCREEN,),
            )
            .unwrap_or((0, 0, 0, 0));
        Some(Widget {
            name,
            attributes,
            rect,
        })
    }

    fn call<R>(
        &self,
        bus: &str,
        path: &OwnedObjectPath,
        interface: &str,
        method: &str,
        body: &(impl zbus::export::serde::Serialize + zbus::zvariant::DynamicType),
    ) -> zbus::Result<R>
    where
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        self.conn
            .call_method(Some(bus), path.as_str(), Some(interface), method, body)?
            .body()
            .deserialize()
    }

    /// Waits until the window shows a widget that `is` picks, with a size, in the same place
    /// on two looks in a row (the window lays out its first frames again: a click on where a
    /// button was a frame ago misses), and returns it. `what` names it in the failure. The labels seen
    /// are logged each time they change, shown if the test fails.
    pub fn find(&self, what: &str, is: impl Fn(&Widget) -> bool) -> Widget {
        let mut seen = String::new();
        let mut hit: Option<Widget> = None;
        let mut settled = false;
        wait_until(&format!("{what} on the screen"), || {
            let widgets = self.widgets();
            let now = widgets
                .iter()
                .find(|w| is(w) && w.rect.2 > 0 && w.rect.3 > 0)
                .cloned();
            settled = matches!((&hit, &now), (Some(a), Some(b)) if a.rect == b.rect);
            hit = now;
            let now = widgets
                .iter()
                .filter(|w| !w.name.is_empty())
                .map(|w| w.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if now != seen {
                eprintln!("the window shows: {now}");
                seen = now;
            }
            settled
        });
        hit.unwrap()
    }

    /// Waits for the widget labelled `label` (a button, a tab, a checkbox…).
    pub fn find_label(&self, label: &str) -> Widget {
        self.find(&format!("{label:?}"), |w| w.name == label)
    }

    /// Whether the window shows a widget labelled `label` now.
    pub fn shows(&self, label: &str) -> bool {
        self.widgets().iter().any(|w| w.name == label)
    }

    /// Clicks the middle of `widget` with the mouse, once X shows the window there: the
    /// window can report its widgets before X has mapped it (its first frames, under load),
    /// and a click then lands on the bare screen. Each click is logged with where the window
    /// was, shown if the test fails.
    pub fn click(&self, widget: &Widget) {
        let (x, y, w, h) = widget.rect;
        let (cx, cy) = (x + w / 2, y + h / 2);
        let mut window = None;
        wait_until(&format!("the window shown under {:?}", widget.name), || {
            window = self.window();
            matches!(window, Some((wx, wy, ww, wh))
                if (wx..wx + ww).contains(&cx) && (wy..wy + wh).contains(&cy))
        });
        eprintln!(
            "click {:?} at {cx},{cy}; the window at {:?}",
            widget.name, window
        );
        // The pointer first, then the button once the window has drawn the pointer's new
        // place: a hover tooltip from where the pointer was (the search box has one) still
        // covers the widget until then, and a press in the same frame lands on the tooltip.
        self.xdotool(&["mousemove", "--sync", &cx.to_string(), &cy.to_string()]);
        let mut before = None;
        wait_until("the window still after the pointer moved", || {
            let now: Vec<_> = self
                .widgets()
                .into_iter()
                .map(|w| (w.name, w.rect))
                .collect();
            let still = before.as_ref() == Some(&now);
            before = Some(now);
            still
        });
        self.xdotool(&["click", "1"]);
    }

    /// Where X shows the app's window (x, y, width, height), if it is mapped and viewable.
    fn window(&self) -> Option<(i32, i32, i32, i32)> {
        let out = Command::new("xdotool")
            .args([
                "search",
                "--onlyvisible",
                "--name",
                "^ez-soundboard$",
                "getwindowgeometry",
                "--shell",
            ])
            .env("DISPLAY", &self.display)
            .output()
            .expect("xdotool runs");
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let get = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
        };
        Some((get("X")?, get("Y")?, get("WIDTH")?, get("HEIGHT")?))
    }

    /// Waits for the widget labelled `label` and clicks it.
    pub fn click_label(&self, label: &str) {
        let widget = self.find_label(label);
        self.click(&widget);
    }

    /// Types `text` on the keyboard, into the widget that has the focus. The window gets
    /// the keyboard first, as a window manager gives it to the window clicked (Xvfb runs
    /// none, and the window ignores keys while it isn't focused).
    pub fn type_text(&self, text: &str) {
        self.xdotool(&[
            "search",
            "--onlyvisible",
            "--name",
            "^ez-soundboard$",
            "windowfocus",
            "type",
            text,
        ]);
    }

    fn xdotool(&self, args: &[&str]) {
        let status = Command::new("xdotool")
            .args(args)
            .env("DISPLAY", &self.display)
            .status()
            .expect("xdotool runs");
        assert!(status.success(), "xdotool {args:?}");
    }
}

/// `org.a11y.Bus`: where the accessibility bus is.
struct A11yBus {
    address: String,
}

#[zbus::interface(name = "org.a11y.Bus")]
impl A11yBus {
    fn get_address(&self) -> String {
        self.address.clone()
    }
}

/// `org.a11y.Status`: on, as when a screen reader runs.
struct Status;

#[zbus::interface(name = "org.a11y.Status")]
impl Status {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn screen_reader_enabled(&self) -> bool {
        true
    }
}

/// The registry's socket, where each app puts its widgets' root.
struct Registry {
    apps: Arc<Mutex<Vec<(String, OwnedObjectPath)>>>,
}

#[zbus::interface(name = "org.a11y.atspi.Socket")]
impl Registry {
    /// The desktop's root comes back as the reply, under the registry's unique name (the
    /// app refuses a well-known one).
    fn embed(
        &self,
        #[zbus(connection)] conn: &zbus::Connection,
        plug: (String, OwnedObjectPath),
    ) -> ((String, OwnedObjectPath),) {
        self.apps.lock().unwrap().push(plug);
        let me = conn.unique_name().expect("connected").to_string();
        ((me, OwnedObjectPath::try_from(ROOT).unwrap()),)
    }
}

/// The portal's file chooser: the folder dialog closes at once with the folder set by
/// [`Desktop::answer_folder_dialog`].
struct FileChooser {
    folder: Arc<Mutex<Option<PathBuf>>>,
}

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
impl FileChooser {
    #[zbus(property)]
    fn version(&self) -> u32 {
        4
    }

    async fn open_file(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        _parent_window: &str,
        _title: &str,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        // The portal's request object: named after the caller and its token. The caller
        // listens there before it calls, so the answer may go out before the reply.
        let sender = header.sender().expect("a caller").as_str().to_owned();
        let token = options
            .get("handle_token")
            .and_then(|t| String::try_from(t.clone()).ok())
            .unwrap_or_default();
        let path = format!(
            "/org/freedesktop/portal/desktop/request/{}/{token}",
            sender.trim_start_matches(':').replace('.', "_")
        );
        let path = OwnedObjectPath::try_from(path).unwrap();
        let folder = self.folder.lock().unwrap().take();
        let mut results: HashMap<&str, Value> = HashMap::new();
        let response = match folder {
            Some(folder) => {
                let uri = format!("file://{}", folder.display());
                results.insert("uris", Value::from(vec![uri]));
                0u32
            }
            None => 1u32,
        };
        conn.emit_signal(
            Some(sender.as_str()),
            path.as_str(),
            "org.freedesktop.portal.Request",
            "Response",
            &(response, results),
        )
        .await?;
        Ok(path)
    }
}
