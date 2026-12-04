#!/usr/bin/env bash
# Run a command in the ez-soundboard dev container.
#
#   scripts/dev.sh build          build the container image
#   scripts/dev.sh <command...>   run <command> in the container, repo mounted at /src
#
# Settings (environment, or a gitignored `.env.local` file in the repo or the main checkout):
#   EZSB_CACHE_DIR   folder for cargo's caches: <dir>/cargo-home (registry, shared) and
#                    <dir>/target/<checkout name> (build output, one per checkout, built with
#                    CARGO_INCREMENTAL=0 to stay small), mounted at /cargo-home and /target;
#                    <dir>/flatpak (the Flatpak runtimes and SDK, shared by every checkout),
#                    mounted at /flatpak. Required.
#   EZSB_MIN_FREE_GB free space floor in GB on the disk of EZSB_CACHE_DIR (default 40): below
#                    it, dev.sh refuses to create a new target/<checkout> (exit 3); existing
#                    ones keep working.
#   EZSB_DOCKER      docker command, e.g. "docker --context <name>". Required: there is no
#                    fallback to plain `docker`, which may be a Docker running other things.
#   EZSB_LABEL       label for the image and container (key=value). Required.
#   EZSB_IMAGE       image name (default: ez-soundboard-dev)
#   EZSB_SHOTS_DIR   folder outside the repo mounted at /shots for screenshots (optional)
#   EZSB_PRIVILEGED  1: run the container --privileged (the Flatpak build's sandbox needs it)
#   EZSB_SHOT        passed into the container when set: windows.sh portable-check saves its
#                    screenshot there (e.g. /shots/<name>.png)
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
main_checkout="$(cd "$repo" && cd "$(git rev-parse --git-common-dir)/.." && pwd)"
for f in "$repo/.env.local" "$main_checkout/.env.local"; do
    if [ -f "$f" ]; then
        set -a
        # shellcheck disable=SC1090
        . "$f"
        set +a
        break
    fi
done

missing=()
if [ -z "${EZSB_DOCKER:-}" ]; then missing+=(EZSB_DOCKER); fi
if [ -z "${EZSB_LABEL:-}" ]; then missing+=(EZSB_LABEL); fi
if [ ${#missing[@]} -gt 0 ]; then
    echo "dev.sh: not set: ${missing[*]}. Put it in .env.local (AGENTS.md \"Run and test\"); nothing was run." >&2
    exit 2
fi

docker_cmd=($EZSB_DOCKER)
image="${EZSB_IMAGE:-ez-soundboard-dev}"
label=(--label "$EZSB_LABEL")

if [ "${1:-}" = build ]; then
    exec "${docker_cmd[@]}" build "${label[@]}" -t "$image" "$repo/container"
fi

: "${EZSB_CACHE_DIR:?set EZSB_CACHE_DIR (environment or .env.local) to a cache folder}"
checkout="$(basename "$repo")"
if [ ! -d "$EZSB_CACHE_DIR/target/$checkout" ]; then
    mkdir -p "$EZSB_CACHE_DIR"
    min_free="${EZSB_MIN_FREE_GB:-40}"
    free="$(df -BG --output=avail "$EZSB_CACHE_DIR" | tail -n 1 | tr -dc 0-9)"
    if [ "$free" -lt "$min_free" ]; then
        echo "dev.sh: only $free GB free on the disk of $EZSB_CACHE_DIR, under the floor of $min_free GB" \
            "(EZSB_MIN_FREE_GB): not creating a new target/$checkout; nothing was run." >&2
        exit 3
    fi
fi
mkdir -p "$EZSB_CACHE_DIR/cargo-home" "$EZSB_CACHE_DIR/flatpak" "$EZSB_CACHE_DIR/target/$checkout"
shots=()
if [ -n "${EZSB_SHOTS_DIR:-}" ]; then
    mkdir -p "$EZSB_SHOTS_DIR"
    shots=(-v "$EZSB_SHOTS_DIR:/shots")
fi
tty=()
if [ -t 0 ] && [ -t 1 ]; then tty=(-it); fi
privileged=()
if [ "${EZSB_PRIVILEGED:-}" = 1 ]; then privileged=(--privileged); fi
shot=()
if [ -n "${EZSB_SHOT:-}" ]; then shot=(-e EZSB_SHOT="$EZSB_SHOT"); fi

exec "${docker_cmd[@]}" run --rm "${tty[@]}" "${privileged[@]}" "${label[@]}" --user 0:0 \
    -v "$repo:/src" \
    -v "$EZSB_CACHE_DIR/cargo-home:/cargo-home" \
    -v "$EZSB_CACHE_DIR/target/$checkout:/target" \
    -v "$EZSB_CACHE_DIR/flatpak:/flatpak" \
    -e CARGO_INCREMENTAL=0 \
    -e EZSB_MIN_FREE_GB="${EZSB_MIN_FREE_GB:-40}" \
    "${shot[@]}" "${shots[@]}" "$image" "$@"
