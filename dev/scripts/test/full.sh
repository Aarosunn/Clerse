#!/usr/bin/env bash
# The disk with the data runs full while the app works, and has room again.
#
#   dev/scripts/test/full.sh <out-dir>
#
# The data folder is a 4 MB tmpfs in a user namespace of this script's own (`unshare -rm`: no root, nothing outside sees
# it; where that is refused it says so and exits 3). One session in it (lib/live.sh, fake claude, no quota):
#   a turn while there is room; a file takes the rest; a message is sent: the app says why it is not taken, the text is not
#   lost, app and daemon live on; the same for a reply that was on its way when the disk ran full; the file goes: the
#   message is sent and answered, and what was there before is whole (SQLite's integrity_check). Then the daemon starts
#   on the full disk.
# <out>/*.png. Exits 1 when a check fails.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: full.sh <out-dir>}
if [ -z "${CLERSE_FULL_NS:-}" ]; then
  unshare -rm true 2>/dev/null || { echo "full: no user namespaces here"; exit 3; }
  CLERSE_FULL_NS=1 exec unshare -rm bash "$0" "$out"
fi
source "$root/dev/scripts/lib/live.sh"
export CLERSE_AGY_BIN=none
live_init "$out" || exit 1
end() { local rc=$?; live_stop_ui; live_stop_daemon term; umount "$live_work/data"; (exit "$rc"); live_end; }
trap end EXIT
mount -t tmpfs -o size=4m tmpfs "$live_work/data" || { echo "full: no tmpfs in the namespace"; exit 3; }
printf '#!/bin/sh\n. "%s/play.sh"\nexec "%s" "$@"\n' "$live_work" "$live_bin/clerse-fake-claude" >"$live_work/claude.sh"
chmod +x "$live_work/claude.sh"
export CLERSE_CLAUDE_BIN=$live_work/claude.sh
python3 "$root/dev/scripts/lib/perf.py" gen-stream "$live_work/stream.ndjson"
play() { echo "export FAKE_CLAUDE_FIXTURE='$1' FAKE_CLAUDE_DELAY_MS=$2" >"$live_work/play.sh"; }
quick() { play "$root/dev/fixtures/claude/resume.ndjson" 5; }
fill() { dd if=/dev/zero of="$live_work/data/ballast" bs=4k 2>/dev/null; echo "left: $(df --output=avail -k "$live_work/data" | tail -1) kB"; }
room() { rm -f "$live_work/data/ballast"; }
failed=0
bad() { echo "FAIL $*"; failed=1; return 1; }
user_n() { [ "$(q node.list '{"project_id":1}' | jq --arg t "$1" '[.[] | select(.role == "user" and .status != "draft" and .content.text == $t)] | length')" = "$2" ]; }
alive() { live_pids_alive || bad "$1: the app or the daemon died"; }
last() { q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "assistant")][-1] | {status, end: .content.end, error: .content.error, length: (.content.text | length)}'; }

quick
LIVE_ARGS=$live_work/project live_start && until_ok 10 live_canvas_ready || exit 1
q settings.set '{"scope":"global","key":"live_memory_mb","value":0}' >/dev/null
live_send "first words" && until_ok 10 user_n "first words" 1 && until_ok 20 streaming_is0 || bad "the first turn"

fill
live_send "plum tree"; sleep 3; live_shot sent-full.png
alive "a message"
if user_n "plum tree" 0; then
  reads composer-box "plum" || bad "the message is nowhere"
  reads composer-status "." && echo "it says: $ui_read"
else
  echo "taken all the same: $(last)"
fi
room; sleep 1
user_n "plum tree" 1 || { live_focus_composer; keys -k Return; }
until_ok 10 user_n "plum tree" 1 || bad "with room again the message is not there once"
until_ok 20 streaming_is0 || bad "with room again its turn does not end"

play "$live_work/stream.ndjson" 10
live_send "tell me more"; until_ok 10 nodes_ok 'any(.[]; .status == "streaming" and (.content.text | length) > 500)' || bad "no reply"
fill
until_ok 60 streaming_is0 || bad "a reply that met the full disk never ends"
sleep 1; live_shot reply-full.png; alive "a reply"
echo "the reply: $(last)"
room; sleep 1; quick
echo "with room: $(last)"
live_focus_composer; live_send "and now"; until_ok 10 user_n "and now" 1 || bad "no message after it"
until_ok 20 streaming_is0 || bad "no end after it"
live_shot after.png
[ "$(last | jq -r .status)" = done ] || bad "the last reply: $(last)"

fill; live_stop_daemon term
# It may refuse, with the reason; it may not break what is there.
"$live_bin/clerse-daemon" >"$live_out/start-full.log" 2>&1 & pid=$!
sleep 3; if kill -0 $pid 2>/dev/null; then echo "it starts on a full disk"; kill $pid; wait $pid; else echo "it does not start: $(tail -2 "$live_out/start-full.log")"; fi
live_shot start-full.png
room; live_start_daemon || bad "no daemon with room again"
for t in "first words" "plum tree" "tell me more" "and now"; do user_n "$t" 1 || bad "\"$t\" is not there once"; done
kept=$(q node.list '{"project_id":1}' | jq '[.[] | select(.content.end == "not_saved") | .content.text | length] | add')
[ "${kept:-0}" -gt 40000 ] || bad "the reply that met the full disk has $kept characters after a restart"
[ "$(sqlite3 "$live_work/data/canvas.db" 'PRAGMA integrity_check')" = ok ] || bad "the database is damaged"
until_ok 40 ui_responsive 5 || bad "no frame at the end"
live_shot end.png
alive "the end"
cp "$live_work/data/daemon.log" "$live_out/" 2>/dev/null
[ "$failed" = 1 ] || echo "PASS full"
exit "$failed"
