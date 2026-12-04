#!/usr/bin/env bash
# Checks a folder (a public checkout) for private details before it goes out.
#
#   scripts/public-export.sh --audit <dir>
#
# Reads the patterns and the allow list from scripts/public-export-patterns.txt (or the
# file EZSB_EXPORT_PATTERNS names). Prints `file:line: pattern` for each hit and exits 1;
# exits 0 when clean, 2 on a usage error. Text files are checked line by line against
# every pattern; binary files only for the `email` pattern (reported as `file: email`).
# The .git folder is skipped.
set -euo pipefail
# Bytes, not characters: under a UTF-8 locale grep treats a line with a non-UTF-8 byte
# as binary and doesn't print the hit.
export LC_ALL=C

usage() { echo "usage: $0 <public checkout> [<private commit>] | --audit <dir>" >&2; exit 2; }

patterns_file=${EZSB_EXPORT_PATTERNS:-$(dirname "$0")/public-export-patterns.txt}

audit() {
    local dir=$1
    [ -d "$dir" ] || { echo "not a folder: $dir" >&2; exit 2; }
    [ -r "$patterns_file" ] || { echo "no patterns file: $patterns_file" >&2; exit 2; }

    local -a labels=() res=() allows=()
    local kind label re rest
    while read -r kind rest; do
        case "$kind" in
            deny) read -r label re <<< "$rest"; labels+=("$label"); res+=("$re") ;;
            allow)
                # The reason follows as ` # comment`.
                rest=$(printf '%s\n' "$rest" | sed -E 's/[[:space:]]+#.*$//')
                allows+=("$rest") ;;
        esac
    done < "$patterns_file"

    local hits=0 f i rel lineno text a excused
    while IFS= read -r -d '' f; do
        rel=${f#"$dir"/}
        if [ -s "$f" ] && ! grep -Iq . "$f"; then
            # Binary: the email only.
            for i in "${!labels[@]}"; do
                if [ "${labels[$i]}" = email ] && grep -aqEi -- "${res[$i]}" "$f"; then
                    echo "$rel: email"; hits=$((hits + 1))
                fi
            done
            continue
        fi
        for i in "${!labels[@]}"; do
            while IFS=: read -r lineno text; do
                excused=
                for a in "${allows[@]+"${allows[@]}"}"; do
                    if printf '%s\n' "$text" | grep -qEi -- "$a"; then excused=1; break; fi
                done
                [ -n "$excused" ] && continue
                echo "$rel:$lineno: ${labels[$i]}"; hits=$((hits + 1))
            done < <(grep -nEi -- "${res[$i]}" "$f" || true)
        done
    done < <(find "$dir" -name .git -prune -o -type f -print0 | sort -z)

    if [ "$hits" -gt 0 ]; then
        echo "audit: $hits private line(s) found in $dir" >&2
        exit 1
    fi
    echo "audit: clean"
}

left_out_paths=(
    '.workflow/*' '.claude/*' 'docs/agents/*' 'AGENTS.md' 'CLAUDE.md' '.env*'
    'scripts/public-export-patterns.txt'
    'publish/*'
)

left_out() {
    local glob
    for glob in "${left_out_paths[@]}"; do
        case "$1" in $glob) return 0 ;; esac
    done
    return 1
}

release_workflow=publish/github/release.yml
public_name="GitH-Michael"
public_email="96454903+GitH-Michael@users.noreply.github.com"

app_version() {
    local commit=$1 v
    v=$(git show "$commit:crates/ez-soundboard/Cargo.toml" 2>/dev/null | sed -nE 's/^version = "([^"]+)"/\1/p' | head -n1)
    [ -n "$v" ] || v=$(git show "$commit:Cargo.toml" | sed -nE 's/^version = "([^"]+)"/\1/p' | head -n1)
    [ -n "$v" ] || { echo "no version in Cargo.toml" >&2; exit 2; }
    printf '%s\n' "$v"
}

write_blob() {
    local mode=$1 sha=$2 dest=$3
    mkdir -p "$(dirname "$dest")"
    if [ "$mode" = 120000 ]; then
        ln -s "$(git cat-file blob "$sha")" "$dest"
    else
        git cat-file blob "$sha" > "$dest"
        [ "$mode" != 100755 ] || chmod +x "$dest"
    fi
}

refuse() { echo "export refused: $*" >&2; exit 2; }

refuse_unsafe_target() {
    local pub=$1 private_top private_git identity
    private_top=$(cd "$(git rev-parse --show-toplevel)" && pwd -P)
    private_git=$(cd "$(git rev-parse --git-common-dir)" && pwd -P)
    case "$private_top/" in "$pub"/*) refuse "$pub is the private checkout or holds it" ;; esac
    case "$pub/" in "$private_git"/*) refuse "$pub is inside the private repository's .git" ;; esac
    if [ ! -e "$pub/.git" ]; then
        [ -z "$(ls -A "$pub")" ] || refuse "$pub has files but no repository"
        return 0
    fi
    [ "$(git -C "$pub" rev-parse --show-toplevel 2>/dev/null)" = "$pub" ] \
        || refuse "$pub/.git is not a repository of its own"
    if git -C "$pub" rev-parse --verify -q HEAD > /dev/null; then
        while IFS= read -r identity; do
            [ "$identity" = "$public_email" ] || refuse "$pub has commits not under the public no-reply address"
        done < <(git -C "$pub" log --format='%ae%n%ce')
    fi
    [ -z "$(git -C "$pub" status --porcelain)" ] || refuse "$pub has uncommitted changes"
}

export_to() {
    local pub=$1 commit
    commit=$(git rev-parse --verify -q "${2:-HEAD}^{commit}") || { echo "not a commit: ${2:-HEAD}" >&2; exit 2; }
    local version
    version=$(app_version "$commit")
    mkdir -p "$pub"
    pub=$(cd "$pub" && pwd -P)
    refuse_unsafe_target "$pub"
    stage=$(mktemp -d)
    trap 'rm -rf "$stage"' EXIT

    local meta mode type sha path
    while IFS=$'\t' read -r -d '' meta path; do
        read -r mode type sha <<< "$meta"
        [ "$type" = blob ] || continue
        if [ "$path" = "$release_workflow" ]; then
            write_blob "$mode" "$sha" "$stage/.github/workflows/release.yml"
        fi
        left_out "$path" && continue
        write_blob "$mode" "$sha" "$stage/$path"
    done < <(git ls-tree -r -z "$commit")

    ( audit "$stage" ) || exit $?

    [ -e "$pub/.git" ] || git -C "$pub" init -q -b main
    find "$pub" -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
    cp -a "$stage/." "$pub/"

    export GIT_AUTHOR_NAME=$public_name GIT_AUTHOR_EMAIL=$public_email
    export GIT_COMMITTER_NAME=$public_name GIT_COMMITTER_EMAIL=$public_email
    git -C "$pub" add -A
    if git -C "$pub" rev-parse --verify -q HEAD > /dev/null && git -C "$pub" diff --cached --quiet; then
        echo "export: nothing changed since the last export"
        return
    fi
    git -C "$pub" -c commit.gpgsign=false commit -q -m "Release v$version"
    echo "export: committed Release v$version in $pub (not pushed)"
}

case "${1:-}" in
    --audit) [ $# = 2 ] || usage; audit "$2" ;;
    -*|"") usage ;;
    *) [ $# -le 2 ] || usage; export_to "$@" ;;
esac
