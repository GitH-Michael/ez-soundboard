//! The tray icon on Windows: a `tray-icon` in the notification area.
//!
//! Its hidden window and menu belong to the thread that made them, so the icon lives on a
//! thread of its own running a Win32 message loop. A click comes back to that loop as a
//! menu or icon event, which goes to the window as a [`TrayEvent`]; a language change asks
//! the loop (a thread message) to put the new labels on the menu. Dropping the returned
//! service ends the loop, which takes the icon out of the notification area.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;

use ezsb_core::t;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostThreadMessageW, TranslateMessage, MSG, WM_APP, WM_QUIT,
};

use super::{icon_argb, Item, Service, TrayEvent, NO_TRAY, SHOWN};

/// The thread message that has the menu read its labels again.
const RELABEL: u32 = WM_APP + 1;

/// The menu's three entries, kept to compare clicks against and to relabel.
struct Entries {
    show: MenuItem,
    stop_all: MenuItem,
    quit: MenuItem,
}

impl Entries {
    fn new() -> Entries {
        Entries {
            show: MenuItem::new(t!("tray.show"), true, None),
            stop_all: MenuItem::new(crate::search::text::stop_all(), true, None),
            quit: MenuItem::new(t!("tray.quit"), true, None),
        }
    }

    fn relabel(&self) {
        self.show.set_text(t!("tray.show"));
        self.stop_all.set_text(crate::search::text::stop_all());
        self.quit.set_text(t!("tray.quit"));
    }

    fn event_of(&self, click: &MenuEvent) -> Option<TrayEvent> {
        [
            (&self.show, TrayEvent::Show),
            (&self.stop_all, TrayEvent::StopAll),
            (&self.quit, TrayEvent::Quit),
        ]
        .into_iter()
        .find(|(entry, _)| click.id == *entry.id())
        .map(|(_, event)| event)
    }
}

/// Puts the icon up on a thread of its own; returns what relabels it and, dropped, takes it
/// down. None when the notification area takes no icon.
pub(super) fn spawn(item: Item) -> Option<Service> {
    let (started, thread_id) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || run(item, started))
        .ok()?;
    match thread_id.recv() {
        Ok(Some(id)) => {
            let icon = IconThread {
                id,
                thread: Some(thread),
            };
            Some(Box::new(move || icon.post(RELABEL)))
        }
        _ => {
            let _ = thread.join();
            None
        }
    }
}

/// The icon's thread: makes the icon, says whether it is up, then runs its messages until
/// told to quit.
fn run(item: Item, started: mpsc::Sender<Option<u32>>) {
    let entries = Entries::new();
    let icon = match make_icon(&entries) {
        Ok(icon) => icon,
        Err(e) => {
            item.state.store(NO_TRAY, Ordering::Release);
            eprintln!("ez-soundboard: no tray icon: {e}");
            let _ = started.send(None);
            return;
        }
    };
    item.state.store(SHOWN, Ordering::Release);
    // SAFETY: no arguments; the id of the thread running this.
    let _ = started.send(Some(unsafe { GetCurrentThreadId() }));

    // SAFETY: MSG is plain data, all zeros is a valid value.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: `msg` is ours to write; a null window takes this thread's messages too.
    // GetMessageW gives 0 on WM_QUIT and -1 on an error: both end the loop.
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        if msg.hwnd.is_null() && msg.message == RELABEL {
            entries.relabel();
        } else {
            // SAFETY: a message GetMessageW just filled in.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // The icon's window procedure, run above, queued what was clicked.
        while let Ok(click) = MenuEvent::receiver().try_recv() {
            if let Some(event) = entries.event_of(&click) {
                item.send(event);
            }
        }
        while let Ok(click) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = click
            {
                item.send(TrayEvent::Show);
            }
        }
    }
    drop(icon);
}

fn make_icon(entries: &Entries) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::with_items(&[&entries.show, &entries.stop_all, &entries.quit])?;
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(crate::TITLE);
    if let Some(icon) = icon(32) {
        builder = builder.with_icon(icon);
    }
    Ok(builder.build()?)
}

/// The fallback icon in the RGBA order Windows takes.
fn icon(size: u32) -> Option<Icon> {
    Icon::from_rgba(rgba(icon_argb(size)), size, size).ok()
}

/// ARGB pixels as RGBA.
fn rgba(mut argb: Vec<u8>) -> Vec<u8> {
    for pixel in argb.as_chunks_mut::<4>().0 {
        pixel.rotate_left(1);
    }
    argb
}

/// The running icon thread: posting to it is how the window reaches it.
struct IconThread {
    id: u32,
    thread: Option<JoinHandle<()>>,
}

impl IconThread {
    fn post(&self, message: u32) {
        // SAFETY: a thread message with no pointers in it; fails harmlessly once the
        // thread has ended.
        unsafe { PostThreadMessageW(self.id, message, 0, 0) };
    }
}

impl Drop for IconThread {
    /// Ends the loop and waits for it, so the icon is gone from the notification area.
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_handed_to_windows_as_rgba() {
        assert!(icon(32).is_some());
        let rgba = rgba(icon_argb(32));
        let at = (16 * 32 + 8) * 4;
        assert_eq!(rgba[at..at + 4], [0x2f, 0x6f, 0xd6, 0xff]);
    }

    /// The icon goes up (or says there is no notification area), takes a relabel, and
    /// goes away again without the window waiting on it.
    #[test]
    fn the_icon_starts_relabels_and_ends() {
        use std::time::{Duration, Instant};

        let tray = super::super::Tray::start(std::sync::Arc::new(|| ()));
        let start = Instant::now();
        while tray.state.load(Ordering::Acquire) == super::super::STARTING {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the icon never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // Until the start thread hands the service over.
        while tray.icon_shown() && tray.service.lock().unwrap().is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no service handed over"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        tray.relabel();
        assert_eq!(tray.events().count(), 0);
        drop(tray);
    }
}
