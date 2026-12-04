#!/usr/bin/env bash
# Inside the dev container: start the window under Xvfb and save a screenshot of it.
#   scripts/screenshot.sh <out.png> [binary [app arguments...]]
# The binary defaults to the debug build in $CARGO_TARGET_DIR. SCREENSHOT_CLICK="x y" clicks
# there first, e.g. SCREENSHOT_CLICK="244 17" for the Settings screen.
set -euo pipefail
. "$(dirname "$0")/xvfb-lib.sh"

out="${1:?usage: screenshot.sh <out.png> [binary]}"
bin="${2:-${CARGO_TARGET_DIR:-target}/debug/ez-soundboard}"
shift; [ "$#" -gt 0 ] && shift

start_xvfb
trap 'kill "${app_pid:-}" 2>/dev/null || true; stop_xvfb' EXIT
"$bin" "$@" &
app_pid=$!
win="$(wait_for_window)"
[ -n "$win" ] || { echo "window did not open" >&2; exit 1; }
sleep 1
# SCREENSHOT_CLICK="x y": click there in the window first (another screen, say).
if [ -n "${SCREENSHOT_CLICK:-}" ]; then
    read -r x y <<<"$SCREENSHOT_CLICK"
    xdotool mousemove --window "$win" "$x" "$y" click 1
    sleep 1
fi
import -window "$win" "$out"
echo "saved $out"
