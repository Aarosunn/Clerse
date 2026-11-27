#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota):
#   add project -> prompt -> permission card -> y -> f -> second prompt in a new window
#   -> kill and restart the daemon -> the tree comes back.
# Everything runs headless in a private sway with a private socket and data dir (the user's
# daemon on the default socket is never touched). Prints the screenshot paths.
# Usage: scripts/e2e-fake.sh [out-dir]   (needs `cargo build` first)
# Env: E2E_SCALE (1), FAKE_CLAUDE_DELAY_MS (40).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "${1:-$root/target/e2e}")
scale=${E2E_SCALE:-1}
for b in clerse clerse-daemon clerse-fake-claude; do
  [ -x "$root/target/debug/$b" ] || { echo "e2e-fake.sh: target/debug/$b not built (cargo build)" >&2; exit 1; }
done
mkdir -p "$out"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data"
export CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data
export CLERSE_CLAUDE_BIN=$root/target/debug/clerse-fake-claude
export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}

daemon_pid=
start_daemon() {
  "$root/target/debug/clerse-daemon" >>"$work/daemon.log" 2>&1 &
  daemon_pid=$!
  for _ in $(seq 50); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "e2e-fake.sh: daemon did not start" >&2; cat "$work/daemon.log" >&2; exit 1; }
}

cat > "$work/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 resolution $((1600 * scale))x$((1000 * scale)) scale $scale
default_border none
default_floating_border none
CONF
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WAYLAND_DISPLAY= DISPLAY= \
  sway -c "$work/sway.conf" >"$work/sway.log" 2>&1 &
sway_pid=$!
cleanup() {
  kill "$sway_pid" 2>/dev/null || true
  [ -n "$daemon_pid" ] && kill "$daemon_pid" 2>/dev/null || true
  wait 2>/dev/null || true
  cp "$work"/*.log "$out"/ 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

export SWAYSOCK="$XDG_RUNTIME_DIR/sway-ipc.$(id -u).$sway_pid.sock"
for _ in $(seq 50); do [ -S "$SWAYSOCK" ] && break; sleep 0.1; done
[ -S "$SWAYSOCK" ] || { echo "e2e-fake.sh: sway did not start" >&2; cat "$work/sway.log" >&2; exit 1; }

start_daemon
swaymsg -q exec "cd $work/project && env CLERSE_SOCKET=$CLERSE_SOCKET CLERSE_DATA_DIR=$CLERSE_DATA_DIR $root/target/debug/clerse >$work/ui.log 2>&1"
for _ in $(seq 100); do swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break; sleep 0.1; done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "e2e-fake.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
sleep 2

# keys <wtype args>: type into the UI (a bare Shift first: wtype's first key is lost to the keymap swap).
keys() {
  rm -f "$work/keys.done"
  swaymsg -q exec "wtype -d 30 -k Shift_L -s 300 $* && touch $work/keys.done"
  for _ in $(seq 200); do [ -e "$work/keys.done" ] && break; sleep 0.1; done
}
n=0
shot() {
  n=$((n + 1))
  local f="$out/e2e-$n-$1.png"
  rm -f "$work/shot.done" "$f"
  swaymsg -q exec "grim $work/shot.png && touch $work/shot.done"
  for _ in $(seq 100); do [ -e "$work/shot.done" ] && break; sleep 0.1; done
  mv "$work/shot.png" "$f"
  echo "$f"
}

keys -M ctrl n -m ctrl -s 600 -k Return          # add the project (field prefilled with the cwd)
sleep 1
keys -k Return -s 400 hello -k Return             # first prompt in the "New thread" window
sleep 6
shot card                                         # the Write request waits on the permission card
keys y                                            # allow once
sleep 3
shot allowed
keys f -s 600 second -k Return                    # fork from the reply, prompt in the new window
sleep 6
keys y
sleep 3
shot forked                                       # two windows joined by the branch line
kill "$daemon_pid"; wait "$daemon_pid" 2>/dev/null || true
sleep 1
shot offline                                      # rail shows the daemon offline
start_daemon
sleep 4
shot recovered                                    # reconnected: the tree reloads from SQLite
