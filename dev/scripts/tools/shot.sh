#!/usr/bin/env bash
# Headless screenshot of the Clerse window: dev/scripts/tools/shot.sh <fixture> <out.png>
#
# Xvfb is not installed here and needs root to add, so this runs a private headless
# sway (wlroots headless backend) and captures with grim. Nothing touches the real desktop.
# Env: SHOT_SCALE (1; 2 matches the 2x mockups), SHOT_WAIT seconds before the input (3),
#      SHOT_W / SHOT_H window size in px (1600 x 1000, the mockups' size),
#      SHOT_BIN ($CARGO_TARGET_DIR or target, /debug/clerse), SHOT_ARGS (replaces "--fixture <fixture>"),
#      SHOT_KEYS (wtype arguments run after the window is up, e.g. "-M ctrl n -m ctrl -s 300 hello -k Return";
#        the run waits until wtype has finished, at most 10 s + the -s pauses + 0.1 s per character,
#        then fails rather than shoot a half-typed state),
#      SHOT_POINTER (pointer steps run after SHOT_KEYS, see below),
#      SHOT_AFTER seconds between the last input and the capture (2),
#      CLERSE_NO_MOTION=1 is always set (no animation: shots are deterministic),
#      CLERSE_FRAME_STATS passed through to the UI when set (frame stats JSON path),
#      CLERSE_CLAUDE_BIN for the daemon the UI starts (default: clerse-fake-claude beside SHOT_BIN, so a
#        live shot whose SHOT_KEYS send a prompt never runs the real claude outside claude-capped.sh;
#        FAKE_CLAUDE_FIXTURE, when set, is the fixture the fake replays (its built-in one otherwise).
#      The UI runs from `swaymsg exec`, in sway's environment, not this script's: only the variables
#      named on that line reach it and the daemon it starts.
# SHOT_POINTER is a list of steps separated by `;` or new lines (dev/scripts/lib/drive.sh, pointer_run),
# in logical window px (the SHOT_W x SHOT_H space whatever SHOT_SCALE is; non-negative integers);
# buttons left (default) / middle / right:
#   move X Y | hover X Y | down [B] | up [B] | glide X Y | click X Y [B] | dblclick X Y
#   drag X1 Y1 X2 Y2 [B] | sleep S | keys <wtype args> | shot PATH
# hover arrives with a motion (what gpui needs to show hover); glide moves in 12 steps with the
# buttons as they are; drag = hover, down, glide, up. `shot PATH` captures mid-run, so a drag can be
# shot held and released in one go:
#   SHOT_POINTER="hover 700 400; down; glide 900 500; shot mid.png; up" dev/scripts/tools/shot.sh canvas-1 after.png
# A bad step (unknown verb, bad coordinate or button) stops the run with exit 1 and no <out.png>.
# The pointer is a virtual device added to the headless seat only when SHOT_POINTER is set
# (dev/scripts/lib/virtual-pointer.py); grim leaves the cursor out of the shots.
set -euo pipefail
fixture=${1:?usage: shot.sh <fixture> <out.png>}
out=${2:?usage: shot.sh <fixture> <out.png>}
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${SHOT_BIN:-${CARGO_TARGET_DIR:-$root/target}/debug/clerse}
scale=${SHOT_SCALE:-1}
win_w=${SHOT_W:-1600}
win_h=${SHOT_H:-1000}
wait_s=${SHOT_WAIT:-3}
args=${SHOT_ARGS:---fixture $fixture}
[ -x "$bin" ] || { echo "shot.sh: $bin not built (cargo build)" >&2; exit 1; }
rm -f "$out" # a failed run leaves no stale shot behind

work=$(mktemp -d)
cat > "$work/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 resolution $((win_w * scale))x$((win_h * scale)) scale $scale
default_border none
default_floating_border none
CONF

WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WAYLAND_DISPLAY= DISPLAY= \
  sway -c "$work/sway.conf" >"$work/sway.log" 2>&1 &
sway_pid=$!
cleanup() {
  kill "$sway_pid" 2>/dev/null || true
  wait "$sway_pid" 2>/dev/null || true
  # The UI starts a detached daemon when none answers; stop the one bound to our private socket.
  for pid in $(pgrep -u "$(id -u)" -x clerse-daemon || true); do
    if { tr '\0' '\n' <"/proc/$pid/environ"; } 2>/dev/null | grep -qx "CLERSE_SOCKET=$work/clerse.sock"; then
      kill "$pid" 2>/dev/null || true
    fi
  done
  rm -rf "$work"
}
trap cleanup EXIT

export SWAYSOCK="$XDG_RUNTIME_DIR/sway-ipc.$(id -u).$sway_pid.sock"
for _ in $(seq 50); do [ -S "$SWAYSOCK" ] && break; sleep 0.1; done
[ -S "$SWAYSOCK" ] || { echo "shot.sh: sway did not start" >&2; cat "$work/sway.log" >&2; exit 1; }
source "$root/dev/scripts/lib/drive.sh" # capture, keys, the pointer verbs (shared with test/e2e.sh)
drive_init "$work"

# Private socket and data dir so a shot never talks to (or starts) the user's daemon.
stats=${CLERSE_FRAME_STATS:+CLERSE_FRAME_STATS=$CLERSE_FRAME_STATS}
fixture=${FAKE_CLAUDE_FIXTURE:+FAKE_CLAUDE_FIXTURE=$FAKE_CLAUDE_FIXTURE}
# A daemon the UI starts sweeps transcripts under a private root, never the owner's Claude projects.
mkdir -p "$work/transcripts"
# ... and runs the fake claude unless the caller names one.
claude_bin=${CLERSE_CLAUDE_BIN:-$(dirname "$bin")/clerse-fake-claude}
swaymsg -q exec "env CLERSE_NO_MOTION=1 CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data CLERSE_TRANSCRIPTS_DIR=$work/transcripts CLERSE_CLAUDE_BIN=$claude_bin $fixture $stats $bin $args >$work/ui.log 2>&1"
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
