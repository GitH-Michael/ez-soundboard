#!/usr/bin/env bash
# Start a headless PipeWire + WirePlumber inside the dev container, run a command against it,
# then stop both. For audio checks that need a real PipeWire graph (no sound card needed).
#
#   scripts/dev.sh scripts/pipewire-session.sh <command...>
#
# The daemons live in a fresh XDG_RUNTIME_DIR (exported to the command). A test source named
# "ezsb-test-mic" (a null-audio-sink adapter of class Audio/Source/Virtual) stands in for the
# user's real mic and is made the default source; feed it with
#   pw-play --target ezsb-test-mic-input <file>
# (its input side is the sink "ezsb-test-mic-input", whose monitor is linked into the source).
set -euo pipefail

if [ $# -eq 0 ]; then
    echo "usage: pipewire-session.sh <command...>" >&2
    exit 2
fi

XDG_RUNTIME_DIR="$(mktemp -d /tmp/ezsb-pw.XXXXXX)"
export XDG_RUNTIME_DIR
chmod 700 "$XDG_RUNTIME_DIR"
log="$XDG_RUNTIME_DIR/daemons.log"
export PIPEWIRE_LOG_SYSTEMD=false DISABLE_RTKIT=1

pids=()
cleanup() {
    for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
    wait 2>/dev/null || true
}
trap cleanup EXIT

if command -v dbus-daemon >/dev/null; then
    eval "$(dbus-launch --sh-syntax 2>/dev/null || true)"
fi

pipewire >>"$log" 2>&1 &
pids+=($!)
for _ in $(seq 100); do
    [ -S "$XDG_RUNTIME_DIR/pipewire-0" ] && break
    sleep 0.05
done
if [ ! -S "$XDG_RUNTIME_DIR/pipewire-0" ]; then
    echo "pipewire-session: pipewire did not start" >&2
    cat "$log" >&2
    exit 1
fi
wireplumber >>"$log" 2>&1 &
pids+=($!)

# The stand-in mic: a sink we can play into, and a virtual source fed by that sink's monitor.
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=ezsb-test-mic-input
    media.class=Audio/Sink audio.position=[FL FR] object.linger=true }' >/dev/null
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=ezsb-test-mic
    node.description="Test Mic" media.class=Audio/Source/Virtual audio.position=[FL FR]
    object.linger=true }' >/dev/null
for _ in $(seq 100); do
    if pw-link -o 2>/dev/null | grep -q '^ezsb-test-mic-input:monitor_FL' \
        && pw-link -i 2>/dev/null | grep -q '^ezsb-test-mic:input_FL'; then
        break
    fi
    sleep 0.05
done
pw-link ezsb-test-mic-input:monitor_FL ezsb-test-mic:input_FL >/dev/null
pw-link ezsb-test-mic-input:monitor_FR ezsb-test-mic:input_FR >/dev/null
# WirePlumber needs a moment to see the source before it can become the default.
for _ in $(seq 100); do
    id="$(pw-dump 2>/dev/null | grep -c '"node.name": "ezsb-test-mic"' || true)"
    if [ "$id" != 0 ] && wpctl status >/dev/null 2>&1; then break; fi
    sleep 0.05
done
src_id="$(pw-cli ls Node 2>/dev/null | awk '/^\tid /{id=$2} /node.name = "ezsb-test-mic"/{gsub(",","",id); print id}')"
wpctl set-default "$src_id" >/dev/null 2>&1 || true

# Tells the tests that need this graph (crates/ez-soundboard/tests/virtual_mic.rs) to run.
export EZSB_PIPEWIRE=1
set +e
"$@"
status=$?
set -e
if [ "$status" -ne 0 ] && [ -n "${EZSB_PW_LOG:-}" ]; then cat "$log" >&2; fi
exit "$status"
