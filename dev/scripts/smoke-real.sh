#!/usr/bin/env bash
# Smoke run of the UI against the real daemon driving the REAL `claude` (uses the user's own login
# and a little quota: 3 turns on haiku, or $CLERSE_REAL_MODEL). Not a test and not run by CI; run
# it by hand, with CLERSE_REAL=1 (so nothing unattended starts it by accident).
#   add project -> Write request -> y -> fork + prompt -> Bash request -> n -> daemon restart.
# Headless in a private sway with a private socket and data dir. Prints the screenshot paths and
# writes the node tree to <out-dir>/nodes.ndjson.
# Real tier budget, the rules of crates/clerse-daemon/tests/real/run.rs: the run holds a lock on
# docs/status/cost-ledger.csv from start to end (real runs go one at a time). It refuses to start
# if the ledger is malformed or spent + its reserve ($1 per claude process, at most 3) could pass
# the $50 cap. The daemon's `claude` runs through dev/scripts/real/claude-capped.sh: --max-budget-usd 1
# per process, at most 3 processes, each one's stdout kept. A provisional row charging the whole
# reserve goes in first, so a killed run still counts; at exit it is replaced by what the
# processes spent, summed from their kept stdout.
# Usage: CLERSE_REAL=1 dev/scripts/smoke-real.sh [out-dir]   (needs `cargo build` first)
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
bin=$root/target/debug
out=$(realpath -m "${1:-$root/target/e2e}")
scale=${E2E_SCALE:-1}

[ "${CLERSE_REAL:-}" = 1 ] || { echo "smoke-real.sh: spends real quota; run it with CLERSE_REAL=1" >&2; exit 1; }
ledger=$root/docs/status/cost-ledger.csv
cap=50.000000
process_cap=1.000000
# The three turns start at most 3 claude processes (a turn that continues a live one starts none).
max_processes=3
reserve=$(awk -v c="$process_cap" -v n="$max_processes" 'BEGIN { printf "%.6f", c * n }')
model=${CLERSE_REAL_MODEL:-haiku}
case $model in *[,\"$'\n'$'\r']*) echo "smoke-real.sh: model '$model' cannot go in the ledger" >&2; exit 1 ;; esac
# ledger_spent <file>: dollars spent so far (6 decimals). Fails, never prints 0, on an empty file,
# a last line without its newline, a wrong first line or a malformed row.
ledger_spent() {
  [ -s "$1" ] && [ -z "$(tail -c 1 "$1")" ] || { echo "ledger: empty, or its last line has no newline" >&2; return 1; }
  awk -F, '
    { sub(/\r$/, "") }
    NR == 1 { if ($0 != "date,test,model,total_cost_usd") { bad = "first line is not the header" ; exit } next }
    $0 == "" { next }
    NF != 4 || $1 == "" || $2 == "" || $3 == "" || $4 !~ /^[0-9]+(\.[0-9]+)?$/ { bad = "line " NR " is malformed: " $0; exit }
    { micros += int($4 * 1000000 + 0.5) }
    END {
      if (NR == 0) bad = "the file is empty"
      if (bad != "") { print "ledger: " bad > "/dev/stderr"; exit 1 }
      printf "%d.%06d\n", int(micros / 1000000), micros % 1000000
    }' "$1"
}
# micros <dollars>: whole micro-dollars, so the cap comparison is exact integer arithmetic.
micros() { awk -v d="$1" 'BEGIN { printf "%d\n", int(d * 1000000 + 0.5) }'; }
# ledger_row <test> <model> <cost>: one row, one write, on fd 9 (the locked ledger, O_APPEND).
ledger_row() { printf '%s,%s,%s,%s\n' "$(date '+%FT%T')" "$1" "$2" "$(awk -v c="$3" 'BEGIN { printf "%.6f", c }')" >&9; }
# process_cost <file>: one process's spend from its kept stdout, the rules of `process_cost` in
# crates/clerse-daemon/tests/real/run.rs: the last result's total_cost_usd if no turn started after
# it, else the process cap (or that total if higher); plus the last total before each
# conversation_reset (a /clear restarts the totals). Each session's total is rounded to the
# micro-dollar before it is added, as `Usd` does. Prints "<usd> <1 if settled, else 0>".
process_cost() {
  jq -Rrn --argjson cap "$process_cap" '
    reduce (inputs | fromjson? | objects) as $m ({total: null, settled: false, banked: 0};
      if $m.type == "result" then
        if ($m.total_cost_usd | type) == "number" then .total = $m.total_cost_usd | .settled = true
        else .settled = false end
      elif $m.type == "conversation_reset" then .banked += ((.total // 0) * 1000000 | round)
        | .total = null
      elif $m.type == "stream_event" or $m.type == "assistant" or $m.type == "user"
        or ($m.type == "system" and $m.subtype == "init") then .settled = false
      else . end)
    | if .settled and .total != null then "\((.banked + (.total * 1000000 | round)) / 1000000) 1"
      else "\((.banked + (([$cap, (.total // 0)] | max) * 1000000 | round)) / 1000000) 0" end' "$1"
}

claude=$(command -v claude) || { echo "smoke-real.sh: no claude on PATH" >&2; exit 1; }
case $claude in /*) ;; *) echo "smoke-real.sh: claude must resolve to an absolute path, got '$claude'" >&2; exit 1 ;; esac
[ -f "$ledger" ] || { echo "smoke-real.sh: no cost ledger at $ledger (it is tracked in git)" >&2; exit 1; }
exec 9>>"$ledger"
flock -n 9 || { echo "smoke-real.sh: waiting for another real run (ledger lock)" >&2; flock 9; }
spent=$(ledger_spent "$ledger") || { echo "smoke-real.sh: cannot read the cost ledger $ledger" >&2; exit 1; }
if [ $(($(micros "$spent") + $(micros "$reserve"))) -gt "$(micros "$cap")" ]; then
  echo "smoke-real.sh: refused: \$$spent spent and this run may cost up to \$$reserve, which could pass the \$$cap cap ($ledger)" >&2
  exit 1
fi
mkdir -p "$out"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data"
export CLERSE_SOCKET=$work/clerse.sock CLERSE_DATA_DIR=$work/data
# The daemon's `claude` (sway and the UI inherit it too, should the UI start a daemon). The daemon
# scrubs its env before spawning it.
printf '#!/usr/bin/env bash\nexec bash %q %q %q %q %q "$@"\n' \
  "$root/dev/scripts/real/claude-capped.sh" "$claude" "$process_cap" "$max_processes" "$work" >"$work/claude"
chmod +x "$work/claude"
export CLERSE_CLAUDE_BIN=$work/claude
export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}
export FAKE_CLAUDE_LOG=$work/fake.log

# The provisional row: the whole reserve. This run holds the lock until it exits, so the row stays
# the ledger's last line until record_run replaces it.
start_len=$(stat -c %s "$ledger")
ledger_row "smoke-real (running or killed; reserve charged)" "$model" "$reserve"
echo "smoke-real.sh: \$$spent of \$$cap spent before this run, \$$reserve reserved; model $model" >&2

daemon_pid=
sway_pid=
# record_run: replace the provisional row with what this run's processes spent (all have ended by
# now); a run that started no process leaves no row. On any error the provisional row stays.
record_run() {
  local f c costs="" usd n unsettled test=smoke-real
  for f in "$work"/claude-*.ndjson; do
    [ -e "$f" ] || continue
    c=$(process_cost "$f") || return 1
    costs+="$c"$'\n'
  done
  truncate -s "$start_len" "$ledger" || return 1
  [ -n "$costs" ] || { echo "smoke-real.sh: no claude process started; no ledger row" >&2; return 0; }
  read -r usd n unsettled < <(printf '%s' "$costs" |
    awk '{ m += int($1 * 1000000 + 0.5); n++; if (!$2) u++ } END { printf "%d.%06d %d %d\n", int(m / 1000000), m % 1000000, n, u }')
  [ "$unsettled" -eq 0 ] || test="smoke-real ($unsettled of $n processes without a final result; cap charged)"
  ledger_row "$test" "$model" "$usd"
  echo "smoke-real.sh: ledger row: $(tail -n 1 "$ledger")" >&2
}
cleanup() {
  [ -n "$sway_pid" ] && kill "$sway_pid" 2>/dev/null || true
  [ -n "$daemon_pid" ] && kill "$daemon_pid" 2>/dev/null || true
  wait 2>/dev/null || true
  record_run || echo "smoke-real.sh: could not record the run; its provisional reserve row stays" >&2
  cp "$work"/*.log "$work"/claude-*.ndjson "$out"/ 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

# Children get no fd 9: a survivor must not keep the ledger locked after this script exits.
start_daemon() {
  "$bin/clerse-daemon" 9>&- >>"$work/daemon.log" 2>&1 &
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
  sway -c "$work/sway.conf" 9>&- >"$work/sway.log" 2>&1 &
sway_pid=$!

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
# A global/claude_bin setting would run claude without claude-capped.sh (the data dir is fresh).
[ "$(q settings.get '{"scope":"global","key":"claude_bin"}')" = null ] || fail "global/claude_bin is set: claude would run uncapped"
q settings.set "$(jq -cn --arg m "$model" '{scope: "global", key: "model", value: $m}')" >/dev/null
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
