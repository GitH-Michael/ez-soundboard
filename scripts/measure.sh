#!/usr/bin/env bash
# Inside the dev container: measure the release build against the spec's targets (spec #1:
# release build, 200 sounds loaded) and print each with PASS or FAIL.
#   scripts/measure.sh [binary [app arguments...]]
# It runs under scripts/pipewire-session.sh (it starts one when not already in one), so the
# virtual mic is live as on a desktop; the app plays to the null output (the container has no
# sound card). 200 sounds are generated (examples/make_sounds.rs) into a tab of a fresh config.
# In order: start-to-window; memory, processes and CPU over MEASURE_IDLE_SECONDS (default 60)
# with the window open and idle; click, hotkey and command to sound (MEASURE_ROUNDS rounds
# each, default 8), timed to the first loud sample a call app recording the mic gets
# (examples/first_sound.rs, at PipeWire's default quantum); CPU over MEASURE_PLAYING_SECONDS
# (default 20) while 4 sounds play; then closed to the tray, memory and CPU over
# MEASURE_HIDDEN_SECONDS (default 60). Open network sockets are looked for at every step, and
# a second run under strace looks for any network socket made at any point.
# Exit: 0 every target passes, 3 one fails, 1 the measuring itself broke.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
if [ -z "${EZSB_PIPEWIRE:-}" ]; then
    exec "$here/pipewire-session.sh" "$here/measure.sh" "$@"
fi
. "$here/xvfb-lib.sh"

bin="${1:-${CARGO_TARGET_DIR:-target}/release/ez-soundboard}"
[ "$#" -gt 0 ] && shift
idle="${MEASURE_IDLE_SECONDS:-60}"
hidden_idle="${MEASURE_HIDDEN_SECONDS:-60}"
playing="${MEASURE_PLAYING_SECONDS:-20}"
rounds="${MEASURE_ROUNDS:-8}"
# Seconds between rounds, so one round's sound and frames are over before the next starts.
round_gap="${MEASURE_ROUND_GAP:-1.2}"
hz="$(getconf CLK_TCK)"
examples="${CARGO_TARGET_DIR:-target}/release/examples"

cargo build --release --locked --quiet -p ez-soundboard --example tray_host
cargo build --release --locked --quiet -p ezsb-audio --example make_sounds --example first_sound

# utime + stime of a process, in clock ticks.
cpu_ticks() { awk '{print $14 + $15}' "/proc/$1/stat"; }
cpu_percent() { awk -v d="$1" -v hz="$hz" -v s="$2" 'BEGIN {printf "%.2f", 100 * d / hz / s}'; }
# Resident memory in MB (1,000,000 bytes, as the spec counts).
rss_mb() { awk '/^VmRSS:/ {printf "%.1f", $2 * 1024 / 1e6}' "/proc/$1/status"; }
minus() { awk -v a="$1" -v b="$2" 'BEGIN {printf "%.1f", a - b}'; }
# The process's heap (MB): what the app itself allocated, besides thread stacks and maps.
heap_mb() { awk '/\[heap\]/ {h = 1; next} /^[0-9a-f]+-/ {h = 0} h && /^Rss:/ {kb += $2}
    END {printf "%.1f", kb * 1024 / 1e6}' "/proc/$1/smaps"; }
threads() { awk '/^Threads:/ {print $2}' "/proc/$1/status"; }
# The biggest parts of a process's resident memory (MB), by file mapped or [anon]/[heap].
rss_parts() {
    awk '/^[0-9a-f]+-[0-9a-f]+ / {name = (NF >= 6) ? $6 : "[anon]"; sub(".*/", "", name)}
         /^Rss:/ {kb[name] += $2}
         END {for (n in kb) if (kb[n] >= 512) printf "%.1f %s\n", kb[n] * 1024 / 1e6, n}' \
        "/proc/$1/smaps" | sort -rn | head -n 10 | awk '{printf "  %s MB %s\n", $1, $2}'
}
# The resident part (MB) of the OpenGL driver's libraries (Mesa, LLVM, libglvnd, libdrm):
# the cost of the glow renderer, which depends on the machine's graphics driver.
gl_driver_mb() {
    awk '/^[0-9a-f]+-[0-9a-f]+ / {gl = ($6 ~ /lib(LLVM|gallium|GL|EGL|GLX|GLdispatch|glapi|drm|z3|xcb-glx|xcb-dri|xshmfence|vulkan|elf|sensors|expat|zstd)[-_.]|_dri\.so|dri\//)}
         /^Rss:/ && gl {kb += $2}
         END {printf "%.1f", kb * 1024 / 1e6}' "/proc/$1/smaps"
}
# Network sockets (TCP, UDP, raw: IPv4 and IPv6) the process holds open now.
net_sockets() {
    local inodes
    inodes="$(find "/proc/$1/fd" -lname 'socket:*' -printf '%l\n' 2>/dev/null | tr -dc '0-9\n')"
    [ -n "$inodes" ] || { echo 0; return; }
    awk 'NR == FNR {mine[$1] = 1; next} FNR > 1 && ($10 in mine) {n++} END {print n + 0}' \
        <(echo "$inodes") /proc/"$1"/net/{tcp,tcp6,udp,udp6,raw,raw6}
}

failed=0
summary=()
# judge <name> <value> <le|lt|eq> <target> <unit> [why]: one PASS/FAIL line, kept for the end.
judge() {
    local verdict
    verdict="$(awk -v v="$2" -v op="$3" -v t="$4" 'BEGIN {
        ok = (op == "le") ? v <= t : (op == "lt") ? v < t : v == t
        print ok ? "PASS" : "FAIL"}')"
    local sign
    case "$3" in le) sign="<=" ;; lt) sign="<" ;; *) sign="=" ;; esac
    [ "$verdict" = PASS ] || failed=$((failed + 1))
    summary+=("$verdict $1: $2 $5 (target $sign $4 $5)${6:+; $6}")
}
net_seen=0
check_net() {
    local n
    n="$(net_sockets "$app_pid")"
    echo "network_sockets_$1: $n"
    net_seen=$((net_seen + n))
}

work="$(mktemp -d)"
"$examples/make_sounds" "$work/sounds" 200 4
# Ctrl+Shift, not Ctrl+Alt: Xvfb's keymap switches consoles with Ctrl+Alt+F-keys.
cat >"$work/config.toml" <<EOF
version = 1

[[tabs]]
name = "measure"
path = "$work/sounds"

[[tabs.sounds]]
file = "sound-001.wav"
hotkey = "Ctrl+Shift+F9"

[settings]
first_run_done = true
EOF
# The app's time marks (src/timing.rs), split per round by timed below.
timing="$work/timing"
export EZSB_TIMING="$timing"
app=("$bin" --config "$work/config.toml" --output null "$@")
# The app's socket, for the commands below (the same for every run here).
export XDG_RUNTIME_DIR

start_xvfb
trap 'kill "${app_pid:-}" "${host_pid:-}" "${bus_pid:-}" "${ear_pid:-}" 2>/dev/null || true; stop_xvfb' EXIT

# A session bus of its own with a desktop tray on it, so closing hides to the tray.
desk="$work/desk"
mkdir -p "$desk"
dbus-daemon --session --address="unix:path=$desk/bus" --nofork >/dev/null 2>&1 &
bus_pid=$!
for _ in $(seq 50); do [ -S "$desk/bus" ] && break; sleep 0.1; done
export DBUS_SESSION_BUS_ADDRESS="unix:path=$desk/bus"
"$examples/tray_host" serve >"$desk/host.log" &
host_pid=$!

# --- Open and idle ---------------------------------------------------------------------
t0="$(date +%s%N)"
"${app[@]}" 2>"$work/app.log" &
app_pid=$!
win="$(wait_for_window)"
t1="$(date +%s%N)"
[ -n "$win" ] || { echo "window did not open" >&2; cat "$work/app.log" >&2; exit 1; }
start_ms=$(((t1 - t0) / 1000000))
check_net start

sleep 2
c0="$(cpu_ticks "$app_pid")"
sleep "$idle"
c1="$(cpu_ticks "$app_pid")"
idle_cpu="$(cpu_percent "$((c1 - c0))" "$idle")"
rss_open="$(rss_mb "$app_pid")"
gl_open="$(gl_driver_mb "$app_pid")"
heap_open="$(heap_mb "$app_pid")"
children="$(pgrep -c -P "$app_pid" || true)"
echo "start_to_window_ms: $start_ms"
echo "rss_open_mb: $rss_open (OpenGL driver $gl_open)"
rss_parts "$app_pid"
echo "idle_cpu_percent_${idle}s: $idle_cpu"
echo "processes: $((1 + children))"
echo "threads: $(threads "$app_pid")"
check_net idle

# --- Click, hotkey and command to sound ------------------------------------------------
"$examples/first_sound" >"$work/onsets" 2>"$work/first_sound.log" &
ear_pid=$!
for _ in $(seq 100); do grep -q '^ready' "$work/onsets" && break; sleep 0.1; done
grep -q '^ready' "$work/onsets" || { echo "nothing records the virtual mic" >&2; cat "$work/first_sound.log" "$work/app.log" >&2; exit 1; }
sleep 1
c0="$(cpu_ticks "$app_pid")"
sleep 10
c1="$(cpu_ticks "$app_pid")"
mic_cpu="$(cpu_percent "$((c1 - c0))" 10)"
echo "idle_cpu_percent_mic_recorded_10s: $mic_cpu"

onsets() { grep -c '^onset ' "$work/onsets" || true; }
# timed <trigger command...>: ms from just before the trigger to the sound's first loud
# sample on the mic; "none" when no sound came within 2 s. Then stops it and waits
# MEASURE_ROUND_GAP, so every round starts from idle (the output stays open, set_keep_open).
# Prints "<ms>/<faults>/<libraries>/<cpu ms>/<input>/<play>/<decode>/<sound>": the app's major
# page faults during the round (pages read back from disk), the shared libraries it loaded,
# the CPU time it used, then the split from the app's EZSB_TIMING marks (ms, "-" when
# missing): trigger to the first frame that sees the press, trigger to the play call, the play
# call itself (decode and queue), and its end to the first loud sample on the mic.
major_faults() { awk '{print $12}' "/proc/$1/stat"; }
# CPU time the process has used, in ms (user + system).
cpu_ms() { awk -v hz="$(getconf CLK_TCK)" '{print int(($14 + $15) * 1000 / hz)}' "/proc/$1/stat"; }
# Shared libraries the process has loaded: one loaded during a round was set up in it.
libraries() { awk '$6 ~ /\.so/ {print $6}' "/proc/$1/maps" | sort -u | wc -l; }
timed() {
    local before start f0 l0 c0 ms
    before="$(onsets)"
    f0="$(major_faults "$app_pid")"
    l0="$(libraries "$app_pid")"
    c0="$(cpu_ms "$app_pid")"
    start="$(date +%s%N)"
    "$@" >/dev/null
    for _ in $(seq 200); do [ "$(onsets)" -gt "$before" ] && break; sleep 0.01; done
    if [ "$(onsets)" -gt "$before" ]; then
        ms="$(grep '^onset ' "$work/onsets" | tail -n 1 | awk -v s="$start" '{printf "%.1f", ($2 - s) / 1e6}')"
    else
        ms=none
    fi
    local onset=0 parts
    [ "$ms" = none ] || onset="$(grep '^onset ' "$work/onsets" | tail -n 1 | awk '{print $2}')"
    parts="$(awk -v s="$start" -v o="$onset" '$2 >= s && !($1 in t) {t[$1] = $2}
        function ms(a, b) {return (a && b) ? sprintf("%.1f", (b - a) / 1e6) : "-"}
        END {printf "%s/%s/%s/%s", ms(s, t["input"]), ms(s, t["play"]), ms(t["play"], t["played"]), ms(t["played"], o)}' \
        "$timing" 2>/dev/null || echo "-/-/-/-")"
    echo "$ms/$(($(major_faults "$app_pid") - f0))/$(($(libraries "$app_pid") - l0))/$(($(cpu_ms "$app_pid") - c0))/$parts"
    "${app[@]}" stop-all >/dev/null
    sleep "$round_gap"
}
# stats <name> <ms/faults/libraries/cpu_ms...>: prints the rounds and judges the slowest against 50 ms (spec
# #1's target holds for every click), naming each slow round with its page faults.
stats() {
    local name="$1"
    shift
    echo "${name}_ms/faults/libraries/cpu_ms/input/play/decode/sound: $*"
    local misses median max slow
    misses="$(printf '%s\n' "$@" | grep -c '^none' || true)"
    read -r median max < <(printf '%s\n' "$@" | grep -v '^none' | cut -d/ -f1 | sort -n |
        awk '{v[NR] = $1} END {if (NR == 0) print "none none"; else print v[int((NR + 1) / 2)], v[NR]}')
    slow="$(printf '%s\n' "$@" | awk -F/ '$1 == "none" || $1 + 0 > 50 {
        part = "-"; big = -1
        if ($5 != "-" && $5 + 0 > big) {big = $5 + 0; part = "input to first frame"}
        if ($6 != "-" && $5 != "-" && $6 - $5 > big) {big = $6 - $5; part = "frame to play call"}
        if ($6 != "-" && $5 == "-" && $6 + 0 > big) {big = $6 + 0; part = "trigger to play call"}
        if ($7 != "-" && $7 + 0 > big) {big = $7 + 0; part = "play call (decode and queue)"}
        if ($8 != "-" && $8 + 0 > big) {big = $8 + 0; part = "play call to first sample"}
        printf "%sround %d: %s ms (input %s, play call at %s, decode %s, to sound %s ms; most in %s), %d pages read from disk, %d libraries loaded, %d ms of CPU", sep, NR, $1, $5, $6, $7, $8, part, $2, $3, $4; sep = "; "}')"
    echo "${name}_max_ms: $max (median $median, missed $misses of $#)"
    if [ "$misses" -gt 0 ]; then
        judge "$name" none le 50 ms "$misses of $# rounds made no sound; $slow"
    else
        judge "$name" "$max" le 50 ms "slowest of $#, median $median ms${slow:+; $slow}"
    fi
}
# The first rows of the grid (720x480 window, 4 buttons a row): a fresh sound each round.
# A hand is on the button before it clicks: the pointer moves there and rests (the window
# draws the hover), and the time runs from the press, as a user hears it.
click_at() { xdotool mousemove --window "$win" "$1" "$2"; sleep 0.3; }
clicks=()
for r in $(seq 0 $((rounds - 1))); do
    click_at $((93 + 178 * (r % 4))) $((193 + 67 * (r / 4)))
    clicks+=("$(timed xdotool click 1)")
done
stats click_to_sound "${clicks[@]}"
keys=()
for _ in $(seq "$rounds"); do keys+=("$(timed xdotool key ctrl+shift+F9)"); done
stats hotkey_to_sound "${keys[@]}"
commands=()
for r in $(seq "$rounds"); do commands+=("$(timed "${app[@]}" play "sound-$((100 + r))")"); done
stats command_to_sound "${commands[@]}"
check_net plays

# --- Four sounds playing ---------------------------------------------------------------
for n in 197 198 199 200; do "${app[@]}" play "sound-$n" >/dev/null; done
sleep 1
now_playing="$("${app[@]}" status | grep -c sound- || true)"
c0="$(cpu_ticks "$app_pid")"
sleep "$playing"
c1="$(cpu_ticks "$app_pid")"
play_cpu="$(cpu_percent "$((c1 - c0))" "$playing")"
echo "playing_cpu_percent_${playing}s: $play_cpu ($now_playing sounds playing)"
rss_playing="$(rss_mb "$app_pid")"
echo "rss_playing_mb: $rss_playing"
check_net playing
"${app[@]}" stop-all >/dev/null
kill "$ear_pid" 2>/dev/null || true
sleep 2

# --- Hidden to the tray ----------------------------------------------------------------
for _ in $(seq 100); do grep -q '^icon ' "$desk/host.log" && break; sleep 0.1; done
grep -q '^icon ' "$desk/host.log" || { echo "the tray icon did not register" >&2; exit 1; }
"$examples/tray_host" close ez-soundboard
sleep 2
kill -0 "$app_pid" 2>/dev/null || { echo "closing ended the app" >&2; exit 1; }
c2="$(cpu_ticks "$app_pid")"
sleep "$hidden_idle"
c3="$(cpu_ticks "$app_pid")"
hidden_cpu="$(cpu_percent "$((c3 - c2))" "$hidden_idle")"
rss_hidden="$(rss_mb "$app_pid")"
gl_hidden="$(gl_driver_mb "$app_pid")"
heap_hidden="$(heap_mb "$app_pid")"
echo "rss_hidden_mb: $rss_hidden (OpenGL driver $gl_hidden)"
rss_parts "$app_pid"
echo "idle_cpu_percent_hidden_${hidden_idle}s: $hidden_cpu"
echo "threads_hidden: $(threads "$app_pid")"
check_net hidden
"${app[@]}" quit >/dev/null || true
for _ in $(seq 50); do kill -0 "$app_pid" 2>/dev/null || break; sleep 0.1; done

# A second start: the app's files are in memory now (as on a desktop where it ran before);
# the first start in a fresh container reads them from a cold disk.
t0="$(date +%s%N)"
"${app[@]}" 2>>"$work/app.log" &
app_pid=$!
second_ms=none
[ -n "$(wait_for_window)" ] && second_ms=$((($(date +%s%N) - t0) / 1000000))
echo "start_to_window_second_ms: $second_ms"
"${app[@]}" quit >/dev/null || true
for _ in $(seq 50); do kill -0 "$app_pid" 2>/dev/null || break; sleep 0.1; done

# --- Every socket made, under strace ---------------------------------------------------
# Start, play, hide, show, quit, with each socket() call written down.
traced=none
if command -v strace >/dev/null; then
    strace -f -qq -e trace=socket -o "$work/strace.log" "${app[@]}" 2>/dev/null &
    traced_pid=$!
    # Each step waits for what it needs (the window, the hide) and is bounded, so a step
    # that goes wrong under load fails the run here instead of hanging it.
    step=""
    if [ -z "$(wait_for_window)" ]; then
        step="the window did not open"
    elif ! timeout 10 "${app[@]}" play sound-002 >/dev/null; then
        step="play failed"
    elif ! timeout 20 "$examples/tray_host" close ez-soundboard; then
        step="closing to the tray failed"
    elif ! timeout 10 "${app[@]}" show >/dev/null; then
        step="show failed"
    elif [ -z "$(wait_for_window)" ]; then
        step="the window did not come back on show"
    elif ! timeout 10 "${app[@]}" quit >/dev/null; then
        step="quit failed"
    fi
    for _ in $(seq 100); do kill -0 "$traced_pid" 2>/dev/null || break; sleep 0.1; done
    if kill -0 "$traced_pid" 2>/dev/null; then
        [ -n "$step" ] || step="the app did not end within 10 s of quit"
        # Name the threads still alive, so a hang says which one holds the app (#54).
        for p in $(pgrep -P "$traced_pid"); do
            for t in /proc/"$p"/task/*; do
                echo "strace_run: alive $(cat "$t/comm" 2>/dev/null) state $(awk '{print $3}' "$t/stat" 2>/dev/null) wchan $(cat "$t/wchan" 2>/dev/null)" >&2
            done
        done
        # The app under strace (strace's child) and strace itself, so nothing outlives the run.
        pkill -KILL -P "$traced_pid" 2>/dev/null || true
        kill -KILL "$traced_pid" 2>/dev/null || true
    fi
    wait "$traced_pid" 2>/dev/null || true
    [ -z "$step" ] || echo "strace_run: $step" >&2
    traced="$(grep -cE 'socket\((AF_INET|AF_INET6|AF_PACKET)' "$work/strace.log" || true)"
    echo "sockets_made: $(grep -oE 'socket\(AF_[A-Z0-9]+' "$work/strace.log" | sort | uniq -c | awk '{printf "%s %s, ", $2, $1}' | sed 's/socket(//g; s/, $//')"
fi

# --- Targets ---------------------------------------------------------------------------
judge rss_open "$rss_open" le 50 MB \
    "OpenGL driver (software, llvmpipe) $gl_open MB of it; without it $(minus "$rss_open" "$gl_open") MB, heap $heap_open MB"
judge rss_hidden "$rss_hidden" le 30 MB \
    "hiding closes the window (OpenGL driver left $gl_hidden MB); clip cache emptied on hide; open $rss_open, after plays $rss_playing, hidden without driver $(minus "$rss_hidden" "$gl_hidden") MB, heap $heap_hidden MB"
judge idle_cpu "$idle_cpu" lt 0.5 % "open, over ${idle} s"
judge idle_cpu_hidden "$hidden_cpu" lt 0.5 % "hidden, over ${hidden_idle} s"
judge idle_cpu_mic_recorded "$mic_cpu" lt 0.5 % "open, something recording the virtual mic, over 10 s"
judge playing_cpu "$play_cpu" lt 5 % "$now_playing sounds playing"
judge start_to_window "$start_ms" le 500 ms \
    "first (cold) start in a fresh container, files read from a cold disk"
if [ "$second_ms" = none ]; then
    summary+=("FAIL start_to_window_warm: the second start opened no window")
    failed=$((failed + 1))
else
    judge start_to_window_warm "$second_ms" le 500 ms "second start, files in memory"
fi
judge processes "$((1 + children))" eq 1 ""
judge network_sockets_open "$net_seen" eq 0 "" "sampled at each step"
if [ "$traced" = none ]; then
    summary+=("FAIL network_sockets_made: not checked (no strace in the container: rebuild it)")
    failed=$((failed + 1))
elif [ -n "$step" ]; then
    summary+=("FAIL network_sockets_made: the run under strace broke ($step); $traced network sockets made before that")
    failed=$((failed + 1))
else
    judge network_sockets_made "$traced" eq 0 "" "every socket() under strace"
fi
echo "targets:"
printf '  %s\n' "${summary[@]}"
echo "failed: $failed of ${#summary[@]}"
[ "$failed" -eq 0 ] || exit 3
