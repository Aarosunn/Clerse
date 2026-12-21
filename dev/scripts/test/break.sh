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
# runs once through the REAL WINDOW (wtype keys, the virtual pointer, swaymsg for window resizes); while
# time is left the quick cases repeat as further rounds, so the sampler also sees a long-running session.
# Each case ends with the same four checks, and any failed one makes the case FAIL with evidence:
#   - the app and the daemon are still alive (the sampler's FAILED file stays empty),
#   - the app draws a frame within 10 s of input (a pointer wiggle changes the screen),
#   - every message the case typed and sent is stored as a user node (none lost),
#   - no assistant node is stuck `streaming` after the case's own wait.
# After the session, `claude` processes still carrying the session's socket are a FAIL ("leftover").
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
all_cases="drag_outside drag_esc drag_20x resize_during_drag fast_typing odd_keys send_while_running stop_midstream resize_during_stream zoom_limits_stream fold_streaming clear_during_turn permission_timeout oversize_attachment daemon_kill socket_removed long_thread 12_chats"
quick_cases="fast_typing odd_keys send_while_running stop_midstream drag_esc drag_20x resize_during_stream zoom_limits_stream fold_streaming clear_during_turn"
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
  } >"$out/break.csv"
  grep -v ',PASS,' "$out/break.csv" | tail -n +2
  echo "$(grep -c ',PASS,' "$out/break.csv") PASS, $(grep -c ',FAIL,' "$out/break.csv") FAIL: $out/break.csv"
  exit 0
fi
# shellcheck source=lib/live.sh
source "$root/dev/scripts/lib/live.sh"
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
# find_tab: TX TY = a point on the chat's folder tab, wherever the window stands: 35 right of and 26 above the
# corner of its head (the head's brick). The strip right of the tab is bare canvas: a press there pans.
# Two looks in a row must agree: a window still gliding to its place is not where the press will be.
find_tab() {
  local i was=
  for i in $(seq 12); do
    pointer_move $((80 + i * 8)) 500 # on bare canvas: the app draws, so a torn capture is not looked at twice
    sleep 0.2
    look_for_tab
    [ -n "$TX" ] && [ "$was" = "$TX $TY" ] && return 0
    was="$TX $TY"
    sleep 0.5
  done
  fail "no chat head on screen, or it does not come to rest"
  return 1
}
look_for_tab() {
  TX= TY=
  capture "$live_work/tab.png" || return
  read -r TX TY < <(python3 -I - "$live_work/tab.png" <<'PY'
import sys
from collections import Counter
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
w, h = im.size
px = im.load()
# A capture can be torn (stripes of an older frame), so no single pixel counts: the head's left is the first column
# with 5 brick pixels, its top the first row with 40.
brick = [(x, y) for y in range(60, h) for x in range(64, w) if px[x, y] == (138, 74, 59)]
cols, rows = Counter(x for x, _ in brick), Counter(y for _, y in brick)
left = min((x for x, n in cols.items() if n >= 5), default=None)
top = min((y for y, n in rows.items() if n >= 40), default=None)
if left is not None and top is not None:
    print(left + 35, top - 26)
PY
  )
}
# drag_slow X1 Y1 X2 Y2: hover, rest 0.3 s (a press straight after a hover is lost, see e2e.sh `grab`), press, glide, release.
drag_slow() { pointer_hover "$1" "$2"; sleep 0.3; pointer_down; pointer_glide "$3" "$4"; pointer_up; }
# tab_at X Y: the chat's folder tab is drawn at X,Y (to 2 px).
tab_at() { look_for_tab; [ -n "$TX" ] && [ $((TX - $1)) -ge -2 ] && [ $((TX - $1)) -le 2 ] && [ $((TY - $2)) -ge -2 ] && [ $((TY - $2)) -le 2 ]; }
# drag_seen X1 Y1 X2 Y2: a drag of the tab, then wait until the window is drawn where it was let go: the next press is aimed
# at what is on screen, not at where a busy app has yet to draw it.
drag_seen() { drag_slow "$@"; until_ok 8 tab_at "$3" "$4"; }
# send_msg <text>: Enter focuses the composer, ctrl+a + BackSpace empties it (a stopped turn puts its text back there), then the text and Enter.
send_msg() { keys -k Return -s 300 -M ctrl a -m ctrl -k BackSpace -s 200 "'$1'" -k Return; echo "$1" >>"$live_work/sent.txt"; }
cvs() { q canvas.get '{"project_id":1}'; }
# where the chat stands in the saved layout: its section once arranged, else its window placement
secpos() { cvs | jq -c '[[(.sections // [])[] | [.x, .y]], [(.windows // [])[] | [.x, .y]]]'; }
# window_seen: a chat's head is on screen, wherever the window stands
window_seen() { look_for_tab; [ -n "$TX" ]; }
window_gone() { ! window_seen; }
relaunch_ui() { # the app again, the canvas opened from the Hub
  live_stop_ui; live_launch_ui
  sleep 2
  pointer_click 340 260; sleep 1.2; pointer_click 340 260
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
claude_n() { python3 "$root/dev/scripts/lib/live-sampler.py" claude-count "$CLERSE_SOCKET"; }
# quiesce <seconds>: answer waiting cards with y until no turn streams.
quiesce() {
  local i
  for i in $(seq $(($1 * 2))); do
    [ "$(streaming_count)" = 0 ] && return 0
    [ "$(pending_n)" != 0 ] && keys -k Escape -s 300 y # Esc: in the text box y is text
    sleep 0.5
  done
  return 1
}
streaming_started() { [ "$(streaming_count)" -ge 1 ]; }
has_text() { q node.list '{"project_id":1}' | jq -e --arg t "$1" 'any(.[]; .role == "user" and .content.text == $t)' >/dev/null; }
focus_composer() { click_slow 700 833; sleep 0.5; }
undo_all() { keys -k Escape -s 300 -k u -k u -k u -k u; sleep 1; }
resize_output() { swaymsg -q output HEADLESS-1 resolution "$1" 2>/dev/null; }

# ---------------------------------------------------------------- cases
c_fast_typing() {
  profile text
  local t="the quick brown fox jumps over the lazy dog 0123456789 abcdefghijklmnopqrstuvwxyz $round"
  keys -k Return -s 300 -d 2 "'$t'" -k Return -k Return -k Return -k Return -k Return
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
# press_stop: the stop square (the brick button right of the composer), found on screen: the window's height follows what
# else is open on the canvas.
press_stop() {
  local x y
  capture "$live_work/stop.png" || return
  read -r x y < <(python3 -I - "$live_work/stop.png" <<'PY2'
import sys
from PIL import Image
px = Image.open(sys.argv[1]).convert("RGB").load()
# brick in its resting and hovered shades
hit = [(x, y) for y in range(640, 960) for x in range(1140, 1200)
       for r, g, b in [px[x, y]] if 130 <= r <= 200 and 60 <= g <= 85 and 50 <= b <= 70]
if len(hit) > 100:
    print(sum(x for x, _ in hit) // len(hit), sum(y for _, y in hit) // len(hit))
PY2
  )
  [ -n "$x" ] || return 1
  click_slow "$x" "$y"
}
last_stopped() { nodes_ok '[.[] | select(.role == "assistant")] | last | .status == "error"'; }
c_stop_midstream() { # the stop square, then ctrl+c in the text box
  profile slow
  local t by
  for by in square ctrl-c; do
    t=$(stream_prompt)
    send_msg "$t"
    until_ok 20 streaming_started || { fail "no stream started (for $by)"; return 1; }
    sleep 1.5
    if [ $by = square ]; then press_stop || { fail "no stop square on screen while a reply streams"; return 1; }; else focus_composer; keys -M ctrl c -m ctrl; fi
    until_ok 10 streaming_is0 || { fail "$by did not stop the turn"; return 1; }
    last_stopped || { fail "$by: the turn ran to its end, it was not stopped"; return 1; }
    sleep 4
    [ "$(claude_n)" = 0 ] || { fail "$(claude_n) claude process(es) still run 4 s after $by"; return 1; }
  done
  detail="the stop square and ctrl+c each stopped a streaming turn; no claude process left"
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
  resize_output 1300x800
  sleep 1
  pointer_glide 780 220 6
  resize_output 1600x1000
  sleep 1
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
  resize_output 1100x700; sleep 1.5
  resize_output 1900x1100; sleep 1.5
  resize_output 1600x1000
  quiesce 90 || { fail "the stream did not end after the resizes"; return 1; }
  detail="output resized three times while a reply streamed; the turn ended"
}
# press_batch X N: N presses of the zoom-bar button at X (y 961), each resting 0.3 s after the hover (a press straight after a
# hover is lost, see drag_slow). The bar's `-` is at 848, `+` at 935, the 100 % label at 891.
press_batch() { local i; for i in $(seq "$2"); do click_slow "$1" 961; done; }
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
  press_batch 848 14 # seven presses reach 20 %; the other seven are past the limit
  quiesce 90 || { fail "the stream did not end"; return 1; }
  settle_ui || return 1
  z0=$(saved_zoom)
  send_msg "$t again"
  until_ok 20 streaming_started || { fail "no second stream started"; return 1; }
  press_batch 935 30 # nine presses from 20 % reach 200 %; the rest are past the limit
  quiesce 90 || { fail "the second stream did not end"; return 1; }
  settle_ui || return 1
  z1=$(saved_zoom)
  click_slow 891 961; click_slow 848 961 # 100 %, then one step out: the 90 % the next cases' positions are for
  awk -v a="$z0" -v b="$z1" 'BEGIN { exit !(a >= 0.199 && a <= 0.21 && b >= 1.99 && b <= 2.001) }' ||
    { fail "zoom limits were $z0 (want 0.2) and $z1 (want 2.0)"; return 1; }
  detail="zoom clamped at $z0 and $z1 with presses past each limit while a reply streamed (the app needed ${caught_up}s after the replies to work through the presses)"
}
c_fold_streaming() {
  profile stream
  local t
  t=$(stream_prompt)
  send_msg "$t"
  until_ok 20 streaming_started || { fail "no stream started"; return 1; }
  click_slow 1198 97 # the section's `-`
  until_ok 10 window_gone || { fail "the section did not fold within 10 s: its chat is still on screen"; return 1; }
  live_shot break/fold-while-streaming.png
  streaming_started || { fail "the reply ended before the fold: this case proved nothing"; return 1; }
  click_slow 1198 97
  until_ok 10 window_seen || { fail "the section did not unfold"; return 1; }
  quiesce 90 || { fail "the stream did not end while folded"; return 1; }
  detail="section folded and unfolded during a stream; the turn ended"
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
# click_slow X Y: hover, rest 0.3 s, press (a press straight after a hover is lost, see drag_slow).
click_slow() { pointer_hover "$1" "$2"; sleep 0.3; pointer_down; pointer_up; }
# new_chat: the rail's + opens a menu, its Chat entry adds a chat root; a lost press is tried once more.
new_chat() {
  local before try
  before=$(roots_n)
  for try in 1 2; do
    click_slow 32 160; sleep 0.6; click_slow 120 157
    until_ok 6 roots_gt "$before" && return 0
    keys -k Escape -s 300
  done
  return 1
}
roots_gt() { [ "$(roots_n)" -gt "$1" ]; }
c_12_chats() {
  # the text fixture: a turn waiting on a permission card holds one of the daemon's two turn slots (max_concurrent_turns), so twelve
  # such chats could not all send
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

# ---------------------------------------------------------------- runner
# A chat with content first: a still empty New chat window is not saved when it is moved, so drag cases need a turn.
warmup() {
  profile text
  send_msg warmup
  until_ok 20 has_text warmup || { echo "break: the warm-up message was not stored" >&2; return 1; }
  quiesce 30
  profile default
  sleep 2
}
warmup
record() { # case status detail shot
  local d=${3//\"/\'}
  d=${d//$'\n'/ }
  printf '%s,%s,%s,"%s",%s\n' "$1" "$round" "$2" "$d" "${4:-}" >>"$live_out/break.csv"
  echo "[$2] $1 (round $round) $d" >&2
}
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
recover() { # a dead app or daemon: start it again so later cases run
  if ! live_pids_alive; then
    [ -n "$live_daemon_pid" ] && kill -0 "$live_daemon_pid" 2>/dev/null || live_start_daemon || true
    [ -n "$live_ui_pid" ] && kill -0 "$live_ui_pid" 2>/dev/null || { : >"$live_work/ui.pid"; live_launch_ui || true; }
  fi
}
run_case() {
  local name=$1 fn=c_$1 rc shot="break/$1-$round.png" lost why
  detail=
  ensure_window || echo "break: no window before $name" >&2
  ui_idle 30 || echo "break: the app was still busy 30 s before $name" >&2
  pointer_click 200 600; sleep 0.5 # primer: the first press after a keys run is lost; a click on bare canvas costs nothing
  "$fn"
  rc=$?
  sleep 0.5
  live_shot "$shot" 2>/dev/null
  why=
  if live_failed; then why="the app or the daemon crashed (FAILED: $(tail -n1 "$live_out/FAILED"))"; fi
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
  if live_failed; then recover; fi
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
  record leftover_processes FAIL "claude processes still running after the session: $(wc -l <"$live_out/leftover.txt") (listed in leftover.txt, then stopped)" ""
else
  round=0
  record leftover_processes PASS "no claude process left after the session ended" ""
fi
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
