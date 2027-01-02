# A private headless sway (wlroots headless backend), the compositor every script that runs or shoots
# the app uses; nothing touches the real desktop. Sourced (bash), not run.
#   source "$root/dev/scripts/lib/sway.sh"
#   sway_start <dir> <width-px> <height-px> <scale> <who> <program> [--cpu | --gpu-i-am-here | --intel | --intel-i-am-here]   # sets sway_pid, exports SWAYSOCK
#   sway_stop [status]        # returns that status of the run, or 3 when a graphics chip hung meanwhile
#   daemon_of <data-folder>        # the daemon that holds it: its process, or nothing; 1 when that cannot be told. The system
#                                  # shows nobody its environment or files: the number is in its lock, which /proc/locks confirms
#   stop_daemon_of <data-folder>   # the daemon an app of ours started there (it outlives the app), or one that waits for the
#                                  # folder; back when it has ended. 1: it had to be killed after 20 s, or cannot be told
# <dir> gets sway.conf and sway.log. The output is <width-px> x <height-px> physical px at <scale>; the caller picks its own
# size, scale and what else to start. <program> is what will draw there: 3 when it may not (gpu-guard.sh). 1, with sway's log
# on stderr, when no IPC socket appears in 10 s; <who> names the caller in that message.

sway_pid=
source "$(dirname "${BASH_SOURCE[0]}")/gpu-guard.sh"

sway_render_node() {
  local dev
  for dev in /sys/class/drm/renderD*/device; do
    [ "$(cat "$dev/boot_vga" 2>/dev/null)" = 1 ] || continue
    dev=${dev%/device}
    echo "/dev/dri/${dev##*/}"
    return
  done
}

sway_start() {
  local dir=$1 w=$2 h=$3 scale=$4 who=${5:-sway} i no_chip=()
  gpu_guard "${6:-}" "${7:-}" || return
  [ -n "$gpu_watched" ] || no_chip=(--unsupported-gpu)
  cat >"$dir/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 resolution ${w}x${h} scale $scale
default_border none
default_floating_border none
CONF
  export SWAYSOCK="$XDG_RUNTIME_DIR/sway-ipc.$(id -u).$BASHPID-$RANDOM.sock"
  "${gpu_box[@]}" env ${gpu_node:+"WLR_RENDER_DRM_DEVICE=$gpu_node"} WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WAYLAND_DISPLAY= DISPLAY= \
    sway "${no_chip[@]}" -c "$dir/sway.conf" >"$dir/sway.log" 2>&1 &
  sway_pid=$!
  for i in $(seq 100); do [ -S "$SWAYSOCK" ] && break; sleep 0.1; done
  [ -S "$SWAYSOCK" ] || { echo "$who: sway did not start" >&2; cat "$dir/sway.log" >&2; return 1; }
}

sway_stop() {
  [ -n "$sway_pid" ] || return "${1:-0}"
  kill "$sway_pid" 2>/dev/null || true
  wait "$sway_pid" 2>/dev/null || true
  sway_pid=
  rm -f "$SWAYSOCK"
  gpu_after "${1:-0}"
}

daemon_of() {
  local lock=$1/canvas.db.lock pid i
  for i in $(seq 20); do
    [ -e "$lock" ] && ! flock -n "$lock" true || return 0
    pid=$(jq -r .pid "$lock" 2>/dev/null) || pid=
    if grep -qE "FLOCK +ADVISORY +WRITE +${pid:-none} [^ ]+:$(stat -c %i "$lock") " /proc/locks; then
      echo "$pid"
      return
    fi
    sleep 0.1
  done
  echo "sway: something holds $lock, and nobody can tell which process" >&2
  return 1
}

stop_daemon_of() {
  local pid= told= free=0 end=$((SECONDS + 20))
  while [ -z "$pid" ] || [ "$SECONDS" -le "$end" ]; do
    pid=$(daemon_of "$1") || return
    if [ -z "$pid" ]; then
      free=$((free + 1))
      [ "$free" -lt 3 ] || return 0
    elif [ "$pid" != "$told" ]; then
      free=0 told=$pid
      kill "$pid" 2>/dev/null
    fi
    sleep 0.1
  done
  echo "sway: the daemon $pid of $1 did not stop when it was told to" >&2
  kill -KILL "$pid"
  return 1
}
