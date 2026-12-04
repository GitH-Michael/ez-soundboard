//! SIGTERM, SIGINT and SIGHUP (a plain `kill`, Ctrl+C, logging out) end ez-soundboard the
//! way closing the window does, so the user's own microphone comes back at once instead
//! of at the next start.
//!
//! The handler only writes the signal's number into a socket pair, about all a signal
//! handler may safely do; a thread of its own reads it and runs the quit.

use std::io::{self, Read};
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

const SIGNALS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// How long the quit may take before the process ends anyway (a window that never gets
/// to close, say after the desktop went away).
const GRACE: Duration = Duration::from_secs(10);

/// The socket the handler writes to (-1 until [`on_quit`] set it).
static WRITE_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(signal: libc::c_int) {
    let fd = WRITE_FD.load(Ordering::Relaxed);
    let byte = signal as u8;
    // SAFETY: write(2) is async-signal-safe and `byte` lives through the call; errno is
    // put back so the code the signal interrupted doesn't see the handler's.
    unsafe {
        let errno = *libc::__errno_location();
        libc::write(fd, (&byte as *const u8).cast(), 1);
        *libc::__errno_location() = errno;
    }
}

/// The byte the quit thread writes when `quit` has returned (no signal has number 0).
const QUIT_DONE: u8 = 0;

/// From now on, the first of these signals runs `quit` on a thread of its own. A second
/// one ends the process at once, even while the quit is still running. Once [`GRACE`]
/// has passed, the process ends as soon as `quit` has returned (or at once if it already
/// has). Either way the status is the one a shell gives a signal (128 + its number).
pub fn on_quit(quit: impl FnOnce() + Send + 'static) -> io::Result<()> {
    on_quit_within(GRACE, quit)
}

/// [`on_quit`] with its grace time given, so a test can shorten it.
fn on_quit_within(grace: Duration, quit: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let (mut reader, writer) = UnixStream::pair()?;
    // A full socket drops the byte instead of blocking the handler.
    writer.set_nonblocking(true)?;
    WRITE_FD.store(writer.into_raw_fd(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            let mut byte = [0u8];
            if reader.read_exact(&mut byte).is_err() {
                return;
            }
            let status = 128 + i32::from(byte[0]);
            let spawned = std::thread::Builder::new()
                .name("signal-quit".into())
                .spawn(move || {
                    quit();
                    on_signal(libc::c_int::from(QUIT_DONE));
                });
            let deadline = std::time::Instant::now() + grace;
            // Without a quit thread there is nothing to wait for after the grace time.
            let mut done = spawned.is_err();
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() && done {
                    std::process::exit(status);
                }
                // Past the grace time, wait without a limit for the quit or a signal.
                let _ = reader.set_read_timeout((!left.is_zero()).then_some(left));
                match reader.read_exact(&mut byte) {
                    Ok(()) if byte[0] == QUIT_DONE => done = true,
                    Ok(()) => std::process::exit(128 + i32::from(byte[0])),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => std::process::exit(status),
                }
            }
        })?;
    for signal in SIGNALS {
        // SAFETY: a zeroed sigaction is a valid empty one; `on_signal` only does
        // async-signal-safe work.
        let result = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut())
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::Instant;

    const CHILD: &str = "EZSB_SIGNALS_TEST_CHILD";

    fn raise(signal: libc::c_int) {
        // SAFETY: raise(3) only sends a signal to this process.
        unsafe { libc::raise(signal) };
    }

    /// Runs only in the child process the test below starts: a quit stuck far past a
    /// short grace time, then a second Ctrl+C.
    #[test]
    fn stuck_quit_child() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        on_quit_within(Duration::from_millis(200), || {
            std::thread::sleep(Duration::from_secs(60))
        })
        .unwrap();
        raise(libc::SIGINT);
        std::thread::sleep(Duration::from_millis(800));
        raise(libc::SIGINT);
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_second_signal_ends_a_quit_stuck_past_the_grace_time() {
        let exe = std::env::current_exe().unwrap();
        let started = Instant::now();
        let mut child = Command::new(exe)
            .args(["--exact", "signals::tests::stuck_quit_child", "--nocapture"])
            .env(CHILD, "1")
            .spawn()
            .unwrap();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() > Duration::from_secs(20) {
                let _ = child.kill();
                panic!("the second Ctrl+C didn't end the process");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(status.code(), Some(128 + libc::SIGINT));
    }
}
