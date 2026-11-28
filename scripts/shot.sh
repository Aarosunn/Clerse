#!/usr/bin/env bash
# Headless screenshot of the Clerse window: scripts/shot.sh <fixture> <out.png>
#
# Xvfb is not installed here and needs root to add, so this runs a private headless
# sway (wlroots headless backend) and captures with grim. Nothing touches the real desktop.
# Env: SHOT_SCALE (1; 2 matches the 2x mockups), SHOT_WAIT seconds before capture (3),
#      SHOT_W / SHOT_H window size in px (1600 x 1000, the mockups' size),
#      SHOT_BIN (target/debug/clerse), SHOT_ARGS (replaces "--fixture <fixture>"),
#      SHOT_KEYS (wtype arguments run after the window is up, e.g. "-M ctrl n -m ctrl -s 300 hello -k Return"),
#      SHOT_AFTER seconds between the keys and the capture (2),
#      CLERSE_NO_MOTION=1 is always set (no animation: shots are deterministic),
#      CLERSE_FRAME_STATS passed through to the UI when set (frame stats JSON path).
set -euo pipefail
fixture=${1:?usage: shot.sh <fixture> <out.png>}
out=${2:?usage: shot.sh <fixture> <out.png>}
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${SHOT_BIN:-$root/target/debug/clerse}
scale=${SHOT_SCALE:-1}
win_w=${SHOT_W:-1600}
win_h=${SHOT_H:-1000}
wait_s=${SHOT_WAIT:-3}
args=${SHOT_ARGS:---fixture $fixture}
[ -x "$bin" ] || { echo "shot.sh: $bin not built (cargo build)" >&2; exit 1; }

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

# Private socket and data dir so a shot never talks to (or starts) the user's daemon.
stats=${CLERSE_FRAME_STATS:+CLERSE_FRAME_STATS=$CLERSE_FRAME_STATS}
swaymsg -q exec "env CLERSE_NO_MOTION=1 CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data $stats $bin $args >$work/ui.log 2>&1"
for _ in $(seq 100); do
  swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break
  sleep 0.1
done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "shot.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
sleep "$wait_s"
if [ -n "${SHOT_KEYS:-}" ]; then
  # The first key or two of a wtype run are lost while the client takes the new virtual keymap; two bare Shifts absorb that.
  swaymsg -q exec "wtype -d 30 -k Shift_L -s 300 -k Shift_L -s 300 $SHOT_KEYS"
  sleep "${SHOT_AFTER:-2}"
fi
mkdir -p "$(dirname "$out")"
abs=$(realpath -m "$out")
rm -f "$abs"
# grim runs inside sway (it needs that compositor's socket); the marker says it has finished writing.
swaymsg -q exec "grim $work/shot.png && touch $work/shot.done"
for _ in $(seq 100); do [ -e "$work/shot.done" ] && break; sleep 0.1; done
[ -e "$work/shot.done" ] || { echo "shot.sh: grim did not finish" >&2; exit 1; }
mv "$work/shot.png" "$abs"
echo "$out"
