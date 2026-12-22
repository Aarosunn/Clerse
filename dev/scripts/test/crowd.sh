#!/usr/bin/env bash
# Twelve turns at once: eight replies stream, three wait at a card, one CLI dies. All end right, and keys still answer.
#
#   dev/scripts/test/crowd.sh <out-dir>
#
# One session (lib/live.sh: private sway, daemon, app, fake claude, no quota). Twelve chats are sent a message over the
# socket at once (`max_concurrent_turns` 12); each process of the fake takes the next part from <work>/next. While they
# run, a click on the rail's `?` opens the keys sheet and Esc closes it, ten times: <out>/keys.txt has how long each took
# until it was drawn, and the same with nothing running before it. Then the three cards are answered by key. Build first.
# Exits 1 when a turn ends wrong, a card stays, or a key takes longer than 2 s (a debug build, a busy machine).
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: crowd.sh <out-dir>}
source "$root/dev/scripts/lib/live.sh"
export CLERSE_AGY_BIN=none
live_init "$out" || exit 1
trap live_stop EXIT
python3 "$root/dev/scripts/lib/perf.py" gen-stream "$live_work/stream.ndjson"
head -n 30 "$live_work/stream.ndjson" >"$live_work/dies.ndjson" # ends without a result: the process exits as a crashed one
cat >"$live_work/claude.sh" <<SH
#!/bin/sh
n=\$(flock "$live_work/next" sh -c 'n=\$((\$(cat "\$0") + 1)); echo \$n >"\$0"; echo \$n' "$live_work/next")
case \$n in
  2 | 5 | 9) export FAKE_CLAUDE_FIXTURE= FAKE_CLAUDE_DELAY_MS=5; unset FAKE_CLAUDE_FIXTURE ;;
  7) export FAKE_CLAUDE_FIXTURE="$live_work/dies.ndjson" FAKE_CLAUDE_DELAY_MS=40 ;;
  *) export FAKE_CLAUDE_FIXTURE="$live_work/stream.ndjson" FAKE_CLAUDE_DELAY_MS=40 ;;
esac
exec "$live_bin/clerse-fake-claude" "\$@"
SH
chmod +x "$live_work/claude.sh"
echo 0 >"$live_work/next"
export CLERSE_CLAUDE_BIN=$live_work/claude.sh
failed=0
bad() { echo "FAIL $*"; failed=1; }
seed() {
  q project.add "{\"path\":\"$live_work/project\"}" >/dev/null
  local s
  for s in '"max_concurrent_turns","value":12' '"permission_timeout_secs","value":600'; do
    q settings.set "{\"scope\":\"global\",\"key\":$s}" >/dev/null
  done
  for _ in $(seq 12); do q branch.create '{"project_id":1}' >/dev/null; done
}
LIVE_ARGS=$live_work/project live_start seed || exit 1
until_ok 10 live_canvas_ready || exit 1
# press <times>: ms from a click on `?` until the sheet is drawn, and from Esc until it is gone.
press() {
  local t0 i name at
  at=$(at rail-Keys) || return
  for i in $(seq "$1"); do
    for name in open close; do
      t0=${EPOCHREALTIME/./}
      # shellcheck disable=SC2086 # X Y
      if [ $name = open ]; then pointer_click $at && wait_for keys-sheet 20; else keys -k Escape && wait_gone keys-sheet 20; fi || return
      echo $(((${EPOCHREALTIME/./} - t0) / 1000))
      sleep 0.2
    done
  done
}
sum() { sort -n | awk '{ a[NR] = $1 } END { print "median " a[int((NR + 1) / 2)] " ms, worst " a[NR] " ms, " NR " keys" }'; }
keys -k Escape
press 5 >"$live_work/idle" || exit 1
roots=$(q node.list '{"project_id":1}' | jq -c '[.[] | select(.parent_id == null) | .id][:12]')
python3 - "$root/dev/scripts/lib" "$CLERSE_SOCKET" "$roots" <<'PY' || bad "a turn was not taken"
import json, sys
sys.path.insert(0, sys.argv[1])
from soak import Client
c = Client(sys.argv[2])
for n in json.loads(sys.argv[3]):
    c.call("turn.send", node_id=n, prompt=f"work {n}")
PY
until_ok 20 pending_is 3 || bad "$(q events.subscribe '{"project_id":1}' | jq length) cards wait, not 3"
echo "running: $(streaming_count)"
live_shot running.png
press 10 >"$live_work/keys" || bad "a key was not answered"
echo "running after the keys: $(streaming_count)"
{ echo "idle: $(sum <"$live_work/idle")"; echo "12 turns: $(sum <"$live_work/keys")"; tr '\n' ' ' <"$live_work/keys"; echo; } | tee "$live_out/keys.txt"
[ "$(sort -n "$live_work/keys" | tail -1)" -le 2000 ] || bad "a key took longer than 2 s"
for i in $(seq 8); do # the first press may only bring the card on screen
  pending_is 0 && break
  live_card_takes_keys 2>/dev/null; sleep 0.7; keys y; sleep 1
done
pending_is 0 || bad "cards still wait"
until_ok 90 streaming_is0 || bad "$(streaming_count) turns did not end"
ends=$(q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "assistant") | .status] | group_by(.) | map({(.[0]): length}) | add')
[ "$ends" = '{"done":11,"error":1}' ] || bad "they ended $ends"
echo "ends: $ends; whole: $(q node.list '{"project_id":1}' | jq '[.[] | select(.role == "assistant" and (.content.text | length) > 40000)] | length')"
ui_responsive 10 || bad "no frame after it"
live_shot after.png
! live_failed || bad "$(cat "$live_out/FAILED")"
[ "$failed" = 1 ] || echo "PASS crowd"
exit "$failed"
