//! Windows: logging off, shutting down and Ctrl+C (or closing the console ez-soundboard
//! was started from) end it the way the tray's Quit does, so the user's own microphone is
//! Windows' default again at once instead of at the next start. The Linux twin is
//! `signals`.
//!
//! Windows tells a program with windows that the session ends through WM_QUERYENDSESSION
//! and WM_ENDSESSION, sent to its top-level windows (even hidden ones, never to
//! message-only ones), and a console program through its console-control handler. Both
//! are caught: a hidden window of its own on a thread of its own, so they come even while
//! the board's window is closed to the tray, and the handler. The quit runs before either
//! returns, since Windows may end the process right after.
//!
//! The answers are plain functions, built and tested on every system; only the window and
//! the handler are Windows'.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::Mutex;

/// The console-control events (wincon.h).
const CTRL_C_EVENT: u32 = 0;
const CTRL_BREAK_EVENT: u32 = 1;
const CTRL_CLOSE_EVENT: u32 = 2;
const CTRL_LOGOFF_EVENT: u32 = 5;
const CTRL_SHUTDOWN_EVENT: u32 = 6;

/// The end-of-session messages (winuser.h).
pub(crate) const WM_QUERYENDSESSION: u32 = 0x0011;
pub(crate) const WM_ENDSESSION: u32 = 0x0016;

/// The quit, run at most once whoever asks first; a later ask waits until it is done.
pub(crate) struct Quit(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl Quit {
    pub(crate) fn new(quit: impl FnOnce() + Send + 'static) -> Quit {
        Quit(Mutex::new(Some(Box::new(quit))))
    }

    /// Runs the quit if nobody has yet; true if this call ran it. The lock is held while
    /// it runs, so a second ask returns only once the microphone is back.
    fn run(&self) -> bool {
        let mut quit = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match quit.take() {
            Some(quit) => {
                quit();
                true
            }
            None => false,
        }
    }
}

/// The console-control handler's answer to `event`: true, handled (the quit has run);
/// false, Windows' own handling (ending the process). A second Ctrl+C ends the process
/// at once, as on Linux.
pub(crate) fn console_event(event: u32, quit: &Quit) -> bool {
    match event {
        CTRL_C_EVENT | CTRL_BREAK_EVENT => quit.run(),
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT => {
            quit.run();
            true
        }
        _ => false,
    }
}

/// The hidden window's answer to `message`, `None` for the ones it leaves to
/// DefWindowProc. Asked whether the session may end, it may (nothing is unsaved); told it
/// ends (`wparam` non-zero), the quit runs. A cancelled end (zero) changes nothing.
pub(crate) fn window_message(message: u32, wparam: usize, quit: &Quit) -> Option<isize> {
    match message {
        WM_QUERYENDSESSION => Some(1),
        WM_ENDSESSION => {
            if wparam != 0 {
                quit.run();
            }
            Some(0)
        }
        _ => None,
    }
}

#[cfg(windows)]
pub(crate) use windows::on_quit;

#[cfg(windows)]
mod windows {
    use std::sync::OnceLock;

    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
        TranslateMessage, MSG, WNDCLASSW,
    };

    use super::{console_event, window_message, Quit};

    static QUIT: OnceLock<Quit> = OnceLock::new();

    unsafe extern "system" fn on_console(event: u32) -> BOOL {
        QUIT.get().is_some_and(|q| console_event(event, q)).into()
    }

    unsafe extern "system" fn on_message(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match QUIT.get().and_then(|q| window_message(message, wparam, q)) {
            Some(answer) => answer,
            // SAFETY: the arguments Windows passed in, handed on.
            None => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    /// From now on, the end of the session and Ctrl+C run `quit` (once). Call it once.
    pub(crate) fn on_quit(quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
        if QUIT.set(Quit::new(quit)).is_err() {
            return Err(std::io::Error::other("the session's end is already caught"));
        }
        // SAFETY: `on_console` is a valid handler for the life of the process.
        if unsafe { SetConsoleCtrlHandler(Some(on_console), 1) } == 0 {
            eprintln!(
                "ez-soundboard: can't catch Ctrl+C: {}",
                std::io::Error::last_os_error()
            );
        }
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("session end".into())
            .spawn(move || listen(ready_tx))?;
        ready_rx
            .recv()
            .unwrap_or_else(|_| Err(std::io::Error::other("the session thread stopped")))
    }

    /// Opens the hidden window and runs its messages until the process ends.
    fn listen(ready: std::sync::mpsc::Sender<std::io::Result<()>>) {
        let class: Vec<u16> = "ez-soundboard session end\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            lpszClassName: class.as_ptr(),
            // SAFETY: an all-zero WNDCLASSW is a valid empty one; the fields that matter
            // are set above.
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: `wc` and the class name it points to live through both calls. The
        // window is top-level (no parent) but never shown: message-only windows get no
        // end-of-session messages.
        let hwnd = unsafe {
            RegisterClassW(&wc);
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            let _ = ready.send(Err(std::io::Error::last_os_error()));
            return;
        }
        let _ = ready.send(Ok(()));
        // SAFETY: an all-zero MSG is valid for GetMessageW to fill in.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        // GetMessageW gives 0 on WM_QUIT and -1 on an error: both end the loop.
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            // SAFETY: a message GetMessageW just filled in.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A quit that counts its runs.
    fn counted() -> (Quit, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let r = runs.clone();
        let quit = Quit::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        (quit, runs)
    }

    #[test]
    fn the_session_ending_runs_the_quit_before_the_answer() {
        let (quit, runs) = counted();
        assert_eq!(window_message(WM_QUERYENDSESSION, 0, &quit), Some(1));
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "asked only: nothing ends yet"
        );
        assert_eq!(window_message(WM_ENDSESSION, 1, &quit), Some(0));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_cancelled_session_end_keeps_the_app_running() {
        let (quit, runs) = counted();
        assert_eq!(window_message(WM_ENDSESSION, 0, &quit), Some(0));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        // Other messages go to DefWindowProc.
        assert_eq!(window_message(0x0001, 0, &quit), None);
    }

    #[test]
    fn ctrl_c_runs_the_quit_and_a_second_one_ends_the_process() {
        let (quit, runs) = counted();
        assert!(console_event(CTRL_C_EVENT, &quit));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(!console_event(CTRL_C_EVENT, &quit));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn logoff_shutdown_and_a_closed_console_run_the_quit_once() {
        for event in [CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT] {
            let (quit, runs) = counted();
            assert!(console_event(event, &quit));
            // The window's WM_ENDSESSION comes too: the quit doesn't run twice.
            window_message(WM_ENDSESSION, 1, &quit);
            assert_eq!(runs.load(Ordering::SeqCst), 1);
        }
    }
}
