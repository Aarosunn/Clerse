#!/usr/bin/env bash
set -uo pipefail
usage() {
  cat >&2 <<'EOF'
Tries the built Clerse on the system it runs on, on Wayland (headless sway) and on X11 (Xvfb), drawn in software, with the fake Claude.

  dev/scripts/test/system.sh <out-dir>

Builds nothing: ${CARGO_TARGET_DIR:-.target}/${LIVE_PROFILE:-debug} holds clerse, clerse-daemon and clerse-fake-claude.
One line a step:  LINUX <system> <wayland|x11|-> <step> ok|fail|untried <why>
  version    clerse --version
  window     the window opens on that display and draws
  send       a workspace is added and one message sent
  card       the permission card is answered with yes
  reply      the reply ends and shows
  picture    <out-dir>/<display>.png; after a failed step there is <display>-failed.png instead, when a window was open
  clean      nothing it started still runs; what does is named, then ended
A missing tool is untried, and so is a machine with a graphics chip: use a container without one. Logs: <out-dir>/<display>/logs.
Needs jq, python3 (3.10), socat, flock, awk, lavapipe; for Wayland sway and grim; for X11 Xvfb, libXtst and the folder
/tmp/.X11-unix, which in a container the caller makes first (as root: mkdir -m 1777 /tmp/.X11-unix). Fedora's sway has a
file capability that a container refuses ("Operation not permitted"): there, as root, setcap -r /usr/bin/sway.
Exits 1 when a step failed, 2 when called wrongly, else 0. Each display has three minutes.
EOF
  exit 2
}
root=$(cd "$(dirname "$0")/../../.." && pwd)
source "$root/dev/scripts/lib/live.sh"
steps=(window send card reply picture)
limit=180
system=$(. /etc/os-release && echo "$ID${VERSION_ID:+-$VERSION_ID}")

line() {
  local why
  why=$(tr -s '[:cntrl:][:space:]' ' ' <<<"${4:-}")
  why=${why% }
  printf 'LINUX %s %s %s %s%s\n' "$system" "$1" "$2" "$3" "${why:+ ${why:0:300}}" | tee -a "$top/${1/#-/version}.txt"
}
failed() { awk '$5 == "fail" { found = 1 } END { exit !found }' "$@"; }
last_line() { grep -v '^[[:space:]]*$' "$1" 2>/dev/null | tail -n 1; }
lavapipe() { compgen -G '/usr/share/vulkan/icd.d/lvp_icd*.json' || compgen -G '/etc/vulkan/icd.d/lvp_icd*.json'; }

lacks() {
  local tool tools=(jq python3 socat flock awk) none=()
  if compgen -G '/dev/dri/renderD*' >/dev/null || compgen -G '/dev/nvidia[0-9]*' >/dev/null; then
    echo "there is a graphics chip, and this draws in software only: run it in a container without the chip"
    return
  fi
  if [ "$1" = wayland ]; then tools+=(sway swaymsg grim); else tools+=(Xvfb); fi
  for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || none+=("$tool"); done
  lavapipe >/dev/null || none+=(lavapipe)
  [ "$1" = wayland ] || python3 -c 'import ctypes; ctypes.CDLL("libXtst.so.6")' 2>/dev/null || none+=(libXtst)
  [ "$1" = wayland ] || [ -d /tmp/.X11-unix ] || none+=("/tmp/.X11-unix (as root: mkdir -m 1777 /tmp/.X11-unix)")
  [ ${#none[@]} = 0 ] || printf 'missing:%s\n' "$(printf ' %s,' "${none[@]}" | sed 's/,$//')"
}

says() { echo "system: $*" >&2; return 1; }

window_step() {
  if [ "$display" = wayland ]; then
    sway_start "$live_work" 1600 1000 1 system "$live_bin/clerse" || return
  else
    x11_start "$live_work" 1600 1000 || return
  fi
  live_start_daemon && live_launch_ui
}
sent() { nodes_ok '[.[] | select(.role == "user" and .content.text == "hello")] | length == 1'; }
send_step() {
  live_add_project && live_send hello || return
  until_ok 10 sent || says "the daemon did not get the message"
}
allowed() { [ "$(grep -c '"behavior":"allow"' "$FAKE_CLAUDE_LOG")" = 1 ]; }
card_step() {
  until_ok 15 pending_is 1 || says "no permission was asked for" || return
  chat=$(root_id)
  wait_for "win-$chat/perm-card" && wait_still && live_answer_card y "win-$chat" || return
  until_ok 10 pending_is 0 || says "the permission is still asked for after yes" || return
  wait_gone "win-$chat/perm-card" || return
  until_ok 5 allowed || says "the fake Claude did not get one yes"
}
reply_step() {
  until_ok 20 nodes_ok '[.[] | select(.role == "assistant")] | length == 1 and .[0].status == "done"' ||
    says "the reply did not end: $(nodes)" || return
  wait_for "win-$chat/reply-$chat-2"
}
picture_step() {
  wait_still && capture "$top/$display.png" || return
  [ "$(stat -c %s "$top/$display.png")" -gt 20000 ] || says "the picture is as good as empty"
}

why_failed() {
  local who pid first
  for who in ui daemon; do
    pid=$(cat "$live_work/$who.pid" 2>/dev/null)
    if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
      echo "${who/ui/app} ended: $(last_line "$live_work/$who.log")"
      return
    fi
  done
  first=$(grep -m 1 -E '^(live|drive|x11|system|GPU GUARD): ' "$1")
  case $first in
    '') last_line "$1" ;;
    *' did not start') echo "$first: $(last_line "$1")" ;;
    *) echo "$first" ;;
  esac
}

stop_all() {
  trap - EXIT
  [ -z "$live_work" ] || live_ui_pid=${live_ui_pid:-$(cat "$live_work/ui.pid" 2>/dev/null)}
  live_stop 2>/dev/null
  [ "$display" = wayland ] || x11_stop
}

try_steps() {
  local step log
  display=$1
  [ "$display" = wayland ] || source "$root/dev/scripts/lib/x11.sh"
  export FAKE_CLAUDE_FIXTURE=$root/dev/fixtures/claude/ask_rule.ndjson
  export WLR_RENDERER=pixman DRIVE_WAIT=20 DRIVE_STILL=20
  VK_DRIVER_FILES=$(lavapipe | head -n 1)
  export VK_DRIVER_FILES
  unset WAYLAND_DISPLAY DISPLAY
  trap stop_all EXIT
  trap 'exit 143' TERM INT
  mkdir -p "$top/$display"
  live_init "$top/$display" 2>"$top/$display/init.log" || { line "$display" window fail "$(<"$top/$display/init.log")"; exit 1; }
  echo "$live_work" >"$top/$display/work"
  mkdir -m 700 "$live_work/run" && export XDG_RUNTIME_DIR=$live_work/run
  for step in "${steps[@]}"; do
    log=$live_work/step-$step.log
    if ! "${step}_step" >"$log" 2>&1; then
      line "$display" "$step" fail "$(why_failed "$log")"
      ! live_pids_alive || capture "$top/$display-failed.png" 2>/dev/null
      exit 1
    fi
    live_sampler note "$live_work"
    line "$display" "$step" ok
  done
}

started_by() {
  grep -lzxF "SYSTEM_RUN=$1" /proc/[0-9]*/environ 2>/dev/null | cut -d/ -f3
  [ ! -e "$top/$display/work" ] || daemon_of "$(<"$top/$display/work")/data"
}

clean_step() {
  local i pid pids left=
  for i in $(seq 30); do
    pids=$(started_by "$1") || { left=" a daemon that nobody can name,"; break; }
    [ -n "$pids" ] || break
    sleep 0.1
  done
  for pid in $pids; do
    left+=" $(cat "/proc/$pid/comm" 2>/dev/null) ($pid),"
    kill -KILL "$pid" 2>/dev/null
  done
  [ ! -s "$top/$display/leftover.txt" ] || left+=" $(paste -sd, "$top/$display/leftover.txt")"
  if [ -n "$left" ]; then line "$display" clean fail "still ran:${left%,}"; else line "$display" clean ok; fi
}

child= stopped=
try_display() {
  local display=$1 run=$1-$$-$RANDOM missing step rc=0
  rm -f "${top:?}/${display:?}.txt" "${top:?}/${display:?}.png" "${top:?}/${display:?}-failed.png" "${top:?}/${display:?}/leftover.txt" "${top:?}/${display:?}/work"
  missing=$(lacks "$display")
  if [ -n "$missing" ]; then
    for step in "${steps[@]}" clean; do line "$display" "$step" untried "$missing"; done
    return
  fi
  SYSTEM_RUN=$run timeout -k 30 "$limit" bash "$0" --steps "$display" "$top" &
  child=$!
  wait "$child" || rc=$?
  while kill -0 "$child" 2>/dev/null; do wait "$child"; rc=$?; done
  child=
  for step in "${steps[@]}"; do
    awk -v step="$step" '$4 == step { found = 1 } END { exit !found }' "$top/$display.txt" 2>/dev/null && continue
    if [ -r "$top/$display.txt" ] && failed "$top/$display.txt"; then line "$display" "$step" untried "a step before it failed"
    elif [ -n "$stopped" ]; then line "$display" "$step" fail "stopped from outside"
    elif [ "$rc" = 124 ] || [ "$rc" = 137 ]; then line "$display" "$step" fail "not done when the $limit seconds were over"
    else line "$display" "$step" fail "the script ended with $rc"; fi
  done
  clean_step "$run"
}

if [ "${1:-}" = --steps ]; then
  top=$3
  try_steps "$2"
  exit
fi
[ $# = 1 ] && [[ $1 != -* ]] || usage
top=$(realpath -m "$1")
mkdir -p "$top" && : >"$top/version.txt" || exit 2
trap 'stopped=1; [ -z "$child" ] || kill "$child" 2>/dev/null' TERM INT

said=$(timeout 20 "$(live_programs)/clerse" --version 2>&1)
said=${said##*$'\n'}
if [[ $said =~ ^clerse\ [0-9]+\.[0-9]+ ]]; then line - version ok "$said"; else line - version fail "$said"; fi
tried=(version.txt)
for display in wayland x11; do
  [ -z "$stopped" ] || break
  try_display "$display"
  tried+=("$display.txt")
done
cd "$top" && ! failed "${tried[@]}" && [ -z "$stopped" ]
