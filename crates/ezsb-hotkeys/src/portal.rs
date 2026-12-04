//! Hotkeys through the desktop's GlobalShortcuts portal (Wayland): the app names its actions
//! (a sound each, stop-all), the desktop gives them keys in its own dialog and says when one
//! is pressed.
//!
//! One thread of its own (`hotkeys-portal`) holds the D-Bus connection and runs it too (zbus
//! starts no thread: `internal_executor(false)`, as the theme reader does). It waits for the
//! desktop's presses and does what the window asks (bind, open the dialog) without blocking
//! the window; it ends, closing its session, when the backend is dropped.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::desktop::{ResponseError, Session};
use futures_lite::future;
use futures_lite::StreamExt;

use crate::trigger::trigger;
use crate::{Action, BackendKind, Hotkey, HotkeyBackend, KeyProblem, OnPress};

/// How long the start waits for the portal's first answer before it gives up on it.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// What the window asks the portal's thread to do.
enum Ask {
    Bind(Vec<Action>),
    Configure,
}

/// Global keys from the desktop's GlobalShortcuts portal.
pub struct PortalBackend {
    asks: async_channel::Sender<Ask>,
    /// Why the portal stopped working, once it has: the keys then come only from the
    /// command line.
    trouble: Arc<Mutex<Option<String>>>,
}

impl PortalBackend {
    /// Connects to the session's portal and opens a session with it, calling `on_press`
    /// with the id of each action the desktop says was pressed. An error says why there is
    /// no portal to use (none on the bus, one without global shortcuts, no answer).
    pub fn connect(on_press: OnPress) -> Result<PortalBackend, String> {
        PortalBackend::start(None, on_press)
    }

    /// As [`PortalBackend::connect`], on the bus at `address` instead of the session's.
    pub fn connect_to(address: &str, on_press: OnPress) -> Result<PortalBackend, String> {
        PortalBackend::start(Some(address.to_owned()), on_press)
    }

    fn start(address: Option<String>, on_press: OnPress) -> Result<PortalBackend, String> {
        let (asks, asked) = async_channel::unbounded();
        let (ready, started) = mpsc::channel();
        let trouble = Arc::new(Mutex::new(None));
        let shared = trouble.clone();
        std::thread::Builder::new()
            .name("hotkeys-portal".into())
            .spawn(move || run(address, on_press, asked, shared, ready))
            .map_err(|e| format!("can't start the portal's thread: {e}"))?;
        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(PortalBackend { asks, trouble }),
            Ok(Err(why)) => Err(why),
            // Dropping `asks` ends the thread once the portal answers.
            Err(_) => Err("the desktop portal didn't answer".into()),
        }
    }

    fn ask(&self, ask: Ask) {
        // The thread only goes when the backend does, or after the bus went away: then
        // there is nothing left to ask.
        let _ = self.asks.try_send(ask);
    }
}

impl HotkeyBackend for PortalBackend {
    fn kind(&self) -> BackendKind {
        match *self.trouble.lock().unwrap() {
            Some(_) => BackendKind::CommandLine,
            None => BackendKind::Portal,
        }
    }

    /// The desktop assigns the keys here, so none is taken from the app (see
    /// [`HotkeyBackend::set_actions`]).
    fn set_keys(&mut self, _keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        Vec::new()
    }

    fn set_actions(&mut self, actions: &[Action]) {
        self.ask(Ask::Bind(actions.to_vec()));
    }

    fn configure(&mut self) {
        self.ask(Ask::Configure);
    }

    fn trouble(&self) -> Option<String> {
        self.trouble.lock().unwrap().clone()
    }
}

/// The portal's thread: connects, says on `ready` whether the portal works, then serves
/// until the backend is dropped or the bus goes away.
fn run(
    address: Option<String>,
    on_press: OnPress,
    asked: async_channel::Receiver<Ask>,
    trouble: Arc<Mutex<Option<String>>>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    async_io::block_on(async {
        let bus = match connect_bus(address.as_deref()).await {
            Ok(bus) => bus,
            Err(e) => {
                let _ = ready.send(Err(format!("no session bus for the desktop portal: {e}")));
                return;
            }
        };
        let drive = async {
            loop {
                bus.executor().tick().await;
            }
        };
        let work = async {
            let opened = open(&bus).await;
            let (portal, session) = match opened {
                Ok(opened) => opened,
                Err(why) => {
                    let _ = ready.send(Err(why));
                    return;
                }
            };
            let _ = ready.send(Ok(()));
            serve(&portal, session, &on_press, &asked, &trouble).await;
        };
        future::or(work, drive).await;
    });
}

async fn connect_bus(address: Option<&str>) -> zbus::Result<zbus::Connection> {
    let builder = match address {
        Some(address) => zbus::connection::Builder::address(address)?,
        None => zbus::connection::Builder::session()?,
    };
    builder.internal_executor(false).build().await
}

/// The portal and a first session: what tells whether the desktop has global shortcuts.
async fn open(
    bus: &zbus::Connection,
) -> Result<(GlobalShortcuts, Session<GlobalShortcuts>), String> {
    let missing = |e: ashpd::Error| format!("the desktop portal has no global shortcuts ({e})");
    let portal = GlobalShortcuts::with_connection(bus.clone())
        .await
        .map_err(missing)?;
    let session = portal
        .create_session(Default::default())
        .await
        .map_err(missing)?;
    Ok((portal, session))
}

/// Calls back for the desktop's presses while doing what the window asks.
async fn serve(
    portal: &GlobalShortcuts,
    mut session: Session<GlobalShortcuts>,
    on_press: &OnPress,
    asked: &async_channel::Receiver<Ask>,
    trouble: &Mutex<Option<String>>,
) {
    // The id of each action by its name, as last bound.
    let ids: RefCell<HashMap<String, u32>> = RefCell::default();
    let listen = async {
        let Ok(mut presses) = portal.receive_activated().await else {
            return;
        };
        while let Some(press) = presses.next().await {
            let id = ids.borrow().get(press.shortcut_id()).copied();
            if let Some(id) = id {
                on_press(id);
            }
        }
    };
    let work = async {
        let mut actions: Vec<Action> = Vec::new();
        let mut bound = false;
        while let Ok(ask) = asked.recv().await {
            let rebind = match ask {
                Ask::Bind(new) => {
                    *ids.borrow_mut() = new.iter().map(|a| (a.name.clone(), a.id)).collect();
                    actions = new;
                    true
                }
                // Version 2 has the desktop's own dialog for a session's shortcuts; before
                // it, binding again is what shows the dialog.
                Ask::Configure if portal.version() >= 2 && bound => {
                    let shown = portal.configure_shortcuts(&session, None, Default::default());
                    if let Err(e) = shown.await {
                        fail(
                            trouble,
                            format!("the desktop portal can't show its dialog ({e})"),
                        );
                    }
                    false
                }
                Ask::Configure => true,
            };
            if !rebind {
                continue;
            }
            if bound {
                // A session's shortcuts are bound once: a new list gets a new session. The
                // desktop keeps each key under its action's name.
                let _ = session.close().await;
                session = match portal.create_session(Default::default()).await {
                    Ok(session) => session,
                    Err(e) => {
                        fail(trouble, format!("the desktop portal stopped working ({e})"));
                        return;
                    }
                };
            }
            bound = true;
            if let Err(why) = bind(portal, &session, &actions).await {
                fail(trouble, why);
            } else {
                *trouble.lock().unwrap() = None;
            }
        }
        let _ = session.close().await;
    };
    future::or(work, listen).await;
}

/// Binds `actions` in `session`. Closing the desktop's dialog is no error: the keys it
/// had stay, and the dialog can be opened again.
async fn bind(
    portal: &GlobalShortcuts,
    session: &Session<GlobalShortcuts>,
    actions: &[Action],
) -> Result<(), String> {
    let shortcuts: Vec<NewShortcut> = actions
        .iter()
        .map(|action| {
            let preferred = action.key.as_ref().map(trigger);
            NewShortcut::new(action.name.clone(), action.description.clone())
                .preferred_trigger(preferred.as_deref())
        })
        .collect();
    let failed = |e: ashpd::Error| format!("the desktop portal refused the shortcuts ({e})");
    let request = portal
        .bind_shortcuts(session, &shortcuts, None, Default::default())
        .await
        .map_err(failed)?;
    match request.response() {
        Ok(_) | Err(ashpd::Error::Response(ResponseError::Cancelled)) => Ok(()),
        Err(e) => Err(failed(e)),
    }
}

fn fail(trouble: &Mutex<Option<String>>, why: String) {
    *trouble.lock().unwrap() = Some(why);
}
