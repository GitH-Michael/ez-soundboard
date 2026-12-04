#!/usr/bin/env bash
# Inside the dev container: checks that wait_for_window (scripts/xvfb-lib.sh), which
# scripts/measure.sh times the start with, sees a window within 30 ms of its coming.
# Opens a window titled ez-soundboard after known delays and times the wait.
#   scripts/check-window-wait.sh        exit 0 every delay seen within 30 ms (best of 3), 1 otherwise
# (Review of #17: `xdotool search --sync` looked every 500 ms, so every start read ~540 ms.)
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/xvfb-lib.sh"
start_xvfb
trap stop_xvfb EXIT
bad=0
# A window that is already up under another name gets the name after the delay, so
# the program's own start (some 50 ms for xmessage) is not counted.
xmessage -title waiting hi &
pid=$!
for _ in $(seq 300); do
    other="$(xdotool search --onlyvisible --name '^waiting$' 2>/dev/null | head -n 1)" || true
    [ -n "$other" ] && break
    sleep 0.01
done
[ -n "$other" ] || { echo "the test window did not open" >&2; exit 1; }
# On a busy machine one try can be late for reasons of its own (the namer's sleep overslept,
# the waiter was not scheduled), so the lateness is counted from the moment the name really
# changed, and a delay fails only when all of its 3 tries are late: a slow poll (500 ms) is
# late every time.
renamed="$(mktemp)"
for delay_ms in 50 100 200 300 450 600; do
    best=""
    for try in 1 2 3; do
        xdotool set_window --name waiting "$other"
        : >"$renamed"
        t0="$(date +%s%N)"
        (
            sleep "$(awk -v d="$delay_ms" 'BEGIN {print d / 1000}')"
            xdotool set_window --name ez-soundboard "$other"
            date +%s%N >"$renamed"
        ) &
        namer=$!
        wait_for_window >/dev/null
        t1="$(date +%s%N)"
        wait "$namer" 2>/dev/null || true
        late=$(((t1 - $(cat "$renamed")) / 1000000))
        echo "window after $delay_ms ms, try $try: measured $(((t1 - t0) / 1000000)) ms, $late ms after the rename"
        if [ -z "$best" ] || [ "$late" -lt "$best" ]; then best="$late"; fi
        [ "$best" -le 30 ] && break
    done
    verdict=ok
    [ "$best" -le 30 ] || { verdict=LATE; bad=1; }
    echo "window after $delay_ms ms: best $best ms after the rename ($verdict)"
done
kill "$pid"
exit "$bad"
