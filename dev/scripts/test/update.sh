#!/usr/bin/env bash
# The program is updated while it works: what a user sees of it.
#
#   dev/scripts/test/update.sh <out-dir> <folder of a newer build> [case...]
#
# Both builds are debug builds; the older one is the usual (lib/live.sh). The newer one is the same source (another first
# migration would put the data aside) with a higher `version` in Cargo.toml: raise it, build, copy clerse, clerse-daemon
# and clerse-fake-claude into a folder, put it back.
# Each case installs the old build into a folder of its own, starts the app, puts the new files over the old ones
# (renamed into place, as a package manager does) and starts the app again. Cases:
#   idle       nothing runs: the new daemon takes over, nothing is said
#   reply      a reply is on its way: the app says so and waits; the reply ends whole, then the new daemon starts by itself
#   restart    the same, and "Restart now": the reply ends there, its text so far is kept
#   window     the old window is still open when a new one starts: it says so
#   same       the same version, built again: its daemon takes over too
#   dev        the data is a database of a development build: put aside, said once, an empty canvas, the old file whole
# <out>/<case>/*.png: what was on the screen. Exits 1 when a case fails.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
top=${1:?usage: update.sh <out-dir> <folder of a newer build> [case...]}
new=$(realpath "${2:?the folder of a newer build}")
shift 2
[ $# -gt 0 ] || set -- idle reply restart window same dev
source "$root/dev/scripts/lib/live.sh"
export CLERSE_AGY_BIN=none
failed=0
bad() { echo "FAIL $case: $*"; failed=1; return 1; }

put_in() { # <folder of a build>: its files over the installed ones
  local b
  for b in clerse clerse-daemon clerse-fake-claude; do cp "$1/$b" "$live_bin/$b.new" && mv -f "$live_bin/$b.new" "$live_bin/$b"; done
}
version() { q daemon.version '{}' | jq -r .version; }
version_is() { [ "$(version)" = "$1" ]; }
daemons() { local p; for p in $(pgrep -u "$(id -u)" -x clerse-daemon); do tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null | grep -qx "CLERSE_SOCKET=$CLERSE_SOCKET" && echo "$p"; done; }
start() { # sway and the app, which starts the daemon itself
  sway_start "$live_work" 1600 1000 1 live || return
  live_sway_pid=$sway_pid
  LIVE_ARGS=$live_work/project live_launch_ui || return
  live_frames & live_frames_pid=$!
  until_ok 10 live_canvas_ready || return
}
again() { live_stop_ui; LIVE_ARGS=$live_work/project live_launch_ui; }
reply() { q node.list '{"project_id":1}' | jq -c '[.[] | select(.role == "assistant")][-1] | {status, end: .content.end, length: (.content.text | length)}'; }
slow() { python3 "$root/dev/scripts/lib/perf.py" gen-stream "$live_work/stream.ndjson"; export FAKE_CLAUDE_FIXTURE=$live_work/stream.ndjson FAKE_CLAUDE_DELAY_MS=${1:-25}; }
says() { reads canvas-no-daemon "$1" || bad "the notice does not say: $1"; }

run_idle() {
  start || return
  local was; was=$(daemons)
  put_in "$new"; again || bad "no window" || return
  until_ok 8 version_is "$newer" || bad "daemon $(version)"
  until_ok 8 live_canvas_ready || bad "no canvas"
  live_shot "after.png"
  [ "$(daemons | wc -l)" = 1 ] && [ "$(daemons)" != "$was" ] || bad "daemons: $was, now $(daemons)"
}
run_reply() {
  slow; start || return
  live_send "count for me"; until_ok 10 nodes_ok 'any(.[]; .status == "streaming" and (.content.text | length) > 0)' || bad "no reply" || return
  put_in "$new"; again || return
  wait_for canvas-no-daemon 8 || bad "nothing is said" || return
  live_shot "waits.png"
  says "1 ?reply still runs"
  version_is "$older" || bad "the old daemon is gone: $(version)"
  until_ok 60 version_is "$newer" || bad "the new daemon did not start" || return
  until_ok 8 live_canvas_ready || bad "no canvas"
  sleep 1; live_shot "after.png"
  echo "reply: $(reply)"
  nodes_ok '[.[] | select(.role == "assistant")][-1] | .status == "done"' || bad "$(reply)"
}
run_restart() {
  slow; start || return
  live_send "count for me"; until_ok 10 nodes_ok 'any(.[]; .status == "streaming" and (.content.text | length) > 200)' || bad "no reply" || return
  put_in "$new"; again || return
  wait_for canvas-restart 8 || bad "no button" || return
  click_on canvas-restart
  sleep 0.3; live_shot "pressed.png"
  until_ok 15 version_is "$newer" || bad "the new daemon did not start" || return
  until_ok 8 live_canvas_ready || bad "no canvas"
  sleep 1; live_shot "after.png"
  echo "reply: $(reply)"
  nodes_ok '[.[] | select(.role == "assistant")][-1] | .status != "streaming" and .content.end == "daemon_restarted" and (.content.text | length) > 200' || bad "$(reply)"
}
run_window() {
  start || return
  local old=$live_ui_pid map=$CLERSE_UI_MAP
  put_in "$new"
  export CLERSE_UI_MAP=$live_work/ui-map-new.json
  LIVE_ARGS=$live_work/project live_launch_ui || return
  until_ok 8 version_is "$newer" || bad "daemon $(version)"
  until_ok 8 live_canvas_ready || bad "no canvas in the new window"
  CLERSE_UI_MAP=$map # the old one, on the left
  until_ok 8 reads composer-status "newer version is running" || bad "the old window does not say what it is"
  live_shot both.png
  kill -0 "$old" && kill "$old" || bad "the old window died"
}
run_same() {
  start || return
  local was; was=$(daemons)
  put_in "$built"; again || return
  until_ok 8 live_canvas_ready || bad "no canvas"
  [ "$(daemons | wc -l)" = 1 ] && [ "$(daemons)" != "$was" ] || bad "daemons: $was, now $(daemons)"
}
run_dev() {
  put_in "$new"
  local db=$CLERSE_DATA_DIR/canvas.db kept
  python3 - "$db" "$root/crates/clerse-daemon/src/data/store/old/v0.2.0-dev.sql" "$live_work/project" <<'PY'
import sqlite3, sys
db = sqlite3.connect(sys.argv[1]); db.executescript(open(sys.argv[2]).read())
db.execute("PRAGMA user_version = 1")
cols = [(c[1], c[2], c[3], c[4]) for c in db.execute("PRAGMA table_info(projects)")]
vals = {n: ("mine" if t == "TEXT" else 1) for n, t, need, d in cols if need and d is None and n != "id"}
if "path" in vals: vals["path"] = sys.argv[3]
db.execute(f"INSERT INTO projects ({','.join(vals)}) VALUES ({','.join('?' * len(vals))})", list(vals.values()))
db.commit(); db.close()
PY
  local sum; sum=$(sqlite3 "$db" .dump | sha256sum)
  sway_start "$live_work" 1600 1000 1 live || return
  live_sway_pid=$sway_pid
  LIVE_ARGS=$live_work/project live_launch_ui || return
  live_frames & live_frames_pid=$!
  wait_for canvas-no-daemon 8 || bad "nothing is said" || return
  live_shot "said.png"
  says "development version"
  click_on canvas-restart || bad "no Go on"
  until_ok 10 live_canvas_ready || bad "no canvas"
  live_shot "after.png"
  [ "$(sqlite3 "$db.old" .dump | sha256sum)" = "$sum" ] || bad "the old file is not whole"
  again || return
  sleep 2; live_shot "second.png"
  ! ui_box canvas-no-daemon >/dev/null || bad "said twice"
  until_ok 8 live_canvas_ready || bad "no canvas"
}

if [ $# -gt 1 ]; then
  for case; do bash "$0" "$top" "$new" "$case" || failed=1; done
  exit "$failed"
fi
case=$1
live_init "$top/$case" || exit 1
trap 'live_stop; stop_daemon_at "$CLERSE_SOCKET"' EXIT
built=$live_bin live_bin=$live_work/bin
mkdir "$live_bin" && put_in "$built"
export CLERSE_CLAUDE_BIN=$live_bin/clerse-fake-claude
older=$("$built/clerse-daemon" --version | cut -d' ' -f2)
newer=$("$new/clerse-daemon" --version | cut -d' ' -f2)
"run_$case" || bad "stopped early"
if [ "$failed" = 0 ]; then echo "PASS $case"; else live_shot "failed.png"; fi
exit "$failed"
