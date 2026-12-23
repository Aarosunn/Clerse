#!/usr/bin/env bash
# The break-it pass: rough handling of the real window, one long session with the sampler on.
#
#   dev/scripts/test/break.sh <out-dir> [--real] [minutes] [--cases=a,b,c] [--jobs=N]   (default 60 minutes, all cases)
#
# --jobs=N deals the cases over N sessions run side by side (each has its own sway, daemon and data) into
# <out>/job<i>/, then merges their rows into <out>/break.csv. A busy machine slows the app: read a
# "no frame within 10 s" from a parallel pass next to a run of that case alone.
#
# One session (dev/scripts/lib/live.sh: private sway, daemon, app, 10 s sampler, motion ON). A list of cases
# runs once through the REAL WINDOW (the virtual keyboard and pointer, swaymsg for window resizes); while
# time is left the quick cases repeat as further rounds, so the sampler also sees a long-running session.
# Each case ends with the same four checks, and any failed one makes the case FAIL with evidence:
#   - the app and the daemon are still alive (the sampler's FAILED file stays empty),
#   - the app draws a frame within 10 s of input (a pointer wiggle changes the canvas under it),
#   - every message the case typed and sent is stored as a user node (none lost),
#   - no assistant node is stuck `streaming` after the case's own wait.
# A case <name>_kill is <name> with the daemon killed (SIGKILL) at its roughest moment and started again.
# After the session, a process the daemon started that still runs is a FAIL ("leftover"). Exits 1 when any case failed.
# <out>/break.csv: case,round,status,detail,shot. <out>/summary.md, <out>/soak.md, <out>/samples.csv.
# Fake claude (default): the deny fixture replays (a Write card per turn) for card cases, a 800-chunk
# stream fixture for streaming cases, a text-only one for the 400-message thread. --real: the real claude
# (haiku, capped) answers short prompts; cases that need a card or a 400-turn thread run on
# the fake for that case only (the daemon restarts with it), never on the real one.
# --real spends quota: it needs CLERSE_REAL=1 and runs under dev/scripts/lib/realrun.py (ledger lock, $50
# check, the spend recorded in docs/status/cost-ledger.csv at exit), one session at a time (no --jobs).
# Env: LIVE_REAL_MAX (processes allowed in --real, $0.50 each, default 80).
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: break.sh <out-dir> [--real] [minutes]}
shift
orig_args=("$@")
real=
minutes=60
jobs=1
for a in "$@"; do
  case $a in
    --real) real=--real ;;
    --jobs=*[!0-9]* | --jobs= | --jobs=0) echo "break.sh: --jobs takes a number of sessions" >&2; exit 2 ;;
    --jobs=*) jobs=${a#--jobs=} ;;
    --cases=*) LIVE_CASES=${a#--cases=}; LIVE_CASES=${LIVE_CASES//,/ } ;;
    *[!0-9]*) echo "break.sh: unknown argument $a" >&2; exit 2 ;;
    *) minutes=$a ;;
  esac
done
all_cases="drag_outside drag_esc drag_20x resize_during_drag fast_typing odd_keys send_while_running stop_midstream resize_during_stream zoom_limits_stream clear_during_turn permission_timeout oversize_attachment daemon_kill socket_removed clear_midstream two_branches fold_asking branch_gone_busy undo_redo_burst clear_midstream_kill two_branches_kill fold_asking_kill branch_gone_busy_kill undo_redo_burst_kill long_thread 12_chats"
quick_cases="fast_typing odd_keys send_while_running stop_midstream drag_esc drag_20x resize_during_stream zoom_limits_stream clear_during_turn clear_midstream two_branches fold_asking undo_redo_burst"
# --cases=a,b,c (or LIVE_CASES="a b c") runs just those cases once (proof runs); LIVE_QUICK sets the repeated ones.
[ -z "${LIVE_CASES:-}" ] || all_cases=$LIVE_CASES
[ -z "${LIVE_QUICK:-}" ] || quick_cases=$LIVE_QUICK
if [ -n "$real" ] && [ "$jobs" -gt 1 ]; then
  echo "break.sh: --real runs one session at a time (real runs share one ledger lock); drop --jobs" >&2
  exit 2
fi
if [ "$jobs" -gt 1 ]; then
  read -ra cases <<<"$all_cases"
  mkdir -p "$out"
  for ((j = 0; j < jobs && j < ${#cases[@]}; j++)); do
    group= again=
    for ((i = j; i < ${#cases[@]}; i += jobs)); do
      group+="${cases[i]} "
      [[ " $quick_cases " != *" ${cases[i]} "* ]] || again+="${cases[i]} "
    done
    LIVE_CASES=$group LIVE_QUICK=${again:-$group} "$0" "$out/job$j" $real "$minutes" >"$out/job$j.log" 2>&1 &
  done
  wait
  {
    echo 'case,round,status,detail,shot'
    for d in "$out"/job*/; do
      j=$(basename "$d")
      if [ -f "$d/break.csv" ]; then
        tail -n +2 "$d/break.csv" | sed "s#,break/\([^,]*\)\$#,$j/break/\1#"
      else
        echo "session_$j,0,FAIL,\"the session did not start, see $j.log\","
      fi
    done
    for c in "${cases[@]}"; do
      grep -qs "^$c," "$out"/job*/break.csv || echo "$c,0,FAIL,\"its session ended before it\","
    done
  } >"$out/break.csv"
  grep -v ',PASS,' "$out/break.csv" | tail -n +2
  echo "$(grep -c ',PASS,' "$out/break.csv") PASS, $(grep -c ',FAIL,' "$out/break.csv") FAIL: $out/break.csv"
  ! grep -q ',FAIL,' "$out/break.csv"
  exit
fi
# shellcheck source=lib/live.sh
source "$root/dev/scripts/lib/live.sh"
export LIVE_FRAME_GAP=0.5 # ui_idle waits for a quiet app, and here the motion is on
[ -z "$real" ] || live_real_guard test/break.sh "${LIVE_REAL_MAX:-80}" "$out" bash "$0" "$out" "${orig_args[@]}"
live_init "$out" $real || exit 1
mkdir -p "$live_out/break"
printf 'case,round,status,detail,shot\n' >"$live_out/break.csv"
: >"$live_work/sent.txt"
python3 "$root/dev/scripts/lib/perf.py" gen-stream "$live_work/stream.ndjson"
fake_bin=$live_bin/clerse-fake-claude
real_bin=${CLERSE_CLAUDE_BIN}
trap 'live_stop' EXIT
live_start || exit 1
live_add_project || exit 1

detail=
round=1
fail() { detail=$*; return 1; }
# ---------------------------------------------------------------- daemon profiles
daemon_with() { # <bin> <fixture|-> <delay-ms>
  live_stop_daemon term
  export CLERSE_CLAUDE_BIN=$1
  if [ "$2" = - ]; then unset FAKE_CLAUDE_FIXTURE; else export FAKE_CLAUDE_FIXTURE=$2; fi
  export FAKE_CLAUDE_DELAY_MS=$3 FAKE_CLAUDE_LOG=$live_work/fake.log
  live_start_daemon || return 1
  sleep 4 # the app reconnects
  ui_idle 30 || echo "break: the app was still busy 30 s after the daemon restarted" >&2
}
profile_now=
profile() { # cards | stream | slow | text | default   (default: the real claude with --real, else the cards fixture)
  [ "$1" = "$profile_now" ] && return 0
  profile_now=$1
  case $1 in
    cards) daemon_with "$fake_bin" - 40 ;;
    stream) if [ -n "$real" ]; then daemon_with "$real_bin" - 0; else daemon_with "$fake_bin" "$live_work/stream.ndjson" 10; fi ;;
    slow) if [ -n "$real" ]; then daemon_with "$real_bin" - 0; else daemon_with "$fake_bin" "$live_work/stream.ndjson" 60; fi ;; # ~48 s: still streaming when a debug app that lags gets to the Stop
    text) daemon_with "$fake_bin" "$root/dev/fixtures/claude/resume.ndjson" 0 ;;
    default) if [ -n "$real" ]; then daemon_with "$real_bin" - 0; else daemon_with "$fake_bin" - 40; fi ;;
  esac
}
# Every prompt differs from all earlier ones (a later round repeats the cases): "is it stored" must not be answered by an old node.
stream_prompt() { if [ -n "$real" ]; then echo "Count from 1 to 150, one number per line, nothing else."; else echo "stream please $RANDOM"; fi; }
msg() { if [ -n "$real" ]; then echo "Say only: ok$1r$round"; else echo "msg$1r$round"; fi; }

# ---------------------------------------------------------------- helpers
# ui_idle [seconds]: the app's CPU stays under 40 % for two seconds running (a quiet app with the motion on spends 3 to 15 %, an app
# working through a long chat or a stream 100 %), so what is typed or pressed now is read at once, not behind a backlog.
ui_idle() {
  local end t0 t1 hz quiet=0
  hz=$(getconf CLK_TCK)
  end=$(($(date +%s) + ${1:-30}))
  while [ "$(date +%s)" -lt "$end" ]; do
    t0=$(awk '{ print $14 + $15 }' "/proc/$live_ui_pid/stat" 2>/dev/null) || return 1
    sleep 1
    t1=$(awk '{ print $14 + $15 }' "/proc/$live_ui_pid/stat" 2>/dev/null) || return 1
    if [ $(((t1 - t0) * 100 / hz)) -lt 40 ]; then quiet=$((quiet + 1)); else quiet=0; fi
    [ "$quiet" -ge 2 ] && return 0
  done
  return 1
}
# find_tab: TX TY = the middle of the chat's section title, by which the whole section is dragged; it must stand still: a
# window still gliding to its place is not where the press will be.
find_tab() {
  wait_rest "$(tab)" && look_for_tab && return 0
  fail "the chat's section title is not on screen, or it does not come to rest"
  return 1
}
tab() { echo "chat-section-$(root_id)/section-title"; }
look_for_tab() { TX= TY=; read -r TX TY < <(at "$(tab)" 2>/dev/null); [ -n "$TX" ]; }
# drag_slow X1 Y1 X2 Y2: hover, rest 0.3 s (a press straight after a hover is lost, see e2e.sh `grab`), press, glide, release.
drag_slow() { pointer_hover "$1" "$2"; sleep 0.3; pointer_down; pointer_glide "$3" "$4"; pointer_up; }
# tab_corner: where the section title begins, also where the edge of the canvas cuts it off (its middle moves then).
tab_corner() { ui_jq -r --arg path "$(tab)" '.marks[] | select(.path == $path) | .bounds[:2] | map(round) | @tsv'; }
# whole_title: scroll the canvas until all of the section title shows (undo can leave it half above the edge): the app lets
# nobody drag a title to there again, so a drag back would not end where it began.
whole_title() {
  local i
  for i in $(seq 10); do
    ui_is --arg path "$(tab)" '.marks[] | select(.path == $path) | .bounds[1] >= 20' && return 0
    pointer_hover 250 500; pointer_wheel -15; wait_rest "$(tab)" || return
  done
  return 1
}
# tab_at X Y: the chat's section title begins at X,Y (to 2 px).
tab_at() {
  local x y
  read -r x y < <(tab_corner) && [ $((x - $1)) -ge -2 ] && [ $((x - $1)) -le 2 ] && [ $((y - $2)) -ge -2 ] && [ $((y - $2)) -le 2 ]
}
# drag_seen X1 Y1 X2 Y2: a drag of the tab, then wait until the window is drawn where it was let go: the next press is aimed
# at what is on screen, not at where a busy app has yet to draw it.
drag_seen() {
  local x y
  read -r x y < <(tab_corner) || return
  drag_slow "$@"
  until_ok 8 tab_at $((x + $3 - $1)) $((y + $4 - $2))
}
# send_msg <text>: Enter focuses the composer, ctrl+a + BackSpace empties it (a stopped turn puts its text back there), then the text and Enter.
# A text that could not be typed counts as sent all the same: lost_messages then fails the case.
send_msg() {
  echo "$1" >>"$live_work/sent.txt"
  live_focus_composer || { fail "the composer did not take the keys for \"$1\""; return 1; }
  keys -M ctrl a -m ctrl -k BackSpace -s 200 "'$1'" -k Return
}
cvs() { q canvas.get '{"project_id":1}'; }
# where the chat stands in the saved layout: its section once arranged, else its window placement
secpos() { cvs | jq -c '[[(.sections // [])[] | [.x, .y]], [(.windows // [])[] | [.x, .y]]]'; }
# window_seen: a chat's head is on screen, wherever the window stands
window_seen() { look_for_tab; [ -n "$TX" ]; }
relaunch_ui() { # the app again, the canvas opened from the Hub
  live_stop_ui; live_launch_ui
  sleep 2
  click_on ws-row-0
  until_ok 10 window_seen
}
ensure_window() { # a case that lost the window must not take the later ones with it
  window_seen && return 0
  undo_all
  window_seen && return 0
  # the camera a fresh chat opens with at 1600x1000: without one the app fits the canvas at 100 %
  q canvas.set '{"project_id":1,"layout":{"camera":{"x":-102.4444,"y":-11.3333,"zoom":0.9},"windows":[]}}' >/dev/null
  relaunch_ui
}
pending_gt0() { [ "$(pending_n)" != 0 ]; }
pending_n() { q events.subscribe '{"project_id":1}' | jq length; }
claude_n() { live_sampler count "$live_work"; }
claude_is() { [ "$(claude_n)" = "$1" ]; }
# quiesce <seconds>: answer waiting cards with y until no turn streams. For 0.6 s after a card appears the app drops keys, Esc
# in the text box too: y is pressed once the box is left, else it would be text.
quiesce() {
  local i
  for i in $(seq $(($1 * 2))); do
    [ "$(streaming_count)" = 0 ] && return 0
    [ "$(pending_n)" != 0 ] && sleep 0.7 && leave_composer 1 2>/dev/null && keys y
    sleep 0.5
  done
  return 1
}
streaming_started() { [ "$(streaming_count)" -ge 1 ]; }
has_text() { q node.list '{"project_id":1}' | jq -e --arg t "$1" 'any(.[]; .role == "user" and .content.text == $t)' >/dev/null; }
focus_composer() { live_focus_composer; }
undo_all() { keys -k Escape -s 300 -k u -k u -k u -k u; sleep 1; }
# resize_output <W>x<H>: and the app has drawn itself in that size.
resize_output() {
  swaymsg -q output HEADLESS-1 resolution "$1" && wait_ui ".size == [${1%x*}, ${1#*x}]" 20 || { fail "the app was not drawn at $1"; return 1; }
}

# ---------------------------------------------------------------- cases
c_fast_typing() {
  profile text
  local t="the quick brown fox jumps over the lazy dog 0123456789 abcdefghijklmnopqrstuvwxyz $round"
  live_focus_composer; keys -d 2 "'$t'" -k Return -k Return -k Return -k Return -k Return
  echo "$t" >>"$live_work/sent.txt"
  until_ok 15 has_text "$t" || { fail "the fast-typed message is not stored as typed; stored user texts: $(q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "user") | .content.text]')"; return 1; }
  [ "$(q node.list '{"project_id":1}' | jq --arg t "$t" '[.[] | select(.role == "user" and .content.text == $t)] | length')" = 1 ] ||
    { fail "an Enter burst sent the message more than once"; return 1; }
  quiesce 20 || { fail "the turn did not end"; return 1; }
  detail="typed at 2 ms per key, 5 Enter presses: one message, stored exactly"
}
c_odd_keys() {
  profile text
  local before after i
  before=$(nodes | jq length)
  keys -k Escape
  for i in $(seq 25); do keys -k Escape -k u -M ctrl r -m ctrl -k u -k u; done
  for i in $(seq 8); do keys -k u -k u -k u -k u -k u -k u -k u -k u -k u -k u; done
  for i in $(seq 8); do keys -M ctrl r -m ctrl -M ctrl r -m ctrl -M ctrl r -m ctrl -M ctrl r -m ctrl -M ctrl r -m ctrl; done
  sleep 1
  after=$(nodes | jq length)
  [ "$before" = "$after" ] || { fail "canvas undo keys changed the chat: $before -> $after nodes"; return 1; }
  cvs | jq -e . >/dev/null || { fail "canvas.get no longer answers"; return 1; }
  detail="Esc/u/ctrl-r x ~350, undo past the start: nodes unchanged ($after), layout answers"
}
c_send_while_running() {
  profile cards
  local a b
  a=$(msg 1) b=$(msg 2)
  send_msg "$a"
  until_ok 15 has_text "$a" || { fail "first message not stored"; return 1; }
  until_ok 15 streaming_started || { fail "no turn started"; return 1; }
  focus_composer
  send_msg "$b"
  sleep 1
  quiesce 60 || { fail "turns did not end: $(nodes | cut -c1-300)"; return 1; }
  until_ok 30 has_text "$b" || { fail "the message sent while a turn ran was lost; users: $(nodes | cut -c1-300)"; return 1; }
  quiesce 60 || { fail "second turn did not end"; return 1; }
  detail="second message sent during a running turn: stored, both turns ended"
}
# press_stop: the stop square of the chat's composer.
press_stop() { click_on "win-$(root_id)/composer-stop"; }
last_stopped() { nodes_ok '[.[] | select(.role == "assistant")] | last | .status == "error"'; }
c_stop_midstream() { # the stop square, then ctrl+c in the text box
  profile slow
  local t by left=
  for by in square ctrl-c; do
    t=$(stream_prompt)
    send_msg "$t"
    until_ok 20 streaming_started || { fail "no stream started (for $by)"; return 1; }
    sleep 1.5
    claude_is 1 || { fail "$(claude_n) processes counted while a reply streams, not 1"; return 1; }
    if [ $by = square ]; then press_stop || { fail "no stop square on screen while a reply streams"; return 1; }; else focus_composer; keys -M ctrl c -m ctrl; fi
    until_ok 10 streaming_is0 || { fail "$by did not stop the turn"; return 1; }
    last_stopped || { fail "$by: the turn ran to its end, it was not stopped"; return 1; }
    # The one process of the chat may wait for the next message; told to keep none, it goes.
    [ "$(claude_n)" -le 1 ] || { fail "$(claude_n) processes of one chat run after $by"; return 1; }
    q settings.set '{"scope":"global","key":"live_memory_mb","value":0}' >/dev/null
    until_ok 5 claude_is 0 || left="$(live_sampler left "$live_work")"
    q settings.set '{"scope":"global","key":"live_memory_mb","value":null}' >/dev/null
    [ -z "$left" ] || { fail "after $by, 5 s after the daemon was told to keep no process, there runs: $left"; return 1; }
  done
  detail="the stop square and ctrl+c each stopped a streaming turn; its process went when none was to be kept"
}
secpos_not() { [ "$(secpos)" != "$1" ]; }
c_drag_outside() { # let go beside the app's window (a 400 px strip of bare output is made on its right), then at its corner
  profile default
  local a b to
  undo_all
  swaymsg -q 'gaps right current set 400'; sleep 1.5
  for to in "1500 600" "1198 998"; do
    find_tab || break
    a=$(secpos)
    pointer_hover $TX $TY; sleep 0.4; pointer_down
    pointer_glide 700 300; pointer_glide $to 20
    pointer_up
    until_ok 8 secpos_not "$a" || true
    b=$(secpos)
    [ "$a" != "$b" ] || { fail "released at $to: the move was not saved ($b)"; break; }
    keys -k Escape -s 300 -k u
    until_ok 8 secpos_not "$b" || { fail "released at $to: u did not take the move back ($b)"; break; }
    detail+="released at $to: $a -> $b, undone to $(secpos); "
  done
  swaymsg -q 'gaps right current set 0'; sleep 1.5
  [[ $detail == *"1198 998: "*undone* ]]
}
c_drag_esc() {
  profile default
  local a b
  undo_all
  ensure_window
  find_tab || return 1
  a=$(secpos)
  pointer_hover $TX $TY; sleep 0.4; pointer_down
  pointer_glide $((TX + 150)) $((TY + 153)) 15
  sleep 0.5
  local x0=$TX
  find_tab; [ "$TX" != "$x0" ] || { pointer_up; fail "the control drag moved nothing: this case proved nothing"; return 1; }
  keys -k Escape -s 200
  sleep 0.5
  live_shot break/drag_esc-held.png
  pointer_up
  sleep 1.5
  b=$(secpos)
  detail="drag cancelled by Esc: section $a -> $b"
  [ "$a" = "$b" ] || { fail "Esc did not cancel the drag: section $a -> $b"; undo_all; return 1; }
  find_tab && [ "$TX" = "$x0" ] || { fail "Esc saved nothing, but the window is not back at its place"; return 1; }
}
c_drag_20x() {
  profile default
  local a b i x y
  ensure_window
  whole_title || { fail "the section title does not come on the screen whole"; return 1; }
  find_tab || return 1
  x=$TX y=$TY
  drag_seen $x $y $((x + 200)) $((y + 103)) || { fail "the control drag did not move the window: this case proved nothing"; return 1; }
  drag_seen $((x + 200)) $((y + 103)) $x $y || { fail "the control drag back did not move the window"; return 1; }
  sleep 1.5 # the layout is saved once the window rests
  a=$(secpos)
  for i in $(seq 20); do
    drag_seen $x $y $((x + 200)) $((y + 103)) || { fail "drag $i out: the window was not drawn where it was let go within 8 s"; undo_all; return 1; }
    drag_seen $((x + 200)) $((y + 103)) $x $y || { fail "drag $i back: the window was not drawn where it was let go within 8 s"; undo_all; return 1; }
  done
  sleep 2
  b=$(secpos)
  detail="20 drags out and back, each seen to land: section $a -> $b"
  [ "$a" = "$b" ] || { fail "the card did not come back to its place: $a -> $b"; undo_all; return 1; }
  [ "$a" != "[[],[]]" ] || { fail "the control drag saved nothing: this case proved nothing"; return 1; }
}
c_resize_during_drag() {
  profile default
  find_tab || return 1
  pointer_hover $TX $TY; sleep 0.4; pointer_down
  pointer_glide 800 200 8
  resize_output 1300x800 || { resize_output 1600x1000; pointer_up; return 1; }
  pointer_glide 780 220 6
  resize_output 1600x1000 || { pointer_up; return 1; }
  pointer_glide 700 150 6
  pointer_up
  sleep 1.5
  detail="output resized 1600x1000 -> 1300x800 -> 1600x1000 under a held drag"
  undo_all
}
c_resize_during_stream() {
  profile stream
  local t
  t=$(stream_prompt)
  send_msg "$t"
  until_ok 20 streaming_started || { fail "no stream started"; return 1; }
  resize_output 1100x700 && resize_output 1900x1100 && resize_output 1600x1000 || { swaymsg -q output HEADLESS-1 resolution 1600x1000; return 1; }
  quiesce 90 || { fail "the stream did not end after the resizes"; return 1; }
  detail="output resized three times while a reply streamed; the turn ended"
}
# press_batch NAME N: N presses of the zoom bar's button NAME.
press_batch() { local i; for i in $(seq "$2"); do click_on "$1"; done; }
# settle_ui: the daemon ends a reply long before the app has drawn it and read the presses made meanwhile; wait for the app to go
# quiet (up to 3 min) and keep the time it took in caught_up.
caught_up=0
settle_ui() {
  local t=$SECONDS
  ui_idle 180 || { fail "the app was still busy 180 s after the reply ended"; return 1; }
  caught_up=$((SECONDS - t))
}
# saved_zoom: the camera the app saved (it saves 1 s after the camera rests, so read it once the reply has ended and a moment has passed).
saved_zoom() { sleep 3; cvs | jq '.camera.zoom'; }
c_zoom_limits_stream() {
  profile stream
  local t z0 z1
  t=$(stream_prompt)
  send_msg "$t"
  until_ok 20 streaming_started || { fail "no stream started"; return 1; }
  press_batch bar-ZoomOut 14 # seven presses reach 20 %; the other seven are past the limit
  quiesce 90 || { fail "the stream did not end"; return 1; }
  settle_ui || return 1
  z0=$(saved_zoom)
  send_msg "$t again"
  until_ok 20 streaming_started || { fail "no second stream started"; return 1; }
  press_batch bar-ZoomIn 30 # nine presses from 20 % reach 200 %; the rest are past the limit
  quiesce 90 || { fail "the second stream did not end"; return 1; }
  settle_ui || return 1
  z1=$(saved_zoom)
  # 100 %, then one step out: the 90 % the next cases' positions are for. Each within the 10 s a frame may take.
  click_on bar-ZoomReset && wait_ui '.zoom == 1 and (.moving | not)' 10 || { fail "10 s after a press on 100 % the zoom was $(ui_jq .zoom)"; return 1; }
  click_on bar-ZoomOut && wait_ui '.zoom > 0.89 and .zoom < 0.91 and (.moving | not)' 10 || { fail "10 s after a step out from 100 % the zoom was $(ui_jq .zoom)"; return 1; }
  awk -v a="$z0" -v b="$z1" 'BEGIN { exit !(a >= 0.199 && a <= 0.21 && b >= 1.99 && b <= 2.001) }' ||
    { fail "zoom limits were $z0 (want 0.2) and $z1 (want 2.0)"; return 1; }
  detail="zoom clamped at $z0 and $z1 with presses past each limit while a reply streamed (the app needed ${caught_up}s after the replies to work through the presses)"
}
c_clear_during_turn() {
  profile cards
  local t
  t=$(msg 3)
  send_msg "$t"
  until_ok 15 streaming_started || { fail "no turn started"; return 1; }
  focus_composer
  keys -s 200 /clear -s 500 -k Return
  sleep 2
  quiesce 60 || { fail "turn stuck after /clear: $(nodes | cut -c1-300)"; return 1; }
  detail="/clear typed during a turn: nothing hung, turn ended; users now $(user_count)"
}
c_permission_timeout() {
  profile cards
  q settings.set '{"scope":"global","key":"permission_timeout_secs","value":10}' >/dev/null
  local t
  t=$(msg 4)
  send_msg "$t"
  until_ok 15 pending_gt0 || { fail "no card appeared"; return 1; }
  sleep 16
  live_shot break/permission-timeout.png
  local rc=0
  [ "$(pending_n)" = 0 ] || { fail "the card was still pending 16 s after a 10 s timeout"; rc=1; }
  if [ $rc = 0 ]; then quiesce 30 || { fail "the turn did not end after the timeout"; rc=1; }; fi
  q settings.set '{"scope":"global","key":"permission_timeout_secs","value":60}' >/dev/null
  [ $rc = 0 ] && detail="a card left alone for 16 s timed out (10 s setting); the turn ended"
  return $rc
}
# attach_send <node> <bytes> <prompt>: turn.send with one `file` attachment of that many bytes over the socket (a drop from
# another app cannot be made in a headless sway); prints the answer's error object, or `ok <assistant node>`.
attach_send() {
  local data
  data=$(head -c "$2" /dev/zero | tr '\0' 'a')
  printf '{"id":1,"method":"turn.send","params":{"node_id":%s,"prompt":"%s","attachments":[{"kind":"file","name":"big.txt","data":"%s"}]}}\n' "$1" "$3" "$data" |
    socat -t5 - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -r 'select(.id == 1) | if .error then (.error | tostring) else "ok \(.result.assistant_node)" end'
}
c_oversize_attachment() {
  profile default
  local tip small big before after
  tip=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id')
  # control: an attachment just under the limit is accepted, so a refusal below is the size and nothing else
  small=$(attach_send "$tip" 200000 "attach small")
  case $small in ok\ *) ;; *) fail "a 200 KB file attachment (under the 256 KB limit) was refused: $small"; return 1 ;; esac
  quiesce 60 || { fail "the control turn did not end"; return 1; }
  tip=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id')
  before=$(q node.list '{"project_id":1}' | jq length)
  big=$(attach_send "$tip" 300000 "attach big")
  case $big in *bad_request*"over 262144 bytes"*) ;; *) fail "a 300 KB file attachment was not refused for its size: $big"; return 1 ;; esac
  after=$(q node.list '{"project_id":1}' | jq length)
  [ "$before" = "$after" ] || { fail "the refused attachment still left nodes behind: $before -> $after"; return 1; }
  detail="200 KB attachment accepted, 300 KB refused by the daemon (bad_request, size), no node created by the refusal; sent over the socket"
}
node_status() { q node.list '{"project_id":1}' | jq -r --argjson n "$1" '.[] | select(.id == $n) | .status'; }
node_done() { [ "$(node_status "$1")" = done ]; }
c_long_thread() {
  profile text
  local i last c rootn ans try
  rootn=$(root_id)
  last=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id')
  for i in $(seq 400); do
    # a node is `done` a moment before its chat takes the next turn: `busy` is tried again for 10 s
    for try in $(seq 20); do
      ans=$(printf '{"id":1,"method":"turn.send","params":{"node_id":%s,"prompt":"thread %s"}}\n' "$last" "$i" |
        socat -t5 - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1)')
      [ "$(jq -r '.error.code // empty' <<<"$ans")" = busy ] || break
      sleep 0.5
    done
    last=$(jq -c '.result.assistant_node.id' <<<"$ans")
    [ -n "$last" ] && [ "$last" != null ] || { fail "turn.send $i from node ${last:-?} gave no assistant node: ${ans:0:300}"; return 1; }
    until_ok 20 node_done "$last" || { fail "turn $i did not end: node $last is $(node_status "$last")"; return 1; }
  done
  c=$(q node.list '{"project_id":1}' | jq length)
  focus_composer
  keys -k Escape -s 300
  keys -d 5 "$(printf 'k%.0s' $(seq 400))" -s 300 "$(printf 'j%.0s' $(seq 400))"
  sleep 2
  detail="400 more turns on one chat ($c nodes), scrolled up and down with 400 k then 400 j"
}
roots_n() { q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)] | length'; }
# new_chat: the rail's + opens a menu, its Chat entry adds a chat root.
new_chat() {
  local before
  before=$(roots_n)
  click_on rail-New && click_on add-drawer/add-row-0 && until_ok 6 roots_gt "$before"
}
roots_gt() { [ "$(roots_n)" -gt "$1" ]; }
c_12_chats() {
  # the text fixture: a turn waiting on a permission card holds a turn slot (max_concurrent_turns, 10), so twelve such chats could
  # not all send
  profile text
  local i n
  for i in $(seq 12); do
    if [ "$i" -gt 1 ]; then new_chat || { fail "chat $i: the rail's + then Chat made no new chat ($(roots_n) chat roots)"; return 1; }; fi
    send_msg "$(msg "c$i")"
    until_ok 20 has_text "$(msg "c$i")" || { fail "chat $i: message not stored"; return 1; }
    until_ok 20 streaming_is0 || { fail "chat $i: its turn did not end"; return 1; }
  done
  quiesce 120 || { fail "turns did not all end"; return 1; }
  n=$(q node.list '{"project_id":1}' | jq '[.[] | select(.parent_id == null)] | length')
  [ "$n" -ge 12 ] || { fail "only $n chat roots after opening 12"; return 1; }
  detail="$n chats opened from the rail, each sent a prompt, all turns ended"
}
c_daemon_kill() {
  profile stream
  local t pid_before
  t=$(stream_prompt)
  send_msg "$t"
  until_ok 20 streaming_started || { fail "no stream started"; return 1; }
  sleep 2
  live_stop_daemon kill
  sleep 3
  live_shot break/daemon-killed.png
  ui_responsive 10 || { fail "the app stopped drawing with the daemon gone"; return 1; }
  [ "$(claude_n)" = 0 ] || { fail "$(claude_n) claude process(es) left after the daemon was killed (SIGKILL)"; return 1; }
  live_start_daemon || { fail "daemon did not restart"; return 1; }
  sleep 5
  [ "$(streaming_count)" = 0 ] || { fail "the interrupted turn is still streaming after the restart"; return 1; }
  live_shot break/daemon-restarted.png
  send_msg "$(msg 5)"
  until_ok 30 has_text "$(msg 5)" || { fail "after the restart the app could not send: the message was not stored"; return 1; }
  quiesce 90 || { fail "turn after restart did not end"; return 1; }
  detail="daemon SIGKILLed mid-stream: app kept drawing, interrupted turn closed, new message sent after restart"
}
c_socket_removed() {
  profile default
  rm -f "$CLERSE_SOCKET"
  sleep 4
  live_shot break/socket-removed.png
  ui_responsive 10 || { fail "the app stopped drawing with the socket file gone"; return 1; }
  live_stop_daemon term
  live_start_daemon || { fail "daemon did not restart"; return 1; }
  sleep 5
  send_msg "$(msg 6)"
  until_ok 30 has_text "$(msg 6)" || { fail "after the socket came back the app could not send"; return 1; }
  quiesce 60 || { fail "turn did not end"; return 1; }
  detail="socket file removed under a running app: it kept drawing; after a daemon restart a message went through"
}

# ---- what v0.2.0 brought: two windows at work, shells, /clear and folds, each also with the daemon killed at that moment
branch_heads() { q node.list '{"project_id":1}' | jq -c '[.[] | select(.content.branch_head and (.content.docked | not)) | .id] | sort'; }
drawn_branches() { ui_jq -c '[.windows[] | select(.kind == "Branch") | .id] | sort'; }
# agree: the app draws the branches the daemon has.
agree() { [ "$(drawn_branches)" = "$(branch_heads)" ]; }
leave_composer() { ui_is '.typing == null' || { keys -k Escape && wait_ui '.typing == null' "${1:-}"; }; } # [seconds]
select_window() { click_on "win-$1/composer-box" && wait_ui "any(.windows[]; .id == $1 and .selected)"; }
streaming_is() { [ "$(streaming_count)" = "$1" ]; }
none_drawn() { local names; names=$(ui_names "$1") && [ -z "$names" ]; } # <regex of names>
no_stop_drawn() { none_drawn 'composer-stop$'; }
follows() { # the app draws a title given over the socket
  local t="t$RANDOM"
  q chat.update "{\"node_id\":$(root_id),\"title\":\"$t\",\"by\":\"owner\"}" >/dev/null
  wait_ui "any(.sections[]; .title == \"$t\")" 2
}
# branch_off: b on a finished reply of the first chat; new_branch is its id. The case takes it away again with drop_branch.
branch_off() {
  local had
  select_window "$(root_id)" && leave_composer && wait_still || { fail "the chat could not be selected"; return 1; }
  had=$(drawn_branches)
  keys -k G -s 200 b
  wait_ui "[.windows[] | select(.kind == \"Branch\") | .id] - $had | length == 1" || { fail "b opened no branch"; return 1; }
  new_branch=$(ui_jq "[.windows[] | select(.kind == \"Branch\") | .id] - $had | .[0]")
  wait_still
}
# to_branch <text>: a message into the new branch.
to_branch() { branch_text=$1; select_window "$new_branch" && send_msg "$1" || { fail "the branch took no message"; return 1; }; }
# goes_with_branch: the branch is about to be deleted; its message is there, and is no loss afterwards.
goes_with_branch() {
  has_text "$branch_text" || { fail "the branch's message was not stored"; return 1; }
  grep -vxF -- "$branch_text" "$live_work/sent.txt" >"$live_work/sent.keep"
  mv "$live_work/sent.keep" "$live_work/sent.txt"
}
drop_branch() {
  goes_with_branch || return 1
  q node.delete "{\"node_id\":$new_branch}" >/dev/null
  until_ok 10 agree || { fail "the deleted branch is still drawn"; return 1; }
}
# killed: SIGKILL to the daemon now, a new one, and all that must hold whatever ran.
killed() {
  live_stop_daemon kill
  sleep 1
  ui_responsive 10 || { fail "the app stopped drawing with the daemon gone"; return 1; }
  [ "$(claude_n)" = 0 ] || { fail "$(claude_n) claude process(es) left after the daemon was killed"; return 1; }
  live_start_daemon || { fail "the daemon did not start again"; return 1; }
  until_ok 20 follows || { fail "the app does not follow the new daemon"; return 1; }
  [ "$(streaming_count)" = 0 ] || { fail "a turn still streams after the restart"; return 1; }
  [ "$(pending_n)" = 0 ] || { fail "a request still waits after the restart"; return 1; }
  [ "$(q shell.running '{}')" = "[]" ] || { fail "a shell is said to run after the restart: $(q shell.running '{}')"; return 1; }
  until_ok 10 no_stop_drawn || { fail "the app still offers Stop after the restart"; return 1; }
  none_drawn 'perm-card$' || { fail "the app still draws a card after the restart"; return 1; }
  until_ok 10 agree || { fail "the app draws the branches $(drawn_branches), the daemon has $(branch_heads)"; return 1; }
}
# goes_on: the first chat takes a message and answers it.
goes_on() {
  local t
  t=$(msg "on$RANDOM")
  select_window "$(root_id)" || { fail "the chat could not be selected afterwards"; return 1; }
  send_msg "$t" && until_ok 20 has_text "$t" || { fail "the next message was not stored"; return 1; }
  quiesce 90 || { fail "the next turn did not end"; return 1; }
}
epoch() { q node.list '{"project_id":1}' | jq "[.[] | select(.id == $(root_id))][0].content.window_session_epoch // 0"; }
epoch_is() { [ "$(epoch)" = "$1" ]; }

c_clear_midstream() { # [kill]
  profile slow
  local before
  before=$(epoch)
  send_msg "$(stream_prompt)"
  until_ok 20 streaming_is 1 || { fail "no stream started"; return 1; }
  keys -s 200 /clear -s 500 -k Return -s 500
  has_text /clear && { fail "/clear went out as a message"; return 1; }
  if [ "${1:-}" = kill ]; then
    killed || return 1
  else
    [ "$(streaming_count)" = 0 ] || press_stop || { fail "no stop square after /clear"; return 1; }
    until_ok 10 streaming_is0 || { fail "the turn could not be stopped after /clear"; return 1; }
  fi
  profile text
  if epoch_is "$before"; then # refused while the turn ran: now it works
    live_focus_composer && keys -M ctrl a -m ctrl -k BackSpace -s 200 /clear -s 500 -k Return
  fi
  until_ok 10 epoch_is $((before + 1)) || { fail "/clear moved the session from $before to $(epoch), not by one"; return 1; }
  wait_still
  goes_on || return 1
  detail="/clear typed while a reply streamed${1:+, then the daemon killed}: session $before -> $(epoch), the next message was answered"
}
c_two_branches() { # [kill]
  profile text
  send_msg "$(msg two)" && until_ok 20 has_text "$(msg two)" && quiesce 30 || { fail "the first turn did not end"; return 1; }
  branch_off || return 1
  profile slow
  to_branch "$(stream_prompt)" || return 1
  until_ok 20 streaming_is 1 || { fail "no stream in the branch"; return 1; }
  select_window "$(root_id)" && send_msg "$(stream_prompt)" || { fail "the chat took no message beside its branch"; return 1; }
  until_ok 20 streaming_is 2 || { fail "the chat and its branch do not stream together"; return 1; }
  if [ "${1:-}" = kill ]; then
    killed || return 1
  else
    click_on "win-$new_branch/composer-stop" || { fail "no stop square in the branch"; return 1; }
    until_ok 10 streaming_is 1 || { fail "Stop in the branch left $(streaming_count) turns"; return 1; }
    press_stop && until_ok 10 streaming_is0 || { fail "Stop in the chat did not end its turn"; return 1; }
  fi
  profile text
  goes_on || return 1
  drop_branch || return 1
  detail="a chat and its branch streamed together${1:+, the daemon was killed}: each ended, the chat went on"
}
c_fold_asking() { # [kill]
  profile cards
  local w
  w=win-$(root_id)
  send_msg "$(msg fold)"
  until_ok 15 pending_gt0 || { fail "no request came"; return 1; }
  live_card_takes_keys "$w" || { fail "the card is not drawn, or Esc does not leave the text box"; return 1; }
  wait_still
  click_on "$w/win-min-frame-$(root_id)" || { fail "no fold button"; return 1; }
  wait_gone "$w/perm-card" || { fail "the card is still drawn in the folded chat"; return 1; }
  wait_still
  live_shot break/fold_asking-folded.png
  [ "$(pending_n)" = 1 ] || { fail "the fold answered the request"; return 1; }
  [ "${1:-}" != kill ] || killed || return 1
  click_on "$w/win-min-frame-$(root_id)" || { fail "no unfold button"; return 1; }
  wait_for "$w/composer-box" || { fail "the chat did not unfold"; return 1; }
  if [ "${1:-}" != kill ]; then
    live_answer_card y "$w" || { fail "the card did not come back with the chat"; return 1; }
    until_ok 10 pending_is 0 || { fail "y did not answer the request"; return 1; }
  fi
  quiesce 30 || { fail "the turn did not end"; return 1; }
  goes_on || return 1
  detail="folded while it asked${1:+, the daemon killed}, unfolded: the card could be answered, the chat went on"
}
# shell_stream: a turn that leaves the command b1 running and then streams.
shell_stream() {
  printf 'said by b1\n' >"$live_work/tasks/b1.output"
  jq -nc --arg out "$live_work/tasks/b1.output" '
    {type: "system", subtype: "init", session_id: "s", model: "m"},
    {type: "assistant", parent_tool_use_id: null, session_id: "s", message: {content: [{type: "tool_use", id: "toolu_b1",
      name: "Bash", input: {command: "run b1", run_in_background: true}}]}},
    {type: "system", subtype: "task_started", task_id: "b1", tool_use_id: "toolu_b1", description: "Wait",
      is_backgrounded: true, task_type: "local_bash"},
    {type: "user", parent_tool_use_id: null, session_id: "s", message: {role: "user", content: [{type: "tool_result",
      tool_use_id: "toolu_b1", is_error: false, content: "Command running in background"}]},
      tool_use_result: {backgroundTaskId: "b1", backgroundOutputPath: $out}}'
  grep -v '"init"' "$live_work/stream.ndjson"
}
shells_run() { [ "$(q shell.running '{}' | jq length)" = "$1" ]; }
c_branch_gone_busy() { # [kill]
  profile text
  send_msg "$(msg gone)" && until_ok 20 has_text "$(msg gone)" && quiesce 30 || { fail "the first turn did not end"; return 1; }
  branch_off || return 1
  shell_stream >"$live_work/shell-stream.ndjson"
  export FAKE_CLAUDE_SHELLS=$live_work/tasks
  daemon_with "$fake_bin" "$live_work/shell-stream.ndjson" 60
  unset FAKE_CLAUDE_SHELLS
  profile_now=
  to_branch "$(stream_prompt)" || return 1
  until_ok 20 shells_run 1 && until_ok 10 streaming_is 1 || { fail "the branch has no shell and stream"; return 1; }
  goes_with_branch || return 1
  leave_composer; wait_still
  keys u
  wait_for question-sheet || { fail "u did not ask about the running shell"; return 1; }
  click_on question-sheet/shells-leave || { fail "no \"leave\" in the question"; return 1; }
  branch_away() { [ "$(branch_heads | jq "index($new_branch)")" = null ]; }
  until_ok 10 branch_away || { fail "the branch was not deleted"; return 1; }
  until_ok 10 streaming_is0 || { fail "the deleted branch still streams"; return 1; }
  shells_run 1 || { fail "\"leave\" did not leave the shell"; return 1; }
  if [ "${1:-}" = kill ]; then
    killed || return 1
  else
    q shell.stop "$(q shell.running '{}' | jq -c '{shell_id: .[0].id}')" >/dev/null
    until_ok 10 shells_run 0 || { fail "the shell of the deleted branch cannot be stopped"; return 1; }
  fi
  until_ok 10 agree || { fail "the app draws the branches $(drawn_branches), the daemon has $(branch_heads)"; return 1; }
  profile text
  goes_on || return 1
  detail="a branch with a stream and a running shell deleted${1:+, the daemon killed}: the turn ended, the shell was left and is over now"
}
c_undo_redo_burst() { # [kill]
  profile text
  send_msg "$(msg burst)" && until_ok 20 has_text "$(msg burst)" && quiesce 30 || { fail "the first turn did not end"; return 1; }
  branch_off || return 1
  profile slow
  to_branch "$(stream_prompt)" || return 1
  until_ok 20 streaming_is 1 || { fail "no stream in the branch"; return 1; }
  leave_composer
  keys -k u -M ctrl r -m ctrl -k u -M ctrl r -m ctrl -k u -M ctrl r -m ctrl -k u -M ctrl r -m ctrl -k u -M ctrl r -m ctrl
  [ "${1:-}" != kill ] || killed || return 1
  sleep 2
  until_ok 15 agree || { fail "after the burst the app draws the branches $(drawn_branches), the daemon has $(branch_heads)"; return 1; }
  quiesce 60 || { fail "a turn still streams after the burst"; return 1; }
  local back=
  if ! has_text "$branch_text"; then # the burst was cut short with the branch undone
    [ "${1:-}" = kill ] || { fail "the burst ended without the branch"; return 1; }
    leave_composer; keys -M ctrl r -m ctrl
    until_ok 10 has_text "$branch_text" || { fail "ctrl+r does not bring back the branch that was undone when the daemon died"; return 1; }
    until_ok 10 agree || { fail "the branch that came back is not drawn"; return 1; }
    back=", ctrl+r brought the branch back"
  fi
  profile text
  goes_on || return 1
  detail="u and ctrl+r five times each while the branch streamed${1:+, the daemon killed}: app and daemon agree on $(branch_heads)$back"
  drop_branch
}
for c in clear_midstream two_branches fold_asking branch_gone_busy undo_redo_burst; do
  eval "c_${c}_kill() { c_$c kill; }"
done

# ---------------------------------------------------------------- runner
# A chat with content first: a still empty New chat window is not saved when it is moved, so drag cases need a turn.
warmup() {
  profile text
  send_msg warmup
  until_ok 20 has_text warmup || { echo "break: the warm-up message was not stored" >&2; return 1; }
  quiesce 30 || { echo "break: the warm-up turn did not end" >&2; return 1; }
  profile default || { echo "break: the daemon did not start again" >&2; return 1; }
  sleep 2
}
record() { # case status detail shot
  local d=${3//\"/\'}
  d=${d//$'\n'/ }
  printf '%s,%s,%s,"%s",%s\n' "$1" "$round" "$2" "$d" "${4:-}" >>"$live_out/break.csv"
  echo "[$2] $1 (round $round) $d" >&2
}
warmup || { record warmup FAIL "no chat with content to work on: no case was run" ""; exit 1; }
lost_messages() { # texts typed and sent that are no longer a user node; they are dropped from the list so one loss fails one case
  local t lost= keep=$live_work/sent.keep
  : >"$keep"
  while IFS= read -r t; do
    [ -n "$t" ] || continue
    if has_text "$t"; then echo "$t" >>"$keep"; else lost+="\"$t\" "; fi
  done <"$live_work/sent.txt"
  mv "$keep" "$live_work/sent.txt"
  echo "$lost"
}
recover() { # a dead app or daemon: start it again so later cases run, and judge them by themselves
  [ -n "$live_daemon_pid" ] && kill -0 "$live_daemon_pid" 2>/dev/null || live_start_daemon || true
  [ -n "$live_ui_pid" ] && kill -0 "$live_ui_pid" 2>/dev/null || relaunch_ui || true
  live_forget
}
run_case() {
  local name=$1 fn=c_$1 rc shot="break/$1-$round.png" lost why died=
  detail=
  ensure_window || echo "break: no window before $name" >&2
  ui_idle 30 || echo "break: the app was still busy 30 s before $name" >&2
  wait_still || echo "break: the canvas was not at rest before $name" >&2 # a restarted app fades in: keys then are lost
  "$fn"
  rc=$?
  sleep 0.5
  live_shot "$shot" 2>/dev/null
  cp "$CLERSE_UI_MAP" "$live_out/${shot%.png}.map.json" 2>/dev/null
  why=
  if live_failed || ! live_pids_alive; then died=1 why="the app or the daemon crashed ($(tail -n1 "$live_out/FAILED" 2>/dev/null))"; fi
  if [ -z "$why" ] && ! ui_responsive 10; then
    # Evidence for the report: a busy app that catches up is a different finding from one that never draws again.
    local t0=$SECONDS
    why="no frame within 10 s of input after the case"
    if ui_responsive 80; then why+=" (a frame came $((SECONDS - t0 + 10)) s after the input)"; else why+=" (none within 90 s)"; fi
  fi
  lost=$(lost_messages)
  [ -z "$lost" ] || why+="${why:+; }lost messages: $lost"
  if [ -z "$why" ] && [ "$(streaming_count)" != 0 ]; then
    sleep 20
    [ "$(streaming_count)" = 0 ] || { why="a turn is stuck streaming 20 s after the case"; live_stuck "$name round $round: $why"; }
  fi
  if [ $rc = 0 ] && [ -z "$why" ]; then record "$name" PASS "$detail" "$shot"; else record "$name" FAIL "${detail:+$detail; }$why" "$shot"; fi
  if [ -n "$died" ]; then recover; fi
}

end=$(($(date +%s) + minutes * 60))
for c in $all_cases; do run_case "$c"; done
while [ "$(date +%s)" -lt "$end" ]; do
  round=$((round + 1))
  for c in $quick_cases; do
    [ "$(date +%s)" -lt "$end" ] || break
    run_case "$c"
  done
done

# ---------------------------------------------------------------- end: no claude left behind
rounds=$round
live_stop
trap - EXIT
if [ -s "$live_out/leftover.txt" ]; then
  round=0
  record leftover_processes FAIL "processes still running after the session: $(wc -l <"$live_out/leftover.txt") (listed in leftover.txt, then stopped)" ""
else
  round=0
  record leftover_processes PASS "no process of the daemon left after the session ended" ""
fi
if live_failed; then record session FAIL "$(tail -n1 "$live_out/FAILED")" ""; fi
{
  echo "# Break pass: $(basename "$live_out") ($([ -n "$real" ] && echo real || echo fake) claude, $minutes min budget, $rounds rounds)"
  echo
  awk -F, 'NR > 1 { c[$3]++ } END { for (k in c) printf "- %s: %d\n", k, c[k] }' "$live_out/break.csv" | sort
  echo
  echo "## Failures"
  awk -F, 'NR > 1 && $3 == "FAIL"' "$live_out/break.csv" | sed 's/^/- /'
  echo
  echo "See soak.md for memory, CPU, crashes, stuck turns and leftover processes."
} >"$live_out/summary.md"
cat "$live_out/summary.md"
! grep -q ',FAIL,' "$live_out/break.csv"
