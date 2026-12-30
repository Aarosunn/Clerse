#!/usr/bin/env bash
# Packs a built libghostty-vt.a to be handed to other machines (CLERSE_VT_LIBRARY). Uploads nothing.
#
#   dev/scripts/tools/pack-terminal-engine.sh <target>/ghostty-vt-*/libghostty-vt.a <folder>
set -euo pipefail

usage='usage: pack-terminal-engine.sh <libghostty-vt.a> <folder for the packed file>'
[[ $# -eq 2 ]] || { echo "$usage" >&2; exit 2; }

unfinished=$(mktemp "$2/libghostty-vt.XXXXXX")
trap 'rm -f "$unfinished"' EXIT
zstd -19 --quiet --stdout "$1" >"$unfinished"
unpacked=$(zstd --decompress --stdout "$unfinished" | sha256sum)
unpacked=${unpacked%% *}
packed_sum=$(sha256sum <"$unfinished")
name=libghostty-vt-x86_64-linux-gnu-${unpacked:0:12}.a.zst
chmod 644 "$unfinished"
mv "$unfinished" "$2/$name"

echo "file:            $2/$name"
echo "size:            $(stat -c %s "$2/$name") bytes"
echo "sha256 packed:   ${packed_sum%% *}"
echo "sha256 unpacked: $unpacked"
