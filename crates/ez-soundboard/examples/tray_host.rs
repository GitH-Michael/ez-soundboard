//! The tray tests' stand-in desktop, for `scripts/measure.sh` (Linux, inside the dev
//! container):
//!   tray_host serve          a tray on $DBUS_SESSION_BUS_ADDRESS until killed; prints
//!                            `icon <bus name>` when an icon registers
//!   tray_host close <title>  presses the close button of the window titled <title> on
//!                            $DISPLAY and waits until it is hidden (exit 1 if it isn't)

#[cfg(target_os = "linux")]
#[path = "../tests/support/tray_host.rs"]
mod tray_host;

#[cfg(target_os = "linux")]
fn main() {
    use std::time::Duration;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wait = Duration::from_secs(10);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve"] => {
            let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
                .expect("DBUS_SESSION_BUS_ADDRESS names the bus");
            let host = tray_host::Host::start(&address);
            let item = host.item(Duration::MAX).expect("waits for ever");
            println!("icon {item}");
            loop {
                std::thread::park();
            }
        }
        ["close", title] => {
            let display = std::env::var("DISPLAY").expect("DISPLAY names the X server");
            let desktop = tray_host::Desktop::open(&display);
            let Some(window) = desktop.wait_window(title, wait) else {
                eprintln!("tray_host: no window titled {title} came within {wait:?}");
                std::process::exit(1);
            };
            desktop.close(window);
            if !desktop.wait_shown(window, false, wait) {
                eprintln!("tray_host: the window stayed on screen");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("usage: tray_host serve | tray_host close <title>");
            std::process::exit(2);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
