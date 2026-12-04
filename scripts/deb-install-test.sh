#!/usr/bin/env bash
# Install the .deb in a clean Debian 13 container and check that it runs:
#
#   EZSB_IMAGE=debian:13 scripts/dev.sh bash /src/scripts/deb-install-test.sh [/target/debian/<file>.deb]
#
# (dev.sh with the plain debian:13 image: a fresh container, the build output at /target.)
# Installs the .deb without its recommended packages, so the Depends alone must be enough;
# runs `ez-soundboard --version`; checks the desktop entry, icon, man page, copyright and
# credits are in place; then, with WirePlumber added (a recommended package) and a headless
# PipeWire running (scripts/pipewire-session.sh), opens the window under Xvfb and checks the
# virtual mic comes up and the window is still running after a few seconds.
set -euo pipefail

# The window step, run inside the PipeWire session (see the end of this script).
if [ "${1:-}" = --window ]; then
    xvfb-run -a timeout 8 ez-soundboard > /tmp/run.log 2>&1 &
    app=$!
    mic=no
    for _ in $(seq 60); do
        if pw-cli ls Node 2>/dev/null | grep -q 'ez-soundboard mic'; then
            mic=yes
            break
        fi
        sleep 0.1
    done
    status=0
    wait "$app" || status=$?
    if [ "$mic" != yes ]; then
        echo "deb-install-test: no \"ez-soundboard mic\" node in PipeWire:" >&2
        tail -n 30 /tmp/run.log >&2
        exit 1
    fi
    echo "virtual mic: \"ez-soundboard mic\" is up"
    # xvfb-run passes on timeout's 124: the window was still up when timeout stopped it.
    if [ "$status" -ne 124 ]; then
        echo "deb-install-test: the window ended early (exit $status):" >&2
        tail -n 30 /tmp/run.log >&2
        exit 1
    fi
    echo "window: still running after 8 s"
    if [ -s /tmp/run.log ]; then
        echo "its output:"
        tail -n 10 /tmp/run.log
    fi
    exit 0
fi

deb="${1:-$(ls -t /target/debian/ez-soundboard_*.deb | head -n 1)}"
export DEBIAN_FRONTEND=noninteractive

apt-get update -qq
apt-get install -y -qq --no-install-recommends "$deb" > /tmp/apt.log 2>&1 \
    || { tail -n 30 /tmp/apt.log; exit 1; }
echo "installed: $(dpkg-query -W -f '${Package} ${Version} ${Installed-Size} KiB' ez-soundboard)"

version="$(ez-soundboard --version)"
echo "version: $version"
case "$version" in
    "ez-soundboard "[0-9]*) ;;
    *) echo "deb-install-test: unexpected --version output" >&2; exit 1 ;;
esac

for f in /usr/share/applications/ez-soundboard.desktop \
    /usr/share/icons/hicolor/scalable/apps/ez-soundboard.svg \
    /usr/share/man/man1/ez-soundboard.1.gz \
    /usr/share/doc/ez-soundboard/copyright \
    /usr/share/doc/ez-soundboard/CREDITS.md; do
    test -f "$f" || { echo "deb-install-test: missing $f" >&2; exit 1; }
done
echo "files: desktop entry, icon, man page, copyright, credits in place"

# The window: the app's libraries come from the .deb's Depends; Xvfb is the test's, and
# WirePlumber the session manager a desktop has (the .deb recommends it).
apt-get install -y -qq --no-install-recommends xvfb xauth wireplumber > /tmp/apt-run.log 2>&1 \
    || { tail -n 30 /tmp/apt-run.log; exit 1; }
export HOME=/tmp/home LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$HOME"
/src/scripts/pipewire-session.sh bash "$0" --window
echo "deb-install-test: passed"
