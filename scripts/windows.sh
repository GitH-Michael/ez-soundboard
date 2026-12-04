#!/usr/bin/env bash
# Inside the dev container: the Windows build, cross-compiled with MinGW, its tests under Wine.
#   scripts/windows.sh build   release build, the zip and the portable exe; prints their paths and sizes
#   scripts/windows.sh portable-check   starts the portable exe alone in an empty folder under Wine
#   scripts/windows.sh check   cargo fmt/clippy for the Windows target (no Wine needed)
#   scripts/windows.sh test [cargo test arguments...]   the tests, run under Wine on Xvfb
# The download is ez-soundboard-<version>-windows-x86_64-portable.exe: one file, no DLL beside it.
# The zip holds ez-soundboard.exe with the licence, credits and readme: unpack anywhere and run.
set -euo pipefail
. "$(dirname "$0")/xvfb-lib.sh"

target=x86_64-pc-windows-gnu
out="${CARGO_TARGET_DIR:-target}/$target"
# The zip must stay small (spec #1): fail the build past this.
max_zip_bytes=$((15 * 1024 * 1024))
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
portable="$(realpath -m "$out/release/ez-soundboard-$version-windows-x86_64-portable.exe")"

# Wine's first start sets up its prefix (a minute); later starts reuse it.
wine_ready() {
    mkdir -p "$WINEPREFIX"
    wineboot --init >/dev/null 2>&1 || true
    wineserver --wait || true
}

# Whether the first start installed the exe in $WINEPREFIX (#65, #67): the exe in
# %LOCALAPPDATA%\Programs\ez-soundboard, its Start Menu shortcut, its Apps list entry, and
# the window's command line ($1) naming the installed copy. Prints a line for each missing
# part; looks again for EZSB_INSTALL_WAIT seconds (default 10), as the installed copy
# writes its entries as it starts.
install_check() {
    local window="$1" wait="${EZSB_INSTALL_WAIT:-10}" missing user
    local key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ez-soundboard'
    while :; do
        missing=()
        user="$(ls -d "$WINEPREFIX"/drive_c/users/*/AppData 2>/dev/null | grep -v '/Public/' | head -n 1)"
        [ -f "$user/Local/Programs/ez-soundboard/ez-soundboard.exe" ] ||
            missing+=('no exe in %LOCALAPPDATA%\Programs\ez-soundboard')
        [ -f "$user/Roaming/Microsoft/Windows/Start Menu/Programs/ez-soundboard.lnk" ] ||
            missing+=('no Start Menu shortcut (ez-soundboard.lnk)')
        WINEDEBUG=-all wine reg query "$key" >/dev/null 2>&1 ||
            missing+=("no Apps list entry ($key)")
        case "$(printf '%s' "$window" | tr '[:upper:]' '[:lower:]')" in
        *'\appdata\local\programs\ez-soundboard\ez-soundboard.exe'*) ;;
        *) missing+=("the window is not the installed copy's (it runs: ${window:-unknown})") ;;
        esac
        [ "${#missing[@]}" = 0 ] && return 0
        [ "$wait" -gt 0 ] || break
        wait=$((wait - 1))
        sleep 1
    done
    printf 'install check: %s\n' "${missing[@]}" >&2
    return 1
}

case "${1:-}" in
install-check)
    install_check "${2:-}"
    ;;
build)
    cargo build --locked --release --target "$target" -p ez-soundboard
    exe="$out/release/ez-soundboard.exe"
    stage="$out/release/zip/ez-soundboard"
    rm -rf "$out/release/zip"
    mkdir -p "$stage"
    cp "$exe" LICENSE CREDITS.md README.md "$stage/"
    zip="$(realpath -m "$out/release/ez-soundboard-$version-windows-x86_64.zip")"
    rm -f "$zip"
    (cd "$out/release/zip" && zip -qr9 "$zip" ez-soundboard)
    # Only Windows' own DLLs: nothing from MinGW has to travel with the exe.
    echo "DLLs:" $(x86_64-w64-mingw32-objdump -p "$exe" | sed -n 's/.*DLL Name: //p' | sort -u)
    bytes="$(stat -c %s "$zip")"
    echo "zip: $zip ($((bytes / 1024)) KiB, exe $(($(stat -c %s "$exe") / 1024)) KiB)"
    [ "$bytes" -le "$max_zip_bytes" ] || { echo "the zip is over 15 MB" >&2; exit 1; }
    cp "$exe" "$portable"
    bytes="$(stat -c %s "$portable")"
    echo "portable: $portable ($((bytes / 1024)) KiB)"
    [ "$bytes" -le "$max_zip_bytes" ] || { echo "the portable exe is over 15 MB" >&2; exit 1; }
    ;;
portable-check)
    [ -f "$portable" ] || { echo "no $portable: run windows.sh build first" >&2; exit 1; }
    dir="$(mktemp -d)"
    cp "$portable" "$dir/"
    exe_name="$(basename "$portable")"
    echo "folder: $(ls "$dir")"
    # A fresh Wine prefix, so the install found afterwards is this start's (a first run).
    export WINEPREFIX="$dir/wine"
    # EZSB_SKIP_INSTALL=1 starts the exe as if the install had launched it: no install,
    # so the check must fail (a proof that it looks).
    skip=()
    [ -n "${EZSB_SKIP_INSTALL:-}" ] && skip=(env EZSB_INSTALLED_START=1)
    start_xvfb
    trap 'wineserver -k 2>/dev/null || true; stop_xvfb' EXIT
    wine_ready
    cd "$dir"
    printed="$(WINEDEBUG=-all wine "./$exe_name" --version 2>&1 | tr -d '\r')" || true
    echo "--version: $printed"
    ok=1
    case "$printed" in *"$version"*) ;; *) echo "--version did not print $version" >&2; ok=0 ;; esac
    WINEDEBUG=err+module "${skip[@]}" wine "./$exe_name" >"$dir/run.log" 2>&1 &
    id="$(wait_for_window || true)"
    echo "window: ${id:-none}"
    if [ -z "$id" ]; then
        echo "the window did not appear; Wine said:" >&2
        tail -n 20 "$dir/run.log" >&2
        ok=0
    else
        # Wine shows a process's Windows path as its command line.
        pid="$(xdotool getwindowpid "$id" 2>/dev/null || true)"
        cmdline="$( [ -n "$pid" ] && tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null | sed 's/ *$//' || true)"
        echo "window runs: ${cmdline:-unknown}"
        install_check "$cmdline" || ok=0
        if [ -n "${EZSB_SHOT:-}" ]; then
            # A picture of the window once it has drawn (EZSB_SHOT=/shots/<name>.png).
            sleep 3
            import -window "$id" "$EZSB_SHOT" && echo "screenshot: $EZSB_SHOT"
        fi
    fi
    [ "$ok" = 1 ] && echo "portable-check: ok"
    [ "$ok" = 1 ]
    ;;
check)
    cargo fmt --check
    cargo clippy --all-targets --target "$target" -- -D warnings
    ;;
test)
    shift
    start_xvfb
    trap 'wineserver -k 2>/dev/null || true; stop_xvfb' EXIT
    wine_ready
    cargo test --target "$target" "$@"
    ;;
*)
    echo "usage: windows.sh build|portable-check|check|test [cargo test arguments...]" >&2
    exit 2
    ;;
esac
