//! scripts/build-flatpak.sh keeps the Flatpak runtimes once, shared by every checkout.
//!
//! Runs the script with fake `flatpak` and `flatpak-builder` on PATH: the fake builder
//! "downloads" the runtimes (logs a line, makes the folder) only when they aren't in
//! FLATPAK_USER_DIR yet. Two checkouts build one after the other into their own output
//! folders; the runtimes must be downloaded once. No real Flatpak is needed.
//! Also: a second build waits while another holds the lock on the shared folder, and
//! CARGO_BUILD_JOBS reaches flatpak-builder as --jobs.

// A shell script with fake tools on PATH: not for the Windows build.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const FLATPAK: &str = r#"#!/bin/sh
if [ "$1" = --user ]; then shift; fi
case "$1" in
    remote-add|install) ;;
    info) [ -d "$FLATPAK_USER_DIR/runtime/${2%%//*}" ] ;;
    pin)
        shift
        if [ $# = 0 ]; then cat "$FLATPAK_USER_DIR/pins" 2>/dev/null || true
        else echo "pin $*" >> "$FAKE_LOG.steps"; fi ;;
    uninstall) echo "$*" >> "$FAKE_LOG.steps"; echo "removed old.Runtime" ;;
    list) ls "$FLATPAK_USER_DIR/runtime" 2>/dev/null || true ;;
    build-bundle) touch "$3" ;;
    run) echo "ez-soundboard 9.9.9" ;;
    *) echo "fake flatpak: $*" >&2; exit 1 ;;
esac
"#;

const BUILDER: &str = r#"#!/bin/sh
echo "$FLATPAK_USER_DIR" >> "$FAKE_LOG.user-dirs"
echo build >> "$FAKE_LOG.steps"
if [ ! -d "$FLATPAK_USER_DIR/runtime" ]; then
    echo download >> "$FAKE_LOG.downloads"
    mkdir -p "$FLATPAK_USER_DIR/runtime/org.freedesktop.Sdk"
fi
for a in "$@"; do
    case "$a" in
        --repo=*) mkdir -p "${a#--repo=}" ;;
        --jobs*) echo "$a" >> "$FAKE_LOG.jobs" ;;
    esac
done
"#;

/// Free space on the shared folder's disk, in GB: FAKE_FREE_GB (default plenty).
const DF: &str = r#"#!/bin/sh
echo " Avail"
echo " ${FAKE_FREE_GB:-1000}G"
"#;

/// The runtimes the manifest names, as the fake keeps them in FLATPAK_USER_DIR/runtime.
const RUNTIMES: [&str; 4] = [
    "org.freedesktop.Platform",
    "org.freedesktop.Sdk",
    "org.freedesktop.Sdk.Extension.rust-stable",
    "org.freedesktop.Sdk.Extension.llvm20",
];

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let root = std::env::temp_dir().join(format!("ezsb-flatpak-{}-{name}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/Cargo.toml"),
            "[workspace.package]\nversion = \"9.9.9\"\n",
        )
        .unwrap();
        let packaging = root.join("src/crates/ez-soundboard/packaging");
        fs::create_dir_all(&packaging).unwrap();
        let manifest = "io.github.ez_soundboard.EzSoundboard.yml";
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("packaging")
                .join(manifest),
            packaging.join(manifest),
        )
        .unwrap();
        for (tool, body) in [
            ("flatpak", FLATPAK),
            ("flatpak-builder", BUILDER),
            ("df", DF),
        ] {
            let path = root.join("bin").join(tool);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Sandbox { root }
    }

    /// Builds as checkout `checkout`: its own output folder, the one shared folder.
    fn build(&self, checkout: &str) -> Output {
        self.command(checkout).output().expect("bash runs")
    }

    fn command(&self, checkout: &str) -> Command {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-flatpak.sh");
        let path = format!(
            "{}:/usr/local/bin:/usr/bin:/bin",
            self.root.join("bin").display()
        );
        let mut command = Command::new("bash");
        command
            .arg(script)
            .env_clear()
            .env("PATH", path)
            .env("FAKE_LOG", self.root.join("log"))
            .env("EZSB_FLATPAK_SRC", self.root.join("src"))
            .env("EZSB_FLATPAK_OUT", self.out(checkout))
            .env("EZSB_FLATPAK_SHARED", self.root.join("shared"));
        command
    }

    fn out(&self, checkout: &str) -> PathBuf {
        self.root.join("target").join(checkout).join("flatpak")
    }

    fn log(&self, kind: &str) -> String {
        fs::read_to_string(self.root.join(format!("log.{kind}"))).unwrap_or_default()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stdout_of(out: &Output) -> String {
    assert!(
        out.status.success(),
        "build-flatpak.sh failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn two_checkouts_download_the_runtimes_once() {
    let sandbox = Sandbox::new("two-checkouts");
    let first = stdout_of(&sandbox.build("checkout-a"));
    let second = stdout_of(&sandbox.build("checkout-b"));

    assert_eq!(sandbox.log("downloads"), "download\n", "downloaded once");
    let shared = sandbox.root.join("shared/user").display().to_string();
    assert_eq!(
        sandbox.log("user-dirs"),
        format!("{shared}\n{shared}\n"),
        "both checkouts use the shared folder"
    );
    assert!(
        first.contains("runtimes downloaded into") && first.contains("org.freedesktop.Sdk"),
        "{first}"
    );
    assert!(second.contains("nothing downloaded"), "{second}");
    for checkout in ["checkout-a", "checkout-b"] {
        let out = sandbox.out(checkout);
        assert!(
            out.join("ez-soundboard.flatpak").is_file(),
            "{checkout}'s bundle"
        );
        assert!(
            !out.join("user").exists(),
            "no runtimes in {checkout}'s folder"
        );
    }
}

#[test]
fn names_runtimes_left_in_the_checkout_from_before() {
    let sandbox = Sandbox::new("old-copy");
    fs::create_dir_all(sandbox.out("checkout-a").join("user/runtime")).unwrap();
    let out = stdout_of(&sandbox.build("checkout-a"));
    assert!(out.contains("from before they were shared"), "{out}");
}

/// Holds the lock on the shared folder, as a running build does, until dropped.
struct LockHolder {
    child: Child,
    release: PathBuf,
}

impl LockHolder {
    fn take(sandbox: &Sandbox) -> LockHolder {
        let shared = sandbox.root.join("shared");
        fs::create_dir_all(&shared).unwrap();
        let held = sandbox.root.join("held");
        let release = sandbox.root.join("release");
        let child = Command::new("flock")
            .arg(shared.join("lock"))
            .args([
                "sh",
                "-c",
                "touch \"$1\"; while [ ! -e \"$2\" ]; do sleep 0.05; done",
                "sh",
            ])
            .arg(&held)
            .arg(&release)
            .spawn()
            .expect("flock runs");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !held.exists() {
            assert!(Instant::now() < deadline, "the test never got the lock");
            thread::sleep(Duration::from_millis(20));
        }
        LockHolder { child, release }
    }
}

impl Drop for LockHolder {
    fn drop(&mut self) {
        let _ = fs::write(&self.release, "");
        let _ = self.child.wait();
    }
}

#[test]
fn a_second_build_waits_for_the_lock_on_the_shared_folder() {
    let sandbox = Sandbox::new("lock");
    let holder = LockHolder::take(&sandbox);
    let mut build = sandbox
        .command("checkout-a")
        .stdout(Stdio::piped())
        .spawn()
        .expect("bash runs");
    let mut stdout = BufReader::new(build.stdout.take().unwrap());
    let mut first = String::new();
    stdout.read_line(&mut first).unwrap();
    assert!(first.contains("another Flatpak build uses"), "{first}");

    // Give a build that didn't wait the time to reach the builder.
    thread::sleep(Duration::from_millis(500));
    assert_eq!(
        sandbox.log("user-dirs"),
        "",
        "builder ran while the lock was held"
    );

    drop(holder);
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut stdout, &mut rest).unwrap();
    let status = build.wait().unwrap();
    assert!(
        status.success(),
        "build-flatpak.sh failed after the lock: {rest}"
    );
    assert!(
        !sandbox.log("user-dirs").is_empty(),
        "builder ran after the release"
    );
    assert!(sandbox
        .out("checkout-a")
        .join("ez-soundboard.flatpak")
        .is_file());
}

#[test]
fn cargo_build_jobs_reaches_flatpak_builder_as_jobs() {
    let sandbox = Sandbox::new("jobs");
    let out = sandbox
        .command("checkout-a")
        .env("CARGO_BUILD_JOBS", "3")
        .output()
        .expect("bash runs");
    stdout_of(&out);
    assert_eq!(sandbox.log("jobs"), "--jobs=3\n");
}

#[test]
fn no_jobs_argument_without_cargo_build_jobs() {
    let sandbox = Sandbox::new("no-jobs");
    stdout_of(&sandbox.build("checkout-a"));
    assert_eq!(sandbox.log("jobs"), "", "no --jobs argument");
}

/// Puts the manifest's runtimes in the shared folder, as an earlier build left them.
fn install_all_runtimes(sandbox: &Sandbox) {
    for runtime in RUNTIMES {
        fs::create_dir_all(sandbox.root.join("shared/user/runtime").join(runtime)).unwrap();
    }
}

#[test]
fn refuses_to_download_runtimes_under_the_free_space_floor() {
    let sandbox = Sandbox::new("floor-missing");
    let out = sandbox
        .command("checkout-a")
        .env("FAKE_FREE_GB", "5")
        .env("EZSB_MIN_FREE_GB", "40")
        .output()
        .expect("bash runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(
        stderr.contains("5 GB free") && stderr.contains("floor of 40 GB"),
        "{stderr}"
    );
    assert_eq!(sandbox.log("downloads"), "", "nothing downloaded");
    assert_eq!(sandbox.log("steps"), "", "builder never ran");
}

#[test]
fn builds_under_the_floor_when_all_runtimes_are_there() {
    let sandbox = Sandbox::new("floor-present");
    install_all_runtimes(&sandbox);
    let out = sandbox
        .command("checkout-a")
        .env("FAKE_FREE_GB", "5")
        .env("EZSB_MIN_FREE_GB", "40")
        .output()
        .expect("bash runs");
    stdout_of(&out);
    assert!(sandbox
        .out("checkout-a")
        .join("ez-soundboard.flatpak")
        .is_file());
}

#[test]
fn removes_unused_runtimes_after_the_build_keeping_the_manifests() {
    let sandbox = Sandbox::new("trim");
    install_all_runtimes(&sandbox);
    fs::write(
        sandbox.root.join("shared/user/pins"),
        "runtime/org.freedesktop.Sdk/*/24.08\n",
    )
    .unwrap();
    let out = stdout_of(&sandbox.build("checkout-a"));
    let steps = sandbox.log("steps");
    let lines: Vec<&str> = steps.lines().collect();
    assert_eq!(lines.first(), Some(&"build"), "{steps}");
    assert_eq!(
        lines.last(),
        Some(&"uninstall --unused -y --noninteractive"),
        "{steps}"
    );
    assert!(
        steps.contains("pin --remove runtime/org.freedesktop.Sdk/*/24.08"),
        "an old version's pin goes: {steps}"
    );
    for runtime in RUNTIMES {
        let pin = format!("pin runtime/{runtime}/*/25.08\n");
        assert!(steps.contains(&pin), "{pin:?} kept: {steps}");
    }
    assert!(
        out.contains("removed old.Runtime"),
        "prints what went: {out}"
    );
}
