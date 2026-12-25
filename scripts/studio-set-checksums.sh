#!/usr/bin/env bash
# Prints a component's `sha256_targets` table for a Studio set (RFC 0320 §4.4.1): the checksum of the program
# inside each plain archive of a published release, one line per target. A release step: run it once the
# release exists, and paste the table into the set that is published beside it.
#
#   scripts/studio-set-checksums.sh alexeyban/EKOS v1.9.0 ekos
#   scripts/studio-set-checksums.sh alexeyban/ekos-lakehouse v0.2.0 ekos-lakehouse
#
# Every archive is checked against the release's SHA256SUMS before it is opened. `ekos studio doctor` hashes
# the running program, so the table holds the program's checksum, never the archive's.
# Needs gh, tar, unzip and sha256sum.

set -euo pipefail

repo="${1:-}"
tag="${2:-}"
program="${3:-}"
if [[ -z "$repo" || -z "$tag" || -z "$program" ]]; then
    echo "usage: studio-set-checksums.sh <owner/repository> <tag> <program>" >&2
    exit 2
fi

version="${tag#v}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

# Releases up to 1.9.0 carry CR LF on the lines the Windows jobs wrote.
gh release download "$tag" -R "$repo" -O - -p SHA256SUMS | tr -d '\r' > "$work/SHA256SUMS"
found=0
echo "[components.$program.sha256_targets]"
for target in \
    x86_64-unknown-linux-gnu \
    x86_64-unknown-linux-musl \
    aarch64-unknown-linux-gnu \
    x86_64-apple-darwin \
    aarch64-apple-darwin \
    x86_64-pc-windows-msvc; do
    stage="$program-$version-$target"
    case "$target" in
        *windows*) archive="$stage.zip"; inner="$stage/$program.exe" ;;
        *) archive="$stage.tar.gz"; inner="$stage/$program" ;;
    esac
    if ! grep -q "  $archive\$" "$work/SHA256SUMS"; then
        continue
    fi
    gh release download "$tag" -R "$repo" -D "$work" -p "$archive"
    (cd "$work" && grep "  $archive\$" SHA256SUMS | sha256sum -c - >/dev/null)
    case "$archive" in
        *.zip) unzip -q -o "$work/$archive" "$inner" -d "$work" ;;
        *) tar -xzf "$work/$archive" -C "$work" "$inner" ;;
    esac
    sum="$(sha256sum "$work/$inner" | cut -d' ' -f1)"
    echo "$target = \"$sum\""
    rm -rf "${work:?}/$archive" "${work:?}/$stage"
    found=$((found + 1))
done

if [[ "$found" -eq 0 ]]; then
    echo "no plain archive of $program $version in $repo's release $tag" >&2
    exit 1
fi
