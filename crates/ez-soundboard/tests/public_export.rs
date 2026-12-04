//! scripts/public-export.sh <public checkout> [<commit>] copies a private commit into a
//! public checkout, audits it and commits under the no-reply identity, never pushing.
//!
//! Each test builds a small private repository and exports it with the real script and
//! patterns file. The private words are put together at run time, so this file passes the
//! audit itself.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const IDENTITY: &str = "GitH-Michael <96454903+GitH-Michael@users.noreply.github.com>";

#[path = "support/export.rs"]
mod export;
use export::{email, no_patterns, root};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Private Dev")
        .env("GIT_AUTHOR_EMAIL", "dev@example.org")
        .env("GIT_COMMITTER_NAME", "Private Dev")
        .env("GIT_COMMITTER_EMAIL", "dev@example.org")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

struct Fixture {
    private: PathBuf,
    public: PathBuf,
}

fn fixture(name: &str) -> Fixture {
    let base = std::env::temp_dir().join(format!("ezsb-export-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let private = base.join("private");
    fs::create_dir_all(&private).unwrap();
    git(&private, &["init", "-q", "-b", "main"]);
    write(
        &private,
        "Cargo.toml",
        "[workspace.package]\nversion = \"0.2.0\"\n",
    );
    write(&private, "README.md", "A soundboard.\n");
    write(&private, "docs/old.md", "Old notes.\n");
    write(
        &private,
        &format!(".{}/STATE.md", "workflow"),
        &format!("on {}{}\n", "mu", "rim"),
    );
    write(&private, ".env.local", &format!("HOST={}.168.1.20\n", 192));
    write(&private, "AGENTS.md", &format!("mail {}\n", email()));
    write(&private, "CLAUDE.md", "@AGENTS.md\n");
    write(
        &private,
        "docs/agents/tracker.md",
        &format!("{}{}\n", "pop-", "os"),
    );
    write(
        &private,
        "scripts/public-export-patterns.txt",
        &format!("deny email {}\n", email()),
    );
    git(&private, &["add", "-A", "-f"]);
    git(&private, &["commit", "-q", "-m", "start"]);
    Fixture {
        private,
        public: base.join("public"),
    }
}

fn export(f: &Fixture) -> Output {
    Command::new("bash")
        .arg(root().join("scripts/public-export.sh"))
        .arg(&f.public)
        .current_dir(&f.private)
        .env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL")
        .output()
        .unwrap()
}

fn ok(out: &Output) {
    assert!(
        out.status.success(),
        "export failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn first_export_leaves_private_files_out_and_commits_as_no_reply() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("first");
    ok(&export(&f));
    let files = git(&f.public, &["ls-files"]);
    assert_eq!(files, "Cargo.toml\nREADME.md\ndocs/old.md");
    assert!(!f.public.join(".workflow").exists());
    assert!(!f.public.join(".env.local").exists());
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(
        git(&f.public, &["log", "-1", "--format=%an <%ae>"]),
        IDENTITY
    );
    assert_eq!(
        git(&f.public, &["log", "-1", "--format=%cn <%ce>"]),
        IDENTITY
    );
    assert_eq!(git(&f.public, &["remote"]), "");
}

#[test]
fn second_export_adds_one_release_commit_and_removes_deleted_files() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("second");
    ok(&export(&f));
    git(&f.private, &["rm", "-q", "docs/old.md"]);
    write(
        &f.private,
        "Cargo.toml",
        "[workspace.package]\nversion = \"0.3.1\"\n",
    );
    git(&f.private, &["commit", "-q", "-am", "next"]);
    ok(&export(&f));
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(
        git(&f.public, &["log", "-1", "--format=%s"]),
        "Release v0.3.1"
    );
    assert_eq!(
        git(&f.public, &["log", "-1", "--format=%an <%ae>"]),
        IDENTITY
    );
    assert_eq!(
        git(&f.public, &["log", "-1", "--format=%cn <%ce>"]),
        IDENTITY
    );
    assert!(!f.public.join("docs/old.md").exists());
    assert_eq!(git(&f.public, &["ls-files"]), "Cargo.toml\nREADME.md");
    assert_eq!(git(&f.public, &["remote"]), "");
}

#[test]
fn private_line_in_an_exported_file_refuses_without_a_commit() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("refuse");
    write(&f.private, "docs/a.md", &format!("lan {}.0.0.5\n", 10));
    git(&f.private, &["add", "docs/a.md"]);
    git(&f.private, &["commit", "-q", "-m", "leak"]);
    let out = export(&f);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("docs/a.md:1: LAN-10"));
    let commits = Command::new("git")
        .args(["rev-parse", "--verify", "-q", "HEAD"])
        .current_dir(&f.public)
        .output()
        .unwrap();
    assert!(!commits.status.success(), "a commit was made");
}

#[test]
fn release_workflow_goes_to_github_workflows() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("workflow");
    write(&f.private, "publish/github/release.yml", "name: release\n");
    git(&f.private, &["add", "publish"]);
    git(&f.private, &["commit", "-q", "-m", "wf"]);
    ok(&export(&f));
    assert_eq!(
        fs::read_to_string(f.public.join(".github/workflows/release.yml")).unwrap(),
        "name: release\n"
    );
}

#[test]
fn exporting_this_repository_passes_the_audit() {
    if no_patterns(79) {
        return;
    }
    let base = std::env::temp_dir().join(format!("ezsb-export-{}-self", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let f = Fixture {
        private: base.join("private"),
        public: base.join("public"),
    };
    copy_tree(&root(), &f.private, true);
    git(&f.private, &["init", "-q", "-b", "main"]);
    git(&f.private, &["add", "-A"]);
    git(&f.private, &["commit", "-q", "-m", "working tree"]);
    ok(&export(&f));
    assert!(f.public.join("Cargo.toml").exists());
    assert!(!f.public.join("scripts/public-export-patterns.txt").exists());
    assert!(!f.public.join("AGENTS.md").exists());
}

fn copy_tree(from: &Path, to: &Path, top: bool) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let skipped_at_top = [".git", ".claude", "public", "target"];
        if top && skipped_at_top.iter().any(|s| name == *s) {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_tree(&entry.path(), &to.join(&name), false);
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

fn refused_without_change(f: &Fixture, kept: &Path, text: &str) {
    let out = export(f);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read_to_string(kept).unwrap(), text);
}

#[test]
fn folder_with_files_but_no_repository_is_refused() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("notrepo");
    write(&f.public, "mywork.txt", "mine\n");
    refused_without_change(&f, &f.public.join("mywork.txt"), "mine\n");
    assert!(!f.public.join(".git").exists());
}

#[test]
fn the_private_checkout_itself_is_refused() {
    if no_patterns(79) {
        return;
    }
    let mut f = fixture("self-target");
    write(&f.private, "untracked.txt", "work\n");
    f.public = f.private.clone();
    refused_without_change(&f, &f.private.join("untracked.txt"), "work\n");
    assert!(f.private.join("AGENTS.md").exists());
    assert_eq!(git(&f.private, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn repository_with_commits_under_another_address_is_refused() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("other-repo");
    fs::create_dir_all(&f.public).unwrap();
    git(&f.public, &["init", "-q", "-b", "main"]);
    write(&f.public, "notes.txt", "other\n");
    git(&f.public, &["add", "notes.txt"]);
    git(&f.public, &["commit", "-q", "-m", "other"]);
    refused_without_change(&f, &f.public.join("notes.txt"), "other\n");
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn refused_audit_on_a_later_release_leaves_public_unchanged_and_export_again_works() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("again");
    ok(&export(&f));
    write(&f.private, "docs/a.md", &format!("lan {}.0.0.5\n", 10));
    git(&f.private, &["add", "docs/a.md"]);
    git(&f.private, &["commit", "-q", "-m", "leak"]);
    let out = export(&f);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("docs/a.md:1: LAN-10"));
    assert_eq!(git(&f.public, &["status", "--porcelain"]), "");
    assert!(!f.public.join("docs/a.md").exists());
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "1");
    write(&f.private, "docs/a.md", "lan fixed\n");
    git(&f.private, &["commit", "-q", "-am", "fix"]);
    ok(&export(&f));
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(git(&f.public, &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(f.public.join("docs/a.md")).unwrap(),
        "lan fixed\n"
    );
}

#[test]
fn repository_with_no_commits_but_files_is_refused() {
    if no_patterns(79) {
        return;
    }
    let f = fixture("empty-repo");
    fs::create_dir_all(&f.public).unwrap();
    git(&f.public, &["init", "-q", "-b", "main"]);
    write(&f.public, "draft.txt", "unsaved\n");
    refused_without_change(&f, &f.public.join("draft.txt"), "unsaved\n");
}

#[test]
fn export_into_a_new_empty_folder_makes_exactly_one_commit() {
    if no_patterns(91) {
        return;
    }
    let f = fixture("empty-folder");
    fs::create_dir_all(&f.public).unwrap();
    ok(&export(&f));
    assert_eq!(git(&f.public, &["log", "--format=%s"]), "Release v0.2.0");
}

#[test]
fn re_export_without_change_makes_no_commit_and_says_so() {
    if no_patterns(91) {
        return;
    }
    let f = fixture("unchanged");
    ok(&export(&f));
    let out = export(&f);
    ok(&out);
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing changed"));
    assert_eq!(git(&f.public, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn re_export_of_changed_files_at_the_same_version_makes_one_commit_naming_it() {
    if no_patterns(91) {
        return;
    }
    let f = fixture("same-version");
    ok(&export(&f));
    write(&f.private, "README.md", "A better soundboard.\n");
    git(&f.private, &["commit", "-q", "-am", "readme"]);
    ok(&export(&f));
    assert_eq!(
        git(&f.public, &["log", "--format=%s"]),
        "Release v0.2.0\nRelease v0.2.0"
    );
}
