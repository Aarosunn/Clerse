#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=$(realpath -m "${1:?usage: look.sh <out-dir> <steps> [text]}")
steps=${2:?usage: look.sh <out-dir> <steps> [text]}
text=${3:-}
bin=${LOOK_BIN:-${CARGO_TARGET_DIR:-$root/.target}/debug/math}
size=${LOOK_SIZE:-760x780} scale=${LOOK_SCALE:-1}
mkdir -p "$out"
work=$(mktemp -d)
source "$root/dev/scripts/lib/sway.sh"
trap 'rc=$?; sway_stop "$rc" || rc=$?; cp "$work/ui.log" "$out/look.log" 2>/dev/null || true; rm -rf "$work"; exit "$rc"' EXIT
sway_start "$work" $((${size%x*} * scale)) $((${size#*x} * scale)) "$scale" look.sh "$bin" --cpu
source "$root/dev/scripts/lib/drive.sh"
drive_init "$work"
printf '%s' "$text" >"$work/text"
printf '#!/usr/bin/env bash\nexec env MATH_TIMES=1 %q "$(<%q)" >%q 2>&1\n' "$bin" "$work/text" "$work/ui.log" >"$work/start.sh"
swaymsg -q exec "bash $work/start.sh"
up=
for _ in $(seq 300); do
  swaymsg -t get_tree | grep -q '"app_id": "clerse-math"' && { up=1; break; }
  sleep 0.05
done
[ -n "$up" ] || { echo "look.sh: no window" >&2; cat "$work/ui.log" >&2; exit 1; }
sleep 1
cd "$out"
pointer_start
pointer_run "$steps"
