//! SignPath Foundation's terms ask for a code signing policy with set wording and a credit line in
//! the README (spec #74, part C). These tests keep that wording from drifting away.

use std::path::Path;

const CREDIT: &str = "Free code signing provided by [SignPath.io](https://signpath.io), certificate by\n[SignPath Foundation](https://signpath.org).";
const PRIVACY: &str = "This program will not transfer any information to other networked systems unless specifically\nrequested by the user or the person installing or operating it.";

fn repo_file(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn policy_has_credit_privacy_and_the_cable_case() {
    let policy = repo_file("CODE_SIGNING_POLICY.md");
    assert!(policy.contains(CREDIT), "credit line missing");
    assert!(policy.contains(PRIVACY), "privacy sentence missing");
    assert!(policy.contains("**Set up the mic**"), "button name missing");
    assert!(policy.contains("VB-CABLE"), "VB-CABLE case missing");
    assert!(
        policy.contains("Approvers: [GitH-Michael]"),
        "approvers missing"
    );
}

#[test]
fn readme_has_credit_and_policy_link() {
    let readme = repo_file("README.md");
    assert!(readme.contains(CREDIT), "credit line missing");
    assert!(
        readme.contains("(CODE_SIGNING_POLICY.md)"),
        "policy link missing"
    );
}
