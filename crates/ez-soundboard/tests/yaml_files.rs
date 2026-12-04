//! Every *.yml / *.yaml file in the repo parses as YAML.

use std::fs;
use std::path::{Path, PathBuf};

const SKIPPED_DIRS: [&str; 4] = [".git", "target", ".workflow", ".claude"];

fn is_nested_checkout(dir: &Path) -> bool {
    dir.join(".git").exists()
}

fn parse_error(text: &str) -> Option<String> {
    use serde::Deserialize;
    serde_yaml_ng::Deserializer::from_str(text)
        .find_map(|doc| serde_yaml_ng::Value::deserialize(doc).err())
        .map(|e| e.to_string())
}

fn yaml_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str())
                && !path.is_symlink()
                && !is_nested_checkout(&path)
            {
                yaml_files(&path, found);
            }
        } else if name.ends_with(".yml") || name.ends_with(".yaml") {
            found.push(path);
        }
    }
}

fn broken_yaml(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    yaml_files(root, &mut files);
    files
        .iter()
        .filter_map(|f| {
            let text = fs::read_to_string(f).unwrap();
            parse_error(&text).map(|e| format!("{}: {e}", f.display()))
        })
        .collect()
}

#[test]
fn every_yaml_file_in_the_repo_parses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    yaml_files(&root, &mut files);
    assert!(files.len() >= 2, "found only {files:?}");
    assert_eq!(broken_yaml(&root), Vec::<String>::new());
}

#[test]
fn a_broken_yaml_file_deep_in_the_tree_is_named() {
    let dir = std::env::temp_dir().join(format!("ezsb-yaml-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("a/b")).unwrap();
    fs::write(dir.join("ok.yml"), "a: [1, 2]\n").unwrap();
    fs::write(dir.join("a/b/bad.yaml"), "a: [1, 2\n").unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::write(dir.join("target/ignored.yml"), "a: [\n").unwrap();
    fs::create_dir_all(dir.join(".claude/worktrees/x")).unwrap();
    fs::write(dir.join(".claude/worktrees/x/bad.yml"), "a: [\n").unwrap();
    fs::create_dir_all(dir.join("nested/.git")).unwrap();
    fs::write(dir.join("nested/bad.yml"), "a: [\n").unwrap();
    fs::write(dir.join("multi.yml"), "a: 1\n---\nb: 2\n").unwrap();
    fs::write(dir.join("multi-bad.yml"), "a: 1\n---\nb: [\n").unwrap();
    fs::write(
        dir.join("markers.yml"),
        "--- # first\na: 1\n...\n--- !!map\nb: 2\n...\n",
    )
    .unwrap();
    fs::write(
        dir.join("markers-bad.yml"),
        "--- # first\na: 1\n...\n--- !!map\nb: [\n",
    )
    .unwrap();
    let broken = broken_yaml(&dir);
    assert!(
        broken.iter().any(|b| b.contains("markers-bad.yml")),
        "{broken:?}"
    );
    assert_eq!(broken.len(), 3, "{broken:?}");
    assert!(
        broken.iter().any(|b| b.contains("a/b/bad.yaml")),
        "{broken:?}"
    );
    assert!(
        broken.iter().any(|b| b.contains("multi-bad.yml")),
        "{broken:?}"
    );
    fs::remove_dir_all(&dir).unwrap();
}
