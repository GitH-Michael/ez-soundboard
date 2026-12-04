# Testing

The Checks, in the dev container:

    scripts/dev.sh scripts/pipewire-session.sh sh -c "cargo fmt --check && cargo clippy --all-targets -- -D warnings && scripts/skip-check.sh cargo test -- --show-output"

`scripts/skip-check.sh <command...>` runs the test command and fails when a test printed a
`skipped` or `skipping` line that names no ticket number as `(#NN)`, or when a test binary's
output has no `successes:` section (the command lacks `-- --show-output`). A failing command
keeps its exit code. Its tests are in `crates/ez-soundboard/tests/skip_check.rs`.
