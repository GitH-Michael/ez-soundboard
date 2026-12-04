#!/usr/bin/env bash
# Writes the audio test fixtures: a short self-made 440 Hz tone in each supported format,
# plus a file that is not audio at all. No downloaded audio.
#
#   scripts/make-fixtures.sh [out dir]   (default: crates/ezsb-audio/tests/fixtures)
#
# Needs ffmpeg. The dev image has none; run it in a throwaway Debian container, from the
# checkout root:
#   docker run --rm --user 0:0 -v "$PWD:/src" -w /src debian:13 scripts/make-fixtures.sh
# As root on Debian it installs ffmpeg itself, and it gives the files to the owner of the
# out dir at the end.
set -euo pipefail

out="${1:-crates/ezsb-audio/tests/fixtures}"
mkdir -p "$out"

if ! command -v ffmpeg >/dev/null; then
    if [ "$(id -u)" = 0 ] && command -v apt-get >/dev/null; then
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends ffmpeg >/dev/null
    else
        echo "make-fixtures.sh: ffmpeg not found" >&2
        exit 1
    fi
fi

# 0.5 s, 440 Hz, mono, 44.1 kHz: the app resamples it to the output rate.
tone=(-f lavfi -i "sine=frequency=440:sample_rate=44100:duration=0.5")
same=(-y -hide_banner -loglevel error -ac 1 -map_metadata -1 -fflags +bitexact -flags:a +bitexact)

ffmpeg "${tone[@]}" "${same[@]}" -c:a pcm_s16le "$out/tone.wav"
ffmpeg "${tone[@]}" "${same[@]}" -c:a flac "$out/tone.flac"
ffmpeg "${tone[@]}" "${same[@]}" -c:a libmp3lame -b:a 64k "$out/tone.mp3"
ffmpeg "${tone[@]}" "${same[@]}" -c:a libvorbis -q:a 2 "$out/tone.ogg"
ffmpeg "${tone[@]}" "${same[@]}" -c:a aac -b:a 64k "$out/tone.m4a"

# Text in a file named like audio: it must show as unplayable, never crash the app.
printf 'This file is not audio. It checks that a file that cannot be decoded is marked.\n' \
    >"$out/corrupt.mp3"

# Little-endian integers as raw bytes.
le16() { printf "\\x$(printf %02x $(($1 & 255)))\\x$(printf %02x $((($1 >> 8) & 255)))"; }
le32() { le16 $(($1 & 65535)); le16 $((($1 >> 16) & 65535)); }

# A 16-bit PCM WAV whose header claims <rate> Hz and <channels> channels, with <frames>
# frames of silence: a broken header must be refused before it costs memory.
header_wav() {
    local rate=$1 channels=$2 frames=$3 file=$4
    local data=$((frames * channels * 2))
    {
        printf 'RIFF'
        le32 $((36 + data))
        printf 'WAVEfmt '
        le32 16
        le16 1
        le16 "$channels"
        le32 "$rate"
        le32 $((rate * channels * 2))
        le16 $((channels * 2))
        le16 16
        printf 'data'
        le32 "$data"
        head -c "$data" /dev/zero
    } >"$file"
}
header_wav 1 2 100 "$out/bad-rate.wav"
header_wav 48000 1000 1 "$out/bad-channels.wav"

# Run as root in a container, the files belong to the checkout's owner, folders included.
if [ "$(id -u)" = 0 ]; then
    d="$out"
    while [ "$d" != . ] && [ "$d" != / ]; do
        chown -R --reference=. "$d"
        d="$(dirname "$d")"
    done
fi
ls -l "$out"
