#!/usr/bin/env bash
# Free. See replies form without a screen: dev/genui/look.sh <out-dir> <times> <sample.json>...
# <times>: "end", or moments as fractions of the time from the first word to the last ("0.2,0.5,end").
# One private headless sway per sample, up to 3 at once; frames are exact moments (genui --at), so
# they repeat. Env: LOOK_SIZE (900x1000), LOOK_BIN (.target/release/genui, else debug),
# LOOK_ARGS (more player arguments, such as --old).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
if [ "${1:-}" = --one ]; then
  out=$2 times=$3 f=$4 size=${LOOK_SIZE:-900x1000}
  work=$(mktemp -d)
  sway_pid=
  trap '[ -z "$sway_pid" ] || { kill "$sway_pid"; wait "$sway_pid"; } 2>/dev/null || true; rm -rf "$work"' EXIT
  source "$root/dev/scripts/lib/sway.sh"
  sway_start "$work" "${size%x*}" "${size#*x}" 1 look.sh
  source "$root/dev/scripts/lib/drive.sh"
  drive_init "$work"
  name=$(basename "$f" .json)
  for t in ${times//,/ }; do
    ms=$(jq -r --arg t "$t" '(.deltas[0][0]) as $a | (.deltas[-1][0]) as $b
      | if $t == "end" then $b + 2500 else $a + ($b - $a) * ($t | tonumber) end | floor' "$f")
    swaymsg -q exec "exec timeout 40 $LOOK_BIN --at $ms ${LOOK_ARGS:-} $f >$work/ui.log 2>&1"
    up=
    for _ in $(seq 300); do
      swaymsg -t get_tree | grep -q '"app_id": "clerse-genui"' && { up=1; break; }
      sleep 0.05
    done
    [ -n "$up" ] || { echo "look.sh: no window for $name" >&2; cat "$work/ui.log" >&2; exit 1; }
    sleep 0.7
    capture "$out/$name@$t.png"
    swaymsg -q '[app_id="clerse-genui"] kill'
    while swaymsg -t get_tree | grep -q '"app_id": "clerse-genui"'; do sleep 0.05; done
  done
  exit
fi
out=$(realpath -m "${1:?out dir}") times=${2:?times}
shift 2
mkdir -p "$out"
bin=$root/.target/release/genui
[ -x "$bin" ] || bin=$root/.target/debug/genui
export LOOK_BIN=${LOOK_BIN:-$bin}
realpath "$@" | xargs -P 3 -I{} "$0" --one "$out" "$times" {}
