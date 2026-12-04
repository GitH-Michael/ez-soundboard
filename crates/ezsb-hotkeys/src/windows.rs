//! Global hotkeys on Windows, with `RegisterHotKey`.
//!
//! A registered key belongs to the thread that registered it, and its presses arrive in that
//! thread's message queue as `WM_HOTKEY`. So the backend runs a thread of its own
//! ("windows-hotkeys") that blocks in `GetMessageW` (no polling): new keys are handed to it
//! over a channel with a thread message, and it answers with the keys it couldn't take.
//! `MOD_NOREPEAT` makes a held key fire once, as on X11. Dropping the backend ends the loop,
//! which lets go of the keys.

use std::collections::HashMap;
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, VkKeyScanW, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_LWIN, VK_RWIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY, WM_QUIT,
};

use crate::keys::{win_key, WinKey};
use crate::{BackendKind, Hotkey, HotkeyBackend, KeyProblem, OnPress};

/// The thread message that has the loop take the keys waiting in the channel.
const SET_KEYS: u32 = WM_APP + 1;

/// Windows' error when another program (or another thread) has the combination.
const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;

type Keys = Vec<(u32, Hotkey)>;

/// Hotkeys through `RegisterHotKey`, on the backend's own message thread.
pub struct WindowsBackend {
    thread_id: u32,
    requests: mpsc::Sender<Keys>,
    replies: mpsc::Receiver<Vec<KeyProblem>>,
    thread: Option<JoinHandle<()>>,
}

impl WindowsBackend {
    /// Starts the message thread; `on_press` is called on it with the id of a pressed key.
    pub fn new(on_press: OnPress) -> Result<WindowsBackend, String> {
        let (requests, wanted) = mpsc::channel();
        let (answer, replies) = mpsc::channel();
        let (started, thread_id) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("windows-hotkeys".into())
            .spawn(move || run(on_press, wanted, answer, started))
            .map_err(|e| e.to_string())?;
        let thread_id = thread_id
            .recv()
            .map_err(|_| "the hotkey thread stopped".to_string())?;
        Ok(WindowsBackend {
            thread_id,
            requests,
            replies,
            thread: Some(thread),
        })
    }
}

/// The message thread: makes its queue, says its id, then registers keys and passes presses
/// on until told to quit.
fn run(
    on_press: OnPress,
    wanted: mpsc::Receiver<Keys>,
    answer: mpsc::Sender<Vec<KeyProblem>>,
    started: mpsc::Sender<u32>,
) {
    // SAFETY: plain Win32 calls on this thread with a zeroed MSG it owns.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // Peeking makes the thread's message queue, so a message posted from now on is kept.
    unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    let _ = started.send(unsafe { GetCurrentThreadId() });
    // Registration number -> the app's id.
    let mut taken: HashMap<i32, u32> = HashMap::new();
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        match msg.message {
            WM_HOTKEY => {
                if let Some(id) = taken.get(&(msg.wParam as i32)) {
                    on_press(*id);
                }
            }
            SET_KEYS => {
                // Only the newest list counts.
                let Some(keys) = wanted.try_iter().last() else {
                    continue;
                };
                let _ = answer.send(register(&keys, &mut taken));
            }
            _ => {}
        }
    }
    register(&[], &mut taken);
}

/// Lets go of every key in `taken`, then takes `keys`; returns the ones it couldn't take.
fn register(keys: &[(u32, Hotkey)], taken: &mut HashMap<i32, u32>) -> Vec<KeyProblem> {
    for number in taken.keys() {
        // SAFETY: a key this thread registered with no window.
        unsafe { UnregisterHotKey(std::ptr::null_mut(), *number) };
    }
    taken.clear();
    let mut problems = Vec::new();
    // Registration numbers start at 1; apps may use 0 to 0xBFFF.
    for (number, (id, hotkey)) in (1..).zip(keys) {
        let problem = |reason: String| KeyProblem { id: *id, reason };
        let Some(vk) = virtual_key(hotkey) else {
            problems.push(problem(format!(
                "no key on this keyboard gives {}",
                hotkey.key()
            )));
            continue;
        };
        // SAFETY: a thread hotkey (no window): its presses come to this thread's queue.
        let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), number, win_mods(hotkey), vk) };
        if ok != 0 {
            taken.insert(number, *id);
        } else {
            problems.push(problem(refusal(unsafe { GetLastError() })));
        }
    }
    problems
}

/// The virtual-key code of `hotkey`'s key on this keyboard, if it has one.
fn virtual_key(hotkey: &Hotkey) -> Option<u32> {
    match win_key(hotkey.key())? {
        WinKey::Vk(vk) => Some(u32::from(vk)),
        WinKey::Char(c) => {
            // SAFETY: a plain lookup in this thread's keyboard layout.
            let scan = unsafe { VkKeyScanW(c as u16) };
            // -1: no key types it; the low byte is the key, the high one the shift state.
            (scan != -1).then_some(u32::from(scan as u16 & 0xff))
        }
    }
}

/// `RegisterHotKey`'s modifier flags for `hotkey`, with no auto-repeat.
pub(crate) fn win_mods(hotkey: &Hotkey) -> u32 {
    let m = hotkey.mods;
    let bit = |on: bool, flag: u32| if on { flag } else { 0 };
    MOD_NOREPEAT
        | bit(m.ctrl, MOD_CONTROL)
        | bit(m.alt, MOD_ALT)
        | bit(m.shift, MOD_SHIFT)
        | bit(m.super_key, MOD_WIN)
}

/// Why Windows refused a combination, for the user.
fn refusal(error: u32) -> String {
    if error == ERROR_HOTKEY_ALREADY_REGISTERED {
        "another app already uses this combination".into()
    } else {
        format!("Windows refused this combination (error {error})")
    }
}

impl HotkeyBackend for WindowsBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Windows
    }

    fn set_keys(&mut self, keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        let stopped = || {
            keys.iter()
                .map(|(id, _)| KeyProblem {
                    id: *id,
                    reason: "the hotkey thread stopped".into(),
                })
                .collect()
        };
        if self.requests.send(keys.to_vec()).is_err() {
            return stopped();
        }
        // SAFETY: posting to the thread this backend started; it has a queue by now.
        if unsafe { PostThreadMessageW(self.thread_id, SET_KEYS, 0, 0) } == 0 {
            return stopped();
        }
        self.replies.recv().unwrap_or_else(|_| stopped())
    }

    /// Either Windows key held down now, as the keyboard reports it.
    fn held_super(&self) -> Option<bool> {
        // SAFETY: plain key state queries; the high bit is "down".
        let down = |vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
        Some(down(VK_LWIN) || down(VK_RWIN))
    }
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        // SAFETY: posting to the thread this backend started.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
