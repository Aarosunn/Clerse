#!/usr/bin/env bash
# Smoke run of the UI against the real daemon driving the REAL `claude` (uses the user's own login
# and a little quota: 3 turns on haiku). Not a test and not run by CI; run it by hand.
#   add project -> Write request -> y -> fork + prompt -> Bash request -> n -> daemon restart.
# Headless in a private sway with a private socket and data dir. Prints the screenshot paths and
# writes the node tree to <out-dir>/nodes.ndjson.
# Usage: scripts/smoke-real.sh [out-dir]   (needs `cargo build` first)
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$root/target/debug
out=$(realpath -m "${1:-$root/target/e2e}")
scale=${E2E_SCALE:-1}
mkdir -p "$out"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data"
export CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data
unset CLERSE_CLAUDE_BIN
export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}
export FAKE_CLAUDE_LOG=$work/fake.log

daemon_pid=
start_daemon() {
  "$bin/clerse-daemon" >>"$work/daemon.log" 2>&1 &
  daemon_pid=$!
  for _ in $(seq 50); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "smoke-real.sh: daemon did not start" >&2; cat "$work/daemon.log" >&2; exit 1; }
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
[ -S "$SWAYSOCK" ] || { echo "smoke-real.sh: sway did not start" >&2; cat "$work/sway.log" >&2; exit 1; }

start_daemon
swaymsg -q exec "cd $work/project && env CLERSE_SOCKET=$CLERSE_SOCKET CLERSE_DATA_DIR=$CLERSE_DATA_DIR $bin/clerse >$work/ui.log 2>&1"
for _ in $(seq 100); do swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break; sleep 0.1; done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "smoke-real.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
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
  local f="$out/smoke-$n-$1.png"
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
fail() { echo "smoke-real.sh: FAIL: $*" >&2; shot failed >&2; exit 1; }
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

assistant_done() { nodes_ok "[.[] | select(.role == \"assistant\" and .status == \"done\")] | length == $1"; }
dump() { q node.list '{"project_id":1}' | jq -c '.[] | {id, parent_id, role, status, text: .content.text[0:160], tools: [.content.tools[]? | {name, is_error}], model: .content.model, cost: .content.cost_usd}'; }
q settings.set '{"scope":"global","key":"model","value":"haiku"}' >/dev/null
keys -M ctrl n -m ctrl -s 600 -k Return
until_ok 5 projects_are 1 || fail "project was not added"
# Turn 1: a tool that needs approval; y allows; the turn continues.
keys -k Return -s 400 "'Use the Write tool to create note.txt containing the single word hello. Then reply: done.'" -k Return
until_ok 60 pending_is 1 || fail "turn 1: no permission request; nodes: $(nodes)"
sleep 1; shot card
keys y
until_ok 10 pending_is 0 || fail "turn 1: request still pending after y"
until_ok 90 assistant_done 1 || fail "turn 1 did not complete; nodes: $(nodes)"
[ "$(cat "$work/project/note.txt" 2>/dev/null | tr -d '\n ')" = hello ] || fail "note.txt not written: $(ls "$work/project")"
sleep 2; shot allowed
# Turn 2: branch (b) from the reply; an independent branch streams its own answer.
keys b -s 600 "'Reply with exactly these two words: forked ok'" -k Return
until_ok 90 assistant_done 2 || fail "turn 2 did not complete; nodes: $(nodes)"
nodes_ok '. as $n | any($n[]; .role == "user" and (.content.text | startswith("Reply with exactly")) and (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' || fail "fork parent is not the assistant reply; nodes: $(nodes)"
sleep 2; shot forked
# Turn 3: k / j move the cursor, Enter focuses the composer, a Bash request, n denies, the turn ends.
keys k -s 200 j -s 200 -k Return -s 400 "'Run the shell command: ls -la   (use the Bash tool, then stop)'" -k Return
until_ok 60 pending_is 1 || fail "turn 3: no permission request; nodes: $(nodes)"
sleep 1; shot card2
keys n
until_ok 10 pending_is 0 || fail "turn 3: request still pending after n"
until_ok 90 nodes_ok '[.[] | select(.role == "assistant" and (.status == "done" or .status == "error"))] | length == 3' || fail "turn 3 did not end; nodes: $(nodes)"
sleep 2; shot denied
before=$(q node.list '{"project_id":1}' | jq length)
kill "$daemon_pid"; wait "$daemon_pid" 2>/dev/null || true
sleep 1; shot offline
start_daemon
until_ok 5 node_count_is "$before" || fail "tree not recovered after restart"
sleep 4; shot recovered
dump > "$out/nodes.ndjson"
echo "smoke-real.sh: all checks passed ($before nodes)" >&2
