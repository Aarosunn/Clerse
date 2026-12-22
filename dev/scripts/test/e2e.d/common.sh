#!/usr/bin/env bash
# What the parts of test/e2e.sh share, and how one runs: common.sh <part> <out-dir> (e2e.sh calls it). It sources
# <part>.sh, whose lines run from top to bottom under `set -e`: the first check that fails ends the part.
# Fixed names: chat0, reply0 (the first chat and its reply), branch0 (a branch of it), as the seeds below set them.
set -eEuo pipefail
e2e_part=${1:?usage: common.sh <part> <out-dir>}
root=$(cd "$(dirname "$0")/../../../.." && pwd)
source "$root/dev/scripts/lib/live.sh"

real=${E2E_REAL:-}
p_hello=hello p_second=second p_plan=plan p_third=third p_fourth=fourth
slash_model=mo # the real CLI may list skills that start with `mo` above /model (list order), so type it whole
if [ -n "$real" ]; then
  p_hello="Use the Write tool to create note.txt containing the word hello, then say done."
  p_second="Use the Write tool to create second.txt containing the word two, then say done."
  p_plan="Call TaskCreate three times for tasks a, b and c, mark each completed with TaskUpdate, then say done."
  p_third="Reply with the single word third and use no tools."
  p_fourth="Reply with the single word fourth and use no tools."
  slash_model=model
fi
fixtures=$root/dev/fixtures/claude
# How long a check waits for what the app draws. A debug build shapes and draws text it has not shown before slowly: with
# every part and the compiles of a busy machine beside it, single frames took 6 s, and it takes no key or event meanwhile.
patience=20
export DRIVE_WAIT=$patience DRIVE_STILL=$patience
# The part chat watches turns stream at the usual pace; in the others a turn only has to end.
[ "$e2e_part" = chat ] || export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-10}

# ---- shots, failure, the end
e2e_n=0
shot() { # shot <name>: <out>/NN-<name>.png; the log says when
  e2e_n=$((e2e_n + 1))
  echo "$e2e_part: $1 at $SECONDS s"
  live_shot "$(printf '%02d' $e2e_n)-$1.png"
}
fail() { echo "$e2e_part: FAIL: $*" >&2; exit 1; }
skipped() { echo "$e2e_part: $*" >>"$(dirname "$live_out")/skipped.txt"; echo "$e2e_part: skipped with the real claude: $*" >&2; }
e2e_err=
trap 'e2e_err="${BASH_SOURCE[0]##*/}:$LINENO: $BASH_COMMAND"' ERR
e2e_end() {
  local rc=$?
  trap - ERR
  set +e
  if [ "$rc" != 0 ]; then
    [ -z "$e2e_err" ] || echo "$e2e_part: stopped at $e2e_err" >&2
    shot failed 2>/dev/null
    echo "$e2e_part: nodes: $(nodes)" >&2
    cp "$CLERSE_UI_MAP" "$live_out/failed-ui-map.json" 2>/dev/null
  fi
  live_stop
  [ "$rc" != 0 ] || [ ! -s "$live_out/FAILED" ] || { echo "$e2e_part: the app or the daemon died: $(<"$live_out/FAILED")" >&2; rc=1; }
  [ "$rc" != 0 ] || echo "$e2e_part: all checks passed in $SECONDS s"
  exit "$rc"
}

# ---- checks (functions, so until_ok asks again at each try)
wait_ok() { # wait_ok <seconds> <check...>: until_ok; a real model answers in seconds, not milliseconds
  local t=$1
  shift
  [ -z "$real" ] || t=$((t * 4))
  until_ok "$t" "$@"
}
list() { q node.list '{"project_id":1}'; }
canvas_now() { q canvas.get '{"project_id":1}'; }
node_count_is() { [ "$(list | jq length)" = "$1" ]; }
root_count_is() { [ "$(list | jq '[.[] | select(.parent_id == null)] | length')" = "$1" ]; }
views_are() { [ "$(q view.list '{"project_id":1}' | jq length)" = "$1" ]; }
mode_of() { q chat.get_mode "{\"node_id\":$1}" | jq -r .mode; }
mode_is() { [ "$(mode_of "$1")" = "$2" ]; }
allows() { grep -c '"behavior":"allow"' "$FAKE_CLAUDE_LOG" 2>/dev/null || true; }
last_reply() { list | jq '[.[] | select(.role == "assistant")] | last | .id'; }
last_reply_done() { nodes_ok '[.[] | select(.role == "assistant")] | last | .status == "done"'; }
# asked <text>: the id of the message with that text (its first attempt); fails while there is none.
asked() { list | jq -e --arg t "$1" '[.[] | select(.role == "user" and .content.text == $t)][0].id // empty'; }
answered() { # answered <text>: that message was sent once and the last reply is done
  list | jq -e --arg t "$1" '[.[] | select(.role == "user" and .content.text == $t)] | length == 1' >/dev/null && last_reply_done
}
sent_count() { list | jq '[.[] | select(.role == "user" and .content.text != "")] | length'; }
# The section of chat0 as saved ("null": none), and the zoom the app draws the canvas at.
section_now() { canvas_now | jq -c --argjson r "$chat0" '[.sections[]? | select(.root == $r)][0]'; }
section_is() { [ "$(section_now)" = "$1" ]; }
sections_now() { canvas_now | jq -c '[.sections // [] | sort_by(.root)[]]'; }
sections_are() { [ "$(sections_now)" = "$1" ]; }
drawn_zoom() { ui_jq .zoom; }
# A real turn runs on for seconds after its card is answered or its node appears: wait it out.
real_idle() { [ -z "$real" ] || wait_ok 30 streaming_is0 || fail "a real turn did not end"; }
# retitle <node> <title>: with the real claude the title derived from its longer prompt, replaced by the fake run's.
retitle() {
  [ -z "$real" ] ||
    q chat.update "{\"node_id\":$1,\"title\":\"$2\",\"by\":\"owner\"}" | jq -e .id >/dev/null ||
    fail "could not retitle node $1"
}

# ---- seeds: what a part starts from, made over the socket before the app starts (live_start <seed...>)
# seed_turn <node> <prompt>: one turn, its cards allowed, waited out; prints its message's id.
seed_turn() {
  local node id
  node=$(q turn.send "$(jq -nc --argjson n "$1" --arg p "$2" '{node_id: $n, prompt: $p}')" | jq -e .user_node.id) || return
  for _ in $(seq 1200); do
    for id in $(q events.subscribe '{"project_id":1}' | jq -r '.[].request_id'); do
      q permission.respond "{\"request_id\":\"$id\",\"decision\":\"allow\"}" >/dev/null
    done
    streaming_is0 && { echo "$node"; return 0; }
    sleep 0.1
  done
  echo "seed: the turn \"$2\" did not end" >&2
  return 1
}
seed_project() { q project.add "{\"path\":\"$live_work/project\"}" | jq -e .id >/dev/null; }
# seed_chat <prompt>: the project and chat0 with one finished turn; reply0 is its reply.
seed_chat() {
  seed_project && seed_turn "$(q branch.create '{"project_id":1}' | jq .id)" "$1" >/dev/null || return
  chat0=$(root_id) reply0=$(last_reply)
  retitle "$chat0" hello
}
# seed_branch: seed_chat, and branch0 under its reply with one finished turn. `branch.create` marks it as a branch
# (`branch_head`), as when `b` makes one: a lone answer to a reply would else be the chat going on.
seed_branch() {
  seed_chat "$p_hello" || return
  branch0=$(seed_turn "$(q branch.create "{\"project_id\":1,\"parent_id\":$reply0}" | jq .id)" "$p_second") || return
  retitle "$branch0" second
}
# open_canvas: the app starts on the Hub; the project's row is the only one and lit, so one click opens its canvas.
open_canvas() { click_on ws-row-0 && wait_ui '.view == "Canvas" and (.windows | length > 0)' && wait_still; }

# ---- the canvas
park() { live_park; }
# undo_until <check...>: one `u` (Esc first: it is a letter while a field has the keys), then the check holds.
undo_until() { keys -k Escape -s 300 u && until_ok $patience "$@"; }
# is_left_of <name> <name>: the first is drawn further left.
is_left_of() { [ "$(at "$1" 0 0 | cut -d' ' -f1)" -lt "$(at "$2" 0 0 | cut -d' ' -f1)" ]; }
# box_at_left_of <name>: the held thing's landing box stands at that window's left edge and is no wider than it (not
# at the held thing's own place, where a drag starts it).
box_at_left_of() {
  local box
  box=$(ui_box "$1") || { ui_unknown "$1"; return 1; }
  wait_ui "($(jq -Rc 'split(" ") | map(tonumber)' <<<"$box")) as \$w | any(.marks[]; .name == \"landing-box\"
    and (.x - \$w[0] | fabs) <= 12 and .w <= \$w[2])"
}
# full_screen <chat>: its arrows fill the canvas with it, where text and buttons are drawn at their real size.
full_screen() {
  click_on "win-$1/win-max-frame-$1" && wait_ui "any(.windows[]; .id == $1 and .expanded)" && wait_still
}
# type_in <text>: into the focused window's composer, without sending it. The text must hold no single quote.
type_in() { live_focus_composer && keys "'$1'"; }
send() { live_send "$1"; }

trap e2e_end EXIT
live_init "$2" ${real:+--real}
[ -z "${E2E_TRACE:-}" ] || { exec 9>"$live_out/trace.log"; BASH_XTRACEFD=9; PS4="+ \$EPOCHREALTIME \${BASH_SOURCE##*/}:\$LINENO "; set -x; }
source "$root/dev/scripts/test/e2e.d/$e2e_part.sh"
