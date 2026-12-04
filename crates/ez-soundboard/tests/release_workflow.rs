//! The public copy's release workflow (spec #74, part D): only a published release or a manual
//! rerun starts it, every action is pinned to a commit, and only the release job may write.
//! The container has no actionlint, so these checks read the file line by line.

use std::path::Path;

fn workflow() -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../publish/github/release.yml");
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(_) => {
            println!("skipped: no publish/github/release.yml (the public copy, #80)");
            None
        }
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn block<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    let mut lines = text.lines().skip_while(|l| *l != key);
    lines.next().expect(key);
    lines
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .collect()
}

#[test]
fn triggers_are_only_a_published_release_and_a_manual_run() {
    let Some(text) = workflow() else { return };
    let on: Vec<String> = block(&text, "on:")
        .iter()
        .map(|l| l.trim_end().to_string())
        .collect();
    let top: Vec<&str> = on
        .iter()
        .filter(|l| indent(l) == 2)
        .map(|l| l.trim())
        .collect();
    assert_eq!(top, ["release:", "workflow_dispatch:"], "{on:?}");
    assert!(on.contains(&"    types: [published]".to_string()), "{on:?}");
}

#[test]
fn every_action_is_pinned_to_a_full_commit() {
    let Some(text) = workflow() else { return };
    let uses: Vec<&str> = text
        .lines()
        .filter_map(|l| l.trim().trim_start_matches("- ").strip_prefix("uses: "))
        .collect();
    assert!(!uses.is_empty());
    for u in uses {
        let (action, rest) = u.split_once('@').unwrap_or_else(|| panic!("unpinned: {u}"));
        let sha = rest.split_whitespace().next().unwrap();
        assert!(
            sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
            "{action} not pinned to a 40-character SHA: {u}"
        );
        assert!(rest.contains("# v"), "{action} has no version comment");
    }
}

#[test]
fn only_the_release_job_may_write() {
    let Some(text) = workflow() else { return };
    let top = block(&text, "permissions:");
    assert_eq!(top, ["  contents: read"]);
    let mut job = "";
    let mut in_perms = false;
    let mut writers = Vec::new();
    for line in block(&text, "jobs:") {
        let t = line.trim();
        match indent(line) {
            2 => {
                job = t.trim_end_matches(':');
                in_perms = false;
            }
            4 => in_perms = t == "permissions:",
            6 if in_perms => {
                assert!(
                    matches!(t, "contents: read" | "contents: write" | "actions: read"),
                    "{job}: {t}"
                );
                if t.ends_with("write") {
                    writers.push(job.to_string());
                }
            }
            _ => {}
        }
    }
    assert_eq!(writers, ["release"]);
    assert!(!text.contains("id-token"));
}

#[test]
fn release_notes_carry_the_signing_credit_and_policy_link() {
    let Some(text) = workflow() else { return };
    assert!(text
        .contains("Free code signing provided by SignPath.io, certificate by SignPath Foundation"));
    assert!(text.contains("/blob/${TAG}/CODE_SIGNING_POLICY.md"));
}

#[test]
fn the_signed_zip_and_the_release_carry_license_and_credits_beside_the_exe() {
    let Some(text) = workflow() else { return };
    let jobs = &text[text.find("\njobs:").expect("jobs")..];
    let job = block(jobs, "  release:");
    let zip = job
        .iter()
        .find(|l| l.trim_start().starts_with("zip "))
        .expect("a zip line");
    let upload = job
        .iter()
        .find(|l| l.contains("gh release upload"))
        .expect("an upload line");
    for name in ["LICENSE", "CREDITS.md"] {
        assert!(zip.contains(name), "the signed zip lacks {name}: {zip}");
        assert!(upload.contains(name), "the release lacks {name}: {upload}");
    }
}

#[test]
fn secrets_and_variables_are_the_documented_names() {
    let Some(text) = workflow() else { return };
    let docs = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/publishing.md"),
    )
    .unwrap();
    for name in [
        "secrets.SIGNPATH_API_TOKEN",
        "vars.SIGNPATH_ORGANIZATION_ID",
        "vars.SIGNPATH_PROJECT_SLUG",
        "vars.SIGNPATH_SIGNING_POLICY_SLUG",
    ] {
        assert!(text.contains(name), "workflow lacks {name}");
        let bare = name.split('.').nth(1).unwrap();
        assert!(docs.contains(bare), "docs/publishing.md lacks {bare}");
    }
}

fn parse(text: &str) -> Result<serde_yaml_ng::Value, serde_yaml_ng::Error> {
    serde_yaml_ng::from_str(text)
}

fn keys(v: &serde_yaml_ng::Value) -> Vec<String> {
    v.as_mapping()
        .expect("a mapping")
        .keys()
        .map(|k| k.as_str().expect("a string key").to_string())
        .collect()
}

#[test]
fn the_workflow_parses_as_yaml_with_its_triggers_and_jobs() {
    let Some(text) = workflow() else { return };
    let doc = parse(&text).expect("release.yml is valid YAML");
    assert_eq!(keys(&doc["on"]), ["release", "workflow_dispatch"]);
    assert_eq!(doc["on"]["release"]["types"][0].as_str(), Some("published"));
    assert_eq!(keys(&doc["jobs"]), ["build", "sign", "release"]);
    assert_eq!(keys(&doc["permissions"]), ["contents"]);
}

#[test]
fn a_broken_copy_of_the_workflow_does_not_parse() {
    let Some(text) = workflow() else { return };
    let tabbed = text.replacen("    types: [published]", "\ttypes: [published]", 1);
    assert!(parse(&tabbed).is_err(), "a tab indent parsed");
    let unclosed = text.replacen("types: [published]", "types: [published", 1);
    assert!(parse(&unclosed).is_err(), "an unclosed [ parsed");
}
