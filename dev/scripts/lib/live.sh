# A session of the real window for the functional passes (test/*.sh, tools). Sourced (bash), not run:
#   live_init <out-dir> [--real]   paths, env, a private work dir; nothing started yet
#   live_start [seed...]           private sway, daemon, app, sampler (samples.csv, crash/, FAILED: live-sampler.py)
#   live_stop                      stops what live_start started, by pid; writes soak.md; 1 when something was wrong
#   trap live_end EXIT             live_stop for a script that exits with a status of its own
# Between them drive.sh (keys, pointer_*, capture), names.sh, and q / until_ok / live_* below. Each session has its own
# CLERSE_SOCKET and CLERSE_DATA_DIR: any number of fake ones run at the same time.
# Fake claude (default): clerse-fake-claude beside the binaries, FAKE_CLAUDE_* from the caller's env.
# --real spends quota: call live_real_guard first (lib/realrun.py: CLERSE_REAL=1, ledger, $50 check). The daemon's claude
# is then the guard's wrapper, <out>/claude/claude: $0.50 a process, at most LIVE_REAL_MAX (80); model CLERSE_REAL_MODEL
# (haiku). A daemon with a global/claude_bin setting, which would go past the wrapper, is refused.
# Binaries: ${CARGO_TARGET_DIR:-<repo>/.target}/${LIVE_PROFILE:-debug}; this never builds. cap-run passes LIVE_PROFILE on
# only after `env`: cap-run <n> <s> env LIVE_PROFILE=release ...

live_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
source "$live_root/dev/scripts/lib/sway.sh"
source "$live_root/dev/scripts/lib/drive.sh"

live_out= live_work= live_real= live_bin= live_frames_pid= live_sampler_pid= live_sway_pid= live_daemon_pid= live_ui_pid=
live_started_at=

live_real_guard() {
  [ -z "${CLERSE_REAL_RUN_DIR:-}" ] || return 0
  local test=$1 max=$2 out
  out=$(realpath -m "$3")
  shift 3
  exec python3 "$live_root/dev/scripts/lib/realrun.py" run --test "$test" --cap 0.50 --max "$max" --dir "$out/claude" -- "$@"
}

live_init() {
  live_out=$(realpath -m "${1:?live_init <out-dir> [--real]}")
  live_real=
  [ "${2:-}" = --real ] && live_real=1
  live_bin=${CARGO_TARGET_DIR:-$live_root/.target}/${LIVE_PROFILE:-debug}
  local b
  for b in clerse clerse-daemon clerse-fake-claude; do
    [ -x "$live_bin/$b" ] || { echo "live: $live_bin/$b not built (cargo build${LIVE_PROFILE:+ --profile $LIVE_PROFILE} -p clerse-ui -p clerse-daemon)" >&2; return 1; }
  done
  mkdir -p "$live_out" && rm -f "$live_out/FAILED" "$live_out/FAILED.before" || return
  live_work=$(mktemp -d /tmp/live.XXXXXX) || return
  mkdir -p "$live_work/project" "$live_work/data" "$live_work/transcripts" "$live_work/tasks" || return
  export CLERSE_SOCKET=$live_work/clerse.sock
  export CLERSE_DATA_DIR=$live_work/data
  export CLERSE_TRANSCRIPTS_DIR=$live_work/transcripts
  export CLERSE_TASKS_DIR=$live_work/tasks
  export CLERSE_CODEX_BIN=none
  export CLERSE_AGY_BIN=none
  export CLERSE_UI_MAP=$live_work/ui-map.json
  if [ -n "$live_real" ]; then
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

live_start_daemon() {
  [ -S "$CLERSE_SOCKET" ] && mv "$CLERSE_SOCKET" "$CLERSE_SOCKET.old" 2>/dev/null
  LIVE_SESSION=$live_work "$live_bin/clerse-daemon" >>"$live_work/daemon.log" 2>&1 &
  live_daemon_pid=$!
  echo "$live_daemon_pid" >"$live_work/daemon.pid"
  local i
  for i in $(seq 100); do [ -S "$CLERSE_SOCKET" ] && break; sleep 0.1; done
  [ -S "$CLERSE_SOCKET" ] || { echo "live: daemon did not start" >&2; cat "$live_work/daemon.log" >&2; return 1; }
  [ -z "$live_real" ] && return 0
  [ "$(q settings.get '{"scope":"global","key":"claude_bin"}')" = null ] ||
    { echo "live: global/claude_bin is set: it would run claude without the run's cap" >&2; live_stop_daemon term; return 1; }
  # The daemon ignores an inherited CLAUDE_CONFIG_DIR (ADR 0025).
  local login
  login=$(python3 "$live_root/dev/scripts/lib/realrun.py" login) &&
    { [ -z "$login" ] || q account.update "$login" | jq -e '.id == 1' >/dev/null; } ||
    { echo "live: account 1 did not take CLAUDE_CONFIG_DIR: the run would spend on another login" >&2; live_stop_daemon term; return 1; }
  q settings.set "{\"scope\":\"global\",\"key\":\"model\",\"value\":\"${CLERSE_REAL_MODEL:-haiku}\"}" >/dev/null
}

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

live_frames() {
  local display
  display=$(<"$live_work/wayland-display") || return
  while sleep "${LIVE_FRAME_GAP:-0.05}"; do WAYLAND_DISPLAY=$display grim -g '0,0 1x1' -t ppm - >/dev/null 2>&1 || true; done
}

live_launch_ui() {
  pointer_start || return
  rm -f "$CLERSE_UI_MAP"
  live_open_ui || return
  local splash='any(.marks[]; .name == "splash")' gone='(.marks | length > 0) and all(.marks[]; .name | startswith("splash") | not)'
  wait_ui "$splash or ($gone)" 15 || return
  [ -n "${LIVE_NO_MOTION:-}" ] || ! ui_is "$splash" || keys -k space
  wait_ui "$gone" || return
}

live_open_ui() {
  : >"$live_work/ui.pid"
  cat >"$live_work/launch-ui.sh" <<EOF
#!/usr/bin/env bash
cd "$live_work/project"
printf '%s\n' "\$\$" >"$live_work/ui.pid"
export CLERSE_SOCKET="$CLERSE_SOCKET" CLERSE_DATA_DIR="$CLERSE_DATA_DIR" CLERSE_TRANSCRIPTS_DIR="$CLERSE_TRANSCRIPTS_DIR"
export CLERSE_TASKS_DIR="$CLERSE_TASKS_DIR" CLERSE_CLAUDE_BIN="$CLERSE_CLAUDE_BIN" CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none
export LIVE_SESSION="$live_work"
${CLERSE_UI_MAP:+export CLERSE_UI_MAP="$CLERSE_UI_MAP"}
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
}

live_stop_ui() {
  local pid=$live_ui_pid
  : >"$live_work/ui.pid"
  [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  live_ui_pid=
  sleep 0.5
}

live_stop() {
  [ -n "$live_work" ] || return 0
  local rc=0 pid i
  if [ -n "$live_sampler_pid" ]; then
    : >"$live_work/sampler.stop"
    wait "$live_sampler_pid" 2>/dev/null ||
      echo "$(date +%H:%M:%S) the sampler ended early: a death after that was not seen; logs/sampler.log" >>"$live_out/FAILED"
    live_sampler_pid=
  fi
  [ -z "$live_frames_pid" ] || kill "$live_frames_pid" 2>/dev/null || true
  live_stop_ui
  live_stop_daemon term
  stop_daemon_at "$CLERSE_SOCKET"
  for i in $(seq 15); do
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
  rm -rf "$live_work"
  live_work=
  return $rc
}
live_end() {
  local rc=$?
  live_stop || rc=1
  trap - EXIT
  exit "$rc"
}

q() {
  local t0=${EPOCHREALTIME/./} ans
  ans=$(printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" 2>/dev/null | jq -c 'select(.id == 1) | .result' 2>/dev/null | head -1)
  if [ -n "$ans" ]; then printf '%s\n' "$ans"; return; fi
  echo "$(date +%H:%M:%S) $1 ${2:0:80}: no answer after $(((${EPOCHREALTIME/./} - t0) / 1000)) ms, load $(cut -d' ' -f1 /proc/loadavg)" >>"$live_out/unanswered.log"
}
q_err() {
  printf '{"id":1,"method":"%s","params":%s}\n' "$1" "$2" |
    socat -t2 - "UNIX-CONNECT:$CLERSE_SOCKET" 2>/dev/null | jq -c 'select(.id == 1) | .error // empty' 2>/dev/null | head -1
}
nodes() { q node.list "{\"project_id\":${1:-1}}" | jq -c '[.[] | {id, parent_id, role, status, text: .content.text[0:30]}]'; }
nodes_ok() { q node.list "{\"project_id\":${2:-1}}" | jq -e "$1" >/dev/null 2>&1; }
pending_is() { [ "$(q events.subscribe '{"project_id":1}' | jq 'length')" = "$1" ]; }
projects_are() { [ "$(q project.list '{}' | jq length)" = "$1" ]; }
root_id() { q node.list '{"project_id":1}' | jq ".[]? | select(.parent_id == null) | .id" | sed -n "${1:-1}p"; }
user_count() { q node.list '{"project_id":1}' | jq '[.[] | select(.role == "user" and .status != "draft")] | length'; }
streaming_is0() { [ "$(streaming_count)" = 0 ]; }
nodes_n_gt() { [ "$(q node.list '{"project_id":1}' | jq length)" -gt "$1" ]; }
views_n_gt() { [ "$(q view.list '{"project_id":1}' | jq length)" -gt "$1" ]; }
users_gt() { [ "$(user_count)" -gt "$1" ]; }
streaming_count() { q node.list '{"project_id":1}' | jq '[.[] | select(.status == "streaming")] | length'; }

until_ok() {
  local end=$((SECONDS + $1))
  shift
  while [ "$SECONDS" -le "$end" ]; do "$@" 2>/dev/null && return 0; sleep 0.1; done
  "$@"
}

live_pids_alive() {
  [ -n "$live_ui_pid" ] && kill -0 "$live_ui_pid" 2>/dev/null &&
    { [ -z "$live_daemon_pid" ] || kill -0 "$live_daemon_pid" 2>/dev/null; }
}
live_forget() { [ ! -e "$live_out/FAILED" ] || { cat "$live_out/FAILED" >>"$live_out/FAILED.before"; rm "$live_out/FAILED"; }; }
live_failed() { [ -s "$live_out/FAILED" ]; }

live_shot() {
  local p=$1
  case $p in /*) ;; *) p=$live_out/$p ;; esac
  capture "$p"
}

ui_slowest=0
ui_responsive() {
  local t=${1:-10} x0 y0 x y w h start turn=0 rest seen now shot=$live_work/resp
  ui_waited=
  read -r x0 y0 < <(live_bare_canvas) || { echo "live: no bare canvas for the pointer" >&2; return 1; }
  read -r x y w h < <(ui_box rail-Keys) || return 1
  button() {
    capture "$shot.png" && magick "$shot.png" -crop "${w%.*}x${h%.*}+${x%.*}+${y%.*}" +repage -depth 8 "rgb:$shot.rgb" && sha256sum <"$shot.rgb"
  }
  pointer_start >/dev/null 2>&1 || true
  pointer_hover "$x0" "$y0" && rest=$(button) || return 1
  start=$(date +%s%3N)
  while now=$(($(date +%s%3N) - start)) && [ "$now" -lt $((t * 1000)) ]; do
    if [ $((now / 2000)) -ge "$turn" ]; then
      if [ $((turn % 2)) = 0 ]; then pointer_hover $((${x%.*} + ${w%.*} / 2)) $((${y%.*} + ${h%.*} / 2)); else pointer_hover "$x0" "$y0"; fi || return 1
      turn=$((now / 2000 + 1))
    fi
    seen=$(button) || return 1
    if [ "$seen" != "$rest" ]; then
      ui_waited=$(($(date +%s%3N) - start))
      [ "$ui_waited" -le "$ui_slowest" ] || ui_slowest=$ui_waited
      pointer_hover "$x0" "$y0"
      return
    fi
  done
  return 1
}

# screen_still [seconds] [WxH+X+Y]: three captures in a row draw the same (the whole screen, or the crop)
screen_still() {
  local secs=${1:-5} now last='' same=0 crop=()
  [[ $secs != *.* ]] || secs=$((${secs%.*} + 1))
  local end=$((SECONDS + secs))
  [ -z "${2:-}" ] || crop=(-crop "$2" +repage)
  while [ "$SECONDS" -le "$end" ]; do
    capture "$live_work/still-screen.png" || return 1
    now=$(magick "$live_work/still-screen.png" "${crop[@]}" -depth 8 rgb:- | sha256sum)
    if [ "$now" = "$last" ]; then same=$((same + 1)); else same=0; fi
    [ "$same" -lt 2 ] || return 0
    last=$now
  done
  echo "live: the screen did not stand still in ${1:-5} s" >&2
  return 1
}

live_bare_canvas() {
  ui_jq -r '.size as [$w, $h] | [.marks[] | select(.w > 0 and .h > 0 and .w < $w * 0.9)] as $m
    | first((150, range(90; $w - 140; 40)) as $x | (500, range(100; $h - 80; 100)) as $y
      | select(all($m[]; .x > $x + 130 or .x + .w < $x - 10 or .y > $y + 10 or .y + .h < $y - 10)) | "\($x) \($y)")' | grep .
}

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

live_canvas_ready() {
  ui_is '.view == "Canvas" and ([.windows[]? | select(.kind == "Chat" or .kind == "Branch") | .mark] as $w | any(.marks[]; .w > 0 and (.name | IN($w[]))))'
}

live_add_project() {
  keys -M ctrl n -m ctrl -s 600 -k Return
  until_ok 8 projects_are 1 || { echo "live: project was not added" >&2; return 1; }
  until_ok 12 live_canvas_ready || { echo "live: the New chat window did not show" >&2; return 1; }
}

live_send() { live_quotable "$1" && live_focus_composer && keys "'$1'" -k Return; }
live_send_leave() { live_quotable "$1" && live_focus_composer && keys "'$1'" -k Return -k Escape; }
live_quotable() { [[ $1 != *"'"* ]] || { echo "live: a single quote cannot be typed: $1" >&2; return 1; }; }
live_focus_composer() {
  wait_ui 'any(.windows[]; .selected)' || return
  ui_is "$live_typing" || { keys -k Return && wait_ui "$live_typing"; }
}
live_typing='.typing != null and .typing == ([.windows[] | select(.selected) | .id][0])'

live_answer_card() { live_card_takes_keys "${2:-}" && keys "$1"; }
live_card_takes_keys() {
  wait_for "${1:+$1/}perm-card" && wait_ui .card_takes_keys 2 || return
  ui_is '.typing == null' || { keys -k Escape && wait_ui '.typing == null'; }
}

live_clipboard() {
  local display
  display=$(cat "$live_work/wayland-display" 2>/dev/null)
  case $display in '' | wayland-1) echo "live: the session's sway has no display of its own" >&2; return 1 ;; esac
  WAYLAND_DISPLAY=$display timeout 5 wl-paste --no-newline 2>/dev/null
}

live_park() { pointer_move 4 500; }

live_stuck() { echo "$(date +%H:%M:%S) $*" >>"$live_out/stuck.log"; }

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
