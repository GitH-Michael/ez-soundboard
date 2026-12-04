# Publishing a release

The project is built in a private repository. Each release goes out as one commit in a
separate public repository, with a fresh history and no private details.

## Steps

1. **Export** (orchestrator). From the private checkout, on the release commit:
   `scripts/public-export.sh public` (the second argument picks another commit; `public/`
   is the default public checkout and is ignored by git). It copies the tracked files
   except the private ones (workflow notes, agent instructions, `.env*` files, the
   audit's patterns file and the paths listed in the script), places
   `publish/github/release.yml` at `.github/workflows/release.yml`, and runs the audit.
2. **Audit**. The export refuses, with no commit, when any file has a private line: it
   prints `file:line: pattern` for each. Fix the line in the private repo, commit, and
   export again. `scripts/public-export.sh --audit <folder>` runs the audit alone: it
   reads the patterns and the allow list from `scripts/public-export-patterns.txt` (or
   the file `EZSB_EXPORT_PATTERNS` names), checks text files line by line against every
   pattern and binary files only for the `email` pattern (`file: email`), skips `.git`,
   excuses a line from one pattern when it matches an allow entry for that pattern
   (`allow <pattern> <regex>   # reason`; it is still checked against all the others),
   and exits 0 when clean, 1 with hits, 2 on a usage error (including an allow entry
   with no regex or naming no `deny` pattern). The reason comment starts at the
   first `#` that has whitespace before it and whitespace or the line end after it;
   a ` #` followed by anything else (such as `a #b`) stays in the regex. To match a
   literal ` # ` in a regex, write it as `[ ]#[ ]`.
3. **Commit**. On a clean audit the export commits "Release vX.Y.Z" (the version from
   `Cargo.toml`) under the public no-reply identity; the first export creates the
   repository. Files removed in private are removed in public. The script never pushes
   and never adds a remote.
4. **Push** (orchestrator). The orchestrator checks the new commit and pushes it to the
   public repository.
5. **Release** (public repository). The release workflow builds the Windows download and
   has it signed (see `CODE_SIGNING_POLICY.md`); the release page carries the files.
   It starts only when a release is published, or by hand ("Run workflow" with the tag)
   to redo one. It runs `scripts/ci-windows.sh` in the container from `container/`,
   sends the portable exe to SignPath, waits for the signing to be approved, attaches the
   signed exe and a zip of it, and adds the SignPath credit and the policy link to the
   release notes.

The build is reproducible from the tag: the Rust version is pinned in `rust-toolchain.toml`
and the build runs `cargo build --locked` against the committed `Cargo.lock`. To move to a
newer Rust, change the version in `rust-toolchain.toml` and the `ARG RUST_TOOLCHAIN=` line in
`container/Dockerfile` together (a test checks they match), then rebuild the container.

## Settings the public repository needs

- Repository variables: `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`,
  `SIGNPATH_SIGNING_POLICY_SLUG`.
- Repository secret: `SIGNPATH_API_TOKEN`.

## Who does what

- Orchestrator: export, read the audit, push.
- Admin chat: sets up the public repository and its access once.
- Owner: approves each release and its signing.
