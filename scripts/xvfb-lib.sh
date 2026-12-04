# Shared helpers for the scripts that run the window under Xvfb (inside the dev container).
# shellcheck shell=bash

# Starts Xvfb on a free display and exports DISPLAY.
start_xvfb() {
    local n=99
    while [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
    Xvfb ":$n" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
    XVFB_PID=$!
    export DISPLAY=":$n"
    for _ in $(seq 50); do
        xdpyinfo >/dev/null 2>&1 && return 0
        sleep 0.1
    done
    echo "Xvfb did not start" >&2
    return 1
}

stop_xvfb() {
    [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true
}

# Waits (up to 30 s) for a visible window named ez-soundboard; prints its id.
# A tight look every 10 ms: `xdotool search --sync` looks only every 500 ms, so a start
# timed with it reads ~540 ms whether the window came at 50 or 450 ms.
wait_for_window() {
    local id end=$(($(date +%s%N) + 30000000000))
    until id="$(xdotool search --onlyvisible --name '^ez-soundboard$' 2>/dev/null | head -n 1)" && [ -n "$id" ]; do
        [ "$(date +%s%N)" -lt "$end" ] || return 0
        sleep 0.01
    done
    echo "$id"
}
