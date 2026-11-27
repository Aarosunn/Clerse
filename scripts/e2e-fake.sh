#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota):
#   add project -> prompt -> permission card -> y -> f -> second prompt in a new window
#   -> kill and restart the daemon -> the tree comes back.
# Everything runs headless in a private sway with a private socket and data dir (the user's
# daemon on the default socket is never touched). Each step is verified against the daemon
# (node.list / events.subscribe over the socket) and the fake claude's stdin log; any failed
# check exits 1 with a message. Prints the screenshot paths.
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
export FAKE_CLAUDE_LOG=$work/fake.log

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

# keys <wtype args>: type into the UI. Each wtype run brings a new virtual keyboard and keymap,
# and the first key or two after it are dropped while the client switches keymaps (seen in the
# UI log: the Shift and the next key never arrive), so two bare Shifts go first.
keys() {
  rm -f "$work/keys.done"
  swaymsg -q exec "wtype -d 30 -k Shift_L -s 300 -k Shift_L -s 300 $* && touch $work/keys.done"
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

# q <method> <params-json>: one request on a fresh connection; prints its result.
q() {
  printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1) | .result' | head -1
}
fail() { echo "e2e-fake.sh: FAIL: $*" >&2; shot failed >&2; exit 1; }
# nodes_ok <jq filter over node.list of project 1 that must yield true>
nodes_ok() { q node.list '{"project_id":1}' | jq -e "$1" >/dev/null; }
nodes() { q node.list '{"project_id":1}' | jq -c '[.[] | {id, parent_id, role, text: .content.text[0:30]}]'; }
# Checks are functions so until_ok re-runs the query each try.
pending_is() { [ "$(q events.subscribe '{"project_id":1}' | jq 'length')" = "$1" ]; }
projects_are() { [ "$(q project.list '{}' | jq length)" = "$1" ]; }
node_count_is() { [ "$(q node.list '{"project_id":1}' | jq length)" = "$1" ]; }
allows() { grep -c '"behavior":"allow"' "$FAKE_CLAUDE_LOG" 2>/dev/null || true; }
# until_ok <seconds> <command...>: retry a check until it passes or time runs out.
until_ok() {
  local t=$1; shift
  for _ in $(seq $((t * 2))); do "$@" 2>/dev/null && return 0; sleep 0.5; done
  "$@"
}

keys -M ctrl n -m ctrl -s 600 -k Return          # add the project (field prefilled with the cwd)
until_ok 5 projects_are 1 || fail "project was not added"
keys -k Return -s 400 hello -k Return             # first prompt in the "New thread" window
until_ok 10 nodes_ok 'any(.[]; .role == "user" and .content.text == "hello") and any(.[]; .role == "assistant")' ||
  fail "first prompt: no user node \"hello\" with a reply; nodes: $(nodes)"
until_ok 15 pending_is 1 || fail "no pending permission request after the first prompt"
sleep 1
shot card                                         # the Write request waits on the permission card
keys y                                            # allow once
until_ok 10 pending_is 0 || fail "request still pending after y"
[ "$(allows)" = 1 ] || fail "claude did not receive an allow (allows: $(allows))"
sleep 2
shot allowed
keys f -s 600 second -k Return                    # fork from the reply, prompt in the new window
until_ok 10 nodes_ok '. as $n | any($n[]; .role == "user" and .content.text == "second" and
     (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' ||
  fail "fork: no user node \"second\" under the assistant reply; nodes: $(nodes)"
nodes_ok '[.[] | select(.role == "user")] | length == 2' ||
  fail "expected exactly two prompts (command keys typed as text?); nodes: $(nodes)"
until_ok 15 pending_is 1 || fail "no permission request for the second prompt"
sleep 1
keys y
until_ok 10 pending_is 0 || fail "second request still pending after y"
[ "$(allows)" = 2 ] || fail "claude did not receive the second allow (allows: $(allows))"
sleep 2
shot forked                                       # two windows joined by the branch line
before=$(q node.list '{"project_id":1}' | jq length)
kill "$daemon_pid"; wait "$daemon_pid" 2>/dev/null || true
sleep 1
shot offline                                      # rail shows the daemon offline
start_daemon
until_ok 5 node_count_is "$before" ||
  fail "tree not recovered after restart"
q settings.get '{"scope":"project:1","key":"ui.fork_heads"}' | jq -e 'length == 1' >/dev/null ||
  fail "fork head not persisted"
sleep 4
shot recovered                                    # reconnected: the tree reloads from SQLite
echo "e2e-fake.sh: all checks passed" >&2
