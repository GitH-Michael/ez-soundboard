//! Global hotkeys on X11: the app grabs each combination on the root window, so the X
//! server sends it the key press whatever window has focus.
//!
//! One thread blocks in `wait_for_event` (no timer, no polling) and calls back on a press.
//! A combination is grabbed four times, with and without NumLock and CapsLock, so those
//! don't change which combination it is. Holding a key down counts once: the thread waits
//! for its release (detectable auto-repeat is asked for, so the server sends no fake
//! releases in between).

use std::sync::{Arc, Mutex};

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode,
    Keycode, ModMask, Window, WindowClass,
};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;

use crate::{BackendKind, Hotkey, HotkeyBackend, KeyProblem, OnPress};

/// The modifiers that make a combination; the others (NumLock, CapsLock, …) are ignored.
const MATTERS: u16 = 0x1 | 0x4 | 0x8 | 0x40; // Shift, Control, Mod1 (Alt), Mod4 (Super)

/// NumLock (Mod2) and CapsLock (Lock), in every mix, grabbed beside each combination.
const LOCKS: [u16; 4] = [0, 0x10, 0x2, 0x10 | 0x2];

/// One grabbed combination.
#[derive(Clone, Copy, Debug)]
struct Grab {
    id: u32,
    keycode: Keycode,
    mods: u16,
    /// Pressed and not let go yet: a repeat isn't a new press.
    held: bool,
}

/// Global hotkeys from an X server.
pub struct X11Backend {
    conn: Arc<RustConnection>,
    root: Window,
    /// The thread's own window: a message to it tells the thread to stop.
    wake: Window,
    grabs: Arc<Mutex<Vec<Grab>>>,
}

impl X11Backend {
    /// Connects to the X server `display` (`None`: the `DISPLAY` variable's) and starts the
    /// thread that calls `on_press` with the id of each combination pressed.
    pub fn connect(display: Option<&str>, on_press: OnPress) -> Result<X11Backend, String> {
        let (conn, screen) = x11rb::connect(display).map_err(|e| e.to_string())?;
        let conn = Arc::new(conn);
        let root = conn.setup().roots[screen].root;
        let wake = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_window(
            0,
            wake,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| e.to_string())?;
        detectable_auto_repeat(&conn);

        let grabs = Arc::new(Mutex::new(Vec::new()));
        let (thread_conn, thread_grabs) = (conn.clone(), grabs.clone());
        std::thread::Builder::new()
            .name("x11-hotkeys".into())
            .spawn(move || listen(&thread_conn, wake, &thread_grabs, &on_press))
            .map_err(|e| e.to_string())?;
        Ok(X11Backend {
            conn,
            root,
            wake,
            grabs,
        })
    }

    fn ungrab_all(&self) {
        let mut grabs = self.grabs.lock().unwrap();
        for grab in grabs.drain(..) {
            for lock in LOCKS {
                let _ =
                    self.conn
                        .ungrab_key(grab.keycode, self.root, ModMask::from(grab.mods | lock));
            }
        }
    }

    /// Grabs `keycode` with `mods`, in each lock mix. Another client holding one of them
    /// undoes the rest and is the error.
    fn grab(&self, keycode: Keycode, mods: u16) -> Result<(), String> {
        for (n, lock) in LOCKS.into_iter().enumerate() {
            let cookie = self.conn.grab_key(
                true,
                self.root,
                ModMask::from(mods | lock),
                keycode,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            );
            let result = cookie.map_err(ReplyError::from).and_then(|c| c.check());
            if let Err(e) = result {
                for lock in &LOCKS[..n] {
                    let _ = self
                        .conn
                        .ungrab_key(keycode, self.root, ModMask::from(mods | lock));
                }
                return Err(match e {
                    ReplyError::X11Error(x) if x.error_kind == ErrorKind::Access => {
                        "another app already uses this combination".to_string()
                    }
                    e => format!("the X server refused it: {e}"),
                });
            }
        }
        Ok(())
    }

    /// The keycode of the key that gives `keysym`, the key's own symbol first.
    fn keycode(&self, keysym: u32) -> Option<Keycode> {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = self
            .conn
            .get_keyboard_mapping(min, max - min + 1)
            .ok()?
            .reply()
            .ok()?;
        let per = usize::from(map.keysyms_per_keycode).max(1);
        let rows: Vec<&[u32]> = map.keysyms.chunks(per).collect();
        (0..per).find_map(|column| {
            let row = rows.iter().position(|r| r.get(column) == Some(&keysym))?;
            Some(min + row as u8)
        })
    }
}

impl HotkeyBackend for X11Backend {
    fn kind(&self) -> BackendKind {
        BackendKind::X11
    }

    fn set_keys(&mut self, keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        self.ungrab_all();
        let mut problems = Vec::new();
        let mut taken = Vec::new();
        for (id, hotkey) in keys {
            let problem = |reason: String| KeyProblem { id: *id, reason };
            let keysym = crate::keys::keysym(hotkey.key()).expect("every key name has a keysym");
            let Some(keycode) = self.keycode(keysym) else {
                problems.push(problem(format!(
                    "no key on this keyboard gives {}",
                    hotkey.key()
                )));
                continue;
            };
            let mods = x11_mods(hotkey);
            match self.grab(keycode, mods) {
                Ok(()) => taken.push(Grab {
                    id: *id,
                    keycode,
                    mods,
                    held: false,
                }),
                Err(reason) => problems.push(problem(reason)),
            }
        }
        *self.grabs.lock().unwrap() = taken;
        let _ = self.conn.flush();
        problems
    }

    /// Mod4 in the pointer's state: the modifiers the server sees held now.
    fn held_super(&self) -> Option<bool> {
        let reply = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(u16::from(reply.mask) & u16::from(ModMask::M4) != 0)
    }
}

impl Drop for X11Backend {
    fn drop(&mut self) {
        self.ungrab_all();
        let message = ClientMessageEvent::new(32, self.wake, AtomEnum::STRING, [0u32; 5]);
        let _ = self
            .conn
            .send_event(false, self.wake, EventMask::NO_EVENT, message);
        // A round trip: the server has let go of the keys before this returns, so another
        // client can take them straight away.
        if let Ok(cookie) = self.conn.get_input_focus() {
            let _ = cookie.reply();
        }
    }
}

fn x11_mods(hotkey: &Hotkey) -> u16 {
    let m = hotkey.mods;
    let bit = |on: bool, mask: ModMask| if on { u16::from(mask) } else { 0 };
    bit(m.ctrl, ModMask::CONTROL)
        | bit(m.alt, ModMask::M1)
        | bit(m.shift, ModMask::SHIFT)
        | bit(m.super_key, ModMask::M4)
}

/// Asks the server not to send a release before each auto-repeated press. Without it a held
/// key still counts once while the repeats come faster than the releases are seen.
fn detectable_auto_repeat(conn: &RustConnection) {
    let ok = conn
        .xkb_use_extension(1, 0)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some_and(|r| r.supported);
    if ok {
        let flag = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        let none = xkb::BoolCtrl::from(0u32);
        let device = xkb::ID::USE_CORE_KBD.into();
        if let Ok(cookie) = conn.xkb_per_client_flags(device, flag, flag, none, none, none) {
            let _ = cookie.reply();
        }
    }
}

/// The thread: waits for events until the backend is dropped or the server goes away.
fn listen(conn: &RustConnection, wake: Window, grabs: &Mutex<Vec<Grab>>, on_press: &OnPress) {
    loop {
        match conn.wait_for_event() {
            Ok(Event::KeyPress(e)) => {
                let mods = u16::from(e.state) & MATTERS;
                let fired = grabs
                    .lock()
                    .unwrap()
                    .iter_mut()
                    .find(|g| g.keycode == e.detail && g.mods == mods)
                    .and_then(|g| (!std::mem::replace(&mut g.held, true)).then_some(g.id));
                if let Some(id) = fired {
                    on_press(id);
                }
            }
            Ok(Event::KeyRelease(e)) => {
                let mut grabs = grabs.lock().unwrap();
                for grab in grabs.iter_mut().filter(|g| g.keycode == e.detail) {
                    grab.held = false;
                }
            }
            Ok(Event::ClientMessage(e)) if e.window == wake => return,
            Ok(_) => {}
            Err(_) => return,
        }
    }
}
