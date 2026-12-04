#!/usr/bin/env bash
# Build the Flatpak from the repo and check `ez-soundboard --version` runs inside it.
# Runs in Flathub's build image (Debian 13's Flatpak 1.16 rejects the 25.08 runtime's GL
# extension), privileged for flatpak-builder's sandbox (bubblewrap):
#
#   EZSB_IMAGE=ghcr.io/flathub-infra/flatpak-github-actions:freedesktop-25.08 \
#       EZSB_PRIVILEGED=1 scripts/dev.sh /src/scripts/build-flatpak.sh
#
# The runtimes and SDK go once into /flatpak/user (dev.sh mounts EZSB_CACHE_DIR/flatpak
# there), shared by every checkout: the first build downloads them, later ones, from any
# checkout, reuse them. The build state, repo and bundle stay in /target/flatpak, the
# checkout's build-output folder. Result: /target/flatpak/ez-soundboard.flatpak.
# One build at a time uses the shared folder (a lock in it); a second one waits.
# CARGO_BUILD_JOBS, when set, limits the jobs of the build inside the Flatpak.
# Floor: with a runtime of the manifest not yet in /flatpak and under EZSB_MIN_FREE_GB
# (default 40, dev.sh passes it on) GB free there, it refuses to download (exit 3).
# Trim: after the build, the manifest's runtimes are pinned, other pins removed, and
# runtimes nothing uses any more are uninstalled (printed), so old versions don't pile up.
#
# EZSB_FLATPAK_SRC, EZSB_FLATPAK_OUT and EZSB_FLATPAK_SHARED replace /src, /target/flatpak
# and /flatpak (for tests).
set -euo pipefail

app=io.github.ez_soundboard.EzSoundboard
src="${EZSB_FLATPAK_SRC:-/src}"
out="${EZSB_FLATPAK_OUT:-/target/flatpak}"
shared="${EZSB_FLATPAK_SHARED:-/flatpak}"
manifest=$src/crates/ez-soundboard/packaging/$app.yml
export FLATPAK_USER_DIR=$shared/user
mkdir -p "$out" "$FLATPAK_USER_DIR"

exec 9>"$shared/lock"
if ! flock -n 9; then
    echo "build-flatpak.sh: another Flatpak build uses $shared; waiting for it"
    flock 9
fi

if [ -d "$out/user" ]; then
    echo "build-flatpak.sh: $out/user holds runtimes from before they were shared; no longer used, it can go"
fi

# The runtimes the manifest names: runtime, sdk and sdk-extensions, all of runtime-version.
version_of_runtimes="$(sed -n "s/^runtime-version: *'\{0,1\}\([^']*\)'\{0,1\} *$/\1/p" "$manifest")"
needed=(
    $(sed -n 's/^runtime: *//p; s/^sdk: *//p' "$manifest")
    $(sed -n '/^sdk-extensions:/,/^[^ ]/s/^ *- *\([A-Za-z0-9._-]*\) *$/\1/p' "$manifest")
)
missing=()
for ref in "${needed[@]}"; do
    flatpak --user info "$ref//$version_of_runtimes" >/dev/null 2>&1 || missing+=("$ref")
done
if [ ${#missing[@]} -gt 0 ]; then
    min_free="${EZSB_MIN_FREE_GB:-40}"
    free="$(df -BG --output=avail "$shared" | tail -n 1 | tr -dc 0-9)"
    if [ "$free" -lt "$min_free" ]; then
        echo "build-flatpak.sh: only $free GB free on the disk of $shared, under the floor of $min_free GB" \
            "(EZSB_MIN_FREE_GB): not downloading ${missing[*]}; nothing was built." >&2
        exit 3
    fi
fi

runtimes() { flatpak --user list --runtime --columns=ref | sort; }
jobs=()
if [ -n "${CARGO_BUILD_JOBS:-}" ]; then jobs=(--jobs="$CARGO_BUILD_JOBS"); fi

flatpak --user remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
before="$(runtimes)"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse --force-clean "${jobs[@]}" \
    --state-dir="$out/state" --repo="$out/repo" "$out/build" "$manifest"
downloaded="$(comm -13 <(echo "$before") <(runtimes))"
if [ -n "$downloaded" ]; then
    echo "runtimes downloaded into $FLATPAK_USER_DIR:" $downloaded
else
    echo "runtimes: all already in $FLATPAK_USER_DIR, nothing downloaded"
fi
flatpak build-bundle "$out/repo" "$out/ez-soundboard.flatpak" "$app"
flatpak --user install -y --noninteractive --reinstall "$out/repo" "$app"

# Trim the shared folder: keep the manifest's runtimes, drop what nothing uses any more.
keep=()
for ref in "${needed[@]}"; do keep+=("runtime/$ref/*/$version_of_runtimes"); done
while IFS= read -r pin; do
    pin="$(echo "$pin" | tr -d ' ')"
    [ -n "$pin" ] || continue
    case " ${keep[*]} " in *" $pin "*) ;; *) flatpak --user pin --remove "$pin" ;; esac
done < <(flatpak --user pin)
for pin in "${keep[@]}"; do flatpak --user pin "$pin"; done
echo "unused runtimes removed from $FLATPAK_USER_DIR:"
flatpak --user uninstall --unused -y --noninteractive

version="$(flatpak run --command=ez-soundboard "$app" --version)"
expected="ez-soundboard $(sed -n 's/^version = "\(.*\)"/\1/p' "$src/Cargo.toml" | head -n 1)"
echo "inside the Flatpak: $version"
if [ "$version" != "$expected" ]; then
    echo "build-flatpak.sh: expected \"$expected\"" >&2
    exit 1
fi
ls -l "$out/ez-soundboard.flatpak"
