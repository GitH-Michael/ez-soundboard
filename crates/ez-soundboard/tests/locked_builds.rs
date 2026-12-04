use std::fs;
use std::path::{Path, PathBuf};

fn joined_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        match line.trim_end().strip_suffix('\\') {
            Some(head) => {
                current.push_str(head);
                current.push(' ');
            }
            None => {
                current.push_str(line);
                lines.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

const FLATPAK_MANIFEST: &str =
    "crates/ez-soundboard/packaging/io.github.ez_soundboard.EzSoundboard.yml";

fn shell_words(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace()
        .map(|w| w.trim_matches(['`', ';', '(', ')', '"', '\'', '$']))
}

fn is_release_build(line: &str) -> bool {
    ["cargo", "build", "--release"]
        .iter()
        .all(|token| shell_words(line).any(|w| w == *token))
}

fn unlocked_release_builds(text: &str) -> Vec<String> {
    joined_lines(text)
        .into_iter()
        .filter(|l| l.contains("cargo deb") || is_release_build(l))
        .filter(|l| !shell_words(l).any(|w| w == "--locked"))
        .collect()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_file(name: &str) -> String {
    fs::read_to_string(repo_root().join(name)).unwrap()
}

fn files_under(base: &Path, dir: &str, names: &mut Vec<String>) {
    for entry in fs::read_dir(base.join(dir)).unwrap() {
        let entry = entry.unwrap();
        let path = format!("{dir}/{}", entry.file_name().into_string().unwrap());
        if entry.file_type().unwrap().is_dir() {
            files_under(base, &path, names);
        } else {
            names.push(path);
        }
    }
}

fn scanned_files(base: &Path) -> Vec<String> {
    let mut names = vec!["AGENTS.md".to_string(), FLATPAK_MANIFEST.to_string()];
    files_under(base, "scripts", &mut names);
    names.sort();
    names
}

#[test]
fn scripts_and_flatpak_manifest_are_scanned() {
    let names = scanned_files(&repo_root());
    assert!(names.contains(&FLATPAK_MANIFEST.to_string()));
    assert!(names.contains(&"scripts/windows.sh".to_string()));
    assert!(names.iter().all(|n| repo_root().join(n).is_file()));
}

#[test]
fn an_unlocked_build_in_a_scripts_subfolder_is_found() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("locked-builds-subfolder");
    fs::create_dir_all(base.join("scripts/sub")).unwrap();
    fs::write(base.join("scripts/top.sh"), "echo\n").unwrap();
    fs::write(
        base.join("scripts/sub/x.sh"),
        "cargo build -p a --release\n",
    )
    .unwrap();
    let names = scanned_files(&base);
    let found: Vec<Vec<String>> = names
        .iter()
        .filter(|n| n.starts_with("scripts/"))
        .map(|n| unlocked_release_builds(&fs::read_to_string(base.join(n)).unwrap()))
        .collect();
    assert!(names.contains(&"scripts/sub/x.sh".to_string()), "{names:?}");
    assert_eq!(found.concat(), ["cargo build -p a --release"]);
}

#[test]
fn deb_and_release_build_commands_pass_locked() {
    for name in [
        "scripts/build-deb.sh",
        "scripts/measure.sh",
        "scripts/windows.sh",
        "AGENTS.md",
        FLATPAK_MANIFEST,
    ] {
        let text = repo_file(name);
        assert!(
            text.contains("cargo deb") || joined_lines(&text).iter().any(|l| is_release_build(l)),
            "{name} has no release build command"
        );
    }
    for name in scanned_files(&repo_root()) {
        assert_eq!(
            unlocked_release_builds(&repo_file(&name)),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn a_release_build_without_locked_is_reported() {
    let text = "a\ndeb=\"$(cargo deb -p x)\"\n`cargo build --release --locked`\n`cargo build --release`\ncargo build --release \\\n  --locked -p y\ncargo build --release \\\n  -p z\ncargo build -p w --release\ncargo build --locked --release --target t\n      - cargo build --release --locked -p v\ncargo build -p debug\nsh -c 'cargo build --release'\nsh -c 'cargo build --release --locked'\n";
    assert_eq!(
        unlocked_release_builds(text),
        [
            "deb=\"$(cargo deb -p x)\"",
            "`cargo build --release`",
            "cargo build --release    -p z",
            "cargo build -p w --release",
            "sh -c 'cargo build --release'"
        ]
    );
}
