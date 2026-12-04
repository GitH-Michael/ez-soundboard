//! scripts/dev.sh must never reach a Docker that `.env.local` didn't name.
//!
//! Each test copies dev.sh into a fresh git repo in a temp folder (so no real `.env.local` is found),
//! puts a fake `docker` on PATH that only logs its arguments, and runs the script with a clean
//! environment. No real Docker is needed.

// A shell script with a fake docker on PATH: not for the Windows build.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let root = std::env::temp_dir().join(format!("ezsb-dev-sh-{}-{name}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let repo = root.join("repo");
        fs::create_dir_all(repo.join("scripts")).unwrap();
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("home")).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/dev.sh");
        fs::copy(script, repo.join("scripts/dev.sh")).unwrap();
        let git = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .env("HOME", root.join("home"))
            .status()
            .expect("git runs");
        assert!(git.success());
        let fake = root.join("bin/docker");
        fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\n",
                root.join("docker.log").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        Sandbox { root }
    }

    fn fake_docker(&self) -> String {
        self.root.join("bin/docker").display().to_string()
    }

    fn run(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        let path = format!(
            "{}:/usr/local/bin:/usr/bin:/bin",
            self.root.join("bin").display()
        );
        Command::new("bash")
            .arg(self.root.join("repo/scripts/dev.sh"))
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.root.join("home"))
            .envs(env.iter().copied())
            .output()
            .expect("bash runs")
    }

    fn docker_log(&self) -> Option<String> {
        fs::read_to_string(self.root.join("docker.log")).ok()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn assert_refused(out: &Output, sandbox: &Sandbox, missing: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "dev.sh should fail, stderr: {stderr}"
    );
    assert_eq!(stderr.lines().count(), 1, "one-line error, got: {stderr}");
    assert!(stderr.contains(missing), "error names {missing}: {stderr}");
    assert_eq!(sandbox.docker_log(), None, "no docker command may run");
}

#[test]
fn refuses_every_command_without_settings() {
    let sandbox = Sandbox::new("none");
    let cache = sandbox.root.join("cache").display().to_string();
    for args in [
        &["build"][..],
        &["true"][..],
        &["sh", "-c", "cargo test"][..],
    ] {
        let out = sandbox.run(&[], args);
        assert_refused(&out, &sandbox, "EZSB_DOCKER");
        assert_refused(&out, &sandbox, "EZSB_LABEL");
        // Even with the cache folder set, nothing runs.
        let out = sandbox.run(&[("EZSB_CACHE_DIR", &cache)], args);
        assert_refused(&out, &sandbox, "EZSB_DOCKER");
    }
}

#[test]
fn refuses_without_docker_setting() {
    let sandbox = Sandbox::new("no-docker");
    for args in [&["build"][..], &["true"][..]] {
        let out = sandbox.run(&[("EZSB_LABEL", "workflow.project=test")], args);
        assert_refused(&out, &sandbox, "EZSB_DOCKER");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("EZSB_LABEL"));
    }
}

#[test]
fn refuses_without_label_setting() {
    let sandbox = Sandbox::new("no-label");
    let docker = sandbox.fake_docker();
    for args in [&["build"][..], &["true"][..]] {
        let out = sandbox.run(&[("EZSB_DOCKER", &docker)], args);
        assert_refused(&out, &sandbox, "EZSB_LABEL");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("EZSB_DOCKER"));
    }
}

#[test]
fn runs_with_settings_from_env_local() {
    let sandbox = Sandbox::new("env-local");
    let cache = sandbox.root.join("cache");
    fs::write(
        sandbox.root.join("repo/.env.local"),
        format!(
            "EZSB_DOCKER=\"{}\"\nEZSB_LABEL=workflow.project=test\nEZSB_CACHE_DIR={}\nEZSB_MIN_FREE_GB=0\n",
            sandbox.fake_docker(),
            cache.display()
        ),
    )
    .unwrap();

    let out = sandbox.run(&[], &["build"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = sandbox.run(&[], &["true"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let log = sandbox.docker_log().expect("docker ran");
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(
        lines[0].starts_with("build --label workflow.project=test -t ez-soundboard-dev "),
        "{log}"
    );
    assert!(
        lines[1].starts_with("run --rm --label workflow.project=test --user 0:0 "),
        "{log}"
    );
    assert!(lines[1].ends_with(" ez-soundboard-dev true"), "{log}");
}

/// Settings for a run that may reach the fake docker, with a free-space floor in GB.
fn floor_env(sandbox: &Sandbox, floor: &str) -> Vec<(String, String)> {
    vec![
        ("EZSB_DOCKER".into(), sandbox.fake_docker()),
        ("EZSB_LABEL".into(), "workflow.project=test".into()),
        (
            "EZSB_CACHE_DIR".into(),
            sandbox.root.join("cache").display().to_string(),
        ),
        ("EZSB_MIN_FREE_GB".into(), floor.into()),
    ]
}

fn run_with(sandbox: &Sandbox, env: &[(String, String)]) -> Output {
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    sandbox.run(&env, &["true"])
}

#[test]
fn refuses_new_target_under_free_space_floor() {
    let sandbox = Sandbox::new("floor-new");
    let out = run_with(&sandbox, &floor_env(&sandbox, "999999"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("GB free"), "names free space: {stderr}");
    assert!(stderr.contains("999999 GB"), "names the floor: {stderr}");
    assert!(!sandbox.root.join("cache/target/repo").exists());
    assert_eq!(sandbox.docker_log(), None, "no docker command may run");
}

#[test]
fn existing_target_keeps_working_under_free_space_floor() {
    let sandbox = Sandbox::new("floor-existing");
    fs::create_dir_all(sandbox.root.join("cache/target/repo")).unwrap();
    let out = run_with(&sandbox, &floor_env(&sandbox, "999999"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(sandbox
        .docker_log()
        .expect("docker ran")
        .starts_with("run --rm "));
}

#[test]
fn creates_new_target_over_free_space_floor() {
    let sandbox = Sandbox::new("floor-ok");
    let out = run_with(&sandbox, &floor_env(&sandbox, "0"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(sandbox.root.join("cache/target/repo").is_dir());
}

/// The Flatpak runtimes live once in the cache folder, not in the checkout's target folder.
#[test]
fn mounts_the_shared_flatpak_folder() {
    let sandbox = Sandbox::new("flatpak-shared");
    let out = run_with(&sandbox, &floor_env(&sandbox, "0"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cache = sandbox.root.join("cache");
    let shared = cache.join("flatpak");
    assert!(shared.is_dir(), "dev.sh makes {}", shared.display());
    let log = sandbox.docker_log().expect("docker ran");
    let run = log.lines().find(|l| l.starts_with("run ")).expect("a run");
    let mount = format!("-v {}:/flatpak ", shared.display());
    assert!(run.contains(&mount), "{mount:?} in {run}");
    let target = format!("-v {}:/target ", cache.join("target/repo").display());
    assert!(run.contains(&target), "{target:?} in {run}");
}

/// build-flatpak.sh inside the container applies the same floor to the shared folder.
#[test]
fn passes_the_free_space_floor_into_the_container() {
    let sandbox = Sandbox::new("floor-passed");
    let out = run_with(&sandbox, &floor_env(&sandbox, "0"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let log = sandbox.docker_log().expect("docker ran");
    let run = log.lines().find(|l| l.starts_with("run ")).expect("a run");
    assert!(run.contains("-e EZSB_MIN_FREE_GB=0 "), "{run}");
}

#[test]
fn runs_privileged_only_with_the_setting() {
    for (i, (value, wanted)) in [(Some("1"), true), (None, false), (Some("0"), false)]
        .into_iter()
        .enumerate()
    {
        let sandbox = Sandbox::new(&format!("privileged-{i}"));
        let mut env = floor_env(&sandbox, "0");
        if let Some(v) = value {
            env.push(("EZSB_PRIVILEGED".into(), v.into()));
        }
        let out = run_with(&sandbox, &env);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        let log = sandbox.docker_log().expect("docker ran");
        let run = log.lines().find(|l| l.starts_with("run ")).expect("a run");
        let has = run.split(' ').any(|a| a == "--privileged");
        assert_eq!(has, wanted, "EZSB_PRIVILEGED={value:?}: {run}");
    }
}

/// windows.sh portable-check reads EZSB_SHOT inside the container (docs/windows.md).
#[test]
fn passes_the_screenshot_path_into_the_container_only_when_set() {
    for (i, (value, wanted)) in [(Some("/shots/w.png"), true), (None, false)]
        .into_iter()
        .enumerate()
    {
        let sandbox = Sandbox::new(&format!("shot-{i}"));
        let mut env = floor_env(&sandbox, "0");
        if let Some(v) = value {
            env.push(("EZSB_SHOT".into(), v.into()));
        }
        let out = run_with(&sandbox, &env);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        let log = sandbox.docker_log().expect("docker ran");
        let run = log.lines().find(|l| l.starts_with("run ")).expect("a run");
        assert_eq!(
            run.contains("-e EZSB_SHOT=/shots/w.png "),
            wanted,
            "EZSB_SHOT={value:?}: {run}"
        );
        assert_eq!(run.contains("EZSB_SHOT"), wanted, "{run}");
    }
}
