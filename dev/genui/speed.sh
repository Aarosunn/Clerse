#!/usr/bin/env bash
# Free. Plays samples in real time in the release build on a private headless sway, two at a time, and
# prints ms per frame: dev/genui/speed.sh <sample.json>...   (build first: cargo build --release -p clerse-genui)
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
if [ "${1:-}" = --one ]; then
  work=$(mktemp -d) sway_pid=
  trap '[ -z "$sway_pid" ] || { kill "$sway_pid"; wait "$sway_pid"; } 2>/dev/null || true; rm -rf "$work"' EXIT
  source "$root/dev/scripts/lib/sway.sh"
  sway_start "$work" 1200 1000 1 speed.sh
  swaymsg -q exec "exec timeout 60 $root/.target/release/genui --no-wait --stats $work/s.json $2 >$work/ui.log 2>&1"
  for _ in $(seq 600); do [ -s "$work/s.json" ] && break; sleep 0.1; done
  jq -r '[.sample, .frame_gap_ms.n, .frame_gap_ms.p50, .frame_gap_ms.p99, .frame_gap_ms.max, .work_ms.p50, .work_ms.p99, .work_ms.max, .paint_ms.p99, .paint_ms.max] | map(if type == "number" then . * 100 | round / 100 else . end) | @tsv' "$work/s.json"
  exit
fi
printf 'sample\tframes\tgap50\tgap99\tgapmax\twork50\twork99\tworkmax\tpaint99\tpaintmax\n'
realpath "$@" | xargs -P 2 -I{} "$0" --one {}
