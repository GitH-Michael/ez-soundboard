//! The command socket on its own, in this process: claiming it under a race, the private
//! folder it falls back to, and clients that are slow or say nothing. No window, no other
//! process (a child forked here could hold a listener for a moment).

#![cfg(target_os = "linux")]

use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use ez_soundboard::ipc::{self, Claim};
use ez_soundboard::Command;

/// A fresh folder of the test's own, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("ezsb-ipc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn uid() -> u32 {
    std::fs::metadata("/proc/self").unwrap().uid()
}

/// Leaves a socket file at `path` that nobody listens on, as a crashed instance does.
fn stale_socket(path: &Path) {
    drop(UnixListener::bind(path).unwrap());
    assert_eq!(
        UnixStream::connect(path).unwrap_err().kind(),
        std::io::ErrorKind::ConnectionRefused
    );
}

#[test]
fn two_claims_at_once_over_a_stale_socket_make_one_instance() {
    let dir = Dir::new("race");
    let path = dir.0.join("ez-soundboard.sock");
    stale_socket(&path);
    for round in 0..1000 {
        let start = Arc::new(Barrier::new(2));
        let claims: Vec<_> = (0..2)
            .map(|_| {
                let (start, path) = (start.clone(), path.clone());
                std::thread::spawn(move || {
                    start.wait();
                    ipc::claim(&path).unwrap()
                })
            })
            .collect();
        let claims: Vec<Claim> = claims.into_iter().map(|t| t.join().unwrap()).collect();
        let ours = claims
            .iter()
            .filter(|c| matches!(c, Claim::Ours(_)))
            .count();
        assert_eq!(ours, 1, "round {round}: {ours} instances");
        // Dropped, the instance leaves its file behind: the next round starts stale again.
    }
}

#[test]
fn without_a_runtime_folder_the_socket_is_in_a_private_folder() {
    let dir = Dir::new("private");
    let path = ipc::socket_path_for(None, &dir.0).unwrap();
    let folder = dir.0.join(format!("ez-soundboard-{}", uid()));
    assert_eq!(path, folder.join("ez-soundboard.sock"));
    let meta = std::fs::symlink_metadata(&folder).unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.uid(), uid());
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    // Asked again, the same folder.
    assert_eq!(ipc::socket_path_for(None, &dir.0).unwrap(), path);
    // A relative runtime folder is ignored, as the XDG spec says.
    assert_eq!(
        ipc::socket_path_for(Some("run".into()), &dir.0).unwrap(),
        path
    );
    // A real one is used as it is.
    let run = dir.0.join("run");
    assert_eq!(
        ipc::socket_path_for(Some(run.clone()), &dir.0).unwrap(),
        run.join("ez-soundboard.sock")
    );
}

#[test]
fn an_open_private_folder_of_ours_is_closed_to_others() {
    let dir = Dir::new("loose");
    let folder = dir.0.join(format!("ez-soundboard-{}", uid()));
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o777)).unwrap();
    ipc::socket_path_for(None, &dir.0).unwrap();
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_private_folder_that_is_a_link_is_refused() {
    let dir = Dir::new("link");
    let elsewhere = dir.0.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let folder = dir.0.join(format!("ez-soundboard-{}", uid()));
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
    let err = ipc::socket_path_for(None, &dir.0).unwrap_err();
    assert!(err.to_string().contains("isn't a folder"), "{err}");
}

#[test]
fn a_private_folder_of_another_user_is_refused() {
    if uid() != 0 {
        // Only root can give a folder to someone else (the dev container runs as root).
        eprintln!("skipped: needs root");
        return;
    }
    let dir = Dir::new("theirs");
    let folder = dir.0.join("ez-soundboard-0");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::chown(&folder, Some(4242), Some(4242)).unwrap();
    let err = ipc::socket_path_for(None, &dir.0).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(err.to_string().contains("belongs to another user"), "{err}");
    assert_eq!(std::fs::metadata(&folder).unwrap().uid(), 4242);
}

#[test]
fn a_slow_or_silent_client_does_not_hold_up_others() {
    let dir = Dir::new("slow");
    let path = dir.0.join("ez-soundboard.sock");
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    server
        .spawn(|command: &Command| Ok(format!("ran {}", command.line())))
        .unwrap();

    // One connects and says nothing; another sends a byte now and then, never a whole line.
    let _silent = UnixStream::connect(&path).unwrap();
    let mut slow = UnixStream::connect(&path).unwrap();
    let trickle = std::thread::spawn(move || {
        for _ in 0..20 {
            if slow.write_all(b"s").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    std::thread::sleep(Duration::from_millis(100));

    let start = Instant::now();
    let reply = ipc::send(&path, &Command::Status).unwrap();
    assert_eq!(reply, Ok("ran status".into()));
    // The server reads a command line for up to 2 s: this one didn't wait behind theirs.
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "waited {:?}",
        start.elapsed()
    );
    trickle.join().unwrap();
}

#[test]
fn a_seventeenth_client_at_once_is_refused_and_slots_come_back() {
    let dir = Dir::new("cap");
    let path = dir.0.join("ez-soundboard.sock");
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    server
        .spawn(|command: &Command| Ok(format!("ran {}", command.line())))
        .unwrap();

    // Sixteen connect and hold on without a word: every slot is taken.
    let holding: Vec<UnixStream> = (0..16)
        .map(|_| UnixStream::connect(&path).unwrap())
        .collect();
    let start = Instant::now();
    // Several tries, each refused at once (a refusal takes no slot of its own).
    for _ in 0..20 {
        let reply = ipc::send(&path, &Command::Status).unwrap();
        assert_eq!(reply, Err("too many commands at once".into()));
    }
    // The server gives a silent client 2 s: these were refused before any was let go.
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "took {:?}",
        start.elapsed()
    );

    // They leave: their slots come back, well before the 2 s read timeout would end them.
    drop(holding);
    let deadline = Instant::now() + Duration::from_millis(1000);
    loop {
        let reply = ipc::send(&path, &Command::Status).unwrap();
        if reply == Ok("ran status".into()) {
            break;
        }
        assert_eq!(reply, Err("too many commands at once".into()));
        assert!(Instant::now() < deadline, "the slots never came back");
        std::thread::sleep(Duration::from_millis(10));
    }
}
