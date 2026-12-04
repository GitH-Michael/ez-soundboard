//! A stand-in for the desktop's GlobalShortcuts portal, on a session bus of the test's own,
//! for the portal backend's tests. It answers like xdg-desktop-portal: `CreateSession` and
//! `BindShortcuts` reply with a request path and send the result as that request's
//! `Response` signal; it records what it was asked and sends `Activated` when told.
//! Also used by the app's tests (`crates/ez-soundboard/tests/hotkeys_desktop.rs`).

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use zbus::message::Header;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";

/// A session bus of the test's own: `dbus-daemon` (in the dev container) on a socket of
/// its own, stopped when dropped.
pub struct PrivateBus {
    daemon: Child,
    pub address: String,
}

impl PrivateBus {
    pub fn start() -> PrivateBus {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon runs (the dev container has it)");
        let mut line = String::new();
        let out = daemon.stdout.take().expect("dbus-daemon's output");
        BufReader::new(out).read_line(&mut line).unwrap();
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        PrivateBus { daemon, address }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// One shortcut as `BindShortcuts` got it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub id: String,
    pub description: String,
    pub preferred: Option<String>,
}

/// What the portal was asked.
#[derive(Default)]
pub struct Seen {
    /// The sessions made, by path.
    pub sessions: Vec<String>,
    /// The sessions closed, by path.
    pub closed: Vec<String>,
    /// Each `BindShortcuts`: its session and shortcuts.
    pub binds: Vec<(String, Vec<Asked>)>,
    /// How often `ConfigureShortcuts` was called.
    pub configured: u32,
}

/// How the mock answers.
#[derive(Clone, Copy)]
pub struct Behaviour {
    /// The interface's `version` property (2 has `ConfigureShortcuts`).
    pub version: u32,
    /// `BindShortcuts`' response code: 0 done, 1 cancelled by the user, 2 failed.
    pub bind_response: u32,
}

impl Default for Behaviour {
    fn default() -> Behaviour {
        Behaviour {
            version: 2,
            bind_response: 0,
        }
    }
}

/// The mock portal, serving on the bus until dropped.
pub struct MockPortal {
    conn: zbus::Connection,
    seen: Arc<Mutex<Seen>>,
}

impl MockPortal {
    pub fn serve(address: &str, behaviour: Behaviour) -> MockPortal {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shortcuts = Shortcuts {
            seen: seen.clone(),
            behaviour,
        };
        let conn = async_io::block_on(async {
            zbus::connection::Builder::address(address)?
                .name(DESKTOP)?
                .serve_at(PATH, shortcuts)?
                .build()
                .await
        })
        .expect("the mock portal starts");
        MockPortal { conn, seen }
    }

    pub fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap()
    }

    /// Waits up to five seconds for `done` to hold for what was asked.
    pub fn wait_for(&self, done: impl Fn(&Seen) -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if done(&self.seen()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// The desktop says the shortcut `id` of the last session was pressed.
    pub fn activate(&self, id: &str) {
        let session = self.seen().sessions.last().cloned().expect("a session");
        let session = ObjectPath::try_from(session.as_str()).unwrap();
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        async_io::block_on(self.conn.emit_signal(
            None::<&str>,
            PATH,
            INTERFACE,
            "Activated",
            &(session, id, 0u64, options),
        ))
        .expect("Activated is sent");
    }
}

/// The caller's part of a request or session path: its unique name without the colon,
/// dots as underscores.
fn caller(header: &Header<'_>) -> String {
    let sender = header.sender().map(|s| s.as_str()).unwrap_or_default();
    sender.trim_start_matches(':').replace('.', "_")
}

fn text(options: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let value = options.get(key)?;
    value.downcast_ref::<&str>().ok().map(str::to_owned)
}

/// Sends `Response` for the request `token` of the caller, and gives its path.
async fn respond(
    conn: &zbus::Connection,
    header: &Header<'_>,
    options: &HashMap<String, OwnedValue>,
    code: u32,
    results: HashMap<&str, Value<'_>>,
) -> zbus::fdo::Result<OwnedObjectPath> {
    let token = text(options, "handle_token").unwrap_or_else(|| "t".into());
    let path = format!("{PATH}/request/{}/{token}", caller(header));
    let path = OwnedObjectPath::try_from(path).map_err(zbus::Error::from)?;
    let to = header.sender().cloned();
    conn.emit_signal(
        to,
        &path,
        "org.freedesktop.portal.Request",
        "Response",
        &(code, results),
    )
    .await?;
    Ok(path)
}

struct Shortcuts {
    seen: Arc<Mutex<Seen>>,
    behaviour: Behaviour,
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
impl Shortcuts {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        self.behaviour.version
    }

    async fn create_session(
        &self,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = text(&options, "session_handle_token").unwrap_or_else(|| "s".into());
        let session = format!("{PATH}/session/{}/{token}", caller(&header));
        let object = Session {
            path: session.clone(),
            seen: self.seen.clone(),
        };
        conn.object_server().at(session.as_str(), object).await?;
        self.seen.lock().unwrap().sessions.push(session.clone());
        let results = HashMap::from([("session_handle", Value::from(session))]);
        respond(conn, &header, &options, 0, results).await
    }

    async fn bind_shortcuts(
        &self,
        session: OwnedObjectPath,
        shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
        _parent_window: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let asked: Vec<Asked> = shortcuts
            .iter()
            .map(|(id, info)| Asked {
                id: id.clone(),
                description: text(info, "description").unwrap_or_default(),
                preferred: text(info, "preferred_trigger"),
            })
            .collect();
        let bound: Vec<(String, HashMap<String, Value<'_>>)> = asked
            .iter()
            .map(|a| {
                let info = HashMap::from([
                    ("description".to_owned(), Value::from(a.description.clone())),
                    (
                        "trigger_description".to_owned(),
                        Value::from(a.preferred.clone().unwrap_or_default()),
                    ),
                ]);
                (a.id.clone(), info)
            })
            .collect();
        let session = session.as_str().to_owned();
        self.seen.lock().unwrap().binds.push((session, asked));
        let code = self.behaviour.bind_response;
        let results = if code == 0 {
            HashMap::from([("shortcuts", Value::from(bound))])
        } else {
            HashMap::new()
        };
        respond(conn, &header, &options, code, results).await
    }

    async fn configure_shortcuts(
        &self,
        _session: OwnedObjectPath,
        _parent_window: String,
        _options: HashMap<String, OwnedValue>,
    ) {
        self.seen.lock().unwrap().configured += 1;
    }
}

struct Session {
    path: String,
    seen: Arc<Mutex<Seen>>,
}

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl Session {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }

    fn close(&self) {
        self.seen.lock().unwrap().closed.push(self.path.clone());
    }
}
