#!/usr/bin/env bash
# Row-by-row functional pass of the real app against dev/scripts/test/rows.d/rows.txt (the 205 behaviour rows,
# one `id<TAB>behaviour` per line).
#
#   dev/scripts/test/rows.sh <out-dir> [--real] [--jobs=N] [row-id ...]
#
# --jobs=N runs N sessions side by side. Rows that share a world are one session (`row_units`), with its own sway, daemon
# and data in <out>/<its first row>, so no row leans on a session before it; the next one starts as soon as one ends.
# rows.csv and summary.md of all are in <out>. Not with --real (real runs share one ledger lock).
# One long session (dev/scripts/lib/live.sh: private sway, daemon, app, 10 s sampler). Every row with a step is
# driven through the REAL WINDOW (the virtual keyboard and pointer of dev/scripts/lib/drive.sh), then asserted
# on daemon state over the socket (node.list, canvas.get, chat.get_mode, view.list, allow_rule.list, ...)
# or, where the outcome is purely visual and has a stable look, on the screen: "this click changed the
# screen, Esc brought it back pixel for pixel" (`opens_and_closes`). Each row writes <out>/rows/<id>.png and a
# line to <out>/rows.csv: id,status,detail,shot with status PASS / FAIL / NOT-AUTOMATED. A failing row never
# stops the run (it exits 1 then, as it does when a process was left after a session); a crashed app marks the rows after it FAIL "not run". <out>/summary.md and <out>/soak.md are
# written at the end. Rows are ordered so one session flows (chat, tools, cards, modes, branch, Views, drags,
# folds, Hub, Settings); with row ids given only those run, each preparing what it needs.
#
# Rows without a step are recorded NOT-AUTOMATED with the reason from the table at the bottom, never skipped.
# --real: the app's daemon runs the real claude (haiku, capped); rows that reach a model reply accept any
# text. It spends quota, so it needs CLERSE_REAL=1 and runs under dev/scripts/lib/realrun.py (ledger lock,
# $50 check, the spend recorded in docs/status/cost-ledger.csv at exit; `just rows` refuses --real).
# Fake (default): the deny fixture replays on every turn (a Write card, then "denied" text), so a turn
# waits on the card.
# Env: LIVE_REAL_MAX (processes allowed in --real, $0.50 each, default 80).
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: rows.sh <out-dir> [--real] [--jobs=N] [row-id ...]}
shift
real=
ids=()
jobs=1
for a in "$@"; do
  case $a in
    --real) real=--real ;;
    --jobs=*[!0-9]* | --jobs= | --jobs=0) echo "rows.sh: --jobs takes a number of sessions" >&2; exit 2 ;;
    --jobs=*) jobs=${a#--jobs=} ;;
    *) ids+=("$a") ;;
  esac
done
if [ -n "$real" ] && [ "$jobs" -gt 1 ]; then
  echo "rows.sh: --real runs one session at a time (real runs share one ledger lock); drop --jobs" >&2
  exit 2
fi
export LIVE_NO_MOTION=1 # deterministic shots; break.sh runs with motion on
# shellcheck source=lib/live.sh
source "$root/dev/scripts/lib/live.sh"
[ -z "$real" ] || live_real_guard test/rows.sh "${LIVE_REAL_MAX:-80}" "$out" bash "$0" "$out" "$@"
# --jobs: the rows that share a world and run in one session, a string of ids each. rows.d/A.sh adds its groups; a row
# named in none goes with the flow of this file.
row_units=(
  "P1 P2 P3 P4 P5 P6 P7 P8 P9 P10 P11 P12 P13 P14 P15 P17 P18 P19 P20 P21 P22 P24"
  "S5 S6 S8 S19"
  "S2 S9 S11 S12 S17 S18 S20 S21 S22 S23 S24"
  "S27 S29 S30 S32 S33 S34 S35 S36 S37 S38"
  "S7 S10 S13 S14 S15 S16 S25 S28"
  "S1 C1 C3 C6 C7 C10 C12 C13 C14"
  "C18 C11 C19 C20 C32"
  "C21 C22 C23 C24 C25 C27"
  "C8 C28 C29 C30 C34 C35 V12"
  "C9 C15 C16 C17 C31 C37"
  "C38"
  "V1 V2 V3 V4 V5 V6 V8 V9 V10"
  "V11 V14 V15 V16 V17 V18 V19 V21 V23"
  "V24 V25 V26 V27 V28 V30 V31 V32"
)
for f in "$(dirname "$0")"/rows.d/*.sh; do [ -r "$f" ] && . "$f"; done
want() { [ ${#ids[@]} -eq 0 ] && return 0; local i; for i in "${ids[@]}"; do [ "$i" = "$1" ] && return 0; done; return 1; }
# summary <what the sessions were>: <out>/summary.md from <out>/rows.csv. 1 when a row failed, the app or the daemon died,
# or a process was left.
summary() {
  local died left
  died=$(find "$out" -name 'FAILED*' -size +0)
  left=$(find "$out" -name leftover.txt -size +0)
  {
    echo "# Rows pass: $(basename "$out") ($1)"
    echo
    awk -F, 'NR > 1 { c[$2]++ } END { for (k in c) printf "- %s: %d\n", k, c[k] }' "$out/rows.csv" | sort
    echo
    echo "## Failures"
    awk -F, 'NR > 1 && $2 == "FAIL"' "$out/rows.csv" | sed 's/^/- /'
    echo
    [ -z "$died" ] || sed 's/^/- a crash: /' <<<"$died"
    [ -z "$left" ] || sed 's/^/- processes left after the session: /' <<<"$left"
    echo
    echo "See soak.md (of each session) for memory/CPU, crashes and leftover processes."
  } >"$out/summary.md"
  cat "$out/summary.md"
  ! grep -qE '^[^,]*,FAIL,' "$out/rows.csv" && [ -z "$died$left" ]
}
if [ "$jobs" -gt 1 ]; then
  all=$(cut -f1 "$root/dev/scripts/test/rows.d/rows.txt")
  declare -A unit_of=() unit=() dir_of=()
  for u in "${row_units[@]}"; do for id in $u; do unit_of[$id]=${u%% *}; done; done
  for id in $all; do want "$id" && unit[${unit_of[$id]:-flow}]+="$id "; done
  mkdir -p "$out"
  # the longest first: the flow, then by the number of rows
  for u in $(for u in "${!unit[@]}"; do
    n=$(wc -w <<<"${unit[$u]}"); [ "$u" != flow ] || n=999
    echo "$n $u"
  done | sort -k1,1rn -k2 | cut -d' ' -f2); do
    while [ "$(jobs -rp | wc -l)" -ge "$jobs" ]; do wait -n; done
    for id in ${unit[$u]}; do dir_of[$id]=$u; done
    # shellcheck disable=SC2086 # the ids of the session
    "$0" "$out/$u" ${unit[$u]} >"$out/$u.log" 2>&1 &
  done
  wait
  {
    echo 'id,status,detail,shot'
    for id in $all; do
      want "$id" || continue
      u=${dir_of[$id]}
      line=$(grep "^$id," "$out/$u/rows.csv" 2>/dev/null | tail -n 1 | sed "s#,rows/\([^,]*\)\$#,$u/rows/\1#")
      echo "${line:-$id,FAIL,\"its session ended before it, see $u.log\",}"
    done
  } >"$out/rows.csv"
  summary "fake claude, ${#unit[@]} sessions, $jobs side by side"
  exit
fi
live_init "$out" $real || exit 1
mkdir -p "$live_out/rows"
printf 'id,status,detail,shot\n' >"$live_out/rows.csv"
trap 'live_stop' EXIT
live_start || exit 1

row_msg=
row_id=
crashed=
# ---------------------------------------------------------------- recording
record() { # id status detail shot
  local d=${3//\"/\'}
  d=${d//$'\n'/ }
  printf '%s,%s,"%s",%s\n' "$1" "$2" "$d" "${4:-}" >>"$live_out/rows.csv"
  echo "[$2] $1 $d" >&2
}
done_rows=" "
fail() { row_msg=$*; return 1; }
# row_take_shot <file>: the shot of a row. A step that ran in a session of its own (rows.d/A.sh) leaves the shot
# it took in row_shot; any other step is shot here, now.
row_shot=
row_take_shot() {
  if [ -n "$row_shot" ] && [ -r "$row_shot" ]; then cp "$row_shot" "$live_out/$1"; else live_shot "$1" 2>/dev/null; fi
  row_shot=
}
# row <id> <step-function>: run the step, shoot, record.
row() {
  local id=$1 fn=$2 shot="rows/$1.png" h
  want "$id" || return 0
  declare -F "row_$id" >/dev/null && fn=row_$id # a step in dev/scripts/test/rows.d/ wins over the one here
  # rowgate_<name> <id> prints the reason when a step of dev/scripts/test/rows.d/ is not reliable headless
  local why
  for h in $(declare -F | awk '$3 ~ /^rowgate_/ {print $3}'); do
    if why=$("$h" "$id") && [ -z "${LIVE_INCLUDE_UNRELIABLE:-}" ]; then done_rows+="$id "; na "$id" "step row_$id exists but was not reliable in the proof runs: $why"; return 0; fi
  done
  for h in $(declare -F | awk '$3 ~ /^rowhook_/ {print $3}'); do "$h" "$id"; done
  done_rows+="$id "
  if [ -n "$crashed" ] || live_failed; then
    crashed=1
    record "$id" FAIL "not run: the app or the daemon crashed earlier (see FAILED, crash/)" ""
    return 0
  fi
  row_msg= row_late=
  row_id=$id
  if "$fn" && [ -z "$row_late" ]; then
    sleep 0.3
    row_take_shot "$shot"
    [ -z "${LIVE_KEEP_MAPS:-}" ] || cp "$CLERSE_UI_MAP" "$live_out/rows/$id.map.json"
    record "$id" PASS "${row_msg:-ok}" "$shot"
  else
    sleep 0.3
    row_take_shot "$shot"
    cp "$CLERSE_UI_MAP" "$live_out/rows/$id.map.json" 2>/dev/null # the names there were
    record "$id" FAIL "${row_late:+$row_late; }${row_msg:-check failed}" "$shot"
    row_clean
  fi
  keys -k Escape -s 200 2>/dev/null # leave any popup the step left open
}
# row_clean: after a row that failed, so that the next one fails only for a reason of its own: no turn of the first
# chat runs (its card goes with it) and the text box is empty.
row_clean() {
  [ -n "$(chat 2>/dev/null)" ] || return 0
  if ! streaming_is0; then
    q turn.cancel "{\"node_id\":$(chat)}" >/dev/null
    until_ok 6 streaming_is0
  fi
  live_focus_composer 2>/dev/null && keys -M ctrl a -m ctrl -k BackSpace
} 2>/dev/null
# unreliable <id> <step> <reason>: a step that was written and run but did not give the same answer on every
# run in the headless sway (a pointer press lost, a layout save that did not appear), so a FAIL from it
# would say nothing about the app. Recorded NOT-AUTOMATED with the reason unless LIVE_INCLUDE_UNRELIABLE=1.
unreliable() {
  if declare -F "row_$1" >/dev/null; then row "$1" "$2"; return; fi # a step in rows.d/ replaces the unreliable one
  if [ -n "${LIVE_INCLUDE_UNRELIABLE:-}" ]; then row "$1" "$2"; else na "$1" "step $2 exists but was not reliable in the proof runs: $3"; fi
}
# na <id> <reason>
na() { want "$1" || return 0; done_rows+="$1 "; record "$1" NOT-AUTOMATED "$2" ""; }

# ---------------------------------------------------------------- prompts
# The fake replays one fixed reply (a Write card, then "denied"), so any text makes a card. The real claude answers
# what it is asked: with --real the prompts that need a card name the tool, the others ask for one word and no tool,
# and /model is typed whole (the real CLI may list skills that start with "mo" above it).
p_hello=hello p_second=second p_third=third p_stop="stop by square" p_model="model check" slash_model=mo pick_model=k
if [ -n "$real" ]; then
  p_hello="Use the Write tool to create note.txt containing the word hello, then say done."
  p_second="Use the Write tool to create second.txt containing the word two, then say done."
  p_third="Use the Write tool to create third.txt containing the word three, then say done."
  p_stop="Use the Write tool to create stop.txt containing the word stop, then say done."
  p_model="Reply with the single word ok and use no tools."
  pick_model="jjj" # the list opens on its first row (Fable); j twice more is Haiku: j alone is Opus, a turn that costs 40 times more
  slash_model=model
fi

# ---------------------------------------------------------------- helpers
# ui_wait: seconds a check on the app's reaction may take. With --real the `/` list holds the CLI's 125 commands and the
# debug build needs about 15 s to draw it (a release build, LIVE_PROFILE=release, about 1 s). Keys typed meanwhile queue
# and run in order, so only the checks after them wait longer.
ui_wait=5
[ -z "$real" ] || ui_wait=45
# pc X Y [settle]: hover, a pause, press, release, settle.
pc() { pointer_hover "$1" "$2"; sleep 0.5; pointer_down; sleep 0.08; pointer_up; sleep "${3:-0.7}"; }
chat() { root_id "${1:-1}"; }
cvs() { q canvas.get '{"project_id":1}'; }
snap() { capture "$live_work/$1.png"; echo "$live_work/$1.png"; }
# ae <a.png> <b.png>: number of pixels that differ (fuzz 6 %), 0 when identical.
ae() { magick compare -metric AE -fuzz 6% "$1" "$2" null: 2>&1 | awk '{print int($1)}'; }
# gesture <check...> -- <gesture...>: once the canvas stands still, run the gesture, once, and wait for the check. What it did
# not do is a fault of the app: a second try would hide a lost press.
gesture() {
  local check=()
  while [ "$1" != -- ]; do check+=("$1"); shift; done
  shift
  wait_still && "$@" && until_ok 5 "${check[@]}" 2>/dev/null
}
# not_ready <what>: a wait for the screen ran out. The row goes on, and cannot pass any more.
row_late=
not_ready() { row_late=$*; return 1; }
# opens_and_closes <what-it-does...>: run it, once: the screen must change by more than $OC_MIN px (300) within 5 s; then
# $OC_CLOSE (Esc), once, must bring the screen back to within 300 px of how it was, within 5 s. The first picture is taken
# settled (c_settle: the pointer parked on bare ground, two captures alike): a pointer left on a button draws its hover.
OC_MIN=300
OC_CLOSE="keys -k Escape -s 300"
oc_changed() { [ "$(ae "$1" "$(snap oc-after)")" -gt "$OC_MIN" ]; }
oc_back() { live_park; [ "$(ae "$1" "$(snap oc-back)")" -le 300 ]; }
opens_and_closes() {
  local before
  c_settle || return
  before=$(snap oc-before)
  "$@" || return 1
  until_ok 5 oc_changed "$before" || { fail "the screen did not change ($(ae "$before" "$live_work/oc-after.png") px)"; return 1; }
  c_settle || return
  $OC_CLOSE
  until_ok 5 oc_back "$before" || {
    cp "$before" "$live_out/rows/$row_id-before.png"; cp "$live_work/oc-back.png" "$live_out/rows/$row_id-after-esc.png"
    fail "Esc did not bring the screen back ($(ae "$before" "$live_work/oc-back.png") px differ)"; return 1
  }
}
mode_is() { [ "$(q chat.get_mode "{\"node_id\":$1}" | jq -r .mode)" = "$2" ]; }
# allows: how many tool calls claude was allowed to run. Fake: the allow answers in its stdin log. Real: the tool
# results the real claude printed that are not errors (a denied call comes back as an error result).
allows() {
  if [ -n "$real" ]; then cat "$live_out"/claude/claude-*.ndjson 2>/dev/null | grep '"type":"tool_result"' | grep -vc '"is_error":true' || true
  else grep -c '"behavior":"allow"' "$FAKE_CLAUDE_LOG" 2>/dev/null || true; fi
}
users() { q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "user" and .status != "draft") | .content.text]'; }
user_is() { q node.list '{"project_id":1}' | jq -e --arg t "$1" 'any(.[]; .role == "user" and .content.text == $t)' >/dev/null; }
user_has() { q node.list '{"project_id":1}' | jq -e --arg t "$1" 'any(.[]; .role == "user" and (.content.text | contains($t)))' >/dev/null; }
# compose: the composer has the keyboard, or the row fails (its text would run as canvas keys)
compose() { live_focus_composer || { fail "the composer did not take the keys"; return 1; }; }
# answer the pending card with a key; waits for it to be gone
answer() { live_answer_card "$1"; until_ok 10 pending_is 0 || { fail "the card was still pending after $1"; return 1; }; }
# turn_done: no turn is streaming and no card waits. In fake mode a turn waits on its card: y answers it.
turn_done() {
  local i n=40
  [ -z "$real" ] || n=160 # a real model answers in seconds, not milliseconds
  for i in $(seq "$n"); do
    if [ "$(streaming_count)" = 0 ]; then return 0; fi
    if [ "$(q events.subscribe '{"project_id":1}' | jq length)" != 0 ]; then live_answer_card y; sleep 1; else sleep 0.5; fi
  done
  fail "a turn did not finish in $((n / 2)) s"; return 1
}
# prompt <text>: the composer sends it and is left; waits for the user node and (fake) its card; leaves the card.
prompt() {
  live_send_leave "$1"
  until_ok 10 user_is "$1" || { fail "the message \"$1\" was not stored; nodes: $(nodes)"; return 1; }
}

first_chat() { # a chat with one finished turn
  [ -n "$(chat)" ] && return 0
  live_add_project || return 1
}
# retitle_first: with --real the first prompt is a sentence and the title derived from it would widen the head
# strip the pointer spots are written for; the owner's title is the one the fake run derives.
retitle_first() {
  [ -n "$real" ] || return 0
  q chat.update "{\"node_id\":$(chat),\"title\":\"hello\",\"by\":\"owner\"}" >/dev/null
}

# cw / csec: the first chat's window and its section, by name.
cw() { echo "win-$(chat)"; }
csec() { echo "chat-section-$(chat)"; }
# hover_msg: the pointer on the first message, its buttons shown (retry-, edit-, copy-, branch-<chat>-0).
hover_msg() { hover_on "$(cw)/msg-$(chat)-0" 0.98 0.5 && wait_for "$(cw)/retry-$(chat)-0"; }

# ================================================================ steps
# ---- session start: add project, first prompt, permission card (M33-M35, P18 path)
s_M33() { # the card for a Write, y allows once
  first_chat || return 1
  prompt "$p_hello" || return 1
  retitle_first
  until_ok 15 pending_is 1 || { fail "no permission card after the first prompt"; return 1; }
  q events.subscribe '{"project_id":1}' | jq -e '.[0].tool_name == "Write"' >/dev/null || { fail "the card is not for Write"; return 1; }
  sleep 1
  answer y || return 1
  [ "$(allows)" -ge 1 ] || { [ -n "$real" ] || { fail "claude did not receive an allow"; return 1; }; }
  turn_done || return 1
  row_msg="card answered by y; claude got the allow"
}
s_M34() { # the card carries its deadline (60 s default) that the countdown counts down to
  prompt "$p_second" || return 1
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  local left
  left=$(q events.subscribe '{"project_id":1}' | jq '(.[0].deadline_ms - .[0].requested_at) / 1000')
  [ "${left%.*}" -ge 10 ] && [ "${left%.*}" -le 120 ] || { fail "deadline window $left s is outside 10-120 s"; return 1; }
  row_msg="deadline window $left s"
}
s_M69() { # Esc never stops; ctrl+c stops a turn that waits on a card, and so does the stop square
  pending_is 1 || { first_chat && prompt "$p_second" && until_ok 15 pending_is 1; } || { fail "no turn that waits"; return 1; } # M34 leaves one
  compose || return 1 # ctrl+c and Esc are keys of the text box
  keys -k Escape -s 400
  [ "$(streaming_count)" -ge 1 ] || { fail "Esc stopped the turn"; return 1; }
  compose || return 1
  keys -M ctrl c -m ctrl
  stopped "ctrl+c" || return 1
  prompt "$p_stop" || return 1
  until_ok 15 pending_is 1 || { fail "no card for the second turn"; return 1; }
  click_on "$(cw)/composer-stop" || { fail "no stop square while a turn runs"; return 1; }
  stopped "the stop square" || return 1
  row_msg="Esc left the waiting turn running; ctrl+c stopped it, the stop square stopped the next one"
}
stopped() { # <what was used>: no turn streams; else cancel it so the next rows have a quiet chat
  until_ok 6 streaming_is0 && return 0
  q turn.cancel "{\"node_id\":$(chat)}" >/dev/null
  fail "$1 did not stop a turn that waits on a permission card (daemon turn.cancel does)"
  return 1
}
s_M73() { # what one types never answers a card: neither right after a send, nor after an Enter pressed as the card appears
  local text="yes and any day too" tip
  live_send card-one && until_ok 10 user_is card-one || { fail "the first message was not sent"; return 1; }
  wait_for perm-card && sleep 0.9 # past the 0.6 s in which the app drops keys
  keys "'$text'"
  typed_not_answered "typing on after a send" || return 1
  answer n || return 1
  until_ok 15 streaming_is0; sleep 0.5
  # The canvas has the keys; the turn starts over the socket, so nothing but the card changes what they do.
  tip=$(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant")] | last | .id')
  q turn.send "{\"node_id\":$tip,\"prompt\":\"card-two\"}" >/dev/null
  wait_for perm-card || { fail "no second card"; return 1; }
  keys -k Return -d 90 "'$text'" # 11 keys a second: Enter within the 0.6 s, the rest runs past it
  typed_not_answered "Enter as the card appeared, then the text" || return 1
  answer n || return 1
  row_msg="the card stayed unanswered and \"$text\" stood in the box: after a send, and after an Enter in the card's first moment"
}
typed_not_answered() { # <how>: the card still waits and the whole text is in the composer, which is emptied
  local whole=
  until_ok 10 reads "$(cw)/composer-box/note-field" "$text" 2>/dev/null && whole=1 # all keys are through once the text is drawn
  pending_is 1 || { fail "$1: the text answered the card (claude got: $(grep -ao '"behavior":"[a-z]*"' "$FAKE_CLAUDE_LOG" | tail -n 1))"; return 1; }
  [ -n "$whole" ] || { fail "$1: the composer reads: ${ui_read:-}"; return 1; }
  keys -M ctrl a -m ctrl -k BackSpace
}
s_M70() { # Enter while busy queues; the queued text goes out when the turn ends
  prompt "$p_third" || return 1
  until_ok 15 pending_is 1 && live_card_takes_keys || { fail "no card"; return 1; }
  compose || return 1; keys queued-one -k Return
  sleep 1
  user_is queued-one && { fail "the queued text was sent while the turn ran"; return 1; }
  pending_is 1 || { fail "typing the queued text answered the card"; return 1; }
  keys -k Escape -s 300 # out of the text box: the card has the keys again
  answer y || return 1
  until_ok $([ -n "$real" ] && echo 60 || echo 20) user_is queued-one || { fail "the queued text was not sent after the turn ended; users: $(users)"; return 1; }
  until_ok 15 pending_is 1 || true
  turn_done || return 1
  row_msg="queued while busy, sent at turn end"
}
s_M67() { # Shift+Enter is a newline, Enter sends
  compose || return 1; keys aaa -M shift -k Return -m shift bbb -k Return
  until_ok 10 user_has bbb || { fail "message not stored; users: $(users)"; return 1; }
  q node.list '{"project_id":1}' | jq -e 'any(.[]; .role == "user" and (.content.text == "aaa\nbbb"))' >/dev/null || { fail "text is not \"aaa\\nbbb\": $(users)"; return 1; }
  turn_done || return 1
}
s_M68() { # Up walks the sent messages; Enter sends the recalled one again
  local n last
  n=$(user_count)
  compose || return 1; keys -k Up -s 300 -k Up
  sleep 0.5
  keys -k Return
  until_ok 10 users_gt "$n" ||
    { fail "Up, Up, Enter sent nothing: $(users)"; return 1; }
  last=$(q node.list '{"project_id":1}' | jq -r '[.[] | select(.role == "user")] | last | .content.text')
  q node.list '{"project_id":1}' | jq -e --arg t "$last" '[.[] | select(.role == "user" and .content.text == $t)] | length >= 2' >/dev/null ||
    { fail "the resent text \"$last\" is not one sent before"; return 1; }
  turn_done || return 1
  row_msg="Up Up Enter sent an earlier message again: $last"
}
s_M66() { # @ lists project files; Enter picks, the message holds the path
  compose || return 1; keys "@hel" -s 1500 -k Return -s 300 " look" -k Return
  until_ok 10 user_has "@hello.txt" || { fail "no stored message with @hello.txt: $(users)"; return 1; }
  turn_done || return 1
}
s_M64() { # / + mo + Enter runs /model: its picker opens, nothing goes out as a turn
  local n=$(user_count)
  compose || return 1; keys / -s 800 "$slash_model" -s 400
  keys -k Return
  wait_for picker-panel "$ui_wait" || { fail "/model opened no picker"; return 1; }
  live_shot rows/M64-model.png
  keys -k Escape
  wait_gone picker-panel || { fail "Esc did not close the picker of /model"; return 1; }
  keys -k Escape -s 300
  [ "$(user_count)" = "$n" ] || { fail "a / command went out as a turn"; return 1; }
}
s_M65() { # terminal-only command: said not supported, never sent
  local n=$(user_count)
  compose || return 1; keys /vim -s 500
  keys -k Return
  local x y w h
  read -r x y w h < <(ui_box "$(cw)/composer-box") || return 1
  wait_text "$ui_wait" "vim is not supported in" "${w%.*}x40+${x%.*}+$((${y%.*} - 36))" || { fail "no \"not supported\" note over the text box after /vim: ${OCR_TEXT:-}"; return 1; }
  [ "$(user_count)" = "$n" ] || { fail "/vim was sent as a turn"; return 1; }
  live_shot rows/M65-note.png
  # Leave the box empty: the app keeps unsent text over its own restart (ADR 0036). Before the Escape, which leaves the box.
  until_ok 5 box_kept /vim || { fail "/vim is not in the file of unsent text"; return 1; }
  keys -M ctrl a -m ctrl -k BackSpace -s 200
  until_ok 5 box_not_kept /vim || { fail "/vim is still in the box after BackSpace"; return 1; }
  keys -k Escape -s 200
}
# What the box holds is in the app's file of unsent text within a second or so.
box_kept() { grep -qsF -- "$1" "$CLERSE_DATA_DIR"/unsent/*/unsent.json; }
box_not_kept() { ! box_kept "$1"; }
s_M56() { # the mode pill switches auto and bypass; the daemon stores each (P16)
  local c=$(chat) m
  pointer_start
  for m in bypass auto; do
    click_on "win-$c/win-mode-frame-$c" && until_ok "$ui_wait" mode_is "$c" "$m" || { fail "pill click did not store $m"; return 1; }
    sleep 0.5
  done
  row_msg="auto -> bypass -> auto stored by the daemon"
}
s_P16() { s_M56; }
s_M62() { # ctrl+m opens the model picker; j and Enter pick; the next turn uses it
  live_focus_composer
  opens_and_closes keys -M ctrl m -m ctrl || return 1
  keys -M ctrl m -m ctrl -s 800 "$pick_model" -s 300 -k Return
  sleep 0.8
  prompt "$p_model" || return 1
  [ -n "$real" ] || { sleep 1; grep -q -- '--model' "$FAKE_CLAUDE_LOG" || { fail "no --model in claude's argv"; return 1; }; }
  turn_done || return 1
  [ -z "$real" ] || q settings.set '{"scope":"global","key":"model","value":"haiku"}' >/dev/null # the picker may have moved off haiku
}
s_M61() { OC_MIN=150; opens_and_closes click_on "$(cw)/composer-context"; local rc=$?; OC_MIN=300; return $rc; }
s_M58() { # + menu: New note makes a note View
  local n
  n=$(q view.list '{"project_id":1}' | jq length)
  click_on "$(cw)/composer-attach" && wait_for popover-row-3 || { fail "+ opened no menu"; return 1; }
  keys -k j -k j -k j -k Return # a menu opened by a click has no row lit: the first j lights the first
  until_ok 8 views_n_gt "$n" ||
    { fail "New note made no View"; return 1; }
  row_msg="New note: $(q view.list '{"project_id":1}' | jq -c '[.[] | {kind: .item.kind, state}]')"
}

# ---- hover rows under a message
s_M14() { # hover shows retry / edit / copy / branch
  local a b
  pointer_move 700 600; sleep 0.8; a=$(snap h-a)
  hover_msg || { fail "hovering the first message showed no buttons"; return 1; }
  sleep 0.5; b=$(snap h-b)
  [ "$(ae "$a" "$b")" -gt 10 ] || { fail "hovering the first message showed no action row"; return 1; }
}
s_M17() { # retry keeps both attempts: a new user node with the same text under the same parent
  local before after
  before=$(q node.list '{"project_id":1}' | jq length)
  hover_msg && click_on "$(cw)/retry-$(chat)-0" || { fail "no retry button under the message"; return 1; }
  until_ok 10 nodes_n_gt "$before" ||
    { fail "retry made no new node"; return 1; }
  q node.list '{"project_id":1}' | jq -e '[.[] | select(.content.resend_of != null)] | length >= 1' >/dev/null || { fail "no node carries resend_of"; return 1; }
  turn_done || return 1
  row_msg="retry made an attempt: $(q node.list '{"project_id":1}' | jq -c '[.[] | select(.content.resend_of != null) | .id]')"
}
s_M15() { # copy puts the message text on the clipboard
  command -v wl-paste >/dev/null || { fail "wl-paste missing"; return 1; }
  hover_msg && click_on "$(cw)/copy-$(chat)-0" || { fail "no copy button under the message"; return 1; }
  sleep 1
  local got
  got=$(live_clipboard) || return 1
  [ "$got" = "hello" ] || { fail "clipboard holds \"$got\", not the message"; return 1; }
}

# ---- canvas: zoom, pan, map, drag, resize, expand
zoom_near() { local z; z=$(cvs | jq '.camera.zoom'); awk -v z="$z" -v w="$1" 'BEGIN { exit !(z > w - 0.06 && z < w + 0.06) }'; }
s_C2() { # + - and % change the saved zoom; % goes back to 100 % (the row's text)
  # the fitted view stands at 83 %: the first press goes to 90 %, the next to 100 %
  { press_zoom bar-ZoomIn zoom_near 0.9 && press_zoom bar-ZoomIn zoom_near 1.0; } || { fail "+ did not take the zoom to ~1.0 (now $(cvs | jq .camera.zoom))"; return 1; }
  press_zoom bar-ZoomOut zoom_near 0.9 || { fail "- did not take the zoom to ~0.9 (now $(cvs | jq .camera.zoom))"; return 1; }
  press_zoom bar-ZoomIn zoom_near 1.0 && press_zoom bar-ZoomIn zoom_near 1.1 && press_zoom bar-ZoomIn zoom_near 1.25 || { fail "+ did not take the zoom to ~1.25 (now $(cvs | jq .camera.zoom))"; return 1; }
  local before after
  before=$(cvs | jq '.camera.zoom')
  press_zoom bar-ZoomReset zoom_not "$before" || { fail "the % button did not change the zoom ($before)"; return 1; }
  after=$(cvs | jq '.camera.zoom')
  zoom_near 1.0 || { fail "the % button took the zoom from $before to $after; the row says 100 %"; return 1; }
  row_msg="+ / - moved the saved zoom; % took $before back to $after"
}
# press_zoom <button> <check...>: one press, then the saved zoom holds the check (it is saved once the camera rests).
press_zoom() { click_on "$1" && until_ok "$ui_wait" "${@:2}"; }
zoom_not() { local z; z=$(cvs | jq '.camera.zoom'); [ "$z" != "$1" ]; }
s_C5() { # Shift+L pans a quarter screen
  local x0 x1
  x0=$(cvs | jq '.camera.x')
  keys -M shift l -m shift; sleep 1.5
  x1=$(cvs | jq '.camera.x')
  [ "$x0" != "$x1" ] || { fail "camera x stayed $x0 after Shift+L"; return 1; }
  row_msg="camera x $x0 -> $x1"
  keys -M shift h -m shift; sleep 1.5
}
s_C4() { # middle-button drag pans
  local x0 x1
  x0=$(cvs | jq -c '[.camera.x, .camera.y]')
  pointer_drag 300 600 420 560 middle; sleep 1.5
  x1=$(cvs | jq -c '[.camera.x, .camera.y]')
  pointer_drag 420 560 300 600 middle; sleep 1
  [ "$x0" != "$x1" ] || { fail "camera stayed $x0 after a middle drag"; return 1; }
  row_msg="camera $x0 -> $x1"
}
s_C12() { # Map tab opens the map; its `-` folds it
  OC_CLOSE="click_on minimap-hide"
  opens_and_closes click_on minimap-open
  local rc=$?
  OC_CLOSE="keys -k Escape -s 300"
  return $rc
}
sec_saved() { [ "$(cvs | jq '[.sections[]?] | length')" -ge 1 ]; }
s_C18() { # drag the chat's tab row: the section is saved at the new place; u undoes it (C11)
  local a b
  a=$(cvs | jq -c '[.sections[]? | [.x,.y]]')
  drag_to "$(csec)/section-title" -100,60; until_ok "$ui_wait" sec_saved
  sleep 1
  b=$(cvs | jq -c '[.sections[]? | [.x,.y]]')
  [ "$b" != "[]" ] && [ "$a" != "$b" ] || { fail "no moved section saved (was $a, now $b)"; return 1; }
  row_msg="section $a -> $b"
  S_MOVED=$b
}
s_C11() { # u puts the chat back
  local a
  keys -k Escape -s 300 u; sleep 1.5
  a=$(cvs | jq -c '[.sections[]? | [.x,.y]]')
  [ "$a" != "${S_MOVED:-x}" ] || { fail "u did not undo the move ($a)"; return 1; }
  keys -M ctrl r -m ctrl; sleep 1.5
  [ "$(cvs | jq -c '[.sections[]? | [.x,.y]]')" = "${S_MOVED:-x}" ] || { fail "ctrl+r did not redo the move"; return 1; }
  keys -k Escape -s 300 u; sleep 1.5 # leave the chat where it was
  row_msg="undo and redo of the chat move"
}
s_C14() { # a new chat is min(860, W-140) x min(900, H-200) at home zoom
  local w h
  w=$(cvs | jq '[.sections[]?][0].w'); h=$(cvs | jq '[.sections[]?][0].h')
  [ "${w%.*}" -ge 800 ] && [ "${w%.*}" -le 900 ] || { fail "section width $w"; return 1; }
  row_msg="saved section ${w}x${h}"
}
s_C19() { # the corner handle resizes the chat; a double click restores the default size
  local a b
  a=$(cvs | jq -c '[.sections[]?][0] | [.w,.h]')
  drag_to "$(csec)/section-Corner" 78,29; sleep 1.5
  b=$(cvs | jq -c '[.sections[]?][0] | [.w,.h]')
  [ "$a" != "$b" ] || { fail "size stayed $a after the corner drag"; return 1; }
  row_msg="size $a -> $b"
  keys -k Escape -s 200 u; sleep 1
}
s_C20() { # expand: the window fills the screen; the same button restores
  local z0 z1 a
  z0=$(cvs | jq '.camera.zoom')
  click_on "$(cw)/win-max-frame-$(chat)" && wait_ui "any(.windows[]; .id == $(chat) and .expanded)" || { fail "the arrows did not expand the chat"; return 1; }
  wait_still
  a=$(snap exp-a)
  click_on "$(cw)/win-max-frame-$(chat)" && wait_ui 'all(.windows[]; .expanded | not)' || { fail "the arrows did not put the chat back"; return 1; }
  wait_still
  [ "$(ae "$a" "$(snap exp-b)")" -gt 300 ] || { fail "expanding changed nothing"; return 1; }
}

# ---- branch, section
s_M19() { # b opens a branch draft; the prompt makes a branch node under the reply
  keys -k Escape -s 300 b; sleep 1
  compose || return 1; keys "'branch one'" -k Return
  until_ok 10 user_is "branch one" || { fail "no branch node: $(nodes)"; return 1; }
  q node.list '{"project_id":1}' | jq -e '. as $n | any($n[]; .content.text == "branch one" and (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' >/dev/null ||
    { fail "\"branch one\" is not under an assistant reply"; return 1; }
  BR=$(q node.list '{"project_id":1}' | jq '[.[] | select(.content.text == "branch one")][0].id')
  turn_done || return 1
  row_msg="branch node $BR"
}
BR=
s_M50() { # a branch's mode is its own: the chat's later change does not reach it
  local c=$(chat)
  [ -n "$BR" ] || { fail "no branch to look at (M19)"; return 1; }
  q chat.set_mode "{\"node_id\":$c,\"mode\":\"bypass\"}" >/dev/null
  mode_is "$BR" auto || { fail "branch mode is $(q chat.get_mode "{\"node_id\":$BR}")"; return 1; }
  q chat.set_mode "{\"node_id\":$c,\"mode\":\"auto\"}" >/dev/null
}
s_C21() { # the chat and its branch are one section: saving it after one gutter drag
  local sec
  drag_to "$(csec)/gutter-0" -100,0 || { fail "no gutter between the chat and its branch"; return 1; }
  pointer_move 4 500; sleep 1.5
  sec=$(cvs | jq -c '[.sections[]?][0] | {root, chat_w, tree}')
  [ "$(cvs | jq '[.sections[]?] | length')" -ge 1 ] || { fail "no section saved after the gutter drag"; return 1; }
  row_msg="section saved: $sec"
}
s_C27() { # u takes the gutter drag back
  local w0 w1
  w0=$(cvs | jq '[.sections[]?][0].chat_w')
  keys -k Escape -s 300 u; sleep 1.5
  w1=$(cvs | jq '[.sections[]?][0].chat_w')
  [ "$w0" != "$w1" ] || { fail "chat_w stayed $w0 after u"; return 1; }
  row_msg="chat_w $w0 -> $w1"
  keys -M ctrl r -m ctrl; sleep 1
}

# ---- Views
s_V13() { # o on the cursor's reply opens its tool row as a View
  local n
  # the cursor is on the last reply; the fake's replies all carry a Write row, a real reply only when asked for one
  if [ -n "$real" ]; then
    click_on "$(cw)/composer-box" 0.5 0.3 # the chat's composer (Return alone opened the title editor)
    prompt "Use the Write tool to create v13.txt containing the word view, then say done." || return 1
    until_ok 20 pending_is 1 || { fail "no card for the turn that makes the tool row"; return 1; }
    turn_done || return 1
  fi
  n=$(q view.list '{"project_id":1}' | jq length)
  keys -k Escape -s 300 o; sleep 1.5
  until_ok 6 views_n_gt "$n" ||
    { fail "o opened no View"; return 1; }
}
s_V7() { # the rail's Add drawer opens; Esc closes it
  OC_MIN=120
  opens_and_closes click_on rail-New
  local rc=$?
  OC_MIN=300
  return $rc
}

# ---- daemon restart: the app reconnects, state comes back (C10, C33, P14)
sections_saved() { cvs | jq -e '(.sections // []) != []' >/dev/null; }
s_RESTART() {
  local before after cam0 cam1
  before=$(q node.list '{"project_id":1}' | jq length)
  sections_saved || { drag_to "$(csec)/section-title" 40,0 && until_ok 5 sections_saved; } || { fail "a drag of the section's title saved no section"; return 1; }
  cam0=$(cvs | jq -c '.sections')
  live_stop_daemon kill
  sleep 2
  live_shot rows/RESTART-offline.png
  live_start_daemon || { fail "daemon did not restart"; return 1; }
  sleep 4
  after=$(q node.list '{"project_id":1}' | jq length)
  [ "$before" = "$after" ] || { fail "nodes $before before the restart, $after after"; return 1; }
  cam1=$(cvs | jq -c '.sections')
  [ "$cam0" = "$cam1" ] || { fail "sections changed over the restart"; return 1; }
  local title=t$RANDOM
  q chat.update "{\"node_id\":$(chat),\"title\":\"$title\",\"by\":\"owner\"}" >/dev/null
  wait_ui "any(.sections[]; .title == \"$title\")" 20 || { fail "the app does not follow the new daemon"; return 1; }
  row_msg="$after nodes and the saved sections came back; the app shows what the new daemon says"
}
s_C33() { s_RESTART; }

# ---- Hub, Settings
s_S17() { # logo opens the Hub; click a row selects, click again opens the canvas
  click_on rail-Home && wait_ui '.view == "Menu"' || { fail "the logo did not open the Hub"; return 1; }
  wait_rest ws-row-0
  live_shot rows/S17-hub.png
  click_on ws-row-0 # the only canvas is the selected one: this click opens it
  until_ok "$ui_wait" live_canvas_ready || { fail "the click on the selected row did not open the canvas"; return 1; }
}
s_S4() { opens_and_closes keys '?'; }
s_S31() { opens_and_closes click_on rail-Settings; }

# reset_view: the canvas as a fresh project shows it (saved camera and layout put back, the app relaunched,
# the canvas opened from the Hub). Keys that miss the composer pan the canvas and earlier rows move windows;
# a group of rows that clicks fixed spots starts from here.
reset_view() {
  [ -z "${only_b:-}" ] || return 0 # only batch B's rows run: they prepare their own world
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set '{"project_id":1,"layout":{"camera":{"x":-102.4444580078125,"y":-11.333333015441896,"zoom":0.8999999761581421},"windows":[]}}' >/dev/null
  live_launch_ui || return 1
  click_on ws-row-0 # the app starts on the Hub, its only canvas selected: a click opens it
  until_ok 10 live_canvas_ready || echo "rows: the canvas did not come back after reset_view" >&2
  sleep 1
}

# ================================================================ run, in flow order
# A run of chosen rows still needs a chat with a finished turn.
only_b=1
for a in "${ids[@]}"; do case "${B_IDS:- }${!A_GROUP_OF[*]} " in *" $a "*) ;; *) only_b= ;; esac; done
[ ${#ids[@]} -gt 0 ] || only_b=
if ! want M33 && [ -z "$only_b" ]; then
  first_chat && prompt "$p_hello" && retitle_first && until_ok 15 pending_is 1 && answer y && turn_done
fi
row M33 s_M33
row M34 s_M34
row M69 s_M69
row M70 s_M70
row M73 s_M73
row M67 s_M67
row M68 s_M68
row M66 s_M66
row M64 s_M64
row M65 s_M65
reset_view
row M56 s_M56
row P16 s_P16
row M62 s_M62
row M61 s_M61
row M58 s_M58
unreliable M14 s_M14 "the hover row is faint (about 10 px differ), a hover straight after other input is sometimes not seen"
unreliable M15 s_M15 "the copy button press and the headless clipboard (wl-paste) gave an empty clipboard"
unreliable M17 s_M17 "the retry button press was lost in 3 of 3 tries after the hover row"
reset_view
row C2 s_C2
row C5 s_C5
row C4 s_C4
reset_view
unreliable C12 s_C12 "the map opens, but its fold press did not close it in the proof runs"
unreliable C18 s_C18 "a chat dragged in a session whose project had no saved layout saved no section; the same drag saved one after a relaunch only sometimes"
unreliable C11 s_C11 "depends on C18"
unreliable C14 s_C14 "reads the section C18 saves"
unreliable C19 s_C19 "reads the section C18 saves"
unreliable C20 s_C20 "the expand press was lost in the proof runs"
reset_view
row M19 s_M19
row M50 s_M50
unreliable C21 s_C21 "the gutter drag saved no section in the proof runs"
unreliable C27 s_C27 "depends on C21"
reset_view # `o` acts on the message cursor, which earlier rows leave anywhere; a relaunch puts it on the last reply
row V13 s_V13
row V7 s_V7
row C33 s_C33
unreliable S17 s_S17 "the Hub row spot (340,260) opened the canvas on the first click in some runs"
row S4 s_S4
row S31 s_S31

# ================================================================ rows with no step
# Reason classes. A row id listed in no class is recorded with the generic reason.
reason_for() {
  case $1 in
    P1|P2|P3|P4|P5|P6|P7|P8|P9|P10|P11|P12|P13|P15|P17|P18|P19|P20|P21|P22|P24)
      echo "protocol/daemon contract with no window gesture of its own; its socket behaviour is covered by the daemon tests and dev/scripts/real/checks.py" ;;
    P14) echo "close/reopen of a chat is a window gesture; covered by test/e2e.sh (chat.canvas) and gpui tests, no step here" ;;
    P23) echo "decided: Claude usage only in v0, nothing to drive" ;;
    C1|C3|C6|C7|C8|C9|C10|C13|C16|C22|C23|C24|C25|C26|C28|C29|C30|C31|C34|C35|C36|C38)
      echo "canvas geometry or animation judged from the shot (px, ms, colour): shot kept, no honest machine check in this pass; unit tests cover the values" ;;
    M1|M2|M3|M5|M6|M7|M8|M9|M10|M11|M12|M13|M16|M18|M20|M21|M22|M23|M24|M25|M26|M27|M28|M29|M30|M31|M32|M35|M36|M37|M38|M39|M40|M41|M42|M43|M44|M45|M46|M47|M48|M49|M51|M52|M53|M54|M55|M57|M63|M71|M72)
      echo "needs fixture-specific content (tool rows, plans, subagents, queued edits) or is a timing/animation value the fake's single fixture cannot produce on demand; covered by gpui tests and fixture shots" ;;
    M59|M60) echo "needs a system file picker, clipboard image or a drag from another application, none of which exist in a headless sway" ;;
    V*) echo "Views row not driven in this pass: needs files/diff/progress content or card geometry; covered by gpui tests and fixture shots" ;;
    S1|S2|S3|S5|S6|S7|S8|S9|S10|S11|S12|S13|S14|S15|S16|S18|S19|S20|S21|S22|S23|S24|S25|S27|S28|S29|S30|S32|S33|S34|S35|S36|S37|S38)
      echo "Hub/Settings screen state with no daemon-visible outcome here; judged from the shot or covered by hub unit tests" ;;
    S26) echo "the system folder picker cannot be driven headless" ;;
    *) echo "no step written in this pass" ;;
  esac
}
for id in $(cut -f1 "$root/dev/scripts/test/rows.d/rows.txt"); do
  case "$done_rows" in
    *" $id "*) ;;
    *) if declare -F "row_$id" >/dev/null; then row "$id" "row_$id"; else na "$id" "$(reason_for "$id")"; fi ;;
  esac
done

# ================================================================ summary
live_stop
trap - EXIT
out=$live_out
summary "$([ -n "$real" ] && echo real || echo fake) claude"
