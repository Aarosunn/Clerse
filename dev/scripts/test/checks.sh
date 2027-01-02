#!/usr/bin/env bash
# The checks, checked: each one here is given the fault it is there for and has to see it.
#
#   dev/scripts/test/checks.sh <out-dir>
#
# Sessions of lib/live.sh with a daemon and no window (fake claude, no quota); a minute. Build first (`cargo build`).
#   count      a CLI that works is counted, and the daemon's guard is not
#   none       a session that leaves nothing: live_stop says 0
#   left       a process that a CLI put out of the daemon's reach is found after the session and stopped; live_stop says 1
#   daemon     lib/sway.sh: a daemon is found by its folder and ended, also one that waits for it; one that cannot be told or
#              does not stop is a fault
#   died       a daemon that is gone though nobody stopped it is seen by the sampler's last look
#   sampler    a sampler that ended early is a fault of the session
#   map        an element that is not drawn is gone; without a map, or with a dead app, nothing is
#   growth     lib/soak.py: files and memory that grow and turns that fail are named, a flat phase is not
#   files      lib/soak.py counts the open files of a process, which the daemon shows nobody
#   wrappers   lib/realrun.py runs-dir, which tools/perf.sh and perf-gate.sh ask for cap-run, finds .runs from a linked worktree
#   binaries   lib/daemon_client.py takes the build of CARGO_TARGET_DIR, never an older one in .target
# Exits 1 when a check did not see its fault.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
top=${1:?usage: checks.sh <out-dir>}
source "$root/dev/scripts/lib/live.sh"
failed=0
is() {
  if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: $2, not $3"; failed=1; fi
}
session() {
  live_init "$top/$1" || exit 1
  python3 "$root/dev/scripts/lib/fixture.py" reply "$live_work/stream.ndjson"
  printf '#!/bin/sh\n%s\nexec "%s" "$@"\n' "${2:-}" "$live_bin/clerse-fake-claude" >"$live_work/claude.sh"
  chmod +x "$live_work/claude.sh"
  export CLERSE_CLAUDE_BIN=$live_work/claude.sh FAKE_CLAUDE_FIXTURE=$live_work/stream.ndjson FAKE_CLAUDE_DELAY_MS=20
  live_start_daemon || exit 1
  q project.add "{\"path\":\"$live_work/project\"}" >/dev/null
}
turn() {
  q turn.send "{\"node_id\":$(q branch.create '{"project_id":1}' | jq .id),\"prompt\":\"go\"}" >/dev/null
  until_ok 10 nodes_ok 'any(.[]; .status == "streaming" and (.content.text | length) > 0)' || { echo "FAIL no reply runs"; exit 1; }
}
trap live_end EXIT

session count
is "count: none before a turn" "$(live_sampler count "$live_work")" 0
turn
is "count: the one that works" "$(live_sampler count "$live_work")" 1
is "count: with the guard" "$(live_sampler left "$live_work" | wc -l)" 2
live_stop
is "none: live_stop" $? 0

session left '(setsid sleep 300 >/dev/null 2>&1 </dev/null &)'
turn
live_stop 2>/dev/null
is "left: live_stop" $? 1
is "left: named" "$(cut -d' ' -f2- "$live_out/leftover.txt")" "sleep 300"
sleep 0.2
is "left: stopped" "$([ -e "/proc/$(cut -d' ' -f1 "$live_out/leftover.txt")" ]; echo $?)" 1

session daemon
theirs=$live_daemon_pid live_daemon_pid=
is "daemon: found" "$(daemon_of "$CLERSE_DATA_DIR")" "$theirs"
is "daemon: a folder without one" "$(daemon_of "$live_work"; echo $?)" 0
cp "$CLERSE_DATA_DIR/canvas.db.lock" "$live_work/number"
echo "{\"pid\":$$}" >"$CLERSE_DATA_DIR/canvas.db.lock"
is "daemon: a number of somebody else" "$(daemon_of "$CLERSE_DATA_DIR" 2>/dev/null; echo $?)" 1
cp "$live_work/number" "$CLERSE_DATA_DIR/canvas.db.lock"
CLERSE_SOCKET=$live_work/second.sock "$live_bin/clerse-daemon" 2>/dev/null & second=$!
mv "$CLERSE_SOCKET" "$CLERSE_SOCKET.old"
live_stop
is "daemon: live_stop" $? 0
is "daemon: both ended" "$(ps -o stat= -p "$theirs,$second" | grep -vc Z)" 0

session stuck
kill -STOP "$live_daemon_pid"
theirs=$live_daemon_pid live_daemon_pid=
live_stop 2>/dev/null
is "stuck: live_stop" $? 1
is "stuck: named" "$(cut -c-27 "$live_out/leftover.txt")" "? the daemon of the app did"
is "stuck: ended" "$(ps -o stat= -p "$theirs" | grep -vc Z)" 0

true & dead_pid=$!
wait "$dead_pid"
session died
daemon=$(<"$live_work/daemon.pid")
echo "$dead_pid" >"$live_work/daemon.pid"
: >"$live_work/sampler.stop"
live_sampler run "$live_out" "$live_work"
echo "$daemon" >"$live_work/daemon.pid"
live_stop 2>/dev/null
is "died: live_stop" $? 1
is "died: named" "$(grep -c "daemon (pid $dead_pid) died" "$live_out/FAILED")" 1

session sampler
false & live_sampler_pid=$!
live_stop 2>/dev/null
is "sampler: live_stop" $? 1

session map
live_ui_pid=$BASHPID
is "map: none yet" "$(is_gone win-1; echo $?)" 1
echo '{"marks":[{"name":"win-1","path":"win-1","x":1,"y":1,"w":5,"h":5}]}' >"$CLERSE_UI_MAP"
is "map: drawn" "$(is_gone win-1; echo $?)" 1
is "map: not drawn" "$(is_gone win-2; echo $?)" 0
live_ui_pid=$dead_pid
is "map: a dead app" "$(is_gone win-2; echo $?)" 1
live_ui_pid=
live_stop

python3 - "$root/dev/scripts/lib" "$top" <<'PY' || failed=1
import contextlib
import io
import os
import sys
from pathlib import Path

sys.path.insert(0, sys.argv[1])
from soak import Soak, open_files


def growth(files=0, failed=0, memory=0):
    soak = Soak.__new__(Soak)
    soak.out, soak.behind, soak.failed = Path(sys.argv[2]), {"text": 0}, {"text": failed}
    soak.rows = [{"phase": "text", "s": n, "rounds": 5 * n, "daemon_kb": 5000 + memory * n, "daemon_files": 20 + files * n}
                 for n in range(40)]
    with contextlib.redirect_stdout(io.StringIO()):
        return len(soak.growth(["text"], soak.rows, "growth-checked.md"))


seen = [growth(), growth(memory=1), growth(files=1), growth(failed=3), growth(memory=900)]
if seen != [0, 0, 1, 1, 1]:
    sys.exit(f"FAIL growth: faults named {seen}, not [0, 0, 1, 1, 1]")
print("PASS growth")
before = open_files(os.getpid())
with open(os.devnull), open(os.devnull):
    more = open_files(os.getpid()) - before
if more != 2:
    sys.exit(f"FAIL files: two more were counted as {more}")
print("PASS files")
PY

repo=$(mktemp -d "$top/wrappers.XXXXXX")
mkdir -p "$repo/main/dev/scripts/lib" && cp "$root/dev/scripts/lib/realrun.py" "$repo/main/dev/scripts/lib/" &&
  git -C "$repo/main" init -q && git -C "$repo/main" add . && git -C "$repo/main" -c user.name=c -c user.email=c@c commit -qm c &&
  git -C "$repo/main" worktree add -q "$repo/main/.runs/wt" 2>/dev/null
is "wrappers: from a worktree" "$(python3 "$repo/main/.runs/wt/dev/scripts/lib/realrun.py" runs-dir)" "$repo/main/.runs"

python3 - "$root/dev/scripts/lib" <<'PY' || failed=1
import os
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, sys.argv[1])
import daemon_client

with tempfile.TemporaryDirectory() as repo, tempfile.TemporaryDirectory() as target:
    (Path(repo) / ".target/debug").mkdir(parents=True)
    (Path(repo) / ".target/debug/clerse-daemon").touch()
    daemon_client.REPO_ROOT = Path(repo)
    os.environ["CARGO_TARGET_DIR"] = target
    try:
        stale = daemon_client.find_binaries()
    except FileNotFoundError:
        stale = None
    (Path(target) / "debug").mkdir()
    (Path(target) / "debug/clerse-daemon").touch()
    built = daemon_client.find_binaries()[0]
if stale or built != Path(target) / "debug/clerse-daemon":
    sys.exit(f"FAIL binaries: took {stale or built}, not the build of CARGO_TARGET_DIR")
print("PASS binaries")
PY
ledger=$(mktemp "$top/ledger.XXXXXX")
budget() { echo "$(python3 "$root/dev/scripts/lib/realrun.py" budget --ledger "$ledger" "$@" 2>/dev/null) $?"; }
printf 'date,test,model,total_cost_usd\nd,t,haiku,12.5\n' >"$ledger"
is "budget: left" "$(budget)" "12.500000 37.500000 0"
is "budget: a reserve up to the cap" "$(budget --reserve 37.5)" "12.500000 37.500000 0"
is "budget: a reserve past the cap" "$(budget --reserve 37.500001)" " 1"
printf 'date,test,model,total_cost_usd\nd,t,haiku,50\n' >"$ledger"
is "budget: nothing left" "$(budget)" " 1"
printf 'date,test,model,total_cost_usd\nd,t,haiku,1' >"$ledger"
is "budget: a cut ledger" "$(budget)" " 1"
fixture() { python3 "$root/dev/scripts/lib/fixture.py" "$@" && jq -sc "$jq_says" "${2:?}"; }
jq_says='{pieces: [.[] | .event.delta.text? // empty] | length, whole: ([.[] | .event.delta.text? // empty] | add) == (.[-1].result),
  started: [.[] | select(.subtype == "task_started") | .task_id], end: .[-1].type}'
is "fixture: a reply" "$(fixture reply "$top/reply.ndjson")" '{"pieces":800,"whole":true,"started":[],"end":"result"}'
is "fixture: a reply of words" "$(fixture reply "$top/reply.ndjson" --words 3)" '{"pieces":3,"whole":true,"started":[],"end":"result"}'
is "fixture: shells" "$(fixture shells "$top/shells.ndjson" "$top/tasks" b1 b2)" \
  '{"pieces":0,"whole":false,"started":["b1","b2"],"end":"result"}'
is "fixture: what a shell says" "$(cat "$top/tasks/b2.output")" "said by b2"
perf() { python3 "$root/dev/scripts/lib/perf.py" "$@"; }
jq -n '{frames: 2, counts: ({draws: {total: 2}} + ([("views", "layouts", "shapes", "glyphs", "primitives", "allocs") | {(.): {total: 6}}] | add))}' \
  >"$top/stats.json"
perf pack-run "$top/run.json" "$top/stats.json" 1 2 none none 1.5 i915 && perf aggregate "$top/perf.json" "idle:$top/run.json" >/dev/null
is "perf: counts per frame" "$(jq -c '.scenarios.idle.counts_per_frame' "$top/perf.json")" \
  '{"views":3.0,"layouts":3.0,"shapes":3.0,"glyphs":3.0,"primitives":3.0,"allocs":3.0}'
is "perf: the chip" "$(jq -r '.scenarios.idle.gpu' "$top/perf.json")" i915
picture=$top/ocr.png
magick -size 400x120 xc:'#1c1c1c' -font "$root/crates/clerse-ui/theme/assets/fonts/Geist-Bold.ttf" -fill '#e8e8e8' \
  -pointsize 28 -annotate +12+50 'Views 2 done' -annotate +12+95 'Read 2 files' "$picture"
is "ocr: the crop" "$(OCR_TONE='-level 20%,80%' ocr_text "$picture" 400x60+0+60)" "Read 2 files"
is "ocr: not a missing picture" "$(ocr_text "$top/none.png" 2>/dev/null; echo $?)" 2
exit "$failed"
