# Shared session helpers for the functional passes of the real window (dev/scripts/test/rows.sh,
# dev/scripts/test/break.sh, and, through test/e2e.sh, dev/scripts/real/e2e.sh). Sourced (bash), not run.
#
#   source "$root/dev/scripts/lib/live.sh"
#   live_init <out-dir> [--real]      # paths, env, private work dir; nothing started yet
#   live_start                        # private sway + daemon + app + sampler; the splash is skipped
#   ... keys / pointer_* / capture (dev/scripts/lib/drive.sh) , q / until_ok / live_* helpers below ...
#   live_stop                         # stops what live_start started, by pid; writes soak.md; 1 when something was wrong
# `trap live_end EXIT` does the last for a script that exits with a status of its own.
#
# One session = one private sway, one daemon, one app, one sampler, one work dir, one output dir; each has
# its own CLERSE_SOCKET / CLERSE_DATA_DIR, so any number of fake sessions run at the same time.
# Fake claude (default): clerse-fake-claude beside the binaries, FAKE_CLAUDE_* from the caller's env.
# --real: the session spends quota, so the script must be running under the guard (dev/scripts/lib/realrun.py:
# CLERSE_REAL=1, ledger lock and $50 check, the ledger row at exit): call `live_real_guard` first, which
# re-runs the script under it. CLERSE_CLAUDE_BIN is then the guard's capped wrapper (<out>/claude/claude: $0.50
# per process, at most LIVE_REAL_MAX processes, default 80), so the session's spend is the sum of
# <out>/claude/claude-*.ndjson; the default model is CLERSE_REAL_MODEL (haiku). Every daemon start checks that
# no global/claude_bin setting bypasses the wrapper, and gives account 1 this shell's login (CLAUDE_CONFIG_DIR).
# Binaries: ${CARGO_TARGET_DIR:-<repo>/.target}/${LIVE_PROFILE:-debug} (build first; this never builds). LIVE_PROFILE=release
# runs an optimised build (cargo build --release -p clerse-ui -p clerse-daemon), to tell debug-build cost from product cost.
# Under cap-run (which passes only CARGO_*/CLERSE_*/... through) set it after `env`: cap-run <n> <s> env LIVE_PROFILE=release ...
#
# The sampler (dev/scripts/lib/live-sampler.py) appends <out>/samples.csv every 10 s: time, UI RSS, daemon RSS,
# UI CPU %, processes of the CLIs, state; it captures the screen each time and, when the UI or the daemon
# dies, saves the last two shots and the logs to <out>/crash/ and writes <out>/FAILED.

live_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
source "$live_root/dev/scripts/lib/sway.sh"
source "$live_root/dev/scripts/lib/drive.sh"

live_out= live_work= live_real= live_bin= live_frames_pid= live_sampler_pid= live_sway_pid= live_daemon_pid= live_ui_pid=
live_started_at=

# live_real_guard <test> <max-processes> <out-dir> <command...>: with --real, once, before live_init: runs
# <command> (the calling script, `bash "$0" ...`) under dev/scripts/lib/realrun.py with the run dir <out-dir>/claude;
# this call does not return then. Inside the guard it does nothing. <test> is the ledger row's name.
live_real_guard() {
  [ -z "${CLERSE_REAL_RUN_DIR:-}" ] || return 0
  local test=$1 max=$2 out
  out=$(realpath -m "$3")
  shift 3
  exec python3 "$live_root/dev/scripts/lib/realrun.py" run --test "$test" --cap 0.50 --max "$max" --dir "$out/claude" -- "$@"
}

# live_init <out-dir> [--real]
live_init() {
  live_out=$(realpath -m "${1:?live_init <out-dir> [--real]}")
  live_real=
  [ "${2:-}" = --real ] && live_real=1
  live_bin=${CARGO_TARGET_DIR:-$live_root/.target}/${LIVE_PROFILE:-debug}
  local b
  for b in clerse clerse-daemon clerse-fake-claude; do
    [ -x "$live_bin/$b" ] || { echo "live: $live_bin/$b not built (cargo build${LIVE_PROFILE:+ --profile $LIVE_PROFILE} -p clerse-ui -p clerse-daemon)" >&2; return 1; }
  done
  mkdir -p "$live_out" && rm -f "$live_out/FAILED" "$live_out/FAILED.before" || return # an earlier session's
  live_work=$(mktemp -d /tmp/live.XXXXXX) || return
  mkdir -p "$live_work/project" "$live_work/data" "$live_work/transcripts" "$live_work/tasks" || return
  export CLERSE_SOCKET=$live_work/clerse.sock
  export CLERSE_DATA_DIR=$live_work/data
  export CLERSE_TRANSCRIPTS_DIR=$live_work/transcripts
  export CLERSE_TASKS_DIR=$live_work/tasks
  # No Codex: the daemon would give the one on this computer an account.
  export CLERSE_CODEX_BIN=none
  export CLERSE_AGY_BIN=none
  export CLERSE_UI_MAP=$live_work/ui-map.json # what the app draws, by name (names.sh)
  if [ -n "$live_real" ]; then
    # The guard's run dir is this session's, or stands beside it when one run holds several sessions (test/e2e.sh).
    local run_dir=${CLERSE_REAL_RUN_DIR:-}
    if [ -z "${CLERSE_REAL_CLAUDE_BIN:-}" ] || { [ "$run_dir" != "$live_out/claude" ] && [ "$run_dir" != "${live_out%/*}/claude" ]; }; then
      echo "live: --real runs under the guard (live_real_guard), with its run dir <out>/claude or beside <out>" >&2
      return 1
    fi
    export CLERSE_CLAUDE_BIN=$CLERSE_REAL_CLAUDE_BIN
  else
    export CLERSE_CLAUDE_BIN=$live_bin/clerse-fake-claude
    export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}
    export FAKE_CLAUDE_LOG=$live_work/fake.log
  fi
  drive_init "$live_work"
  printf 'hello from the live project\n' >"$live_work/project/hello.txt"
  printf '# Live project\n' >"$live_work/project/README.md"
  : >"$live_out/stuck.log"
}

# live_start_daemon: the daemon on the private socket (also after a kill, for a restart).
live_start_daemon() {
  [ -S "$CLERSE_SOCKET" ] && mv "$CLERSE_SOCKET" "$CLERSE_SOCKET.old" 2>/dev/null
  LIVE_SESSION=$live_work "$live_bin/clerse-daemon" >>"$live_work/daemon.log" 2>&1 &
  live_daemon_pid=$!
  echo "$live_daemon_pid" >"$live_work/daemon.pid"
  local i
  for i in $(seq 100); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "live: daemon did not start" >&2; cat "$live_work/daemon.log" >&2; return 1; }
  [ -z "$live_real" ] && return 0
  # A global/claude_bin setting would run claude without the wrapper's cap.
  [ "$(q settings.get '{"scope":"global","key":"claude_bin"}')" = null ] ||
    { echo "live: global/claude_bin is set: it would run claude without the run's cap" >&2; live_stop_daemon term; return 1; }
  # The daemon ignores an inherited CLAUDE_CONFIG_DIR: hand it over, or the run spends on another login.
  local login
  login=$(python3 "$live_root/dev/scripts/lib/realrun.py" login) &&
    { [ -z "$login" ] || q account.update "$login" | jq -e '.id == 1' >/dev/null; } ||
    { echo "live: account 1 did not take CLAUDE_CONFIG_DIR: the run would spend on another login" >&2; live_stop_daemon term; return 1; }
  q settings.set "{\"scope\":\"global\",\"key\":\"model\",\"value\":\"${CLERSE_REAL_MODEL:-haiku}\"}" >/dev/null
}

# live_stop_daemon: SIGKILL (a crash) or, with "term", an orderly stop. Clears daemon.pid first so the
# sampler does not call it a crash.
live_stop_daemon() {
  local sig=${1:-kill}
  live_sampler note "$live_work" || echo "live: what stands under the daemon was not noted" >&2
  : >"$live_work/daemon.pid"
  if [ -n "$live_daemon_pid" ]; then
    kill "-${sig^^}" "$live_daemon_pid" 2>/dev/null || true
    wait "$live_daemon_pid" 2>/dev/null || true
  fi
  live_daemon_pid=
}

# live_start [seed...]: sway, daemon, app, sampler. The app's window is up and the splash is skipped on return.
# The command <seed...> runs once the daemon answers, before the app starts (chats made over the socket).
live_start() {
  sway_start "$live_work" "${LIVE_W:-1600}" "${LIVE_H:-1000}" 1 live || return
  live_sway_pid=$sway_pid
  live_start_daemon || return
  [ $# = 0 ] || "$@" || { echo "live: the seed failed: $*" >&2; return 1; }
  live_launch_ui || return
  live_started_at=$(date +%s)
  live_frames & live_frames_pid=$!
  live_sampler run "$live_out" "$live_work" 10 >"$live_work/sampler.log" 2>&1 &
  live_sampler_pid=$!
}

live_sampler() { python3 "$live_root/dev/scripts/lib/live-sampler.py" "$@"; }

# live_frames: a display that is looked at. A headless output with nothing new to show may keep the app's next frame
# waiting until some input comes, so what the app does by itself (a glide, the answer to an event) is drawn late or not at
# all. Reading one pixel of the screen makes sway finish a frame: twenty times a second, 7 ms of CPU each.
# With the motion on the app draws an animation frame for each, which keeps a debug build busy: a script that waits for a
# quiet app sets LIVE_FRAME_GAP (seconds between two).
live_frames() {
  local display
  display=$(<"$live_work/wayland-display") || return
  while sleep "${LIVE_FRAME_GAP:-0.05}"; do WAYLAND_DISPLAY=$display grim -g '0,0 1x1' -t ppm - >/dev/null 2>&1 || true; done
}

# live_launch_ui: the app, started in the project folder; waits for its window and skips the splash. It opens on the
# menu's Home; with LIVE_ARGS (may be empty) the app gets these arguments instead of --home.
live_launch_ui() {
  # Before the app: one started on a seat without a keyboard gets no keymap, on which gpui panics.
  pointer_start || return
  : >"$live_work/ui.pid"
  rm -f "$CLERSE_UI_MAP" # what an app before this one drew
  cat >"$live_work/launch-ui.sh" <<EOF
#!/usr/bin/env bash
cd "$live_work/project"
printf '%s\n' "\$\$" >"$live_work/ui.pid"
export CLERSE_SOCKET="$CLERSE_SOCKET" CLERSE_DATA_DIR="$CLERSE_DATA_DIR" CLERSE_TRANSCRIPTS_DIR="$CLERSE_TRANSCRIPTS_DIR"
export CLERSE_TASKS_DIR="$CLERSE_TASKS_DIR" CLERSE_CLAUDE_BIN="$CLERSE_CLAUDE_BIN" CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none
export CLERSE_UI_MAP="$CLERSE_UI_MAP" LIVE_SESSION="$live_work"
${LIVE_NO_MOTION:+export CLERSE_NO_MOTION=1}
${CLERSE_FRAME_STATS:+export CLERSE_FRAME_STATS="$CLERSE_FRAME_STATS"}
${LIVE_WAYLAND_DEBUG:+export WAYLAND_DEBUG=1}
exec "$live_bin/clerse" ${LIVE_ARGS---home}
EOF
  swaymsg -q exec "bash $live_work/launch-ui.sh >>$live_work/ui.log 2>&1" || return
  local i
  for i in $(seq 150); do
    swaymsg -t get_tree 2>/dev/null | grep -q '"app_id": "clerse"' && [ -s "$live_work/ui.pid" ] && break
    sleep 0.1
  done
  swaymsg -t get_tree | grep -q '"app_id": "clerse"' || { echo "live: no clerse window" >&2; cat "$live_work/ui.log" >&2; return 1; }
  live_ui_pid=$(<"$live_work/ui.pid")
  # The splash plays ~6.5 s and takes every key and press while it shows. Once its first moment is over a key skips it.
  # With motion off it goes by itself, at once: a key would reach the Hub, where space marks a canvas and moves on.
  local splash='any(.marks[]; .name == "splash")' gone='(.marks | length > 0) and all(.marks[]; .name | startswith("splash") | not)'
  wait_ui "$splash or ($gone)" 15 || return
  [ -n "${LIVE_NO_MOTION:-}" ] || ! ui_is "$splash" || keys -k space
  wait_ui "$gone" || return
}

# live_stop_ui: SIGTERM by pid (the session's own app), pid file cleared first (not a crash).
live_stop_ui() {
  local pid=$live_ui_pid
  : >"$live_work/ui.pid"
  [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  live_ui_pid=
  sleep 0.5
}

# live_stop: stop the app, the daemon, sway and the sampler by their pids; count the processes that outlived the
# session (leftovers go into <out>/leftover.txt and are then stopped); soak.md; logs copied. 1 when the app or the daemon
# died on its own, the sampler did not live to the end, or a process was left.
live_stop() {
  [ -n "$live_work" ] || return 0
  local rc=0 pid i
  if [ -n "$live_sampler_pid" ]; then # first: its last look is at an app and a daemon nobody stopped
    : >"$live_work/sampler.stop"
    wait "$live_sampler_pid" 2>/dev/null ||
      echo "$(date +%H:%M:%S) the sampler ended early: a death after that was not seen; logs/sampler.log" >>"$live_out/FAILED"
    live_sampler_pid=
  fi
  [ -z "$live_frames_pid" ] || kill "$live_frames_pid" 2>/dev/null || true
  live_stop_ui
  live_stop_daemon term
  stop_daemon_at "$CLERSE_SOCKET" # one the app started
  for i in $(seq 15); do # 3 s: the guard gives the CLIs 2 s to end
    live_sampler left "$live_work" >"$live_out/leftover.txt" || { echo "? they could not be counted" >"$live_out/leftover.txt"; break; }
    [ -s "$live_out/leftover.txt" ] || break
    sleep 0.2
  done
  while read -r pid _; do [ "$pid" = '?' ] || kill "$pid" 2>/dev/null || true; done <"$live_out/leftover.txt"
  [ -z "$live_sway_pid" ] || { kill "$live_sway_pid" 2>/dev/null || true; wait "$live_sway_pid" 2>/dev/null || true; }
  mkdir -p "$live_out/logs"
  cp "$live_work"/*.log "$live_out/logs/" 2>/dev/null || true
  live_soak
  if live_failed; then sed 's/^/live: /' "$live_out/FAILED" >&2; rc=1; fi
  if [ -s "$live_out/leftover.txt" ]; then sed 's/^/live: left after the session: /' "$live_out/leftover.txt" >&2; rc=1; fi
  # the work dir is scratch (sockets, data): removed with the session
  rm -rf "$live_work"
  live_work=
  return $rc
}
# live_end: for `trap live_end EXIT`: the script's own status, or 1 when live_stop found something.
live_end() {
  local rc=$?
  live_stop || rc=1
  trap - EXIT
  exit "$rc"
}

# ---- socket

# q <method> <params-json>: one request on a fresh connection; prints its result (null / empty on error).
# No answer at all prints nothing, which a check easily reads as "there is none": <out>/unanswered.log says when that was.
q() {
  local t0=${EPOCHREALTIME/./} ans
  ans=$(printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" 2>/dev/null | jq -c 'select(.id == 1) | .result' 2>/dev/null | head -1)
  if [ -n "$ans" ]; then printf '%s\n' "$ans"; return; fi
  echo "$(date +%H:%M:%S) $1 ${2:0:80}: no answer after $(((${EPOCHREALTIME/./} - t0) / 1000)) ms, load $(cut -d' ' -f1 /proc/loadavg)" >>"$live_out/unanswered.log"
}
# q_err <method> <params-json>: the error object of the answer (empty when it succeeded).
q_err() {
  printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" 2>/dev/null | jq -c 'select(.id == 1) | .error // empty' 2>/dev/null | head -1
}
# nodes [project]: node.list as compact JSON.
nodes() { q node.list "{\"project_id\":${1:-1}}" | jq -c '[.[] | {id, parent_id, role, status, text: .content.text[0:30]}]'; }
# nodes_ok <jq filter over node.list of project 1 that must yield true> [project]
nodes_ok() { q node.list "{\"project_id\":${2:-1}}" | jq -e "$1" >/dev/null 2>&1; }
pending_is() { [ "$(q events.subscribe '{"project_id":1}' | jq 'length')" = "$1" ]; }
projects_are() { [ "$(q project.list '{}' | jq length)" = "$1" ]; }
# root_id [n]: id of the nth (default 1st) chat root of project 1; nothing while there is no such project
# (node.list answers with an error then, and q prints null).
root_id() { q node.list '{"project_id":1}' | jq ".[]? | select(.parent_id == null) | .id" | sed -n "${1:-1}p"; }
# user_count / streaming_count: counts over project 1.
user_count() { q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .status != "draft")] | length'; }
streaming_is0() { [ "$(streaming_count)" = 0 ]; }
nodes_n_gt() { [ "$(q node.list '{"project_id":1}' | jq length)" -gt "$1" ]; }
views_n_gt() { [ "$(q view.list '{"project_id":1}' | jq length)" -gt "$1" ]; }
users_gt() { [ "$(user_count)" -gt "$1" ]; }
streaming_count() { q node.list '{"project_id":1}' | jq '[.[] | select(.status == "streaming")] | length'; }

# until_ok <seconds> <command...>: retry a check until it passes or time runs out (the last try is not silenced).
until_ok() {
  local end=$((SECONDS + $1))
  shift
  while [ "$SECONDS" -le "$end" ]; do "$@" 2>/dev/null && return 0; sleep 0.1; done
  "$@"
}

# ---- window

live_pids_alive() {
  [ -n "$live_ui_pid" ] && kill -0 "$live_ui_pid" 2>/dev/null &&
    { [ -z "$live_daemon_pid" ] || kill -0 "$live_daemon_pid" 2>/dev/null; }
}
# live_forget: a crash that was reported and recovered from no longer counts against what comes after it (soak.md has it).
live_forget() { [ ! -e "$live_out/FAILED" ] || { cat "$live_out/FAILED" >>"$live_out/FAILED.before"; rm "$live_out/FAILED"; }; }
# live_failed: 0 once the sampler wrote FAILED (the UI or the daemon died on its own).
live_failed() { [ -s "$live_out/FAILED" ]; }

# live_shot <path>: a screenshot (path relative to the out dir unless absolute).
live_shot() {
  local p=$1
  case $p in /*) ;; *) p=$live_out/$p ;; esac
  capture "$p"
}

# ui_responsive [seconds]: the app draws a frame in answer to input within the time (default 10). The pointer
# leaves a dot stream on bare canvas (C7). Compares the strip under it at rest with the strip after a wiggle until they
# differ: a stream, a caret or a glide elsewhere is no answer. On the canvas only, and with the motion on.
ui_responsive() {
  local t=${1:-10} end a=$live_work/resp-a.png b=$live_work/resp-b.png x x0 y rest
  read -r x0 y < <(live_bare_canvas) || { echo "live: no bare canvas for the pointer" >&2; return 1; }
  end=$(($(date +%s) + t))
  pointer_start >/dev/null 2>&1 || true
  strip() { magick "$1" -crop "140x20+$((x0 - 5))+$((y - 10))" +repage -depth 8 rgb:- | sha256sum; }
  capture "$a" && rest=$(strip "$a") || return 1
  while [ "$(date +%s)" -lt "$end" ]; do
    for x in 0 40 80 120; do pointer_move $((x0 + x)) "$y" || true; done
    capture "$b" || return 1
    [ "$(strip "$b")" = "$rest" ] || return 0
  done
  return 1
}

# live_bare_canvas: X Y of a strip of 120 px to the right that nothing named covers (what spans the window aside).
live_bare_canvas() {
  ui_jq -r '.size as [$w, $h] | [.marks[] | select(.w > 0 and .h > 0 and .w < $w * 0.9)] as $m
    | first((150, range(90; $w - 140; 40)) as $x | (500, range(100; $h - 80; 100)) as $y
      | select(all($m[]; .x > $x + 130 or .x + .w < $x - 10 or .y > $y + 10 or .y + .h < $y - 10)) | "\($x) \($y)")' | grep .
}

# live_still [seconds]: waits (default 8) until the window stands still: two shots in a row are equal. Screens
# dissolve into each other and the headless sway may hold a frame back until input comes, so the pointer moves
# between the shots; it ends on the same spot each time, so hover looks the same in both.
live_still() {
  local end=$(($(date +%s) + ${1:-8})) now last=
  while [ "$(date +%s)" -le "$end" ]; do
    pointer_move 700 700 && pointer_move 720 700 || return 1
    sleep 0.2
    capture "$live_work/still.png" || return 1
    now=$(sha256sum <"$live_work/still.png")
    [ "$now" = "$last" ] && return 0
    last=$now
  done
  return 1
}

# live_canvas_ready: the canvas is open and a chat's window stands on it.
live_canvas_ready() {
  ui_is '.view == "Canvas" and ([.windows[]? | select(.kind == "Chat" or .kind == "Branch") | .mark] as $w | any(.marks[]; .w > 0 and (.name | IN($w[]))))'
}

# live_add_project: ctrl+n adds the project in the app's cwd (the field is prefilled); waits for the daemon
# to hold it and the window to draw.
live_add_project() {
  keys -M ctrl n -m ctrl -s 600 -k Return
  until_ok 8 projects_are 1 || { echo "live: project was not added" >&2; return 1; }
  until_ok 12 live_canvas_ready || { echo "live: the New chat window did not show" >&2; return 1; }
}

# live_send <text>: focuses the composer (Enter), types the text (single quotes keep its spaces: `keys` hands
# its words to a shell) and sends it with Enter. The text must hold no single quote.
live_send() { live_focus_composer && keys "'$1'" -k Return; }
# live_send_leave <text>: the same, then Escape at once: the composer keeps the keyboard after a send, and what follows
# here are keys for the canvas or a card. At once, because an Escape after the card came would be dropped for a while.
live_send_leave() { live_focus_composer && keys "'$1'" -k Return -k Escape; }
# live_focus_composer: the selected chat's composer has the keys: Enter gives them to it, unless it has them already.
live_focus_composer() {
  wait_ui 'any(.windows[]; .selected)' || return
  ui_is "$live_typing" || { keys -k Return && wait_ui "$live_typing"; }
}
live_typing='.typing != null and .typing == ([.windows[] | select(.selected) | .id][0])'


# live_answer_card <key> [window]: answer the permission card that waits, by its key. For 0.6 s after a request appears
# the app drops keys on purpose (state::MODAL_GRACE_MS: nobody answers a card they have not seen).
live_answer_card() { live_card_takes_keys "${2:-}" && keys "$1"; }
# A dropped key starts the 0.6 s again. A composer that has the keyboard is left first: there the key would be text.
live_card_takes_keys() {
  wait_for "${1:+$1/}perm-card" && sleep 0.7 || return
  ui_is '.typing == null' || { keys -k Escape && wait_ui '.typing == null'; }
}

# live_clipboard: the text on the clipboard of the session's own sway, never the desktop's.
live_clipboard() {
  local display
  display=$(cat "$live_work/wayland-display" 2>/dev/null)
  case $display in '' | wayland-1) echo "live: the session's sway has no display of its own" >&2; return 1 ;; esac
  WAYLAND_DISPLAY=$display timeout 5 wl-paste --no-newline 2>/dev/null
}

# live_park: the pointer to the page margin where nothing hovers.
live_park() { pointer_move 4 500; }

# live_stuck <what>: record a turn that never ended (kept in <out>/stuck.log and soak.md).
live_stuck() { echo "$(date +%H:%M:%S) $*" >>"$live_out/stuck.log"; }

# ---- reports

# live_soak: <out>/soak.md from samples.csv: RSS at start / end / peak for the app and the daemon, growth per
# hour, crashes, stuck turns, leftover processes, peak of the CLIs' processes.
live_soak() {
  local csv=$live_out/samples.csv f=$live_out/soak.md
  {
    echo "# Soak: $(basename "$live_out")"
    echo
    if [ -s "$csv" ] && [ "$(wc -l <"$csv")" -gt 1 ]; then
      awk -F, 'NR > 1 {
          n++; if (n == 1) t0 = $1; t1 = $1
          if ($2 != "") { if (u0 == "") u0 = $2; u1 = $2; if ($2 > up) up = $2 }
          if ($3 != "") { if (d0 == "") d0 = $3; d1 = $3; if ($3 > dp) dp = $3 }
          if ($4 != "") { cs += $4; cn++ }
          if ($5 > cp) cp = $5
          if ($6 != "ok") bad++
        }
        END {
          h = (t1 - t0) / 3600
          printf "- samples: %d over %.1f min (every 10 s)\n", n, (t1 - t0) / 60
          printf "- app RSS: start %d kB, end %d kB, peak %d kB, growth %s kB/h\n", u0, u1, up, (h > 0.05 ? sprintf("%d", (u1 - u0) / h) : "n/a (under 3 min)")
          printf "- daemon RSS: start %d kB, end %d kB, peak %d kB, growth %s kB/h\n", d0, d1, dp, (h > 0.05 ? sprintf("%d", (d1 - d0) / h) : "n/a (under 3 min)")
          printf "- app CPU: mean %.1f %%\n", (cn ? cs / cn : 0)
          printf "- processes of the CLIs: peak %d\n", cp
          printf "- samples that saw a death: %d\n", bad
        }' "$csv"
    else
      echo "- no samples (the session was shorter than one sampling interval)"
    fi
    if live_failed || [ -s "$live_out/FAILED.before" ]; then echo "- crashes:"; cat "$live_out"/FAILED* | sed 's/^/  - /'; else echo "- crashes: none"; fi
    if [ -s "$live_out/stuck.log" ]; then echo "- stuck turns:"; sed 's/^/  - /' "$live_out/stuck.log"; else echo "- stuck turns: none"; fi
    if [ -s "$live_out/leftover.txt" ]; then echo "- leftover processes after the session (stopped by pid):"; sed 's/^/  - /' "$live_out/leftover.txt"; else echo "- leftover processes after the session: none"; fi
  } >"$f"
}
