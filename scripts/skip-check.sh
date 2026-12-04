#!/usr/bin/env bash
# Runs a test command (cargo test ... -- --show-output) and fails when a test printed a
# `skipped` or `skipping` line that names no ticket number as (#NN), or when a test
# binary's output has no `successes:` section (the command lacks -- --show-output):
#
#   scripts/skip-check.sh cargo test -- --show-output
#
# A failing command keeps its exit code. Tests in tests/skip_check.rs.
set -uo pipefail

if [ $# -eq 0 ]; then
    echo "usage: skip-check.sh <command...>" >&2
    exit 2
fi

log="$(mktemp /tmp/ezsb-skip-check.XXXXXX)"
trap 'rm -f "$log"' EXIT

"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
    exit "$status"
fi

target_rules='
    /^ *Running unittests / { target = $4; sub(/.*\//, "", target); sub(/-[0-9a-f]+\)$/, "", target); target = target " (" $3 ")" }
    /^ *(Running|Doc-tests) / && !/^ *Running unittests / { target = $2 }
'

unshown="$(awk "$target_rules"'
    /^ *(Running|Doc-tests) / { seen = 0 }
    /^successes:$/ { seen = 1 }
    /^test result: / && !seen { print "  " target }
' "$log")"
if [ -n "$unshown" ]; then
    echo "skip-check: no successes: section, run the tests with -- --show-output:" >&2
    echo "$unshown" >&2
    exit 1
fi

bare="$(awk "$target_rules"'
    /^---- .* stdout ----$/ { name = $2; next }
    /^(successes|failures):$/ { name = "" }
    name != "" && tolower($0) ~ /^skip(ped|ping)/ && !/#[0-9]+/ { print "  " target ": " name ": " $0 }
' "$log")"
if [ -n "$bare" ]; then
    echo "skip-check: these tests skipped without a ticket number (#NN):" >&2
    echo "$bare" >&2
    exit 1
fi
