#!/usr/bin/env bash
# The app loses its connection at the moment of a call: nothing is asked twice and nothing is lost.
#
#   dev/scripts/test/cut.sh <out-dir> [case...]
#
# A session per case (lib/live.sh: private sway, daemon, fake claude, no quota) with a socket between app and daemon that
# breaks at a chosen call (lib/cut.py). Each case does it twice: "after", the daemon has the call and its answer is lost, and
# "before", the call never got there. After: what was asked runs, once, and no box holds it. Before: the text is back in
# its box (a card asks again), and the same key brings it there, once. Build first. Cases:
#   send       a message
#   edit       an edit of a sent message
#   btw        a side question
#   yes        "y" to a permission card
#   no         "no, because ..." to a card: the reason
# <out>/<case>/<after|before>-*.png. Exits 1 when a case fails.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
lib=$root/dev/scripts/lib
out=${1:?usage: cut.sh <out-dir> [case...]}
shift
[ $# -gt 0 ] || set -- send edit btw yes no
# A session each: an app that is let go of again and again waits ever longer before it comes back.
if [ $# -gt 1 ]; then
  rc=0
  for case; do bash "$0" "$out" "$case" || rc=1; done
  exit "$rc"
fi
case=$1
source "$root/dev/scripts/lib/live.sh"
export CLERSE_AGY_BIN=none
live_init "$out/$case" || exit 1
printf '#!/bin/sh\n. "%s/play.sh"\nexec "%s" "$@"\n' "$live_work" "$live_bin/clerse-fake-claude" >"$live_work/claude.sh"
chmod +x "$live_work/claude.sh"
export CLERSE_CLAUDE_BIN=$live_work/claude.sh
cut_pid=
end() { local rc=$?; [ -z "$cut_pid" ] || kill "$cut_pid"; (exit "$rc"); live_end; }
trap end EXIT
# A card for a command (only that one takes a reason), then the end of the turn.
cat >"$live_work/ask.ndjson" <<'JSON'
{"type":"system","subtype":"init","session_id":"s","model":"m"}
{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}
{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"t1","input":{"command":"ls"}}}
{"type":"result","subtype":"success","is_error":false,"result":"ok","session_id":"s"}
JSON
play() { # text | ask
  case $1 in
    text) echo "export FAKE_CLAUDE_FIXTURE='$root/dev/fixtures/claude/resume.ndjson' FAKE_CLAUDE_DELAY_MS=5" ;;
    ask) echo "export FAKE_CLAUDE_FIXTURE='$live_work/ask.ndjson' FAKE_CLAUDE_DELAY_MS=5" ;;
  esac >"$live_work/play.sh"
}
start() {
  sway_start "$live_work" 1600 1000 1 live || return
  live_sway_pid=$sway_pid
  live_start_daemon || return
  q settings.set '{"scope":"global","key":"live_memory_mb","value":0}' >/dev/null
  python3 "$lib/cut.py" "$live_work" & cut_pid=$!
  until_ok 5 test -S "$live_work/cut.sock" || return
  local real=$CLERSE_SOCKET
  export CLERSE_SOCKET=$live_work/cut.sock
  LIVE_ARGS=$live_work/project live_launch_ui || return
  export CLERSE_SOCKET=$real
  live_frames & live_frames_pid=$!
  until_ok 10 live_canvas_ready || return
  play text; live_send "first words"; until_ok 10 user_n "first words" 1 && done_all
}
bad() { echo "FAIL $case $when: $*"; failed=1; return 1; }
cut() { echo "$1 $when" >"$live_work/cut"; }
is_cut() { [ ! -e "$live_work/cut" ]; }
done_all() { until_ok "${1:-20}" streaming_is0; }
user_n() { [ "$(q node.list '{"project_id":1}' | jq --arg t "$1" '[.[] | select(.role == "user" and .status != "draft" and .content.text == $t)] | length')" = "$2" ]; }
aside_n() { [ "$(q aside.list '{"project_id":1}' | jq --arg t "$1" '[.[] | select(.question == $t)] | length')" = "$2" ]; }
box() { reads "$1" "${2:0:10}" 2>/dev/null; } # not its end, where the caret stands
# settled: it is cut, and the app has read everything again.
settled() {
  until_ok 10 is_cut || bad "the call never came" || return
  until_ok 10 back || bad "the app did not come back" || return
  sleep 1; live_shot "$when-back.png"
}
back() { tac "$live_work/cut.log" | sed "/ \(after\|before\)$/q" | grep -q "^canvas.get"; }
empty() { ! box composer-box "$1" && [ -n "$ui_read" ]; } # read, and something else is in it: its placeholder

c_send() {
  local t="$when plum"
  cut turn.send; live_send "$t"; settled || return
  if [ "$when" = before ]; then
    user_n "$t" 0 || bad "the daemon has it"
    box composer-box "$t" || bad "not back in the box: $ui_read" || return
    keys -k Return
  fi
  until_ok 10 user_n "$t" 1 || bad "it is not there once"
  sleep 1; empty "$t" || bad "still in the box"
  done_all || bad "the turn did not end"
}
c_edit() {
  local t="$when cherry" m
  wait_for win-1/msg-1-0 || return
  m=$(ui_names '^win-1/msg-1-[0-9]+$' | tail -1)
  hover_on "$m" 0.98 0.5; wait_for "$m/edit-${m##*/msg-}" && sleep 0.4 && click_on "$m/edit-${m##*/msg-}" || return
  wait_for edit-form || return
  cut turn.resend; keys -M ctrl a -m ctrl "'$t'" -k Return; settled || return
  if [ "$when" = before ]; then
    user_n "$t" 0 || bad "the daemon has it"
    box composer-box "$t" || bad "not back in the box: $ui_read" || return
    live_focus_composer; keys -k Return
  fi
  until_ok 10 user_n "$t" 1 || bad "it is not there once"
  nodes_ok "any(.[]; .content.text == \"$t\" and .content.resend_of != null)" || bad "not in the place of the old one"
  sleep 1; empty "$t" || bad "still in the box"
  done_all || bad "the turn did not end"
}
c_btw() {
  local t="$when walnut"
  keys -k Escape -s 300 B; wait_for btw-panel && sleep 0.6 || return
  cut aside.ask; keys "'$t'" -k Return; settled || return
  if [ "$when" = before ]; then
    aside_n "$t" 0 || bad "the daemon has it"
    box btw-panel "$t" || bad "not back in the panel: $ui_read" || return
    click_on btw-panel; sleep 0.3 # its box: the canvas has the keys since it was asked
    keys -k Return
  fi
  until_ok 10 aside_n "$t" 1 || bad "it is not there once"
  sleep 2; live_shot "$when-after.png"
  aside_n "$t" 1 || bad "asked twice"
  keys -k Escape -s 300 -k Escape
}
answers() { grep -c '"type":"control_response"' "$FAKE_CLAUDE_LOG"; }
ask() { play ask; live_send "ask $case $when"; wait_for perm-card 10 && live_card_takes_keys && sleep 0.7; }
answered_once() { [ "$(($(answers) - had))" = 1 ]; }
c_yes() {
  local had; had=$(answers)
  ask || return
  cut permission.respond; keys y; settled || return
  if [ "$when" = before ]; then
    ui_box perm-card >/dev/null || bad "the card is gone" || return
    live_card_takes_keys; sleep 0.7; keys y
  fi
  wait_gone perm-card || bad "the card stays"
  done_all || bad "the turn did not end"
  answered_once || bad "the CLI got $(($(answers) - had)) answers"
}
c_no() {
  local had t="$when because"; had=$(answers)
  ask || return
  keys r; sleep 0.5; cut permission.respond; keys "'$t'" -k Return; settled || return
  if [ "$when" = before ]; then
    ui_box perm-card >/dev/null || bad "the card is gone" || return
    live_card_takes_keys; sleep 0.7; keys r; sleep 0.5
    box perm-card "$t" || bad "the reason is not there again: $ui_read" || return
    live_shot "$when-again.png"
    keys -k Return
  fi
  wait_gone perm-card || bad "the card stays"
  done_all || bad "the turn did not end"
  answered_once || bad "the CLI got $(($(answers) - had)) answers"
  grep '"type":"control_response"' "$FAKE_CLAUDE_LOG" | tail -1 | grep -q "$t" || bad "the CLI did not get the reason"
  empty "$t" || bad "the reason arrived, and stands in the message box too"
}

start || { echo "cut: no session"; exit 1; }
all=0
for when in after before; do
  failed=0
  "c_$case" || bad "stopped early"
  kill -0 "$live_ui_pid" || bad "the app died"
  if [ "$failed" = 0 ]; then echo "PASS $case $when"; else all=1; live_shot "$when-failed.png"; fi
  play text
done
cp "$live_work/cut.log" "$live_out/"
exit "$all"
