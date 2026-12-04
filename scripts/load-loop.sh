#!/usr/bin/env bash
# Runs a test again and again beside busy loops, to catch the timing failures a busy machine
# brings out. In the dev container, as one heavy job:
#
#   wf heavy --timeout 3600 -- scripts/dev.sh scripts/load-loop.sh <runs> <busy loops> <cargo test args...>
#   e.g. scripts/load-loop.sh 20 24 -p ez-soundboard --test virtual_mic
#
# Builds once first, then starts the busy loops (two per core is a load average around 30 on
# a 12-thread machine), then runs the test <runs> times, each in a fresh
# scripts/pipewire-session.sh. Prints one line per run and the output of each failed run;
# exits 1 if any run failed.
set -uo pipefail

if [ $# -lt 3 ]; then
    echo "usage: load-loop.sh <runs> <busy loops> <cargo test args...>" >&2
    exit 2
fi
runs=$1
busy=$2
shift 2
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

cargo test "$@" --no-run --quiet || exit 1

pids=()
stop() {
    kill "${pids[@]}" 2>/dev/null
    wait 2>/dev/null
}
trap stop EXIT
trap 'exit 130' INT TERM
for _ in $(seq "$busy"); do
    while :; do :; done &
    pids+=($!)
done
sleep 20 # let the load average climb

log="$(mktemp)"
failed=0
for n in $(seq "$runs"); do
    start=$(date +%s)
    "$here/pipewire-session.sh" cargo test "$@" >"$log" 2>&1
    status=$?
    line="run $n: exit $status, $(($(date +%s) - start)) s, load $(cut -d' ' -f1-3 /proc/loadavg)"
    echo "$line"
    if [ "$status" -ne 0 ]; then
        failed=$((failed + 1))
        echo "--- run $n output"
        grep -v -E '^\s*(Compiling|Finished|Running|Blocking)' "$log"
        echo "---"
    fi
    grep '^slow:' "$log" | sed "s/^/run $n: /"
done
rm -f "$log"
echo "load-loop: $failed of $runs runs failed ($busy busy loops)"
[ "$failed" -eq 0 ]
