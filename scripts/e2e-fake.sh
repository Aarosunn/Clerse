#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota):
#   add project -> prompt -> permission card -> y -> b -> second prompt in a new window
#   -> kill and restart the daemon -> the tree comes back -> o opens a View of the reply's
#   tool row -> a prompt whose turn builds a plan from the task tools (plan card) -> B asks a
#   btw -> btw -> branch -> chat close / reopen (the final state).
# Mouse-only actions (a chat's x, the btw's "Turn into branch") have no pointer here: their
# daemon calls go over the socket and the shots show the UI following the events; the clicks
# themselves are covered by the gpui tests in crates/clerse-ui/src/app/workbench/tests/windows.rs
# (the x) and crates/clerse-ui/src/popups/radial.rs (Turn into branch).
# Everything runs headless in a private sway with a private socket and data dir (the user's
# daemon on the default socket is never touched). Each step is verified against the daemon
# (node.list / events.subscribe over the socket) and the fake claude's stdin log; any failed
# check exits 1 with a message. Prints the screenshot paths.
# Usage: scripts/e2e-fake.sh [out-dir]   (runs `cargo build` first, under an 8 GB compile cap)
# Env: E2E_SCALE (1), FAKE_CLAUDE_DELAY_MS (40).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "${1:-$root/target/e2e}")
scale=${E2E_SCALE:-1}
# The binaries under test are always the current code (`cargo test` does not build the app).
# Compiling is not running: it gets its own scope (outside any run cap the caller put this
# script under) with the compile cap of docs/plans/port-run.md, Watchdogs (8 GB, -j 8).
systemd-run --user --scope -q -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo build --manifest-path "$root/Cargo.toml" -q -j 8 -p clerse-ui -p clerse-daemon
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
keys -k Return -s 400 hello -k Return             # first prompt in the "New chat" window
until_ok 10 nodes_ok 'any(.[]; .role == "user" and .content.text == "hello") and any(.[]; .role == "assistant")' ||
  fail "first prompt: no user node \"hello\" with a reply; nodes: $(nodes)"
until_ok 15 pending_is 1 || fail "no pending permission request after the first prompt"
sleep 1
shot card                                         # the Write request waits on the permission card
keys y                                            # allow once
until_ok 10 pending_is 0 || fail "request still pending after y"
[ "$(allows)" = 1 ] || fail "claude did not receive an allow (allows: $(allows))"
sleep 2
shot allowed                                      # card gone, turn done; the replayed deny.ndjson still reads "denied"
keys b -s 600 second -k Return                    # branch from the reply, prompt in the new window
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
# The restarted daemon replays the task-tool fixtures (plan card, btw ticking).
export FAKE_CLAUDE_FIXTURE=$root/fixtures/claude/plan_tasks.ndjson
export FAKE_CLAUDE_ASIDE_FIXTURE=$root/fixtures/claude/btw_tasks.ndjson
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

views_are() { [ "$(q view.list '{"project_id":1}' | jq length)" = "$1" ]; }
keys o                                            # the cursor's reply: its Write row opens a View
until_ok 5 views_are 1 || fail "o: no View from the tool row; views: $(q view.list '{"project_id":1}')"
sleep 1
shot view

last_reply() { q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id'; }
plan_has() { [ "$(q plan.get "{\"node_id\":$(last_reply)}" | jq length)" = "$1" ]; }
keys -k Return -s 400 plan -k Return              # a turn that makes its plan with TaskCreate / TaskUpdate
until_ok 15 plan_has 3 || fail "no 3-task plan from the task tools; plan: $(q plan.get "{\"node_id\":$(last_reply)}")"
until_ok 15 nodes_ok '[.[] | select(.role == "assistant")] | last | .status == "done"' || fail "plan turn did not finish"
sleep 2
# The checks above are daemon-side (the plan exists). That its card shows on screen is gated by
# the gpui tests in crates/clerse-ui/src/app/workbench/tests: stream.rs (the window follows the
# reply) and items.rs (the card under a long reply is drawn); this shot is for a human look.
shot plan                                         # the plan turn's reply with its plan card

asides_done() { q aside.list '{"project_id":1}' | jq -e 'length == 1 and .[0].status == "done"' >/dev/null; }
keys -k Escape -s 300 B -s 600 why -k Return     # B: the btw panel; ask on the side
until_ok 15 asides_done || fail "btw: no finished aside; asides: $(q aside.list '{"project_id":1}')"
sleep 1
shot btw
aside=$(q aside.list '{"project_id":1}' | jq '.[0].id')
count=$(q node.list '{"project_id":1}' | jq length)
q aside.branch "{\"aside_id\":$aside}" | jq -e '.branch_node_id != null' >/dev/null || fail "aside.branch gave no branch"
until_ok 5 nodes_ok "length > $count" || fail "btw -> branch: no new nodes"
sleep 2
shot btw-branch                                   # its branch window opens right of the chat, with its own plan card

chat=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)][0].id')
q chat.canvas "{\"node_id\":$chat,\"off_canvas\":true}" | jq -e '.content.off_canvas == true' >/dev/null ||
  fail "chat.canvas did not close the chat"
sleep 2
shot closed                                       # the chat left the canvas
q chat.canvas "{\"node_id\":$chat,\"off_canvas\":false}" >/dev/null
nodes_ok "[.[] | select(.id == $chat)][0].content.off_canvas | not" || fail "chat did not reopen"
sleep 2
shot reopened                                     # the final state: back in its row with its branches
# No zoomed-out overview after it: under headless sway a camera glide (the zoom keys) lands
# seconds late and unevenly (seen: 89% or 80% two seconds after two steps from 90%).
q node.list '{"project_id":1}' | jq -c '.[] | {id, parent_id, role, status, text: .content.text[0:60], tools: [.content.tools[]? | .name], off: .content.off_canvas}' > "$out/nodes.ndjson"
echo "e2e-fake.sh: all checks passed" >&2
