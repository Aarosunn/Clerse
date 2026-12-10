#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota):
#   add project -> prompt -> permission card -> y -> the mode pill cycles -> `/` opens the
#   composer's list, /plan runs and runs again -> b -> second prompt in a new window (saved
#   at the chat's bottom-right corner)
#   -> kill and restart the daemon -> the tree comes back -> o opens a View of the reply's
#   tool row -> the pointer drags the View by its head (its spot is saved), then nudges it (the
#   spot moves by the pointer's move) -> a prompt whose turn builds a plan from the task tools
#   (plan card) -> B asks a btw -> btw -> branch -> chat close / reopen -> the pointer resizes
#   the branch by its corner handle (its size is saved), nudges it, then double-clicks the handle
#   (the default size comes back where it stands) -> the pointer drags the branch by its head
#   (its new spot is saved as one undo step) -> u puts it back -> the pointer pans the canvas and
#   drags the chat by its head (its branches and View move with it, all saved in one undo step),
#   nudges it -> u, u put the whole section back -> a second chat dropped onto the first pushes
#   it, u undoes -> the Section button hides and shows the frames -> chat 2's arrows expand it
#   to full screen and its arrows again put it back -> in chat 2 a message, /clear (the window epoch moves, the
#   divider shows), another message starts a fresh session without --resume -> `@` + letters of a
#   project file lists it, Enter picks it, the message is stored with its @path -> the composer's `+`
#   menu makes a note View -> Tidy tiles it beside chat 2, u puts it back -> the pointer on chat 2's
#   last message retries it (a new attempt, the pill 2/2, no new window), the pill's ‹ shows the
#   first attempt again (the final state).
# The pointer is a virtual device on the headless seat (scripts/lib/drive.sh, as in shot.sh);
# its coordinates are the View's spot in the `view` shot. Two other mouse-only actions (a chat's
# x, the btw's "Turn into branch") still make their daemon calls over the socket and the shots
# show the UI following the events; those clicks are covered by the gpui tests in
# crates/clerse-ui/src/app/workbench/tests/windows.rs (the x) and crates/clerse-ui/src/popups/radial.rs
# (Turn into branch).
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
# Binaries come from cargo's target dir (a worktree lane sets CARGO_TARGET_DIR); E2E_JOBS lowers -j for it.
bin_dir=${CARGO_TARGET_DIR:-$root/target}/debug
jobs=${E2E_JOBS:-8}
# The binaries under test are always the current code (`cargo test` does not build the app).
# Compiling is not running: it gets its own scope (outside any run cap the caller put this
# script under) with the compile cap of docs/plans/port-run.md, Watchdogs (8 GB, -j 8).
systemd-run --user --scope -q -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo build --manifest-path "$root/Cargo.toml" -q -j "$jobs" -p clerse-ui -p clerse-daemon
for b in clerse clerse-daemon clerse-fake-claude; do
  [ -x "$bin_dir/$b" ] || { echo "e2e-fake.sh: $bin_dir/$b not built (cargo build)" >&2; exit 1; }
done
mkdir -p "$out"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data" "$work/transcripts"
export CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data
# `/clear` and the transcript sweep act under this root, never the owner's Claude projects.
export CLERSE_TRANSCRIPTS_DIR=$work/transcripts
export CLERSE_CLAUDE_BIN=$bin_dir/clerse-fake-claude
export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}
export FAKE_CLAUDE_LOG=$work/fake.log

daemon_pid=
start_daemon() {
  "$bin_dir/clerse-daemon" >>"$work/daemon.log" 2>&1 &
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
source "$root/scripts/lib/drive.sh" # capture, keys, the pointer verbs (shared with shot.sh)
drive_init "$work"

start_daemon
swaymsg -q exec "cd $work/project && env CLERSE_SOCKET=$CLERSE_SOCKET CLERSE_DATA_DIR=$CLERSE_DATA_DIR CLERSE_TRANSCRIPTS_DIR=$CLERSE_TRANSCRIPTS_DIR $bin_dir/clerse >$work/ui.log 2>&1"
for _ in $(seq 100); do swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break; sleep 0.1; done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "e2e-fake.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
# The launch splash plays (5.6 s), holds 0.5 s and fades (0.47 s); a key while it shows only skips
# it (artifact `wsplash`). Skip it once it takes keys (after its first 50 ms), then wait out the
# fade, rather than sleeping past it (a slow frame there turned the first real key into the skip).
sleep 0.5
keys -k space
sleep 1

n=0
shot() {
  n=$((n + 1))
  local f="$out/e2e-$n-$1.png"
  capture "$f"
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
# The mode pill in the chat's head (C23u, ADR 0013): clicks cycle ask -> auto -> plan -> bypass and the
# daemon stores each (chat.get_mode); the pill shows the stored mode. A branch starts in ask.
chat0=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)][0].id')
mode_of() { q chat.get_mode "{\"node_id\":$1}" | jq -r .mode; }
mode_is() { [ "$(mode_of "$1")" = "$2" ]; }
[ "$(mode_of "$chat0")" = ask ] || fail "mode pill: a new chat did not start in ask: $(mode_of "$chat0")"
pointer_start
for m in auto plan bypass; do
  pointer_click 1125 148                          # the pill, left of the head's controls in the allowed shot
  until_ok 5 mode_is "$chat0" "$m" || fail "mode pill: the click did not store $m (pill at 1125,148?): $(mode_of "$chat0")"
  sleep 0.6                                       # the pill cycles from the mode the UI holds: let the answer/event reach it
done
pointer_hover 4 500
sleep 1
shot mode-bypass                                  # the brick pill: approvals off
pointer_click 1125 148                            # bypass -> ask: the later steps run in ask again
until_ok 5 mode_is "$chat0" ask || fail "mode pill: a fourth click did not come back to ask: $(mode_of "$chat0")"
pointer_hover 4 500
# The composer's `/` list (C20b): `/` opens it over the chat's composer; `/pl` + Enter runs the
# lit /plan (chat.set_mode, nothing sent as a turn); typing /plan again puts the chat back in ask.
keys -k Return -s 400 /
sleep 1
shot slash                                        # the / list over the chat's composer, /clear first
keys pl -s 300 -k Return
until_ok 5 mode_is "$chat0" plan || fail "slash: /pl + Enter did not store plan: $(mode_of "$chat0")"
keys / -s 300 plan -s 300 -k Return
until_ok 5 mode_is "$chat0" ask || fail "slash: /plan + Enter did not come back to ask: $(mode_of "$chat0")"
keys -k Escape -s 300
nodes_ok '[.[] | select(.role == "user")] | length == 1' ||
  fail "slash: a / command went out as a turn; nodes: $(nodes)"
# C17: the right hover radial. The pointer rests 90 ms in the zone beside the chat's right edge (x 1214, mid-height 520 in
# the slash shot; the zone is 6..34 px out at 90 %), the arc fan opens (shot), and its upper round button
# (New branch, 74 px out at -42 degrees: 50 px right, 45 px up) opens the branch draft on the reply, as `b` does;
# the node exists once its prompt is sent, which the fork check below reads from node.list.
# This replaces the `b` key here; the key is covered by the model's key tests.
# Fork isolation (ADR 0013, R-B3): the branch below is made from a Bypass parent and must still start in
# ask and prompt. The pill clicks above already cover the UI path; the socket sets it here.
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"bypass\"}" >/dev/null
until_ok 5 mode_is "$chat0" bypass || fail "fork isolation: could not put the chat in bypass: $(mode_of "$chat0")"
sleep 0.6                                         # let the mode event reach the UI before branching
pointer_hover 422 520                             # the left zone first: btw history + Views (no btws or Views yet, so no counts)
sleep 1
shot fan-left                                     # the bump and the two round buttons left of the chat
pointer_hover 1232 520
sleep 1
shot fan-right                                    # the bump and the two round buttons right of the chat
pointer_click 1264 475
sleep 0.8                                         # the new branch is a draft window until its prompt is sent
keys second -k Return                             # the prompt goes in the new window; the fork check below reads node.list
until_ok 10 nodes_ok '. as $n | any($n[]; .role == "user" and .content.text == "second" and
     (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' ||
  fail "fork: no user node \"second\" under the assistant reply; nodes: $(nodes)"
nodes_ok '[.[] | select(.role == "user")] | length == 2' ||
  fail "expected exactly two prompts (command keys typed as text?); nodes: $(nodes)"
until_ok 15 pending_is 1 || fail "no permission request for the second prompt"
branch0=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text == "second")][0].id')
[ "$(mode_of "$branch0")" = ask ] || fail "fork isolation: a branch of a bypass chat did not start in ask: $(mode_of "$branch0")"
mode_is "$chat0" bypass || fail "fork isolation: branching changed the parent's mode: $(mode_of "$chat0")"
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"ask\"}" >/dev/null   # the later steps run in ask again
until_ok 5 mode_is "$chat0" ask || fail "fork isolation: the chat did not come back to ask: $(mode_of "$chat0")"
# C13: the new branch opens at its parent's bottom-right corner, 24 px clear, and that spot is
# saved as soon as it shows (canvas.set, size 0 = derived). The chat is the first row's, at
# layout (382, 124), a new chat's size on this output: 860 x 871.11 (see the size reset below).
branch_at_corner() {
  q canvas.get '{"project_id":1}' | jq -e --argjson b "$branch0" '[.windows[] | select(.kind == "branch" and .id == $b)][0]
    | . != null and .x == 382 + 860 + 24 and ((.y - (124 + (964 / 0.9 - 200) + 24)) | fabs) < 0.01 and .w == 0 and .h == 0' >/dev/null
}
until_ok 5 branch_at_corner ||
  fail "branch placement: the new branch was not saved at the chat's bottom-right corner + 24; layout: $(q canvas.get '{"project_id":1}')"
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

# Drag the View by its head with the pointer (scripts/lib/drive.sh): shot half-way with the
# button held, then dropped; the drop saves the View's spot in the canvas layout (canvas.set).
# Then a measured nudge from where the head was dropped: the saved spot must move by exactly the
# pointer's move over the zoom. The press point is fixed px from the view shot: before its first
# drag a View has no placement in canvas.get (the UI derives its spot) and the saved camera lags
# the screen by up to a second, so the daemon cannot say where the head is drawn.
view_id=$(q view.list '{"project_id":1}' | jq '.[0].id')
view_at() { q canvas.get '{"project_id":1}' | jq -c --argjson v "$view_id" '[.windows[] | select(.kind == "view" and .id == $v) | {x, y}][0]'; }
view_spot=$(view_at)
view_moved() { [ "$(view_at)" != null ] && [ "$(view_at)" != "$view_spot" ]; }
# view_moved_by DX DY: the saved spot is $view_spot moved by DX DY screen px (1 px slack), at the
# camera's zoom.
view_moved_by() {
  q canvas.get '{"project_id":1}' | jq -e --argjson v "$view_id" --argjson from "$view_spot" \
    --argjson dx "$1" --argjson dy "$2" '.camera.zoom as $z
      | [.windows[] | select(.kind == "view" and .id == $v)][0]
      | ((.x - $from.x) * $z - $dx | fabs) <= 1 and ((.y - $from.y) * $z - $dy | fabs) <= 1' >/dev/null
}
park() { pointer_move 4 500; }                    # the page margin left of the rail: nothing hovers there
pointer_start
pointer_hover 965 98                              # the View's head, top right in the view shot
pointer_down
pointer_glide 915 248
sleep 0.5
shot view-held                                    # half-way: the View follows the held pointer
pointer_glide 865 398
pointer_up
park
until_ok 5 view_moved ||
  fail "drag: the View's spot was not saved (head no longer at 965,98, or the pointer not bound yet?); layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot view-dropped                                 # 100 px left, 300 px down from the view shot
view_spot=$(view_at)
pointer_drag 865 398 965 248                      # the nudge: +100, -150 px
park
until_ok 5 view_moved_by 100 -150 ||
  fail "nudge: the View's spot did not move by (+100, -150) px at the zoom; was $view_spot, layout: $(q canvas.get '{"project_id":1}')"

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
shot reopened                                     # back in its row with its branches

# Resize the branch "second" (a branch is a chat: the same handles) by its bottom-right corner
# handle, as the View drag above: a drag at fixed px from the reopened shot saves the branch's
# placement with its new size (canvas.set w / h), then a measured nudge of the corner from
# where it was dropped must change the saved size by exactly the pointer's move over the zoom.
# The minimap covers the corner in that shot, so `m` hides it first.
# A new branch's spot is saved when it opens (C13), with no size: the resize is what saves one.
branches_sized() { q canvas.get '{"project_id":1}' | jq '[.windows[] | select(.kind == "branch" and (.w > 0 or .h > 0))] | length'; }
[ "$(branches_sized)" = 0 ] || fail "resize: a branch had a saved size before its resize; layout: $(q canvas.get '{"project_id":1}')"
branch_size() { q canvas.get '{"project_id":1}' | jq -c '[.windows[] | select(.kind == "branch") | {w, h}][0]'; }
# branch_sized_by DX DY: the saved size is $branch_from grown by DX DY screen px (1 px slack),
# at the camera's zoom.
branch_sized_by() {
  q canvas.get '{"project_id":1}' | jq -e --argjson from "$branch_from" --argjson dx "$1" --argjson dy "$2" \
    '.camera.zoom as $z | [.windows[] | select(.kind == "branch")][0]
      | ((.w - $from.w) * $z - $dx | fabs) <= 1 and ((.h - $from.h) * $z - $dy | fabs) <= 1' >/dev/null
}
keys -k Escape -s 300 m
sleep 1
pointer_hover 1562 864                            # the branch's corner handle (its edges: x 1564, y 866)
pointer_down
pointer_glide 1512 834
sleep 0.5
shot resize-held                                  # half-way: the branch follows the held corner
pointer_glide 1462 804
pointer_up
park
branch_sized() { q canvas.get '{"project_id":1}' | jq -e '[.windows[] | select(.kind == "branch" and .w > 0 and .h > 0)] | length == 1' >/dev/null; }
until_ok 5 branch_sized ||
  fail "resize: the branch's size was not saved (corner no longer at 1562,864?); layout: $(q canvas.get '{"project_id":1}')"
branch_from=$(branch_size)
pointer_drag 1462 804 1522 844                    # the nudge: +60, +40 px
park
until_ok 5 branch_sized_by 60 40 ||
  fail "resize nudge: the saved size did not grow by (+60, +40) px at the zoom; was $branch_from, layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot resized                                      # the branch 40 / 20 screen px narrower / shorter

# Double-click the same corner handle (where the nudge left it): the branch takes a new chat's
# size again where it stands, saved once. The default for this 1600 x 1000 output
# (layout::default_chat_size of the canvas less the rail 72 and frames 18, at the home zoom
# 0.9): w = min(860, 1510 / 0.9 - 140) = 860, h = min(900, 964 / 0.9 - 200) = 871.11.
branch_at() { q canvas.get '{"project_id":1}' | jq -c '[.windows[] | select(.kind == "branch") | {x, y}][0]'; }
branch_spot=$(branch_at)
branch_reset() {
  q canvas.get '{"project_id":1}' | jq -e --argjson at "$branch_spot" '[.windows[] | select(.kind == "branch")][0]
    | {x, y} == $at and .w == 860 and ((.h - (964 / 0.9 - 200)) | fabs) < 0.001' >/dev/null
}
pointer_dblclick 1522 844
park
until_ok 5 branch_reset ||
  fail "reset: the branch did not take the default size 860 x 871.11 at $branch_spot; layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot size-reset                                   # the branch at a new chat's size

# Drag the branch "second" by its head (a branch is a chat window: the same head drag, C8),
# pressed on the free head between its tab and its controls at fixed px from the size-reset
# shot: the saved spot (canvas.set x / y; the resize gave it a placement) must move by exactly
# the pointer's move over the zoom (1 px slack), its size unchanged. The drop is one undo
# step: `u` puts the spot back exactly.
branch_rect() { q canvas.get '{"project_id":1}' | jq -c '[.windows[] | select(.kind == "branch") | {x, y, w, h}][0]'; }
branch_from=$(branch_rect)
# branch_moved_by DX DY: the saved spot is $branch_from moved by DX DY screen px (1 px slack),
# at the camera's zoom, with the same size.
branch_moved_by() {
  q canvas.get '{"project_id":1}' | jq -e --argjson from "$branch_from" --argjson dx "$1" --argjson dy "$2" \
    '.camera.zoom as $z | [.windows[] | select(.kind == "branch")][0]
      | ((.x - $from.x) * $z - $dx | fabs) <= 1 and ((.y - $from.y) * $z - $dy | fabs) <= 1
        and .w == $from.w and .h == $from.h' >/dev/null
}
branch_back() { [ "$(branch_rect)" = "$branch_from" ]; }
pointer_hover 1200 104                            # the branch's head, right of its "second" tab
pointer_down
pointer_glide 1150 179
sleep 0.5
shot head-held                                    # half-way: the branch follows the held head
pointer_glide 1100 254
pointer_up
park
until_ok 5 branch_moved_by -100 150 ||
  fail "head drag: the branch's spot did not move by (-100, +150) px at the zoom (head no longer at 1200,104?); was $branch_from, layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot head-dropped                                 # 100 px left, 150 px down from size-reset
keys -k Escape -s 300 u
until_ok 5 branch_back ||
  fail "head drag undo: u did not put the branch back at $branch_from; layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot head-undone                                  # the branch back where it was

# Drag the chat by its head (C9): its whole section rides along (artifact `moveOwned`): both
# branches and the View move by the chat's delta and the release saves them all in one
# canvas.set, one undo step "move chat". The chat's head is above the screen here, so a left
# drag on the empty canvas first pans it into view (+300, +850 px). The first drag gives the chat
# and the btw's branch (derived spots until now) placements and must move the saved spots of the
# branch "second" and the View by the pointer's move over the zoom; then a measured nudge of the
# chat's head from where it was dropped must move every saved window of the section (the chat,
# both branches, the View) by exactly the nudge (1 px slack), sizes unchanged. `u` takes the
# nudge back whole, a second `u` the first drag (the chat and the btw's branch derived again).
layout_now() { q canvas.get '{"project_id":1}' | jq -c '.windows | sort_by(.kind, .id)'; }
# moved_by FROM DX DY: every window placed in FROM (a layout_now) is placed DX DY screen px from
# there now (1 px slack, at the camera's zoom), with its size.
moved_by() {
  q canvas.get '{"project_id":1}' | jq -e --argjson from "$1" --argjson dx "$2" --argjson dy "$3" \
    '.camera.zoom as $z | .windows as $now | $from | length > 0 and all(. as $b
      | [$now[] | select(.kind == $b.kind and .id == $b.id)][0]
      | . != null and .w == $b.w and .h == $b.h
        and ((.x - $b.x) * $z - $dx | fabs) <= 1 and ((.y - $b.y) * $z - $dy | fabs) <= 1)' >/dev/null
}
section_placed() { [ "$(layout_now | jq '[.[] | select(.kind == "chat" or .kind == "branch")] | length')" = 3 ]; }
layout_is() { [ "$(layout_now)" = "$1" ]; }
section_from=$(layout_now)
pointer_drag 300 100 600 950                      # pan: the chat comes down into view
park
sleep 1
shot section-panned                               # the chat's head on screen
pointer_hover 500 140                             # the chat's head (its tab row)
pointer_down
pointer_glide 550 200
sleep 0.5
shot section-held                                 # half-way: the chat, its branches and View move as one
pointer_glide 600 260
pointer_up
park
until_ok 5 section_placed ||
  fail "section drag: the chat and its branches were not all saved (head no longer at 500,140?); layout: $(layout_now)"
moved_by "$section_from" 100 120 ||
  fail "section drag: the branch and View did not move by the chat's (+100, +120) px; was $section_from, layout: $(layout_now)"
sleep 1
shot section-dropped                              # the section 100 px right, 120 px down
section_moved=$(layout_now)
pointer_drag 600 260 540 310                      # the nudge: -60, +50 px
park
until_ok 5 moved_by "$section_moved" -60 50 ||
  fail "section nudge: the chat, its branches and View did not all move by (-60, +50) px; was $section_moved, layout: $(layout_now)"
keys -k Escape -s 300 u
until_ok 5 layout_is "$section_moved" ||
  fail "section undo: u did not put the whole section back before the nudge; layout: $(layout_now)"
keys -s 300 u
until_ok 5 layout_is "$section_from" ||
  fail "section undo: a second u did not put the section back where it was; layout: $(layout_now)"
sleep 1
shot section-undone                               # the final state: the section back where it was

# Drop a second chat onto the first (C10): overlap push-down with mover precedence (`canvas::relax`).
# Create a second root chat via the rail's Add menu (`+` -> Chat): it derives 107 canvas px below
# chat 1's bottommost branch (`ROW_PAD_BOTTOM 35 + SECTION_GAP 52 + ROW_PAD_TOP 20`) and `Follow`
# centres the camera on it. Pan down +200 screen px so chat 2's head sits clear of the top edge
# (no keep_reachable clamp), then drag chat 2's head (+800, -60) screen px onto chat 1's bottom
# branch (the btw's branch, at the corner of the branch "second", C13), so pushing up
# (60 / z - 27 = 39.7 canvas px) is shorter than pushing right (382 + 800 / z + 860 + 80 - 2150
# = 60.9):
# - chat 2 (the mover) stays where dropped;
# - chat 1's whole section (chat 1, both branches, and its View) is pushed UP clear of chat 2 by
#   exactly `60 / z - 107 + 80 = 60 / z - 27` canvas px (1 px slack), saved in the same
#   `canvas.set` and one undo step "move chat";
# - one `u` puts both chats back (chat 2 derived again, chat 1's saved windows back at push_from).
root_count_is() { [ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)] | length')" = "$1" ]; }
push_from=$(layout_now)
chat2_id=$(q branch.create '{"project_id":1}' | jq '.id')
until_ok 5 root_count_is 2 ||
  fail "push: branch.create did not create a second root chat; nodes: $(nodes)"
sleep 0.5
pointer_click 820 42                              # crumb chat title opens chat switcher
sleep 0.3
keys -k Down -s 150 -k Return                     # select chat 2; Follow centres the camera on it
sleep 1.5                                         # camera glide settles on chat 2
pointer_drag 200 200 200 400                      # pan down 200 px so chat 2's head row is at ~750,348
park
sleep 1.2                                         # let camera save settle
shot push-before                                  # chat 2 below chat 1's bottom branch
# Every window of chat 1 before the drop: the saved ones (branch "second", the View) as push_from
# has them; the derived ones (chat 1 itself and the btw's branch, back to derived since the C9
# undo) where section_moved had them less the C9 drag's delta, measured on a window saved in both
# (a carry moves every window by the same delta). Adding chat 2 in the row below does not move
# chat 1's row, so these are its drawn spots now.
pre_drop=$(jq -cn --argjson from "$push_from" --argjson moved "$section_moved" '
  ($from | map({key: "\(.kind)/\(.id)", value: .}) | from_entries) as $f
  | [$moved[] | select($f["\(.kind)/\(.id)"] != null)][0] as $s
  | $f["\($s.kind)/\($s.id)"] as $s0
  | [$moved[] | $f["\(.kind)/\(.id)"] // (.x -= $s.x - $s0.x | .y -= $s.y - $s0.y)]')
[ "$(jq length <<<"$pre_drop")" = 4 ] ||
  fail "push: chat 1 should have 4 windows (chat, 2 branches, View) before the drop; got $pre_drop"
# pushed_ok FROM CHAT2 DY: chat 2 is placed, and every window in FROM (all of chat 1's, the
# derived ones too) is saved moved up by (-DY/z - 107 + 80) = (-DY/z - 27) canvas px (1 px slack;
# chat 2 derives 107 px below the btw branch, chat 1's bottommost window), sizes unchanged.
pushed_ok() {
  q canvas.get '{"project_id":1}' | jq -e --argjson from "$1" --argjson c2 "$2" --argjson dy "$3" \
    '.camera.zoom as $z | .windows as $now | ((-$dy / $z) - 27) as $push
      | ([$now[] | select(.kind == "chat" and .id == $c2)] | length == 1)
      and ([$now[] | select(.kind == "chat")] | length == 2)
      and ($from | length > 0 and all(. as $b
          | [$now[] | select(.kind == $b.kind and .id == $b.id)][0]
          | . != null and .w == $b.w and .h == $b.h
            and ((.x - $b.x) | fabs) <= 1
            and ((.y - ($b.y - $push)) | fabs) <= 1))' >/dev/null
}
pointer_hover 750 348                             # chat 2's free head row
pointer_down
pointer_glide 1550 288                            # +800, -60 screen px onto chat 1's btw branch
pointer_up
park
until_ok 5 pushed_ok "$pre_drop" "$chat2_id" -60 ||
  fail "push: dropping chat 2 onto chat 1 did not push all of chat 1's section by -(60/z - 27) px; was $pre_drop, layout: $(layout_now)"
# Where chat 2 is derived (the Tidy step at the end needs it): its spot saved by the drop less the
# pointer's move over the zoom.
chat2_home=$(q canvas.get '{"project_id":1}' | jq -c --argjson c "$chat2_id" '.camera.zoom as $z
  | [.windows[] | select(.kind == "chat" and .id == $c)][0] | {x: (.x - 800 / $z), y: (.y + 60 / $z)}')
sleep 1
shot push-after                                   # chat 2 stayed put, chat 1's section pushed up clear
keys -k Escape -s 300 u
until_ok 5 layout_is "$push_from" ||
  fail "push undo: u did not restore both chats to $push_from; layout: $(layout_now)"
sleep 1
shot push-undone                                  # both chats back where they were
# The bottom bar's Section button (C11) hides the chats' section frames and a second click shows them
# again. UI-only: neither click may send a `canvas.set`, so the saved layout stays what push-undone
# left. The frames are pixels only, so the shots are compared: the click changes the canvas, the second
# click restores it exactly (the pointer rests on the button for all three captures, so its hover is
# the same in each).
pointer_hover 705 954                             # the Section button, inside the bottom bar
sleep 0.5
capture "$work/sec-shown.png"
pointer_click 705 954
sleep 0.8
shot sections-hidden                              # the frames gone, windows and lines as they were
capture "$work/sec-hidden.png"
[ "$(sha256sum <"$work/sec-hidden.png")" != "$(sha256sum <"$work/sec-shown.png")" ] ||
  fail "section toggle: the click on the Section button did not change the canvas (button not at 705,954?)"
pointer_click 705 954
sleep 0.8
capture "$work/sec-back.png"
[ "$(sha256sum <"$work/sec-back.png")" = "$(sha256sum <"$work/sec-shown.png")" ] ||
  fail "section toggle: the second click did not restore the frames exactly"
until_ok 5 layout_is "$push_from" ||
  fail "section toggle: the layout changed (a click sent canvas.set?); was $push_from, layout: $(layout_now)"
# Full screen (C12): chat 2's arrows fill the canvas with it at 80% (between the crumb and the bar,
# 8 px sides) and the expanded window's arrows put it back. UI-only: no `canvas.set`, so the layout
# stays push-undone's, and once the camera's glide back has landed the canvas equals the capture
# before the first click (the pointer rests on chat 2's arrows for both captures). The expanded
# window's arrows sit 32 px left of the canvas's right edge less 8, in the middle of its head.
pointer_hover 1038 347                            # chat 2's arrows (head right, after the mode pill)
sleep 0.5
capture "$work/exp-before.png"
pointer_click 1038 347
sleep 0.5
# The 320 ms glide lands late and unevenly under headless sway (a fixed sleep 2 was not always
# enough, so the next click hit where the arrows were still moving): wait until two captures
# 0.4 s apart are the same, i.e. the camera has landed, before using the expanded window.
canvas_still() {
  capture "$work/exp-a.png"; sleep 0.4; capture "$work/exp-b.png"
  [ "$(sha256sum <"$work/exp-a.png")" = "$(sha256sum <"$work/exp-b.png")" ]
}
until_ok 10 canvas_still || fail "expand: the canvas never settled after the click on chat 2's arrows"
shot expanded                                     # chat 2 full screen; no View, no other window
capture "$work/exp-on.png"
[ "$(sha256sum <"$work/exp-on.png")" != "$(sha256sum <"$work/exp-before.png")" ] ||
  fail "expand: the click on chat 2's arrows did not change the canvas (arrows not at 1038,347?)"
pointer_click 1543 94                             # the expanded window's arrows
sleep 0.5
pointer_hover 1038 347
back_as_before() {
  capture "$work/exp-back.png"
  [ "$(sha256sum <"$work/exp-back.png")" = "$(sha256sum <"$work/exp-before.png")" ]
}
until_ok 10 back_as_before ||
  fail "expand: the second click (1543,94) did not put chat 2 and the camera back exactly"
until_ok 5 layout_is "$push_from" ||
  fail "expand: the layout changed (a click sent canvas.set?); was $push_from, layout: $(layout_now)"
# `/clear` (C21u, ADR 0015): in chat 2 (selected, back from full screen) a message, then `/clear` +
# Enter. The daemon's window epoch moves (the head's `window_session_epoch`), the divider shows
# (shot), and the next message starts a fresh session: its argv has no `--resume` and its node is
# in epoch 1. (The two sends are the only turns after the pushes: the fake log's last argv is theirs.)
chat2_epoch_is() { q node.list '{"project_id":1}' | jq -e --argjson c "$chat2_id" "[.[] | select(.id == \$c)][0].content.window_session_epoch == $1" >/dev/null; }
turn_done() { q node.list '{"project_id":1}' | jq -e --arg t "$1" '[.[] | select(.role == "user" and .content.text == $t)] | length == 1' >/dev/null &&
  [ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .status' | tr -d '"')" = done ]; }
spawns() { grep -c '^argv ' "$FAKE_CLAUDE_LOG"; }
keys -k Return -s 400 third -k Return
until_ok 15 turn_done third || fail "clear: the message before /clear did not finish; nodes: $(nodes)"
users=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')
sleep 1
keys -k Return -s 400 /clear -s 400 -k Return
until_ok 5 chat2_epoch_is 1 || fail "clear: /clear + Enter did not move chat 2's window epoch to 1; nodes: $(nodes)"
[ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')" = "$users" ] ||
  fail "clear: /clear went out as a turn; nodes: $(nodes)"
sleep 1
shot cleared                                      # chat 2: its message, then the divider "next message starts a fresh session"
spawned=$(spawns)
keys fourth -k Return
until_ok 15 turn_done fourth || fail "clear: the message after /clear did not finish; nodes: $(nodes)"
[ "$(spawns)" -gt "$spawned" ] || fail "clear: the next message did not start a new claude process (the cleared one was kept)"
grep '^argv ' "$FAKE_CLAUDE_LOG" | tail -1 | grep -qv -- '--resume' ||
  fail "clear: the first message after /clear resumed the old session: $(grep '^argv ' "$FAKE_CLAUDE_LOG" | tail -1)"
q node.list '{"project_id":1}' | jq -e '[.[] | select(.content.text == "fourth")][0].content.session_epoch == 1' >/dev/null ||
  fail "clear: the message after /clear is not in epoch 1; nodes: $(nodes)"
sleep 1
shot cleared-next                                 # the divider now reads just "cleared", the new message below it
# `@file` completion (C22u): a file in the project folder; in chat 2 `see @mention-t` lists it
# (shot, the daemon's `project.files` answered), Enter picks it (the composer reads `see
# @mention-target.txt `, nothing is sent as a turn), Enter again sends it as typed: the stored user
# message holds `@mention-target.txt` and no file was attached.
echo mention > "$work/project/mention-target.txt"
users=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')
keys -k Return -s 400 see -k space @mention-t
sleep 1.5
shot mention                                      # the file list over chat 2's composer, mention-target.txt in it
keys -k Return
sleep 1
[ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')" = "$users" ] ||
  fail "mention: picking the file sent a turn; nodes: $(nodes)"
shot mention-picked                               # the composer reads "see @mention-target.txt "
keys -k Return
sent_with_mention() { q node.list '{"project_id":1}' | jq -e '[.[] | select(.role == "user" and (.content.text | contains("see @mention-target.txt")))] | length == 1' >/dev/null; }
until_ok 15 sent_with_mention || fail "mention: no user message holding @mention-target.txt; nodes: $(nodes)"
q node.list '{"project_id":1}' | jq -e '[.[] | select(.role == "user" and (.content.text | contains("@mention-target.txt"))) | (.content.attachments // []) | length] == [0]' >/dev/null ||
  fail "mention: the file was attached to the message; nodes: $(nodes)"
last_reply_done() { [ "$(q node.list '{"project_id":1}' | jq -r '[.[] | select(.role == "assistant")] | last | .status')" = done ]; }
until_ok 15 last_reply_done || fail "mention: the reply did not finish; nodes: $(nodes)"
shot mention-sent                                 # the message in chat 2 with the @path as typed
# The composer's `+` menu (C3): ctrl-u opens it (the same menu as the `+` button; its place in
# chat 2's composer is not fixed here), the shot shows Upload a file / Add an image / New note /
# btw, and New note (two rows down, Enter) makes a note View linked to chat 2: `view.list` has a
# note tab made at chat 2's last turn and linked to chat 2's window (its head, as a View's chain
# links). The file and image rows open portal dialogs, so they are not driven here.
views_before=$(q view.list '{"project_id":1}' | jq length)
keys -M ctrl u -m ctrl
sleep 1
shot plus                                         # the + menu over chat 2's composer, four rows with their notes
keys -k j -k j -k Return
note_view_linked() { q view.list '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson b "$views_before" \
  'length == $b + 1 and (map(select(.tabs[0].kind == "note" and .linked_id == $c)) | length == 1)' >/dev/null; }
until_ok 10 note_view_linked || fail "plus: New note did not make one linked note View; views: $(q view.list '{"project_id":1}')"
q node.list '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson v "$(q view.list '{"project_id":1}' | jq '[.[] | select(.linked_id != null)][0].linked_id')" \
  '(map({(.id | tostring): .parent_id}) | add) as $p | [$v | recurse(if $p[tostring] != null then $p[tostring] else empty end)] | index($c) != null' >/dev/null ||
  fail "plus: the note View is not linked to a node of chat 2; views: $(q view.list '{"project_id":1}')"
sleep 1
shot plus-note                                    # the new note View beside chat 2, its editor holding the keys
# The chat description (C19u, ADR 0014): a click on chat 2's one-line row ("Add a description" under
# the head) opens its field, the typed word + Enter stores it as the owner's (`chat.update`, by
# owner: `described_by` "owner"); the row again, then "Let Claude write it", asks `chat.describe`:
# the fake answers the one-shot aside with the btw fixture's text and the root node reads
# `described_by` "agent" with a new text. (Pointer positions are chat 2's row and the field's button
# in the plus-note shot's layout.)
desc_of() { q node.list '{"project_id":1}' | jq -r --argjson c "$chat2_id" '[.[] | select(.id == $c)][0].content | "\(.description // "")|\(.described_by // "")"'; }
desc_is() { [ "$(desc_of)" = "$1" ]; }
described_by_claude() { case "$(desc_of)" in *"|agent") return 0 ;; *) return 1 ;; esac; }
pointer_click 430 187                             # the row: "Add a description"
sleep 0.8
shot description-field                            # the field with its bar, "Let Claude write it" at the right
keys Timeouts -k Return
until_ok 5 desc_is "Timeouts|owner" || fail "description: typing + Enter did not store the owner's text; chat 2 reads $(desc_of)"
sleep 0.8
shot description                                  # the row now reads "Timeouts"
pointer_click 430 187
sleep 0.8
# 1000,238 (was 1085,241 before C13): chat 2 is as wide as ever (774 px) but 72 px further left on
# screen since C13 (49da86d) put a branch at its parent's bottom-right corner. The camera follows
# the branch "second" (same screen spot before and after), so its parent chat, and every window
# after the section pan, sits 72 px further left: chat 2 spans 296..1070, not 368..1142 (C28).
pointer_click 1000 238                            # "Let Claude write it", right end of the field's bar
until_ok 20 described_by_claude || fail "description: Let Claude write it did not store Claude's text (button at 1000,238?); chat 2 reads $(desc_of)"
[ "$(desc_of)" != "Timeouts|agent" ] || fail "description: Claude's text is the owner's old one"
sleep 0.8
shot description-claude                           # the row reads Claude's sentence, "by Claude" after it
# The subagent strip (C24b): restart the daemon on the real subagent capture (an `Agent` spawn whose
# own lines carry `parent_tool_use_id`), send a message in chat 2, and the daemon's list for chat 2
# has one finished agent (`subagent.list`, daemon memory, so a restart empties it first). The strip
# stands above chat 2's head (shot); the UI only ever reads this list, so nothing else is sent.
export FAKE_CLAUDE_FIXTURE=$root/fixtures/claude/subagent.ndjson
export FAKE_CLAUDE_RESUMED_FIXTURE=$root/fixtures/claude/subagent.ndjson
kill "$daemon_pid"; wait "$daemon_pid" 2>/dev/null || true
start_daemon
agents_of() { q subagent.list "{\"node_id\":$chat2_id}"; }
none_listed() { [ "$(agents_of | jq length)" = 0 ]; }
until_ok 10 none_listed || fail "agents: the restarted daemon already lists subagents: $(agents_of)"
sleep 3
keys -k Return -s 400 agents -k Return
agent_done() { agents_of | jq -e 'length == 1 and .[0].status == "done" and .[0].tool_call_count > 0' >/dev/null; }
until_ok 30 agent_done || fail "agents: no finished subagent for chat 2 after the message; list: $(agents_of); nodes: $(nodes)"
sleep 2
shot agents                                       # chat 2 with its subagent strip above the head
# Tidy (C14): the bottom bar's Tidy tiles chat 2's open View (the note) beside it: one square as
# tall as the chat (floor(871.11) = 871, a new chat's size on this output), 32 px right of it, level
# with its top (`canvas::tidy::compact`), saved with its size in one canvas.set; chat 2 itself stays
# derived where it is (chat2_home, from the push step; 0.5 px slack for that step's zoom division),
# and nothing else moves (chat 1's section is 107 px above). `u` puts the layout back exactly.
tidy_from=$(layout_now)
note_id=$(q view.list '{"project_id":1}' | jq '[.[] | select(.tabs[0].kind == "note")][0].id')
tiled_ok() {
  q canvas.get '{"project_id":1}' | jq -e --argjson v "$note_id" --argjson c "$chat2_home" --argjson from "$tidy_from" \
    '.windows as $now
      | ([$now[] | select(.kind == "view" and .id == $v)][0]
        | . != null and .w == 871 and .h == 871
          and ((.x - ($c.x + 860 + 32)) | fabs) <= 0.5 and ((.y - $c.y) | fabs) <= 0.5)
      and ([$now[] | select(.kind != "view" or .id != $v)] | sort_by(.kind, .id))
        == [$from[] | select(.kind != "view" or .id != $v)]' >/dev/null
}
pointer_click 800 954                             # Tidy, right of Section in the bottom bar
park
until_ok 5 tiled_ok ||
  fail "tidy: chat 2's note View was not tiled 871 x 871 at chat 2 + (892, 0) (Tidy not at 800,954?); chat 2 at $chat2_home, was $tidy_from, layout: $(layout_now)"
# The camera then fits chat 2's section (artifact `camFit`): the box chat + 32 + tile, 16 px margins
# each side, is 1795 px wide, so the zoom is (1510 - 64) / 1795 = 0.8056 (the height allows 0.854).
# Under headless sway a glide only steps while frames come (seen: it stalled at 89% after this
# click), so the pointer moves over the canvas until the saved camera is the fit.
fitted() {
  pointer_move 300 500; sleep 0.3; park; sleep 0.3
  q canvas.get '{"project_id":1}' | jq -e '((.camera.zoom - 1446 / 1795) | fabs) < 0.001' >/dev/null
}
until_ok 10 fitted || fail "tidy: the camera did not fit chat 2's section (zoom 1446/1795); camera: $(q canvas.get '{"project_id":1}' | jq -c .camera)"
until_ok 10 canvas_still || fail "tidy: the canvas never settled after the camera's fit"
shot tidied                                       # the note View a square beside chat 2, the camera on chat 2's section
keys -k Escape -s 300 u
until_ok 5 layout_is "$tidy_from" ||
  fail "tidy undo: u did not put the layout back; was $tidy_from, layout: $(layout_now)"
# No zoomed-out overview after it: under headless sway a camera glide (the zoom keys) lands
# seconds late and unevenly (seen: 89% or 80% two seconds after two steps from 90%).
# Retry / edit attempts (C18, ADR 0016): the note View (back over chat 2's last message after the
# undo) is minimised first with its `-`, so the message shows. The pointer on that message ("agents") shows
# retry / edit / copy under it (shot); retry asks it again: the daemon stores one sibling user node
# with `resend_of` = that message and answers it. The window shows the new attempt in the old one's
# place with the pill "2/2" under the message and no window opens for the old attempt (shot); the
# pill's ‹ shows the first attempt and its answer again (shot), and sends nothing. (Pointer spots
# are the message, its retry button and the pill's ‹ in the tidied shot's camera, whose fit takes in
# chat 2's subagent strip: 13 px x 0.806 = 10.5 px lower than a fit without it.)
agents_id=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text == "agents")][0].id')
resent_once() { q node.list '{"project_id":1}' | jq -e --argjson a "$agents_id" '[.[] | select(.content.resend_of == $a)] | length == 1' >/dev/null; }
pointer_click 719 317                             # the note View's `-` (its head, over chat 2)
note_minimised() { q view.list '{"project_id":1}' | jq -e --argjson v "$note_id" '[.[] | select(.id == $v)][0].state == "minimised"' >/dev/null; }
until_ok 5 note_minimised || fail "attempts: the note View's - (719,317) did not minimise it; views: $(q view.list '{"project_id":1}')"
pointer_move 731 656                              # the "agents" message
sleep 0.8
shot retry-hover                                  # retry / edit / copy under the message
pointer_click 709 681                             # retry, the first of the three
until_ok 15 resent_once || fail "attempts: retry did not resend \"agents\" (retry at 709,681?); nodes: $(nodes)"
until_ok 30 last_reply_done || fail "attempts: the new attempt's answer did not finish; nodes: $(nodes)"
sleep 2
shot retried                                      # the same window, the pill "2/2" under "agents", no new window
count=$(q node.list '{"project_id":1}' | jq length)
pointer_click 643 681                             # the pill's ‹
sleep 1
park
sleep 0.5
shot first-attempt                                # "1/2": the first attempt's answer again
[ "$(q node.list '{"project_id":1}' | jq length)" = "$count" ] || fail "attempts: flipping sent something; nodes: $(nodes)"
q node.list '{"project_id":1}' | jq -c '.[] | {id, parent_id, role, status, text: .content.text[0:60], tools: [.content.tools[]? | .name], off: .content.off_canvas}' > "$out/nodes.ndjson"
echo "e2e-fake.sh: all checks passed" >&2
