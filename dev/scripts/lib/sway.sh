# A private headless sway (wlroots headless backend), the compositor every script that runs or shoots
# the app uses; nothing touches the real desktop. Sourced (bash), not run.
#
#   source "$root/dev/scripts/lib/sway.sh"
#   sway_start <dir> <width-px> <height-px> <scale> [who]   # sets sway_pid, exports SWAYSOCK
#
# <dir> gets sway.conf and sway.log. The output is <width-px> x <height-px> physical px at <scale>;
# the caller picks its own size, scale and what else to start. The caller stops sway by `sway_pid`
# (kill, then wait). Returns 1 with sway's log on stderr when no IPC socket appears in 10 s;
# <who> names the caller in that message.

sway_pid=

sway_start() {
  local dir=$1 w=$2 h=$3 scale=$4 who=${5:-sway} i
  cat >"$dir/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 resolution ${w}x${h} scale $scale
default_border none
default_floating_border none
CONF
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WAYLAND_DISPLAY= DISPLAY= \
    sway -c "$dir/sway.conf" >"$dir/sway.log" 2>&1 &
  sway_pid=$!
  export SWAYSOCK="$XDG_RUNTIME_DIR/sway-ipc.$(id -u).$sway_pid.sock"
  for i in $(seq 100); do [ -S "$SWAYSOCK" ] && break; sleep 0.1; done
  [ -S "$SWAYSOCK" ] || { echo "$who: sway did not start" >&2; cat "$dir/sway.log" >&2; return 1; }
}
