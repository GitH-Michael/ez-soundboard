//! The real binary, headless under its own Xvfb with `--output null`, driven only through
//! its socket by second launches. Each test has its own XDG_RUNTIME_DIR, so the socket is
//! its own. Needs Xvfb on PATH (the dev container has it).

// The socket in XDG_RUNTIME_DIR: Unix only. Windows' pipe is tests/pipe.rs.
#![cfg(unix)]

mod common;

use common::{write_tone, Xvfb};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");

/// A test's folder: the runtime folder (socket) and a folder of sounds.
struct Place {
    dir: PathBuf,
    /// Whether XDG_RUNTIME_DIR is set (to `run/`); else TMPDIR is `tmp/` and the variable
    /// is unset.
    runtime_dir: bool,
}

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("ezsb-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        std::fs::create_dir_all(dir.join("sounds")).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
        std::fs::copy(fixtures.join("tone.wav"), dir.join("sounds/Beep.wav")).unwrap();
        write_tone(&dir.join("sounds/long.wav"), 440.0, 10);
        Place {
            dir,
            runtime_dir: true,
        }
    }

    /// A place where XDG_RUNTIME_DIR isn't set.
    fn without_runtime_dir(name: &str) -> Place {
        let mut place = Place::new(name);
        place.runtime_dir = false;
        place
    }

    fn runtime(&self) -> PathBuf {
        self.dir.join("run")
    }

    fn socket(&self) -> PathBuf {
        use std::os::unix::fs::MetadataExt;
        if self.runtime_dir {
            return self.runtime().join("ez-soundboard.sock");
        }
        let uid = std::fs::metadata("/proc/self").unwrap().uid();
        self.dir
            .join(format!("tmp/ez-soundboard-{uid}"))
            .join("ez-soundboard.sock")
    }

    /// The environment the binary runs in: the test's runtime or temporary folder.
    fn env<'c>(&self, command: &'c mut Command) -> &'c mut Command {
        if self.runtime_dir {
            command.env("XDG_RUNTIME_DIR", self.runtime())
        } else {
            command
                .env_remove("XDG_RUNTIME_DIR")
                .env("TMPDIR", self.dir.join("tmp"))
        }
    }

    /// The instance's config: its saved tabs (none unless a test writes some).
    fn config(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    /// A second launch with `args`, as a desktop shortcut would run it.
    fn cli(&self, args: &[&str]) -> Output {
        self.env(Command::new(BIN).args(args))
            .output()
            .expect("binary runs")
    }

    /// A plain start on the display of `x`, its output to nowhere.
    fn spawn(&self, x: &Xvfb) -> Child {
        self.env(
            Command::new(BIN)
                .args(["--output", "null", "--folder"])
                .arg(self.dir.join("sounds"))
                .arg("--config")
                .arg(self.config())
                .env("DISPLAY", &x.display)
                .env_remove("WAYLAND_DISPLAY")
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )
        .spawn()
        .expect("binary runs")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The running instance; killed on drop.
struct Instance {
    child: Child,
    _x: Xvfb,
}

impl Instance {
    /// Starts the app on `place` and waits until it answers on its socket.
    fn start(place: &Place) -> Instance {
        let x = Xvfb::start();
        let child = place.spawn(&x);
        let mut instance = Instance { child, _x: x };
        let start = Instant::now();
        while !place.cli(&["status"]).status.success() {
            assert!(
                instance.child.try_wait().unwrap().is_none(),
                "the instance exited"
            );
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "no answer in 30 s"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        instance
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout(&out)
}

#[test]
fn commands_play_stop_list_and_report_in_the_running_instance() {
    let place = Place::new("commands");
    let _app = Instance::start(&place);

    let list = ok(place.cli(&["list"]));
    assert!(list.starts_with("tab 0 sounds\n"), "{list}");
    assert!(list.contains("\n0:0 Beep\n0:1 long\n"), "{list}");

    assert_eq!(ok(place.cli(&["play", "long"])), "playing 0:1 long\n");
    assert_eq!(ok(place.cli(&["status"])), "0:1 long\n");
    assert_eq!(ok(place.cli(&["stop", "0:1"])), "stopped 0:1 long\n");
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");

    ok(place.cli(&["play", "0:1"]));
    assert_eq!(ok(place.cli(&["stop-all"])), "stopped everything\n");
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");

    let out = place.cli(&["play", "air", "horn"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no sound 'air horn'"));
}

#[cfg(unix)]
#[test]
fn the_socket_is_private_to_the_user() {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let place = Place::new("private");
    let _app = Instance::start(&place);
    let meta = std::fs::metadata(place.socket()).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_second_plain_start_brings_the_first_forward_and_exits() {
    let place = Place::new("second");
    let mut app = Instance::start(&place);
    // A second start, with a display it could open a window on: it must not.
    let x = Xvfb::start();
    let other = place.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let other = other.to_str().unwrap();
    for args in [
        &[][..],
        &["--output", "null"],
        &["--folder", other],
        &["show"],
    ] {
        let mut second = Command::new(BIN)
            .args(args)
            .env("DISPLAY", &x.display)
            .env("XDG_RUNTIME_DIR", place.runtime())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = second.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let _ = second.kill();
                panic!("the second start {args:?} kept running");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "{args:?}");
        let out = second.wait_with_output().unwrap();
        assert_eq!(stdout(&out), "shown\n", "{args:?}");
    }
    assert!(app.is_running());
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");
    // The handed-over `--folder` opened no tab of its own anywhere.
    let list = ok(place.cli(&["list"]));
    assert!(!list.contains("other"), "{list}");
}

#[test]
fn commands_reach_every_tab_and_a_broken_sound_is_an_error() {
    let place = Place::new("tabs");
    // A saved tab before the `--folder` one, so the shown tab is the second.
    let more = place.dir.join("more");
    std::fs::create_dir_all(&more).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures");
    std::fs::copy(fixtures.join("corrupt.mp3"), more.join("broken.mp3")).unwrap();
    write_tone(&more.join("long.wav"), 440.0, 10);
    let mut store = ezsb_core::ConfigStore::open(place.config());
    store.config_mut().tabs.push(ezsb_core::TabConfig {
        name: "more".into(),
        path: more,
        sort: ezsb_core::SortMode::default(),
        ..ezsb_core::TabConfig::default()
    });
    store.save().unwrap();
    let _app = Instance::start(&place);

    // The background check may have marked broken already: "(can't play)" after it.
    let list = ok(place.cli(&["list"]));
    assert!(list.starts_with("tab 0 more\n0:0 broken"), "{list}");
    assert!(
        list.ends_with("\n0:1 long\ntab 1 sounds\n1:0 Beep\n1:1 long\n"),
        "{list}"
    );
    // By id in either tab; by name, the first match.
    assert_eq!(ok(place.cli(&["play", "1:1"])), "playing 1:1 long\n");
    assert_eq!(ok(place.cli(&["play", "long"])), "playing 0:1 long\n");
    assert_eq!(ok(place.cli(&["status"])), "0:1 long\n1:1 long\n");
    ok(place.cli(&["stop-all"]));

    let out = place.cli(&["play", "broken"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("can't play broken: "), "{err}");
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");
}

#[test]
fn a_stale_socket_from_a_crashed_instance_is_replaced() {
    let place = Place::new("stale");
    // A crash (SIGKILL: no clean-up) leaves a socket file nobody listens on. A real
    // process, not a listener made here: a listener in this process can live on for a
    // moment in a child another test forks.
    let mut crashed = Instance::start(&place);
    crashed.child.kill().unwrap();
    crashed.child.wait().unwrap();
    assert!(place.socket().exists());
    let out = place.cli(&["status"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("isn't running"), "{err}");

    let _app = Instance::start(&place);
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");
}

/// Waits until one of `children` exits and returns its index.
fn first_to_exit(children: &mut [Child]) -> usize {
    let start = Instant::now();
    loop {
        for (i, child) in children.iter_mut().enumerate() {
            if child.try_wait().unwrap().is_some() {
                return i;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "both starts kept running: two instances"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn two_starts_at_once_over_a_stale_socket_leave_one_instance() {
    let place = Place::new("race");
    let x = Xvfb::start();
    // A crashed instance (SIGKILL: no clean-up) leaves its socket file each round.
    let mut crashed = Instance::start(&place);
    for round in 0..3 {
        crashed.child.kill().unwrap();
        crashed.child.wait().unwrap();
        assert!(place.socket().exists());

        let mut starts = [place.spawn(&x), place.spawn(&x)];
        let gone = first_to_exit(&mut starts);
        let [a, b] = starts;
        let (gone, mut kept) = if gone == 0 { (a, b) } else { (b, a) };
        let out = gone.wait_with_output().unwrap();
        assert!(out.status.success(), "round {round}");
        assert_eq!(stdout(&out), "shown\n", "round {round}");
        // The other one is the instance, and stays.
        assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");
        std::thread::sleep(Duration::from_millis(300));
        assert!(kept.try_wait().unwrap().is_none(), "round {round}");
        crashed.child = kept;
    }
}

#[cfg(unix)]
#[test]
fn without_a_runtime_folder_the_socket_is_in_a_private_folder() {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    let place = Place::without_runtime_dir("no-runtime");
    let _app = Instance::start(&place);
    assert_eq!(ok(place.cli(&["status"])), "nothing playing\n");
    let socket = std::fs::metadata(place.socket()).unwrap();
    assert!(socket.file_type().is_socket());
    let folder = std::fs::symlink_metadata(place.socket().parent().unwrap()).unwrap();
    assert!(folder.is_dir());
    assert_eq!(folder.uid(), socket.uid());
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    // Nothing of ours is left loose in the shared temporary folder.
    let loose: Vec<_> = std::fs::read_dir(place.dir.join("tmp"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(loose.len(), 1, "{loose:?}");
}

/// Inodes of the sockets in a `/proc/net` table (column `col`).
fn net_inodes(table: &str, col: usize) -> HashSet<String> {
    let text = std::fs::read_to_string(format!("/proc/net/{table}")).unwrap_or_default();
    text.lines()
        .skip(1)
        .filter_map(|l| l.split_whitespace().nth(col).map(String::from))
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn the_app_opens_no_network_socket() {
    let place = Place::new("network");
    let app = Instance::start(&place);
    ok(place.cli(&["play", "long"]));
    // What `ss`/`lsof` read: the process's socket inodes against the kernel's tables.
    let mine: HashSet<String> = std::fs::read_dir(format!("/proc/{}/fd", app.pid()))
        .unwrap()
        .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
        .filter_map(|l| {
            let l = l.to_string_lossy().into_owned();
            Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_string())
        })
        .collect();
    let unix = net_inodes("unix", 6);
    assert!(
        mine.iter().any(|i| unix.contains(i)),
        "the check sees no unix socket either: {mine:?}"
    );
    for table in [
        "tcp", "tcp6", "udp", "udp6", "raw", "raw6", "udplite", "udplite6",
    ] {
        let net = net_inodes(table, 9);
        let open: Vec<_> = mine.intersection(&net).collect();
        assert!(open.is_empty(), "{table} sockets open: {open:?}");
    }
}
