#!/usr/bin/env bash
# Two windows of the app side by side on one daemon and one workspace: what one does, the other shows, once.
#
#   dev/scripts/test/two.sh <out-dir> [case...]
#
# One session (lib/live.sh: private sway, daemon, fake claude, no quota), window A on the left half of the screen and B on
# the right; `on A` / `on B` says which one gets the keys and whose names (names.sh) are meant. Build first. Cases:
#   message    sent from A: B shows it and its reply, once
#   drafts     half a message typed in each: each keeps its own, also while the other sends
#   card       a permission card shows in both; answered in B it is gone from both, and the CLI got one answer
#   crossed    both answer the same card at once: one answer counts, no window keeps the card
#   both       both send to one chat at once: none is lost, each is stored once (one may have to be sent again)
#   rename     the chat's name, given in A, is B's too
#   move       A moves the chat, then B moves it: B's move stands, and what A did is not taken back by a pan in B
#   clear      /clear in A empties the chat in B
#   newchat    a chat made and used in A shows in B
#   close      a chat closed in A goes from B, `u` brings it back in both
# <out>/<case>-*.png. Exits 1 when a case fails.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: two.sh <out-dir> [case...]}
shift
[ $# -gt 0 ] || set -- message drafts card crossed both rename move clear newchat close
source "$root/dev/scripts/lib/live.sh"
export CLERSE_AGY_BIN=none
live_init "$out" || exit 1
printf '#!/bin/sh\n. "%s/play.sh"\nexec "%s" "$@"\n' "$live_work" "$live_bin/clerse-fake-claude" >"$live_work/claude.sh"
chmod +x "$live_work/claude.sh"
export CLERSE_CLAUDE_BIN=$live_work/claude.sh
end() { local rc=$?; live_stop_other; (exit "$rc"); live_end; }
trap end EXIT
play() { # text | card: what the next processes of the fake do
  case $1 in
    text) echo "export FAKE_CLAUDE_FIXTURE='$root/dev/fixtures/claude/resume.ndjson' FAKE_CLAUDE_DELAY_MS=5" ;;
    card) echo "export FAKE_CLAUDE_DELAY_MS=5" ;;
  esac >"$live_work/play.sh"
}

# ---- two windows. The names of one are in its own px: B's stand half a screen to the right.
eval "$(declare -f ui_box | sed '1s/ui_box/ui_box_own/')"
ui_box() { local b; b=$(ui_box_own "$1") || return; awk -v dx="$win_dx" '{ $1 += dx; print }' <<<"$b"; }
win_dx=0 pid_a= pid_b=
on() { # A | B: it has the keyboard
  case $1 in
    A) win_dx=0 CLERSE_UI_MAP=$live_work/ui-map.json live_ui_pid=$pid_a ;;
    B) win_dx=1600 CLERSE_UI_MAP=$live_work/ui-map-b.json live_ui_pid=$pid_b ;;
  esac
  [ -z "$live_ui_pid" ] || { swaymsg -q "[pid=$live_ui_pid] focus" && sleep 0.2; }
}
live_stop_other() { [ -z "$pid_b" ] || kill "$pid_b" 2>/dev/null || true; live_ui_pid=$pid_a; }
start() {
  sway_start "$live_work" 3200 1000 1 live || return
  live_sway_pid=$sway_pid
  live_start_daemon || return
  # No process waits for the next message: each turn plays what play.sh says by then.
  q settings.set '{"scope":"global","key":"live_memory_mb","value":0}' >/dev/null
  LIVE_ARGS=$live_work/project live_launch_ui || return
  pid_a=$live_ui_pid
  live_frames & live_frames_pid=$!
  until_ok 10 live_canvas_ready || return
  on B; LIVE_ARGS=$live_work/project live_launch_ui || return
  pid_b=$live_ui_pid
  until_ok 10 live_canvas_ready || return
  on A; sleep 1
}

# ---- what is there
chat() { q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null and .content.resend_of == null) | .id] | max'; }
send() { live_focus_composer && keys "'$1'" -k Return; }
done_all() { until_ok "${1:-20}" streaming_is0; }
stored() { q node.list '{"project_id":1}' | jq --arg t "$1" '[.[] | select(.role == "user" and .content.text == $t)] | length'; }
stored_is() { [ "$(stored "$1")" = "$2" ]; }
# sees <A|B> <text> [times | some]: how often the chat's window there shows a text
sees() { local n; on "$1" && { reads "${see_in:-win-$C}" "$2" 2>/dev/null; [ -n "$ui_read" ]; } && n=$({ grep -oiE -- "$2" <<<"$ui_read" || true; } | wc -l) && if [ "${3:-1}" = some ]; then [ "$n" -gt 0 ]; else [ "$n" = "${3:-1}" ]; fi; }
both_see() { local w; for w in A B; do until_ok 8 sees $w "$1" "${2:-1}" || { bad "$w does not show \"$1\" ${2:-once}: $(tr '\n' '|' <<<"$ui_read")"; return 1; }; done; }
title_in() { ui_jq -r --argjson c "$C" '[.windows[] | select(.id == $c)][0].title'; }
title_is() { on "$1"; [ "$(title_in)" = "$2" ]; }
gone() { on "$1"; is_gone "$2"; }
bad() { echo "FAIL $case: $*"; failed=1; return 1; }

c_message() {
  play text; on A; send "pancake one" || return
  until_ok 8 stored_is "pancake one" 1 || bad "stored $(stored "pancake one") times"
  done_all || bad "the reply did not end"
  C=$(chat); both_see "pancake one"
}
c_drafts() {
  on A; live_focus_composer; keys "'apricot half'"
  on B; live_focus_composer; keys "'walnut half'"
  sleep 0.5; live_shot drafts-both.png
  sees A "apricot half" && sees B "walnut half" || bad "a draft is not in its window"
  on B; keys -k Return; until_ok 8 stored_is "walnut half" 1 || bad "B's was not sent"
  done_all || bad "B's turn did not end"
  both_see "walnut half"
  sees A "apricot half" || bad "A's draft is gone"
  sees B "apricot half" 0 || bad "A's draft is in B"
  on A; live_focus_composer; keys -k Return; until_ok 8 stored_is "apricot half" 1 || bad "A's was not sent"
  done_all || bad "A's turn did not end"
  both_see "apricot half"
}
no_card() { gone A perm-card && gone B perm-card; }
answers() { grep -c '"type":"control_response"' "$FAKE_CLAUDE_LOG"; }
card() { # <text>: a card in both windows
  play card; on A; send "$1" || return
  on A; wait_for perm-card 10 || return
  on B; wait_for perm-card 10 || return
}
# Its card is ready for a key: the composer is left first, and after that the app waits 0.6 s again.
ready() { on "$1"; live_card_takes_keys && sleep 0.7; }
c_card() {
  local n; n=$(answers)
  card "ask me first" || bad "no card in both" || return
  live_shot card-both.png
  ready B; keys y
  until_ok 8 no_card || bad "the card stays"
  done_all || bad "the turn did not end"
  live_shot card-after.png
  [ "$(($(answers) - n))" = 1 ] || bad "the CLI got $(($(answers) - n)) answers"
}
c_crossed() {
  local n; n=$(answers)
  card "ask me twice" || bad "no card in both" || return
  ready A; ready B
  keys y; swaymsg -q "[pid=$pid_a] focus"; keys n
  until_ok 8 no_card || bad "the card stays"
  done_all || bad "the turn did not end"
  [ "$(($(answers) - n))" = 1 ] || bad "the CLI got $(($(answers) - n)) answers"
  sleep 0.5; live_shot crossed-after.png
}
c_both() {
  play text
  on A; live_focus_composer; keys "'left hand'"; on B; live_focus_composer; keys "'right hand'"
  keys -k Return; swaymsg -q "[pid=$pid_a] focus"; keys -k Return
  # The daemon takes one turn at a time for a chat: a message it refused is still in its box.
  sleep 2; done_all || bad "the first of the two turns did not end"
  live_shot both-first.png
  on A; stored_is "left hand" 1 || { echo "both: A's again"; keys -k Return; }
  on B; stored_is "right hand" 1 || { echo "both: B's again"; keys -k Return; }
  until_ok 15 stored_is "left hand" 1 || bad "A's: $(stored "left hand")"
  until_ok 15 stored_is "right hand" 1 || bad "B's: $(stored "right hand")"
  sleep 1; done_all || bad "a turn did not end"
  # Both to the same reply: the later one may be a branch beside.
  local see_in=chat-section-$C
  both_see "left hand" some; both_see "right hand" some # a branch has it in its title too
  live_shot both-after.png
}
c_rename() {
  on A; keys -k Escape; dblclick_on "win-$C/win-title" && wait_for "win-$C/rename-$C" || return
  keys -M ctrl a -m ctrl -s 200 Renamed -s 200 -k Return
  until_ok 6 title_is A Renamed || bad "A: $(title_in)"
  until_ok 6 title_is B Renamed || bad "B: $(title_in)"
}
place() { q canvas.get '{"project_id":1}' | jq -c --argjson c "$C" '[.sections[]? | select(.root == $c) | [.x, .y] | map(round)][0]'; }
place_not() { [ "$(place)" != "$1" ]; }
camera() { q canvas.get '{"project_id":1}' | jq -c .camera; }
camera_not() { [ "$(camera)" != "$1" ]; }
c_move() {
  local at a b cam
  at=$(place)
  on A; keys -k Escape; drag_to "chat-section-$C/section-title" 90,40; until_ok 6 place_not "$at" || bad "A's move was not stored"
  a=$(place)
  on B; keys -k Escape; pointer_move 2300 960; sleep 2; cam=$(camera); pointer_wheel 15 3 # a pan stores the camera
  until_ok 6 camera_not "$cam" || bad "the wheel in B did not pan: $cam"
  [ "$(place)" = "$a" ] || bad "a pan in B took A's move back: $a, now $(place)"
  live_shot move-panned.png
  pointer_wheel -15 3; sleep 1 # the title is on the screen again
  on B; drag_to "chat-section-$C/section-title" 60,70; until_ok 6 place_not "$a" || bad "B's move was not stored"
  sleep 1; b=$(place); live_shot move-after.png
  echo "place: $at, A $a, B $b"
}
c_clear() {
  on A; live_focus_composer; keys "'/clear'" -s 400 -k Return -s 400
  live_shot clear-a.png
  is_gone clear-confirm || keys -k Return
  until_ok 8 sees B "pancake" 0 || bad "B still shows the old text"
  until_ok 8 sees A "pancake" 0 || bad "A still shows the old text"
  live_shot clear-after.png
}
c_newchat() {
  play text; on A; keys -k Escape; local n; n=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)] | length')
  click_on rail-New && click_on add-drawer/add-row-0 || return
  sleep 1; send "second chat" || return
  until_ok 8 stored_is "second chat" 1 || bad "not stored" || return
  done_all || bad "its turn did not end"
  C=$(q node.list '{"project_id":1}' | jq '[.[] | select(.content.text == "second chat")][0].id')
  on B; until_ok 8 ui_is --argjson c "$C" 'any(.windows[]; .id == $c)' || bad "B has no window of it: $(ui_jq -c .windows)"
  live_shot newchat-after.png
}
has_window() { on "$1"; ui_is --argjson c "$C" 'any(.windows[]; .id == $c)'; }
no_window() { ! has_window "$1"; }
c_close() {
  on A; keys -k Escape; click_on "win-$C/win-close-frame-$C"; sleep 1; live_shot close-a.png
  until_ok 6 no_window A || bad "A still has it"
  until_ok 6 no_window B || bad "B still has it"
  on A; keys u; until_ok 6 has_window A || bad "u did not bring it back"
  until_ok 6 has_window B || bad "not back in B"
  live_shot close-after.png
}

start || { echo "two: no session"; exit 1; }
all=0 C=1
for case; do
  failed=0
  "c_$case" || bad "stopped early"
  kill -0 "$pid_a" && kill -0 "$pid_b" || bad "a window died"
  if [ "$failed" = 0 ]; then echo "PASS $case"; else all=1; live_shot "$case-failed.png"; fi
done
exit "$all"
