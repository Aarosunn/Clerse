#!/usr/bin/env bash
# Single-run executor for dev/scripts/tools/perf.sh (invoked through cap-run).
# Usage: bash dev/scripts/lib/perf-run.sh <scenario> <bin_dir> <out_run_json>
#
# Runs one scenario in a private headless sway (1600x1000, scale 1) with private CLERSE_SOCKET,
# CLERSE_DATA_DIR, CLERSE_TRANSCRIPTS_DIR, fake claude only, and motion ON (CLERSE_NO_MOTION unset).
set -euo pipefail

scenario=${1:?usage: perf-run.sh <scenario> <bin_dir> <out_run_json>}
bin_dir=${2:?usage: perf-run.sh <scenario> <bin_dir> <out_run_json>}
out_json=${3:?usage: perf-run.sh <scenario> <bin_dir> <out_run_json>}

root=$(cd "$(dirname "$0")/../../.." && pwd)
perf_py="$root/dev/scripts/lib/perf.py"
clerse_bin="$bin_dir/clerse"
daemon_bin="$bin_dir/clerse-daemon"
fake_claude="$bin_dir/clerse-fake-claude"

work=$(mktemp -d)
mkdir -p "$work/project" "$work/data" "$work/transcripts"
printf '# Perf Project\n\nSmall deterministic workspace for dev/scripts/tools/perf.sh.\n' > "$work/project/README.md"

export CLERSE_SOCKET="$work/clerse.sock"
export CLERSE_DATA_DIR="$work/data"
export CLERSE_TRANSCRIPTS_DIR="$work/transcripts"
export CLERSE_CLAUDE_BIN="$fake_claude"
# No Codex: the daemon would give the one on this computer an account.
export CLERSE_CODEX_BIN=none
export CLERSE_AGY_BIN=none
unset CLERSE_NO_MOTION || true

daemon_pid=
sway_pid=

source "$root/dev/scripts/lib/sway.sh"
cleanup() {
  if [ -n "${sway_pid:-}" ]; then
    kill "$sway_pid" 2>/dev/null || true
    wait "$sway_pid" 2>/dev/null || true
  fi
  if [ -n "${daemon_pid:-}" ]; then
    kill "$daemon_pid" 2>/dev/null || true
    wait "$daemon_pid" 2>/dev/null || true
  fi
  # Stop any daemon spawned by the UI on our private socket.
  stop_daemon_at "$work/clerse.sock"
  rm -rf "$work"
}
trap cleanup EXIT

sway_start "$work" 1600 1000 1 perf-run || exit 1

# shellcheck source=dev/scripts/lib/drive.sh
source "$root/dev/scripts/lib/drive.sh"
drive_init "$work"

read_proc_mem() {
  local pid=$1 field=$2
  awk -v f="$field:" '$1 == f { print $2; found=1; exit } END { exit !found }' "/proc/$pid/status" ||
    { echo "perf-run: no $field of process $pid ($scenario)" >&2; return 1; }
}

q() {
  printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1) | .result' | head -1
}

# reply_done <reply's node id>: it has ended well within 30 s; a smaller scene than the scenario's would look faster.
reply_done() {
  local i status=
  for i in $(seq 150); do
    status=$(q node.list '{"project_id":1}' | jq -r --argjson n "$1" '.[] | select(.id == $n) | .status') || status="not to be read"
    [ "$status" != done ] || return 0
    sleep 0.2
  done
  echo "perf-run: reply $1 is ${status:-not there}, not done ($scenario)" >&2
  return 1
}

wait_projects_1() {
  local i
  for i in $(seq 40); do
    if [ "$(q project.list '{}' 2>/dev/null | jq 'length' 2>/dev/null || echo 0)" = "1" ]; then
      return 0
    fi
    sleep 0.25
  done
  echo "perf-run: project was not added" >&2
  return 1
}

start_daemon() {
  "$daemon_bin" >"$work/daemon.log" 2>&1 &
  daemon_pid=$!
  local i
  for i in $(seq 50); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "perf-run: daemon did not start" >&2; cat "$work/daemon.log" >&2; exit 1; }
}

launch_ui() {
  local extra_args=$1
  local stats_file="$work/stats.json"
  cat > "$work/launch-ui.sh" <<EOF
#!/usr/bin/env bash
cd "$work/project"
printf '%s\n' "\$\$" > "$work/ui.pid"
export CLERSE_SOCKET="$CLERSE_SOCKET"
export CLERSE_DATA_DIR="$CLERSE_DATA_DIR"
export CLERSE_TRANSCRIPTS_DIR="$CLERSE_TRANSCRIPTS_DIR"
export CLERSE_CLAUDE_BIN="$CLERSE_CLAUDE_BIN"
export CLERSE_CODEX_BIN=none
export CLERSE_AGY_BIN=none
export CLERSE_FRAME_STATS="$stats_file"
unset CLERSE_NO_MOTION || true
exec "$clerse_bin" $extra_args
EOF
  swaymsg -q exec "bash $work/launch-ui.sh >$work/ui.log 2>&1"
  local i
  for i in $(seq 100); do
    swaymsg -t get_tree | grep -q '"app_id": "clerse"' && [ -s "$work/ui.pid" ] && [ -s "$stats_file" ] && break
    sleep 0.1
  done
  swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "perf-run: no clerse window ($scenario)" >&2; cat "$work/ui.log" >&2; exit 1; }
  [ -s "$work/ui.pid" ] || { echo "perf-run: missing ui.pid ($scenario)" >&2; exit 1; }
  [ -s "$stats_file" ] || { echo "perf-run: missing frame stats ($scenario)" >&2; cat "$work/ui.log" >&2; exit 1; }
}

t0=$(date +%s.%N)

case "$scenario" in
  idle)
    start_daemon
    launch_ui --home
    sleep 0.5
    keys -k space
    sleep 0.8
    keys -M ctrl n -m ctrl -s 400 -k Return
    wait_projects_1
    sleep 8
    ;;

  long-chat)
    launch_ui "--fixture perf-long-chat"
    sleep 0.5
    up_keys=$(printf 'k%.0s' $(seq 400))
    down_keys=$(printf 'j%.0s' $(seq 400))
    keys -d 10 "$up_keys" -s 300 "$down_keys"
    sleep 1.2
    ;;

  tiles-20)
    launch_ui "--fixture perf-tiles-20"
    sleep 0.5
    pointer_start
    pointer_run "
      hover 800 500; down middle;
      glide 250 250 45; glide 1350 250 45; glide 1350 750 45; glide 250 750 45; glide 800 500 45;
      glide 250 250 45; glide 1350 250 45; glide 1350 750 45; glide 250 750 45; glide 800 500 45;
      up middle
    "
    sleep 1.2
    ;;

  stream)
    python3 "$perf_py" gen-stream "$work/stream.ndjson"
    export FAKE_CLAUDE_FIXTURE="$work/stream.ndjson"
    export FAKE_CLAUDE_DELAY_MS=10
    start_daemon
    launch_ui --home
    sleep 0.5
    keys -k space
    sleep 0.8
    keys -M ctrl n -m ctrl -s 400 -k Return
    wait_projects_1
    keys -k Return -s 300 "explain the canvas pipeline" -k Return
    # Wait for the 800-chunk (~4000-token) stream to complete + FrameStats quiet flush.
    done_stream=0
    for _ in $(seq 120); do
      if [ -s "$work/stats.json" ] && jq -e '(.deltas // 0) >= 750 and .stream != null' "$work/stats.json" >/dev/null 2>&1; then
        done_stream=1
        break
      fi
      sleep 0.5
    done
    [ "$done_stream" = 1 ] || { echo "perf-run: stream did not finish in time" >&2; cat "$work/stats.json" "$work/ui.log" "$work/daemon.log" >&2; exit 1; }
    sleep 2.2
    ;;

  drag)
    # Only a live project can be arranged: three chats with a long reply each, seen from afar, and
    # the first one dragged by its section's tab across the free canvas beside them.
    python3 "$perf_py" gen-stream "$work/stream.ndjson"
    export FAKE_CLAUDE_FIXTURE="$work/stream.ndjson"
    export FAKE_CLAUDE_DELAY_MS=0
    start_daemon
    q project.add "{\"path\":\"$work/project\"}" >/dev/null
    for i in 1 2 3; do
      node=$(q branch.create '{"project_id":1}' | jq .id)
      reply_done "$(q turn.send "{\"node_id\":$node,\"prompt\":\"Chat $i of the drag benchmark\"}" | jq .assistant_node.id)"
    done
    q canvas.set '{"project_id":1,"layout":{"windows":[],"camera":{"x":0,"y":0,"zoom":0.35}}}' >/dev/null
    launch_ui --home
    sleep 0.5
    keys -k space
    sleep 0.8
    keys -k Return
    sleep 1
    pointer_start
    # 600 glide steps * ~16 ms = ~10 s of continuous dragging.
    pointer_run "
      hover 170 33; down;
      glide 700 150 100; glide 1100 150 100; glide 1100 500 100; glide 600 500 100; glide 600 150 100; glide 170 33 100;
      up
    "
    sleep 1.2
    ;;

  zoom)
    python3 "$perf_py" gen-stream "$work/stream.ndjson"
    export FAKE_CLAUDE_FIXTURE="$work/stream.ndjson"
    export FAKE_CLAUDE_DELAY_MS=0
    start_daemon
    q project.add "{\"path\":\"$work/project\"}" >/dev/null
    node=$(q branch.create '{"project_id":1}' | jq .id)
    for i in 1 2; do
      node=$(q turn.send "{\"node_id\":$node,\"prompt\":\"Reply $i of the zoom benchmark\"}" | jq .assistant_node.id)
      reply_done "$node"
    done
    launch_ui --home
    sleep 0.5
    keys -k space
    sleep 0.8
    keys -k Return
    sleep 2
    # A step every 150 ms, less than a glide takes: the camera moves all the time.
    keys -d 150 "=============" -s 400 0 -s 600 "=============" -s 400 0
    sleep 1.2
    ;;

  *)
    echo "perf-run: unknown scenario: $scenario" >&2
    exit 2
    ;;
esac

# Let the 1 s FrameStats ticker flush the final snapshot before reading RSS and stats.
sleep 1.1

ui_pid=$(<"$work/ui.pid")
[ -r "/proc/$ui_pid/status" ] || { echo "perf-run: ui process $ui_pid exited early ($scenario)" >&2; cat "$work/ui.log" >&2; exit 1; }
ui_rss=$(read_proc_mem "$ui_pid" VmRSS)
ui_hwm=$(read_proc_mem "$ui_pid" VmHWM)

daemon_rss=none
daemon_hwm=none
if [ -n "${daemon_pid:-}" ] && [ -r "/proc/$daemon_pid/status" ]; then
  daemon_rss=$(read_proc_mem "$daemon_pid" VmRSS)
  daemon_hwm=$(read_proc_mem "$daemon_pid" VmHWM)
fi

t1=$(date +%s.%N)
elapsed=$(awk -v a="$t0" -v b="$t1" 'BEGIN { printf "%.3f", b - a }')

python3 "$perf_py" pack-run "$out_json" "$work/stats.json" "$ui_rss" "$ui_hwm" "$daemon_rss" "$daemon_hwm" "$elapsed"
