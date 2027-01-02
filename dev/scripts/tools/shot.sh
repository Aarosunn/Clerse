#!/usr/bin/env bash
# Headless screenshot of the Clerse window: dev/scripts/tools/shot.sh [--cpu | --gpu-i-am-here] <fixture> <out.png>
# A private headless sway (lib/sway.sh) and grim, no animation unless it films. The two options: tools/perf.sh.
# Env: SHOT_SCALE (1; 2 matches the 2x mockups), SHOT_W / SHOT_H (1600 x 1000 logical px),
#      SHOT_BIN (${CARGO_TARGET_DIR:-.target}/debug/clerse), SHOT_ARGS (instead of "--fixture <fixture>"; --home: the live app),
#      SHOT_WAIT seconds before the input (3), SHOT_AFTER seconds between the last input and the capture (2),
#      SHOT_KEYS (lib/drive.sh `keys`, e.g. "-M ctrl n -m ctrl -s 300 hello -k Return"),
#      SHOT_POINTER, after the keys: steps of lib/drive.sh `pointer_run`, e.g. "hover 700 400; down; glide 900 500; shot mid.png; up";
#        to film a part (movement on, 5 s at most, an animated PNG): "film move.png 600 300 500 400; click 700 400; sleep 1; cut"
#      CLERSE_FRAME_STATS (path of the frame stats), CLERSE_CLAUDE_BIN (clerse-fake-claude beside SHOT_BIN),
#      FAKE_CLAUDE_FIXTURE (what the fake replays). Other variables do not reach the app: sway starts it.
# Exit 1 and no <out.png> when a step is wrong or the typing does not end in time.
set -euo pipefail
mode=
case ${1:-} in --cpu | --gpu-i-am-here) mode=$1; shift ;; esac
fixture=${1:?usage: shot.sh <fixture> <out.png>}
out=${2:?usage: shot.sh <fixture> <out.png>}
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${SHOT_BIN:-${CARGO_TARGET_DIR:-$root/.target}/debug/clerse}
scale=${SHOT_SCALE:-1}
win_w=${SHOT_W:-1600}
win_h=${SHOT_H:-1000}
wait_s=${SHOT_WAIT:-3}
args=${SHOT_ARGS:---fixture $fixture}
[ -x "$bin" ] || { echo "shot.sh: $bin not built (cargo build)" >&2; exit 1; }
rm -f "$out"

work=$(mktemp -d)
source "$root/dev/scripts/lib/sway.sh"
cleanup() {
  local rc=$?
  sway_stop "$rc" || rc=$?
  stop_daemon_of "$work/data" || rc=$((rc > 0 ? rc : 1))
  rm -rf "$work"
  exit "$rc"
}
trap cleanup EXIT

sway_start "$work" $((win_w * scale)) $((win_h * scale)) "$scale" shot.sh "$bin" "$mode" || exit
source "$root/dev/scripts/lib/drive.sh"
drive_init "$work"

stats=${CLERSE_FRAME_STATS:+CLERSE_FRAME_STATS=$CLERSE_FRAME_STATS}
fixture=${FAKE_CLAUDE_FIXTURE:+FAKE_CLAUDE_FIXTURE=$FAKE_CLAUDE_FIXTURE}
motion=CLERSE_NO_MOTION=1
case ${SHOT_POINTER:-} in *film\ *) motion= ;; esac
mkdir -p "$work/transcripts"
claude_bin=${CLERSE_CLAUDE_BIN:-$(dirname "$bin")/clerse-fake-claude}
swaymsg -q exec "env -u CLERSE_HOME $motion CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data CLERSE_TRANSCRIPTS_DIR=$work/transcripts CLERSE_CLAUDE_BIN=$claude_bin CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none $fixture $stats $bin $args >$work/ui.log 2>&1"
for _ in $(seq 100); do
  swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break
  sleep 0.1
done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "shot.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
sleep "$wait_s"
[ -z "${SHOT_KEYS:-}" ] || keys "$SHOT_KEYS"
if [ -n "${SHOT_POINTER:-}" ]; then
  pointer_start
  pointer_run "$SHOT_POINTER"
fi
[ -z "${SHOT_KEYS:-}${SHOT_POINTER:-}" ] || sleep "${SHOT_AFTER:-2}"
capture "$out"
echo "$out"
