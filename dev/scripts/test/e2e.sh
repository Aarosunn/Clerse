#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota):
#   add project -> prompt typed in the composer, Enter sends -> permission card -> y -> the mode pill
#   cycles -> `/` opens the composer's list, /plan runs and runs again -> b opens a branch draft, a
#   second prompt makes the branch a tile in the chat's section -> the pointer drags the gutter between
#   chat and branch (the saved section keeps the chat's width) -> kill and restart the daemon -> the
#   tree and the section come back -> o opens a View in the section's Views window -> the Views tab is
#   dropped on a branch's edge (one undo step) -> a prompt whose turn builds a plan from the task tools
#   (plan card) -> B asks a btw -> btw -> branch -> chat close / reopen -> the gutter between two branch
#   tiles, a branch tile's head, the chat's folder tab (flips the section) and the section's title are
#   dragged, each saved and undone by `u` -> the section's `-` folds it and again opens it -> a branch's
#   `-` docks it on its message's version switcher, `u` opens it again -> a second chat dropped onto
#   the first pushes it, u undoes -> chat 2's arrows expand it to full screen and its arrows again put
#   it back -> in chat 2 a message, /clear (the window epoch moves, the divider shows), another message
#   starts a fresh session without --resume -> `@` + letters of a project file lists it, Enter picks it,
#   the message is stored with its @path -> the composer's `+` menu makes a note View -> the description
#   row is written by the owner and by Claude -> a subagent strip -> the pointer on chat 2's last message
#   retries it (a new attempt, the pill 2/2, no new window), the pill's ‹ shows the first attempt again ->
#   a reply is hidden from its hover row -> the rail's Add drawer opens a Views window (the final state).
# The pointer is a virtual device on the headless seat (dev/scripts/lib/drive.sh, as in shot.sh);
# its coordinates are spots in the shots (the zoom is 46 % for the section steps, 80 % in full screen). Two other mouse-only actions (a chat's
# x, the btw's "Turn into branch") still make their daemon calls over the socket and the shots
# show the UI following the events; those clicks are covered by the gpui tests in
# crates/clerse-ui/src/app/workbench/tests/windows.rs (the x) and crates/clerse-ui/src/popups/radial.rs
# (Turn into branch).
# Everything runs headless in a private sway with a private socket and data dir (the user's
# daemon on the default socket is never touched). Each step is verified against the daemon
# (node.list / events.subscribe over the socket) and the fake claude's stdin log; any failed
# check exits 1 with a message. Prints the screenshot paths.
# Usage: dev/scripts/test/e2e.sh [out-dir]   (runs `cargo build` first, under an 8 GB compile cap)
# Env: E2E_SCALE (1), FAKE_CLAUDE_DELAY_MS (40).
# E2E_REAL=1 (set by dev/scripts/real/e2e.sh, which runs this under dev/scripts/lib/realrun.py: CLERSE_REAL=1, ledger
# lock and $50 check, capped claude; run directly it refuses): the same flow with the real claude (haiku).
# Steps that rest on the fake's fixed reply are adapted: the prompts say which tools to
# use (Write, so a card appears; the task tools, so a plan is made), each real turn is waited out, titles
# derived from those longer prompts are replaced by the fake run's (the pointer spots depend on them), /plan
# is typed whole, the fake's argv log check becomes a new-session-id check, and the stages whose pointer spots
# or asserted text come from fixture replies (subagent strip, retry / attempts, hide a reply) are skipped and
# named in <out>/skipped.txt. The default (E2E_REAL unset) is unchanged.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=$(realpath -m "${1:-$root/target/e2e}")
scale=${E2E_SCALE:-1}
# Binaries come from cargo's target dir (a worktree lane sets CARGO_TARGET_DIR); E2E_JOBS lowers -j for it.
bin_dir=${CARGO_TARGET_DIR:-$root/target}/debug
jobs=${E2E_JOBS:-8}
# The binaries under test are always the current code (`cargo test` does not build the app).
# Compiling is not running: it gets its own scope (outside any run cap the caller put this
# script under) with the compile cap of docs/plans/autonomous-runs.md (8 GB, -j 8).
systemd-run --user --scope -q -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo build --manifest-path "$root/Cargo.toml" -q -j "$jobs" -p clerse-ui -p clerse-daemon
for b in clerse clerse-daemon clerse-fake-claude; do
  [ -x "$bin_dir/$b" ] || { echo "e2e.sh: $bin_dir/$b not built (cargo build)" >&2; exit 1; }
done
mkdir -p "$out"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data" "$work/transcripts"
export CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data
# `/clear` and the transcript sweep act under this root, never the owner's Claude projects.
export CLERSE_TRANSCRIPTS_DIR=$work/transcripts
real=${E2E_REAL:-}
if [ -n "$real" ]; then
  [ -n "${CLERSE_REAL_CLAUDE_BIN:-}" ] || { echo "e2e.sh: E2E_REAL=1 spends quota; run dev/scripts/real/e2e.sh (it holds the ledger and the cap)" >&2; exit 1; }
  export CLERSE_CLAUDE_BIN=$CLERSE_REAL_CLAUDE_BIN
else
  export CLERSE_CLAUDE_BIN=$bin_dir/clerse-fake-claude
fi
skipped() { echo "$*" >>"$out/skipped.txt"; echo "e2e.sh: skipped with the real claude: $*" >&2; }
[ -z "$real" ] || : >"$out/skipped.txt"
p_hello=hello p_second=second p_plan=plan p_third=third p_fourth=fourth
slash_plan=pl # the real CLI lists skills that start with `pl`, above /plan (list order), so type it whole
if [ -n "$real" ]; then
  p_hello="Use the Write tool to create note.txt containing the word hello, then say done."
  p_second="Use the Write tool to create second.txt containing the word two, then say done."
  p_plan="Call TaskCreate three times for tasks a, b and c, mark each completed with TaskUpdate, then say done."
  p_third="Reply with the single word third and use no tools."
  p_fourth="Reply with the single word fourth and use no tools."
  slash_plan=plan
fi
export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}
export FAKE_CLAUDE_LOG=$work/fake.log
# The headless sway has no DRM device ("Failed to get backend DRM FD"), so the client's frames reach it
# by copy. With only the boot GPU's driver loaded (the app's default, src/app/gpu.rs) that GPU was Intel
# here and the captures came out torn (garbled rows mid-glide and in the first frames, so pixel checks
# failed); with every driver loaded, as before that default, they are clean. Override with CLERSE_GPU.
export CLERSE_GPU=${CLERSE_GPU:-any}

# Defined before start_daemon, which checks claude_bin and sets the model through it for the real claude.
q() {
  printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1) | .result' | head -1
}
# The saved zoom is the exact one; the canvas is drawn, and the pointer's moves are taken, at the nearest
# 1 % step (`quantize_zoom` in crates/clerse-ui/src/canvas/paint.rs).
# `.camera.zoom | drawn` in a jq program that starts with $jq_drawn is the zoom a move in px is divided by.
jq_drawn='def drawn: (. * 100 | round) / 100;'
daemon_pid=
start_daemon() {
  "$bin_dir/clerse-daemon" >>"$work/daemon.log" 2>&1 &
  daemon_pid=$!
  for _ in $(seq 50); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "e2e.sh: daemon did not start" >&2; cat "$work/daemon.log" >&2; exit 1; }
  [ -z "$real" ] && return 0
  # A global/claude_bin setting would run claude without the wrapper's cap.
  [ "$(q settings.get '{"scope":"global","key":"claude_bin"}')" = null ] ||
    { echo "e2e.sh: global/claude_bin is set: it would run claude without the run's cap" >&2; exit 1; }
  q settings.set "{\"scope\":\"global\",\"key\":\"model\",\"value\":\"${CLERSE_REAL_MODEL:-haiku}\"}" >/dev/null
}

sway_pid=
cleanup() {
  [ -n "$sway_pid" ] && kill "$sway_pid" 2>/dev/null || true
  [ -n "$daemon_pid" ] && kill "$daemon_pid" 2>/dev/null || true
  wait 2>/dev/null || true
  cp "$work"/*.log "$out"/ 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

source "$root/dev/scripts/lib/sway.sh"
sway_start "$work" $((1600 * scale)) $((1000 * scale)) "$scale" e2e.sh || exit 1
source "$root/dev/scripts/lib/drive.sh" # capture, keys, the pointer verbs (shared with shot.sh)
drive_init "$work"

start_daemon
swaymsg -q exec "cd $work/project && env CLERSE_SOCKET=$CLERSE_SOCKET CLERSE_DATA_DIR=$CLERSE_DATA_DIR CLERSE_TRANSCRIPTS_DIR=$CLERSE_TRANSCRIPTS_DIR $bin_dir/clerse >$work/ui.log 2>&1"
for _ in $(seq 100); do swaymsg -t get_tree | grep -q '"app_id": "clerse"' && break; sleep 0.1; done
swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "e2e.sh: no clerse window" >&2; cat "$work/ui.log" >&2; exit 1; }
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
fail() { echo "e2e.sh: FAIL: $*" >&2; shot failed >&2; exit 1; }
# nodes_ok <jq filter over node.list of project 1 that must yield true>
nodes_ok() { q node.list '{"project_id":1}' | jq -e "$1" >/dev/null; }
nodes() { q node.list '{"project_id":1}' | jq -c '[.[] | {id, parent_id, role, text: .content.text[0:30]}]'; }
# Checks are functions so until_ok re-runs the query each try.
pending_is() { [ "$(q events.subscribe '{"project_id":1}' | jq 'length')" = "$1" ]; }
projects_are() { [ "$(q project.list '{}' | jq length)" = "$1" ]; }
node_count_is() { [ "$(q node.list '{"project_id":1}' | jq length)" = "$1" ]; }
allows() { grep -c '"behavior":"allow"' "$FAKE_CLAUDE_LOG" 2>/dev/null || true; }
turns_idle() { nodes_ok '[.[] | select(.status == "streaming")] | length == 0'; }
# A real turn runs on for seconds after its card is answered or its node appears: wait it out.
real_idle() { [ -z "$real" ] || until_ok 30 turns_idle || fail "a real turn did not end; nodes: $(nodes)"; }
# retitle <node> <title>: a real first prompt is a sentence, so the titles derived from it would move the
# fixed pointer spots (crumb, tabs, heads). The owner's title is the one the fake run derives.
retitle() {
  [ -z "$real" ] ||
    q chat.update "{\"node_id\":$1,\"title\":\"$2\",\"by\":\"owner\"}" | jq -e .id >/dev/null ||
    fail "could not retitle node $1"
}
# until_ok <seconds> <command...>: retry a check until it passes or time runs out.
until_ok() {
  local t=$1; shift
  [ -z "$real" ] || t=$((t * 4)) # a real model answers in seconds, not milliseconds
  for _ in $(seq $((t * 2))); do "$@" 2>/dev/null && return 0; sleep 0.5; done
  "$@"
}

park() { pointer_move 4 500; }                    # the page margin left of the rail: nothing hovers there
# A camera glide lands late and unevenly under headless sway (a fixed sleep was not always enough, so the
# next click hit where things were still moving): wait until two captures 0.4 s apart differ by under 200 px
# (ignoring the pulsing eye-glow on an empty chat, ~50 px, while still catching any camera glide).
canvas_still() {
  capture "$work/exp-a.png"; sleep 0.4; capture "$work/exp-b.png"
  local d
  d=$(magick compare -metric AE -fuzz 6% "$work/exp-a.png" "$work/exp-b.png" null: 2>&1 || true)
  [ "${d%%[^0-9]*}" -lt 200 ]
}
# canvas_differs <png>: the screen is not the capture in <png> any more (something drew or moved).
canvas_differs() {
  capture "$work/differs.png"
  [ "$(sha256sum <"$work/differs.png")" != "$(sha256sum <"$1")" ]
}
keys -M ctrl n -m ctrl -s 600 -k Return          # add the project (field prefilled with the cwd)
until_ok 5 projects_are 1 || fail "project was not added"
# The daemon has the project as soon as it answers, but the UI then loads it and draws its "New chat"
# window: a key before that finds no window (typed `hello` is then canvas commands, h and l pan).
# The chat's head is the first brick-red pixel run on the canvas, 800,133 in a 1600 x 1000 output.
chat_drawn() {
  capture "$work/ready.png" &&
    [ "$(magick "$work/ready.png" -format '%[fx:p{800,133}.r > 0.4 ? 1 : 0]' info:)" = 1 ]
}
until_ok 10 chat_drawn || fail "project: the UI did not draw the New chat window (head at 800,133)"
keys -k Return -s 400 "'$p_hello'" -k Return      # first prompt in the "New chat" window
nodes_ok_text() { q node.list '{"project_id":1}' | jq -e --arg t "$p_hello" 'any(.[]; .role == "user" and .content.text == $t) and any(.[]; .role == "assistant")' >/dev/null; }
until_ok 10 nodes_ok_text ||
  fail "first prompt: no user node \"$p_hello\" with a reply; nodes: $(nodes)"
until_ok 15 pending_is 1 || fail "no pending permission request after the first prompt"
sleep 1
shot card                                         # the Write request waits on the permission card
keys y                                            # allow once
until_ok 10 pending_is 0 || fail "request still pending after y"
[ -n "$real" ] || [ "$(allows)" = 1 ] || fail "claude did not receive an allow (allows: $(allows))"
real_idle
# Real claude: the allowed Write really ran (smoke-real.sh used to check this).
[ -z "$real" ] || [ "$(tr -d '\n ' <"$work/project/note.txt" 2>/dev/null)" = hello ] ||
  fail "real claude: note.txt was not written by the allowed Write: $(ls "$work/project")"
sleep 2
shot allowed                                      # card gone, turn done; the replayed deny.ndjson still reads "denied"
# The mode pill in the chat's head (C23u, ADR 0013): clicks cycle ask -> auto -> plan -> bypass and the
# daemon stores each (chat.get_mode); the pill shows the stored mode. A branch starts in ask.
chat0=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)][0].id')
retitle "$chat0" hello
mode_of() { q chat.get_mode "{\"node_id\":$1}" | jq -r .mode; }
mode_is() { [ "$(mode_of "$1")" = "$2" ]; }
[ "$(mode_of "$chat0")" = ask ] || fail "mode pill: a new chat did not start in ask: $(mode_of "$chat0")"
pointer_start
for m in auto plan bypass; do
  pointer_click 1111 141                          # the pill, left of the head's controls (the right end of the pill, which grows to the left)
  until_ok 5 mode_is "$chat0" "$m" || fail "mode pill: the click did not store $m (pill at 1111,141?): $(mode_of "$chat0")"
  sleep 0.6                                       # the pill cycles from the mode the UI holds: let the answer/event reach it
done
pointer_hover 4 500
sleep 1
shot mode-bypass                                  # the brick pill: approvals off
pointer_click 1111 141                            # bypass -> ask: the later steps run in ask again
until_ok 5 mode_is "$chat0" ask || fail "mode pill: a fourth click did not come back to ask: $(mode_of "$chat0")"
pointer_hover 4 500
# The composer's `/` list (C20b): `/` opens it over the chat's composer; `/pl` + Enter runs the
# lit /plan (chat.set_mode, nothing sent as a turn); typing /plan again puts the chat back in ask.
keys -k Return -s 400 /
sleep 1
shot slash                                        # the / list over the chat's composer, /clear first
keys "$slash_plan" -s 300 -k Return
until_ok 5 mode_is "$chat0" plan || fail "slash: /pl + Enter did not store plan: $(mode_of "$chat0")"
keys / -s 300 plan -s 300 -k Return
until_ok 5 mode_is "$chat0" ask || fail "slash: /plan + Enter did not come back to ask: $(mode_of "$chat0")"
keys -k Escape -s 300
nodes_ok '[.[] | select(.role == "user")] | length == 1' ||
  fail "slash: a / command went out as a turn; nodes: $(nodes)"
# Branch from the reply: the right hover radial and its New branch button are gone (the page hides them);
# `b` on the cursor's reply opens the branch draft tile, and the node exists once its prompt is sent,
# which the fork check below reads from node.list.
# Fork isolation (ADR 0013, R-B3): the branch below is made from a Bypass parent and must still start in
# ask and prompt. The pill clicks above already cover the UI path; the socket sets it here.
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"bypass\"}" >/dev/null
until_ok 5 mode_is "$chat0" bypass || fail "fork isolation: could not put the chat in bypass: $(mode_of "$chat0")"
sleep 0.6                                         # let the mode event reach the UI before branching
pointer_hover 422 520                             # the left zone first: btw history + Views (no btws or Views yet, so no counts)
sleep 1
shot fan-left                                     # the bump and the two round buttons left of the chat
pointer_hover 1232 520                            # the old right zone: no radial any more
sleep 1
shot fan-right-gone                               # nothing right of the chat
keys b
sleep 1
shot branch-draft                                 # the branch draft tile beside the chat
keys -k Return -s 400 "'$p_second'" -k Return     # the prompt goes in the new tile; the fork check below reads node.list
second_forked() {
  q node.list '{"project_id":1}' | jq -e --arg t "$p_second" '. as $n | any($n[]; .role == "user" and .content.text == $t and
     (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' >/dev/null
}
until_ok 10 second_forked ||
  fail "fork: no user node \"second\" under the assistant reply; nodes: $(nodes)"
nodes_ok '[.[] | select(.role == "user")] | length == 2' ||
  fail "expected exactly two prompts (command keys typed as text?); nodes: $(nodes)"
if [ -z "$real" ]; then
  until_ok 15 pending_is 1 || fail "no permission request for the second prompt"
else
  turn_ended_or_card() { pending_is 1 || turns_idle; }
  until_ok 15 turn_ended_or_card || fail "the second prompt neither asked nor finished"
fi
branch0=$(q node.list '{"project_id":1}' | jq --arg t "$p_second" '[.[] | select(.role == "user" and .content.text == $t)][0].id')
[ "$(mode_of "$branch0")" = ask ] || fail "fork isolation: a branch of a bypass chat did not start in ask: $(mode_of "$branch0")"
mode_is "$chat0" bypass || fail "fork isolation: branching changed the parent's mode: $(mode_of "$chat0")"
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"ask\"}" >/dev/null   # the later steps run in ask again
until_ok 5 mode_is "$chat0" ask || fail "fork isolation: the chat did not come back to ask: $(mode_of "$chat0")"
# Sections (C21-C23): the chat and its open branches are one tiled box, the branch a tile right of the chat.
# Nothing about the box is saved until the owner arranges it: the first arrangement below saves it.
none_saved() { q canvas.get '{"project_id":1}' | jq -e '(.sections // []) | length == 0' >/dev/null; }
none_saved || fail "branch placement: a new branch saved a section before any arrangement; layout: $(q canvas.get '{"project_id":1}')"
sleep 1
# Fake: y allows. Real claude: n denies in the real window (smoke-real.sh used to check this): the request
# is answered, the turn ends (done or error, never stuck) and the denied Write wrote nothing.
answer=y
[ -z "$real" ] || answer=n
[ "$(q events.subscribe '{"project_id":1}' | jq length)" = 0 ] || keys "$answer"
until_ok 10 pending_is 0 || fail "second request still pending after $answer"
[ -n "$real" ] || [ "$(allows)" = 2 ] || fail "claude did not receive the second allow (allows: $(allows))"
real_idle
[ -z "$real" ] || [ ! -e "$work/project/second.txt" ] || fail "real claude: second.txt exists, the denied Write ran"
[ -z "$real" ] || nodes_ok '[.[] | select(.role == "assistant" and (.status == "done" or .status == "error"))] | length == 2' ||
  fail "real claude: the denied turn did not end; nodes: $(nodes)"
retitle "$branch0" second
sleep 2
shot forked                                       # the chat and its branch: two tiles of one section
# The gutter between the two tiles (x 823 at the 81 % zoom the camera fits the section to): a drag
# of the pointer moves the chat's column by exactly its move over the zoom and is the section's first
# arrangement, so the section is saved now (canvas.set) with the branch as its one tile. A new
# chat is 860 canvas px wide on this output.
section_now() { q canvas.get '{"project_id":1}' | jq -c --argjson r "$chat0" '[.sections[]? | select(.root == $r)][0]'; }
section_is_saved() { [ "$(section_now)" = "$section_saved" ]; }
chat_w_is() { # chat_w_is WIDTH_AT_ZOOM_1 PX_MOVED: the chat's column is WIDTH less PX over the drawn zoom
  q canvas.get '{"project_id":1}' | jq -e --argjson r "$chat0" --argjson b "$branch0" --argjson w "$1" --argjson dx "$2" \
    "$jq_drawn"'(.camera.zoom | drawn) as $z | [.sections[]? | select(.root == $r)][0]
      | . != null and .tree == {"leaf": {"branch": $b}} and (.chat_w - ($w - $dx / $z) | fabs) <= 1' >/dev/null
}
pointer_hover 823 500
pointer_down
pointer_glide 773 500
sleep 0.5
shot gutter-held                                  # half-way: the chat's column follows the held gutter
pointer_glide 723 500
pointer_up
park
until_ok 5 chat_w_is 860 100 ||
  fail "gutter drag: the chat's column was not saved 100 px narrower (gutter no longer at 823,500?); layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot gutter-dropped                               # the chat narrower, its branch wider
section_saved=$(section_now)
before=$(q node.list '{"project_id":1}' | jq length)
# The restarted daemon replays the task-tool fixtures (plan card, btw ticking).
export FAKE_CLAUDE_FIXTURE=$root/dev/fixtures/claude/plan_tasks.ndjson
export FAKE_CLAUDE_ASIDE_FIXTURE=$root/dev/fixtures/claude/btw_tasks.ndjson
kill "$daemon_pid"; wait "$daemon_pid" 2>/dev/null || true
sleep 1
shot offline                                      # rail shows the daemon offline
start_daemon
until_ok 5 node_count_is "$before" ||
  fail "tree not recovered after restart"
q settings.get '{"scope":"project:1","key":"ui.fork_heads"}' | jq -e 'length == 1' >/dev/null ||
  fail "fork head not persisted"
[ "$(section_now)" = "$section_saved" ] || fail "restart: the arranged section did not come back; was $section_saved, now $(section_now)"
sleep 4
shot recovered                                    # reconnected: the tree reloads from SQLite

views_are() { [ "$(q view.list '{"project_id":1}' | jq length)" = "$1" ]; }
capture "$work/before-o.png"
keys o                                            # the cursor's reply: its Write row opens a View
until_ok 5 views_are 1 || fail "o: no View from the tool row; views: $(q view.list '{"project_id":1}')"
# The View is the section's Views window, a new tile, and the camera glides to fit the wider section.
until_ok 10 canvas_differs "$work/before-o.png" || fail "o: the canvas did not change after the View opened"
until_ok 10 canvas_still || fail "o: the canvas never settled after the View opened"
shot view

# Drag the Views window by its tab (the View lives in the section's Views window, one card in it): held
# with the pointer past the 6 px slop, dropped on the left edge of the branch tile, it takes the place left
# of the branch. The drop is one canvas.set (one undo step): the section's tree is a row of the Views window
# and the branch, the Views window holds the View (`views_tree`). The pointer spots are fixed px from the
# `view` shot (the camera fitted the three tiles at 60 %): the Views tab at 1250,237, the branch's left edge
# at 590,450. `u` puts the section back as it was.
view_id=$(q view.list '{"project_id":1}' | jq '.[0].id')
views_left_of_branch() {
  section_now | jq -e --argjson b "$branch0" --argjson v "$view_id" \
    '. != null and .tree == {"split": {"dir": "row", "share": 0.5, "a": {"leaf": "views"}, "b": {"leaf": {"branch": $b}}}}
      and .views_tree == {"leaf": $v}' >/dev/null
}
pointer_hover 1250 237                            # the Views window's tab, right end of the section in the view shot
pointer_down
pointer_glide 900 350
pointer_glide 590 450
sleep 0.5
shot view-held                                    # the Views window dims in place, a see-through box where it would land
pointer_up
park
until_ok 5 views_left_of_branch ||
  fail "views drag: the Views window was not saved left of the branch (tab no longer at 1250,237?); layout: $(q canvas.get '{"project_id":1}')"
sleep 1
shot view-dropped                                 # the Views window between the chat and the branch
keys -k Escape -s 300 u
until_ok 5 section_is_saved ||
  fail "views drag undo: u did not put the section back; was $section_saved, now $(section_now)"
sleep 1

last_reply() { q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id'; }
plan_has() { [ "$(q plan.get "{\"node_id\":$(last_reply)}" | jq length)" = "$1" ]; }
keys -k Return -s 400 "'$p_plan'" -k Return       # a turn that makes its plan with TaskCreate / TaskUpdate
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
aside_branch=$(q aside.branch "{\"aside_id\":$aside}" | jq '.branch_node_id')
[ "$aside_branch" != null ] && [ -n "$aside_branch" ] || fail "aside.branch gave no branch"
until_ok 5 nodes_ok "length > $count" || fail "btw -> branch: no new nodes"
sleep 2
shot btw-branch                                   # its branch window opens right of the chat, with its own plan card

chat=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)][0].id')
q chat.canvas "{\"node_id\":$chat,\"off_canvas\":true}" | jq -e '.content.off_canvas == true' >/dev/null ||
  fail "chat.canvas did not close the chat"
sleep 2
shot closed                                       # the chat left the canvas: the "New chat" window, fitted
# The camera's saved zoom (canvas.get; saved once a glide has landed and the camera rested 1 s).
zoom_saved() { q canvas.get '{"project_id":1}' | jq '.camera.zoom'; }
zoom_is() { jq -en --argjson z "$(zoom_saved)" "\$z != null and ($1)" >/dev/null; }
# A chat that comes back keeps a held zoom of 70 % or more (C8, UX page `camFit(r, true)`), and closing the
# only chat fitted the "New chat" window at 83 %: the bar's `-` (848,960) takes the camera under 70 % first,
# one step per click (80, 70, 60 %; 70 % is still kept, and is saved as 0.6999...), so the reopened
# section is fitted whole (46 %), the view the pointer spots below are measured in.
until_ok 10 canvas_still || fail "close: the canvas never settled after the chat closed"
until_ok 5 zoom_is '$z >= 0.7' || fail "close: the New chat window was not fitted at 70 % or more; camera: $(q canvas.get '{"project_id":1}' | jq -c .camera)"
for _ in 1 2 3 4 5; do
  zoom_is '$z < 0.65' && break
  was_zoom=$(zoom_saved)
  pointer_click 841 966; park
  until_ok 5 zoom_is "\$z < $was_zoom - 0.01" || true   # a lost click is clicked again
done
zoom_is '$z < 0.65' || fail "close: the bar's - did not take the camera under 70 %; camera: $(q canvas.get '{"project_id":1}' | jq -c .camera)"
q chat.canvas "{\"node_id\":$chat,\"off_canvas\":false}" >/dev/null
nodes_ok "[.[] | select(.id == $chat)][0].content.off_canvas | not" || fail "chat did not reopen"
until_ok 10 zoom_is '($z - 0.46 | fabs) < 0.03' ||
  fail "reopen: the camera did not fit the reopened section (46 %); camera: $(q canvas.get '{"project_id":1}' | jq -c .camera)"
sleep 1
shot reopened                                     # back in its row with its branches

# The section now holds four tiles in a row (the chat, the branch "second", the btw's branch "why" and the
# Views window) and the camera has fitted them (46 %). Gestures below are pointer spots fixed in px from that
# settled screen. A held gesture is released where it was dragged to, so nothing may move the pointer while
# one is held; after a release the pointer is wiggled until frames have drawn the result (a glide only steps
# while frames come under headless sway).
until_ok 10 canvas_still || fail "section: the canvas never settled after the chat reopened"
settle() { # best effort: the screen is drawn up to date, and is not an animation or a status line away from it
  local i
  for i in 1 2 3 4 5 6; do
    pointer_move 300 800; sleep 0.3; park; sleep 0.3
    canvas_still && return 0
  done
  return 0
}
# A `keys` run adds a virtual keyboard to the seat and the client binds its pointer again: a press right
# after it is lost, so a gesture that follows a key waits, and presses after the pointer has rested a moment.
undo() { keys -k Escape -s 300 u; sleep 1; }
# undo_until CHECK...: `u` until CHECK holds. A key of a `keys` run is now and then dropped while the client
# switches keymaps (the two leading Shifts are not always enough), so a `u` that did nothing is sent again.
undo_until() {
  local i
  for i in 1 2 3; do
    undo
    until_ok 3 "$@" 2>/dev/null && return 0
  done
  return 1
}
# spot X Y: sets spot_x / spot_y to where X Y is on the screen now. The spots of the section steps below were
# measured with the canvas at the exact zoom the camera fits (46 %); it is drawn at the nearest zoom step (45 %)
# about the canvas's centre, 823,500 in this output, so each spot lies that much nearer the centre.
spot() {
  read -r spot_x spot_y < <(q canvas.get '{"project_id":1}' | jq -r --argjson x "$1" --argjson y "$2" \
    "$jq_drawn"'((.camera.zoom | drawn) / .camera.zoom) as $k
      | "\(823 + ($x - 823) * $k | round) \(500 + ($y - 500) * $k | round)"')
}
click_spot() { spot "$1" "$2" && pointer_click "$spot_x" "$spot_y"; }
hover_spot() { spot "$1" "$2" && pointer_hover "$spot_x" "$spot_y"; }
# grab X Y [MOVED]: press at the spot X Y (MOVED px right of it: where an earlier drag let go of it).
# drag_to X Y then glides there by exactly the px between the two, whatever the spot came to.
grab() {
  spot "$1" "$2" || return
  local moved=${3:-0}
  grab_dx=$((spot_x - $1)) grab_dy=$((spot_y - $2))
  pointer_hover $((spot_x + moved)) "$spot_y"; sleep 0.3; pointer_down
}
drag_to() { pointer_glide $(($1 + grab_dx)) $(($2 + grab_dy)); }
# gesture_until CHECK GESTURE: run GESTURE (a function taking the attempt number) until CHECK holds on the
# saved state. A press is sometimes not delivered to the client at all (seen after a `keys` run; the UI shows
# no sign of it, not even the select), which leaves the state as it was, so the gesture is run again, up to
# three times. A gesture that did take effect is never run again: CHECK sees it.
gesture_until() {
  local i
  for i in 1 2 3; do
    "$2" "$i"
    until_ok 3 "$1" 2>/dev/null && return 0
  done
  return 1
}
leaves() { section_now | jq -c '[.tree | .. | .leaf? // empty]'; }
inner_share() { section_now | jq '.tree.split.a.split.share'; }
section_is() { [ "$(section_now)" = "$1" ]; }
tile_row="[{\"branch\":$branch0},{\"branch\":$aside_branch},\"views\"]"
section_0=$(section_now)

# Gutter between two branch tiles (C23 `gutV`): each drag saves the section with the new split; the
# first one also settles the tiles that joined since it was saved (the btw's branch, the Views window).
# The split is a share of the pair's room, so the pointer's move is checked by symmetry, not by a constant:
# 60 px right widens "second", 60 px back narrows it by the same share, 60 px right again is the first
# share again; `u` takes the drags back one by one, exactly.
share_is() { jq -en --argjson s "$(inner_share)" "$1" >/dev/null; }
# Grabbed at y 330, above the floating scrollbar pill of "second" (C38): the pill sits in the middle of the
# gutter, beside the lower half of the tile (thumb at y 365-690), and takes a press there.
# The gutter follows the pointer one drawn frame at a time and headless frames are slow: a glide that outruns
# it leaves the pointer over the tile left of the gutter, which then gets the moves, and the drag stops short
# (-60 px came out as -20). So the pointer is stepped 10 px at a time with a pause for a frame after each.
paced_to() { # paced_to X Y: from the pointer's place to X Y in 10 px steps, like drag_to (the grab's offset applies)
  local tx=$(($1 + grab_dx)) ty=$(($2 + grab_dy)) x
  x=$pointer_x
  while [ "$x" != "$tx" ]; do
    if [ "$x" -lt "$tx" ]; then x=$((x + 10 > tx ? tx : x + 10)); else x=$((x - 10 < tx ? tx : x - 10)); fi
    pointer_move "$x" "$ty"; sleep 0.4
  done
}
gutter_right() { # the gutter between "second" and "why", +60 px
  grab 906 330; paced_to 966 330
  sleep 0.5; [ "$1" = 1 ] && shot gutter-held
  pointer_up; settle
}
gutter_left() { grab 906 330 60; paced_to 906 330; pointer_up; settle; }   # -60 px
leaves_are_row() { [ "$(leaves)" = "$tile_row" ]; }
gesture_until leaves_are_row gutter_right ||
  fail "gutter: dragging right did not save the four tiles in a row; layout: $(section_now)"
share_wide=$(inner_share)
section_1=$(section_now)
shot gutter-wide                                  # "second" wider, "why" narrower
narrower() { share_is "$share_wide - \$s > 0.04 and $share_wide - \$s < 0.15"; }
gesture_until narrower gutter_left ||
  fail "gutter: dragging 60 px back did not narrow \"second\" (share was $share_wide, now $(inner_share))"
section_2=$(section_now)
wide_again() { share_is "($share_wide - \$s | fabs) < 0.005"; }
gesture_until wide_again gutter_right ||
  fail "gutter: dragging 60 px right again did not bring back the share $share_wide (now $(inner_share))"
undo_until section_is "$section_2" || fail "gutter undo: u did not take the third drag back; was $section_2, now $(section_now)"
undo_until section_is "$section_1" || fail "gutter undo: a second u did not take the second drag back; was $section_1, now $(section_now)"
settle

# A branch tile by its head to another side of a tile (C34, `tMove`): "why" dropped on the left edge of
# "second" takes the place left of it; one canvas.set, one undo step.
tile_drag() { # "why"'s free head to the left edge of "second"
  grab 1100 296; drag_to 800 400; drag_to 470 450
  sleep 0.8; [ "$1" = 1 ] && shot tile-held     # "why" dims in place, a see-through box where it would land
  pointer_up; settle
}
tile_row_moved() { [ "$(leaves)" = "[{\"branch\":$aside_branch},{\"branch\":$branch0},\"views\"]" ]; }
gesture_until tile_row_moved tile_drag ||
  fail "tile drag: \"why\" was not saved left of \"second\" (head no longer at 1100,296?); layout: $(section_now)"
shot tile-dropped
undo_until section_is "$section_1" || fail "tile drag undo: u did not put the tiles back; was $section_1, now $(section_now)"
settle

# The main chat by its tab to the other end of the row (C35): dropped past the section's middle it flips.
chat_drag() { # the chat's tab (its name, not the free head), past the section's middle
  grab 130 296; drag_to 600 400; drag_to 1100 450
  sleep 0.8; [ "$1" = 1 ] && shot chat-held     # the chat dims in place, the box at the right end
  pointer_up; settle
}
flipped_is() { [ "$(section_now | jq .flipped)" = "$1" ]; }
chat_flipped() { flipped_is true; }
gesture_until chat_flipped chat_drag ||
  fail "chat drag: the chat was not flipped to the right end (tab no longer at 130,296?); layout: $(section_now)"
shot chat-flipped
undo_until section_is "$section_1" || fail "chat drag undo: u did not put the chat back; was $section_1, now $(section_now)"
settle

# The whole section by its title (C21): the saved x / y move by the pointer's move over the zoom, one undo step.
section_moved_by() { # section_moved_by DX DY: from $section_1, by screen px at the drawn zoom
  q canvas.get '{"project_id":1}' | jq -e --argjson from "$section_1" --argjson dx "$1" --argjson dy "$2" \
    --argjson r "$chat0" "$jq_drawn"'(.camera.zoom | drawn) as $z | [.sections[] | select(.root == $r)][0]
      | ((.x - $from.x) * $z - $dx | fabs) <= 1 and ((.y - $from.y) * $z - $dy | fabs) <= 1
        and .w == $from.w and .h == $from.h and .tree == $from.tree' >/dev/null
}
section_drag() { # the section's title tab, +100, +100 px
  grab 125 277; drag_to 175 327; drag_to 225 377
  sleep 0.8; [ "$1" = 1 ] && shot section-held  # the whole section follows the held title
  pointer_up; settle
}
section_dragged() { section_moved_by 100 100; }
gesture_until section_dragged section_drag ||
  fail "section drag: the section did not move by (+100, +100) px at the zoom (title no longer at 125,277?); layout: $(section_now)"
shot section-dropped
undo_until section_is "$section_1" || fail "section drag undo: u did not put the section back; was $section_1, now $(section_now)"
settle

# Fold (C23 `foldSect`): the section's `-` folds the box to its tab, saved (`folded`); the tab's `+` opens it
# again; neither sends anything but one canvas.set each, and the layout is otherwise untouched.
folded_is() { [ "$(section_now | jq .folded)" = "$1" ]; }
fold_click() { click_spot 1529 277; settle; }  # the section's `-`, right end of its tab row; the same spot opens it
is_folded() { folded_is true; }
is_open() { folded_is false; }
gesture_until is_folded fold_click || fail "fold: the section's - did not fold it (button no longer at 1529,277?); layout: $(section_now)"
settle
shot section-folded                               # only the tab
[ "$(section_now | jq 'del(.folded)')" = "$(jq 'del(.folded)' <<<"$section_1")" ] ||
  fail "fold: folding changed more than the flag; was $section_1, now $(section_now)"
gesture_until is_open fold_click || fail "fold: the button did not open the folded section again; layout: $(section_now)"
section_is "$section_1" || fail "fold: opening the section did not bring it back as it was; was $section_1, now $(section_now)"
settle
shot section-unfolded                             # the four tiles again

# Dock (M52): the `-` of the branch "second" folds it onto its message's version switcher (`branch.dock`,
# the head's `content.docked`) instead of closing it, and `u` opens it as a tile again. The switcher's look
# is the shot's (the pill beside the message); the daemon's flag and the undo are asserted.
docked_is() { q node.list '{"project_id":1}' | jq -e --argjson b "$branch0" ".[] | select(.id == \$b) | (.content.docked // false) == $1" >/dev/null; }
is_docked() { docked_is true; }
is_undocked() { docked_is false; }
dock_click() { click_spot 924 295; settle; }   # the head's `-`, left of its arrows
gesture_until is_docked dock_click || fail "dock: the branch's - did not dock it onto its message (button no longer at 924,295?); node: $(q node.list '{"project_id":1}' | jq -c --argjson b "$branch0" '.[] | select(.id == $b) | .content')"
sleep 1; settle
shot docked                                       # the branch is not a tile any more; its message carries the switcher
undo_until is_undocked || fail "dock undo: u did not open the docked branch as a tile again"
section_is "$section_1" || fail "dock: docking and undoing changed the saved section; was $section_1, now $(section_now)"
settle
shot undocked

# Drop a second chat's section onto the first (C10, `canvas::relax`): overlap push with mover precedence.
# A second root chat is made over the socket (the rail's Add menu makes the same call); the crumb's chat
# switcher selects it and the camera follows (both sections on screen, 46 %). Chat 2's section is dragged
# by its title (+700, -220 px) onto chat 1's section:
# - chat 2 (the mover) is saved where it was dropped, exactly the pointer's move right of its row start;
# - chat 1's section is pushed clear: the saved boxes do not overlap and chat 1's moved;
# - it is one undo step "move section": one `u` puts both back (chat 2 derived again, chat 1 as it was).
# A nudge of chat 2's title then moves its saved spot by exactly the pointer's move over the zoom.
root_count_is() { [ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)] | length')" = "$1" ]; }
sections_now() { q canvas.get '{"project_id":1}' | jq -c '[.sections // [] | sort_by(.root)[]]'; }
sections_are() { [ "$(sections_now)" = "$1" ]; }
chat2_id=$(q branch.create '{"project_id":1}' | jq '.id')
until_ok 5 root_count_is 2 ||
  fail "push: branch.create did not create a second root chat; nodes: $(nodes)"
sleep 1
# word_spot <WxH+X+Y> <word>: sets spot_x / spot_y to the centre of the first occurrence of <word> inside that
# crop of the screen now (tesseract reads the crop negated and enlarged: UI text is light on dark). The crumb and
# its chat switcher are laid out from the chat's own title, so their words are found, not fixed.
word_spot() {
  capture "$work/word.png" || return 1
  local xy=${1#*+} x0 y0
  x0=${xy%%+*} y0=${xy#*+}
  magick "$work/word.png" -crop "${1}" +repage -resize 300% -colorspace Gray -level 20%,80% -negate "$work/word-c.png" || return 1
  read -r spot_x spot_y < <(tesseract "$work/word-c.png" - --psm 6 tsv 2>/dev/null |
    awk -F'\t' -v w="$2" -v x0="$x0" -v y0="$y0" 'NR > 1 && tolower($12) ~ tolower(w) {
      printf "%d %d\n", x0 + ($7 + $9 / 2) / 3, y0 + ($8 + $10 / 2) / 3; exit }')
  [ -n "${spot_x:-}" ]
}
# light_spot <WxH+X+Y>: sets spot_x / spot_y to the middle of the pixels in that crop that are lighter than the
# dark ground (text too faint for tesseract).
light_spot() {
  capture "$work/light.png" || return 1
  read -r spot_x spot_y < <(python3 -I - "$work/light.png" "$1" <<'PY'
import re, sys
from PIL import Image
w, h, x, y = map(int, re.match(r"(\d+)x(\d+)\+(\d+)\+(\d+)", sys.argv[2]).groups())
im = Image.open(sys.argv[1]).convert("RGB").crop((x, y, x + w, y + h))
pts = [(i % w, i // w) for i, p in enumerate(im.getdata()) if p[0] > 70]
if pts:
    print(x + (min(p[0] for p in pts) + max(p[0] for p in pts)) // 2, y + (min(p[1] for p in pts) + max(p[1] for p in pts)) // 2)
PY
  )
  [ -n "${spot_x:-}" ]
}
switch_to_chat2() {
  local title
  title=$(q node.list '{"project_id":1}' | jq -r --argjson c "$chat0" '.[] | select(.id == $c) | .content.title // ""')
  word_spot 600x50+500+10 "${title%% *}" && pointer_click "$spot_x" "$spot_y"   # the crumb's chat title opens the chat switcher
  settle
  word_spot 500x150+700+55 "New" && pointer_click "$spot_x" "$spot_y"            # its row for chat 2 (a New chat)
  settle
}
# The selected window's head is brick red: chat 2's, at 300,573, once the camera has followed to it.
chat2_selected() {
  spot 300 573 && capture "$work/sel.png" &&
    [ "$(magick "$work/sel.png" -format "%[fx:p{$spot_x,$spot_y}.r > 0.4 ? 1 : 0]" info:)" = 1 ]
}
gesture_until chat2_selected switch_to_chat2 || fail "push: the chat switcher did not select chat 2 (title at 820,42, its row at 680,114?)"
until_ok 10 canvas_still || fail "push: the camera never settled on chat 2"
shot push-before                                  # chat 2's section below chat 1's
push_from=$(sections_now)
[ "$(jq length <<<"$push_from")" = 1 ] || fail "push: only chat 1's section should be saved before the drop; got $push_from"
push_drag() { # chat 2's section title, +700, -220 px, onto chat 1's section
  grab 128 553; drag_to 400 440; drag_to 828 333
  sleep 0.8; [ "$1" = 1 ] && shot push-held     # chat 2 follows the held title over chat 1's section
  pointer_up; settle
}
disjoint_after_push() {
  q canvas.get '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson from "$push_from" '
    ([.sections[] | select(.root == $c)][0]) as $m
    | ([.sections[] | select(.root != $c)][0]) as $o
    | $m != null and $o != null and $o != $from[0]
      and ($m.x + $m.w <= $o.x or $o.x + $o.w <= $m.x or $m.y + $m.h <= $o.y or $o.y + $o.h <= $m.y)' >/dev/null
}
gesture_until disjoint_after_push push_drag ||
  fail "push: dropping chat 2 onto chat 1 did not save chat 2 and push chat 1 clear; was $push_from, now $(sections_now)"
chat2_x_is() { q canvas.get '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson x "$1" "$jq_drawn"'(.camera.zoom | drawn) as $z
  | [.sections[] | select(.root == $c)][0].x | (. - ($x + 700 / $z) | fabs) <= 1' >/dev/null; }
chat1_x=$(jq '.[0].x' <<<"$push_from")
chat2_x_is "$chat1_x" || fail "push: chat 2 is not 700 px right of its row start where it was dropped; now $(sections_now)"
sleep 1
shot push-after                                   # chat 2 stayed where dropped, chat 1's section pushed clear
# `u` puts both back: chat 1's box exactly as it was, chat 2's where it stood below it (the undo step saves
# the derived spot it had, so chat 2 is a saved section from here on).
pushed_back() {
  q canvas.get '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson from "$push_from" '
    ([.sections[] | select(.root == $c)][0]) as $m
    | [.sections[] | select(.root != $c)] == $from
      and $m != null and $m.x == $from[0].x and $m.y >= $from[0].y + $from[0].h' >/dev/null
}
undo_until pushed_back ||
  fail "push undo: u did not put chat 1 back and chat 2 below it; was $push_from, now $(sections_now)"
settle
# Full screen (C12): chat 2's arrows fill the canvas with it (between the crumb and the bar) and the expanded
# window's arrows put it back. UI-only: no `canvas.set`, so the saved sections stay as the push undo left
# them, and once the camera's glide back has landed the canvas equals the capture before the first click
# (the pointer rests on chat 2's arrows for both captures).
push_done=$(sections_now)
hover_spot 485 574                             # chat 2's arrows (head right, after the mode pill)
until_ok 10 chat2_selected || fail "expand: chat 2 is not on screen with its head selected before the click"
sleep 0.5
capture "$work/exp-before.png"
click_spot 485 574
settle
until_ok 10 canvas_still || fail "expand: the canvas never settled after the click on chat 2's arrows"
shot expanded                                     # chat 2 full screen; nothing else
capture "$work/exp-on.png"
[ "$(sha256sum <"$work/exp-on.png")" != "$(sha256sum <"$work/exp-before.png")" ] ||
  fail "expand: the click on chat 2's arrows did not change the canvas (arrows not at 485,574?)"
# The expanded window's arrows, at its head's right end: full screen shows only the mode pill and the arrows
# (no - or x), so 1543 is the pill's right end, whose click cycles the mode.
# The expanded window fills the canvas: its brick head starts at the canvas's top and the frame's right border
# marks the end of its head, whose arrows sit 15 px inside that border, 9 px below the head's top.
expanded_arrows() {
  capture "$work/arrows.png" || return 1
  read -r spot_x spot_y < <(python3 -I - "$work/arrows.png" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
top = next((y for y in range(40, 200) if (lambda p: p[0] > 150 and p[1] < 90)(im.getpixel((300, y)))), None)
edge = next((x for x in range(1599, 1000, -1) if im.getpixel((x, 500))[0] > 60), None)
if top is not None and edge is not None:
    print(edge - 15, top + 9)
PY
  )
  [ -n "${spot_x:-}" ]
}
expanded_arrows || fail "expand: the expanded window's head and frame were not found on the screen"
pointer_click "$spot_x" "$spot_y"                 # the expanded window's arrows
settle
hover_spot 485 574
# Chat 2's box only (the other sections carry "n min ago" labels that tick over during the run), with the
# composer's status line (it names the last action) and the head's buttons (the arrows' hover look is
# drawn only once a frame follows the pointer, and the "Expand" tooltip that appears under the resting pointer)
# painted over, and the empty chat's mark (its eye looks around by itself).
masked_sum() { magick "$1" -crop 420x440+95+545 +repage -fill black -draw "rectangle 200,358 410,378" -draw "rectangle 340,15 420,60" -draw "rectangle 190,140 240,190" -format '%#' info:; }
back_as_before() {
  capture "$work/exp-back.png"
  [ "$(masked_sum "$work/exp-back.png")" = "$(masked_sum "$work/exp-before.png")" ]
}
until_ok 10 back_as_before || {
  cp "$work/exp-before.png" "$work/exp-back.png" "$out/"
  fail "expand: the second click on the expanded window's arrows did not put chat 2 and the camera back exactly (captures kept in $out)"
}
until_ok 5 sections_are "$push_done" ||
  fail "expand: the layout changed (a click sent canvas.set?); was $push_done, now $(sections_now)"
# The steps below work in chat 2 at the size of a full screen (80 %: text and buttons are drawn at their
# real size, where the 46 % overview of the sections draws chats as outlines).
click_spot 485 574
settle
until_ok 10 canvas_still || fail "expand: the canvas never settled after the second click on chat 2's arrows"
# `/clear` (C21u, ADR 0015): in chat 2 (selected, back from full screen) a message, then `/clear` +
# Enter. The daemon's window epoch moves (the head's `window_session_epoch`), the divider shows
# (shot), and the next message starts a fresh session: its argv has no `--resume` and its node is
# in epoch 1. (The two sends are the only turns after the pushes: the fake log's last argv is theirs.)
chat2_epoch_is() { q node.list '{"project_id":1}' | jq -e --argjson c "$chat2_id" "[.[] | select(.id == \$c)][0].content.window_session_epoch == $1" >/dev/null; }
turn_done() { q node.list '{"project_id":1}' | jq -e --arg t "$1" '[.[] | select(.role == "user" and .content.text == $t)] | length == 1' >/dev/null &&
  [ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .status' | tr -d '"')" = done ]; }
spawns() { grep -c '^argv ' "$FAKE_CLAUDE_LOG"; }
keys -k Return -s 400 "'$p_third'" -k Return
until_ok 15 turn_done "$p_third" || fail "clear: the message before /clear did not finish; nodes: $(nodes)"
users=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')
retitle "$chat2_id" third
sleep 1
keys -k Return -s 400 /clear -s 400 -k Return
until_ok 5 chat2_epoch_is 1 || fail "clear: /clear + Enter did not move chat 2's window epoch to 1; nodes: $(nodes)"
[ "$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text != "")] | length')" = "$users" ] ||
  fail "clear: /clear went out as a turn; nodes: $(nodes)"
sleep 1
shot cleared                                      # chat 2: its message, then the divider "next message starts a fresh session"
[ -n "$real" ] || spawned=$(spawns)
keys "'$p_fourth'" -k Return
until_ok 15 turn_done "$p_fourth" || fail "clear: the message after /clear did not finish; nodes: $(nodes)"
if [ -z "$real" ]; then
  [ "$(spawns)" -gt "$spawned" ] || fail "clear: the next message did not start a new claude process (the cleared one was kept)"
  grep '^argv ' "$FAKE_CLAUDE_LOG" | tail -1 | grep -qv -- '--resume' ||
    fail "clear: the first message after /clear resumed the old session: $(grep '^argv ' "$FAKE_CLAUDE_LOG" | tail -1)"
else
  # No argv log: a session that did not resume has a new id.
  session_of() {
    q node.list '{"project_id":1}' | jq -r --arg t "$1" '. as $n | ([$n[] | select(.content.text == $t)][0].id) as $u
      | [$n[] | select(.parent_id == $u and .role == "assistant")][0].claude_session_id // empty'
  }
  before_clear=$(session_of "$p_third") after_clear=$(session_of "$p_fourth")
  [ -n "$before_clear" ] && [ -n "$after_clear" ] && [ "$before_clear" != "$after_clear" ] ||
    fail "clear: the first message after /clear did not start a new session (before $before_clear, after $after_clear)"
fi
q node.list '{"project_id":1}' | jq -e --arg t "$p_fourth" '[.[] | select(.content.text == $t)][0].content.session_epoch == 1' >/dev/null ||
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
sent_with_mention() { q node.list '{"project_id":1}' | jq -e '[.[] | select(.role == "user" and (.content.text | contains("see @mention-target.txt")))] | length == 1' >/dev/null; }
send_mention() { keys -k Return; }                # a lone key after the list is shut is now and then dropped: sent again
gesture_until sent_with_mention send_mention || true   # the check below says what is missing
until_ok 15 sent_with_mention || fail "mention: no user message holding @mention-target.txt; nodes: $(nodes)"
q node.list '{"project_id":1}' | jq -e '[.[] | select(.role == "user" and (.content.text | contains("@mention-target.txt"))) | (.content.attachments // []) | length] == [0]' >/dev/null ||
  fail "mention: the file was attached to the message; nodes: $(nodes)"
last_reply_done() { [ "$(q node.list '{"project_id":1}' | jq -r '[.[] | select(.role == "assistant")] | last | .status')" = done ]; }
until_ok 15 last_reply_done || fail "mention: the reply did not finish; nodes: $(nodes)"
shot mention-sent                                 # the message in chat 2 with the @path as typed
# The composer's `+` menu (C3): ctrl-u opens it (the same menu as the `+` button; its place in
# chat 2's composer is not fixed here), the shot shows Upload a file / Add an image / New note /
# btw, and New note (two rows down, Enter) makes a note View linked to chat 2: `view.list` has a
# note item made at chat 2's last turn and linked to chat 2's window (its head, as a View's chain
# links). The file and image rows open portal dialogs, so they are not driven here.
views_before=$(q view.list '{"project_id":1}' | jq length)
keys -M ctrl u -m ctrl
sleep 1
shot plus                                         # the + menu over chat 2's composer, four rows with their notes
keys -k j -k j -k Return
note_view_linked() { q view.list '{"project_id":1}' | jq -e --argjson c "$chat2_id" --argjson b "$views_before" \
  'length == $b + 1 and (map(select(.item.kind == "note" and .linked_id == $c)) | length == 1)' >/dev/null; }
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
# in the full-screen layout.)
desc_of() { q node.list '{"project_id":1}' | jq -r --argjson c "$chat2_id" '[.[] | select(.id == $c)][0].content | "\(.description // "")|\(.described_by // "")"'; }
desc_is() { [ "$(desc_of)" = "$1" ]; }
described_by_claude() { case "$(desc_of)" in *"|agent") return 0 ;; *) return 1 ;; esac; }
# The page draws the row only once the chat has a description (owner 2026-12-20: no "Add a description"
# line), so Claude's first one comes over the socket (what a chat message that asks for it makes); the
# click, the typing and the owner's text are the UI's.
q chat.update "{\"node_id\":$chat2_id,\"description\":\"Seeded note\",\"by\":\"agent\"}" >/dev/null || fail "description: chat.update could not seed Claude's description"
sleep 1
word_spot 900x80+70+80 "Seeded" || fail "description: the row with Claude's text is not under chat 2's head"
pointer_click "$spot_x" "$spot_y"                 # the row (chat 2 is full screen)
sleep 0.8
shot description-field                            # the field with its bar, "Let Claude write it" at the right
keys -M ctrl a -m ctrl -s 200 Timeouts -k Return   # the field opens holding Claude's text: select it, type over it
until_ok 5 desc_is "Timeouts|owner" || fail "description: typing + Enter did not store the owner's text; chat 2 reads $(desc_of)"
sleep 0.8
shot description                                  # the row now reads "Timeouts"
word_spot 900x80+70+80 "Timeouts" || fail "description: the row does not read the owner's text"
pointer_click "$spot_x" "$spot_y"
sleep 0.8
shot description-field2                           # the field again, its bar with "Let Claude write it"
# Chat 2 is full screen here: the button is at the right end of the field's bar.
# (its grey 10 px text is too faint for tesseract: the bar's right end is scanned for the lit pixels of the words)
light_spot 280x18+1300+134 || fail "description: no \"Let Claude write it\" button at the right end of the field's bar"
pointer_click "$spot_x" "$spot_y"                 # "Let Claude write it"
until_ok 20 described_by_claude || fail "description: Let Claude write it did not store Claude's text; chat 2 reads $(desc_of)"
[ "$(desc_of)" != "Timeouts|agent" ] || fail "description: Claude's text is the owner's old one"
sleep 0.8
shot description-claude                           # the row reads Claude's sentence, "by Claude" after it
if [ -n "$real" ]; then
  skipped "subagent strip, retry / attempts, hide a reply: they rest on the subagent and plan fixtures' replies (pointer spots and asserted text)"
else
# The subagent strip (C24b): restart the daemon on the real subagent capture (an `Agent` spawn whose
# own lines carry `parent_tool_use_id`), send a message in chat 2, and the daemon's list for chat 2
# has one finished agent (`subagent.list`, daemon memory, so a restart empties it first). The strip
# stands above chat 2's head (shot); the UI only ever reads this list, so nothing else is sent.
export FAKE_CLAUDE_FIXTURE=$root/dev/fixtures/claude/subagent.ndjson
export FAKE_CLAUDE_RESUMED_FIXTURE=$root/dev/fixtures/claude/subagent.ndjson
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
# Retry / edit attempts (C18, ADR 0016): the pointer on chat 2's last message ("agents") shows
# retry / edit / copy under it (shot); retry asks it again: the daemon stores one sibling user node
# with `resend_of` = that message and answers it. The window shows the new attempt in the old one's
# place with the pill "2/2" under the message and no window opens for the old attempt (shot); the
# pill's ‹ shows the first attempt and its answer again (shot), and sends nothing. (Pointer spots
# are the message, its retry button and the pill's ‹ in the tidied shot's camera, whose fit takes in
# chat 2's subagent strip: 13 px x 0.806 = 10.5 px lower than a fit without it. Tool rows now render
# in turn order (before the final text), so the bottom-anchored list sits 10 px lower than when tools
# came after the reply text.)
agents_id=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .content.text == "agents")][0].id')
resent_once() { q node.list '{"project_id":1}' | jq -e --argjson a "$agents_id" '[.[] | select(.content.resend_of == $a)] | length == 1' >/dev/null; }
# The message and the buttons under it are found on the screen: the thread is bottom-anchored, so where the
# message sits depends on everything above it. The buttons are right-aligned under the bubble, the retry one
# 45 px left of the bubble's middle and 28 px below it.
word_spot 400x700+900+150 "agents" || fail "attempts: the \"agents\" message is not on the screen"
agents_x=$spot_x agents_y=$spot_y
pointer_move "$agents_x" "$agents_y"              # the "agents" message (chat 2 full screen)
sleep 0.8
shot retry-hover                                  # retry / edit / copy under the message
pointer_click $((agents_x - 45)) $((agents_y + 28))   # retry, the first of the four
until_ok 15 resent_once || fail "attempts: retry did not resend \"agents\" (the buttons under the message at $agents_x,$agents_y); nodes: $(nodes)"
until_ok 30 last_reply_done || fail "attempts: the new attempt's answer did not finish; nodes: $(nodes)"
sleep 2
shot retried                                      # the same window, the pill "2/2" under "agents", no new window
count=$(q node.list '{"project_id":1}' | jq length)
word_spot 400x700+900+150 "agents" || fail "attempts: the retried \"agents\" message is not on the screen"
pointer_click $((spot_x - 87)) "$spot_y"          # the pill's ‹ ("‹ 2/2 ›" stands left of the bubble, on its row; M18)
sleep 1
park
sleep 0.5
shot first-attempt                                # "1/2": the first attempt's answer again
[ "$(q node.list '{"project_id":1}' | jq length)" = "$count" ] || fail "attempts: flipping sent something; nodes: $(nodes)"
# Hide a reply (M25): the pointer on chat 2's earlier reply ("All 3 tasks done") shows copy / hide / edit
# under it; hide (the middle one) sends `reply.update` hidden: the stored reply is marked `hidden` and its
# text is kept (the window collapses it to a line; the shot shows that).
hidden_replies() { q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "assistant" and .content.hidden == true) | .content.text[0:11]]'; }
hide_click() {
  # The last line of a reply ("Or skip chmod ...") starts with "Or" at the reply column's left edge; the reply's
  # copy / hide / edit buttons show under it on hover, the hide one (the middle) 24 px right of the "Or" and 22 px below.
  word_spot 400x500+400+160 '^Or$' || return 1
  local hx=$((spot_x + 24)) hy=$((spot_y + 22))
  pointer_move 700 450; sleep 0.8; pointer_glide "$spot_x" "$spot_y"; sleep 0.5; pointer_glide "$hx" "$hy"; sleep 0.5
  [ "$1" = 1 ] && shot reply-hover               # copy / hide / edit under the reply's text
  pointer_click "$hx" "$hy"; settle
}
reply_hidden() { [ "$(hidden_replies)" = '["All 3 tasks"]' ]; }
gesture_until reply_hidden hide_click || fail "hide: the reply's hide button did not mark it hidden (the buttons under a reply's last line not found?); hidden: $(hidden_replies)"
sleep 1; settle
shot reply-hidden                                 # the reply is one line now
no_hidden() { [ "$(hidden_replies)" = '[]' ]; }
undo_until no_hidden || fail "hide: u did not show the reply again; hidden: $(hidden_replies)"
settle
fi
# The rail's Add drawer (V7, UX `C.addView`): + opens it with Chat and View. Chat makes a third root chat
# (`branch.create`, the same call as over the socket) and selects it; View then opens an empty Views window
# in the selected chat's section, saved (`views_open`). (Chats 1 and 2 already have Views, so a View row
# on them only lights the window; the gpui tests cover that.) The drawer's rows sit level with the rail's +
# (Chat at 122,156, View at 122,191).
root_count_is 2 || fail "drawer: there are not two root chats before the drawer's Chat row"
drawer_chat() { pointer_click 32 160; sleep 0.8; pointer_move 34 162; sleep 0.4; [ "$1" = 1 ] && shot drawer; pointer_click 122 156; settle; }
three_roots() { root_count_is 3; }
gesture_until three_roots drawer_chat || fail "drawer: the Chat row (122,156) did not make a third root chat; nodes: $(nodes)"
chat3_id=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null) | .id] | max')
chat3_views_open() { q canvas.get '{"project_id":1}' | jq -e --argjson c "$chat3_id" '[.sections[] | select(.root == $c)][0].views_open == true' >/dev/null; }
! chat3_views_open || fail "drawer: chat 3's Views window is open before View was picked"
sleep 2; settle                                   # the new chat is drawn (its section known to the UI) before the next pick
drawer_view() { pointer_click 32 160; sleep 1; pointer_move 34 162; sleep 0.5; pointer_move 122 191; sleep 0.5; pointer_click 122 191; sleep 1; settle; }
gesture_until chat3_views_open drawer_view || fail "drawer: the View row (122,191) did not open chat 3's Views window; sections: $(sections_now)"
sleep 1
shot drawer-view                                  # chat 3 with its empty Views window
q node.list '{"project_id":1}' | jq -c '.[] | {id, parent_id, role, status, text: .content.text[0:60], tools: [.content.tools[]? | .name], off: .content.off_canvas}' > "$out/nodes.ndjson"
echo "e2e.sh: all checks passed" >&2
