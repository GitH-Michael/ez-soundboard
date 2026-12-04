#!/usr/bin/env bash
# Build the .deb (release build) and check it with lintian. Runs in the dev container:
#
#   scripts/dev.sh scripts/build-deb.sh
#
# Prints the .deb's path and size; fails on a lintian error or warning (info and pedantic
# tags are shown, not failed on), or when the .deb is over 15 MB (spec: "Download").
set -euo pipefail

limit=$((15 * 1000 * 1000))

deb="$(cargo deb --locked -p ez-soundboard | tail -n 1)"
size="$(stat -c %s "$deb")"
echo "deb: $deb"
echo "size: $size bytes ($((size / 1000)) kB; limit $((limit / 1000)) kB)"
dpkg-deb --info "$deb" | sed -n '/Package:/,$p'
dpkg-deb --contents "$deb"

# A new version needs its entry at the top of the package's changelog.
version="$(dpkg-deb -f "$deb" Version)"
changelog=crates/ez-soundboard/packaging/changelog
if ! head -n 1 "$changelog" | grep -qF "($version)"; then
    echo "build-deb: $changelog starts with no entry for $version: add one" >&2
    exit 1
fi

echo "lintian:"
# Run as root in the container; lintian only reads the file.
# Left out: initial-upload-closes-no-bugs asks a first upload to the Debian archive to close
# its "intent to package" bug; this .deb is not uploaded to Debian.
# Shown, not failed on (info): .comment section, no fortify functions (Rust code calls no
# glibc _chk functions) and no md5sums file (cargo-deb writes none; dpkg works without).
lintian --allow-root --fail-on error,warning --display-info --pedantic \
    --suppress-tags initial-upload-closes-no-bugs "$deb"
echo "lintian: no errors or warnings"

if [ "$size" -gt "$limit" ]; then
    echo "build-deb: $deb is $size bytes, over the 15 MB limit" >&2
    exit 1
fi
