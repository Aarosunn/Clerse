# An Xvfb for lib/live.sh and drive.sh instead of sway: source it after live.sh. x11-input.py types, points and takes pictures.
#   x11_start <dir> <width-px> <height-px>   (1 when no display comes in 10 s)   ... x11_stop

x11_pid= x11_env=()

x11_start() {
  local dir=$1 i
  : >"$dir/x11-display"
  Xvfb -displayfd 3 -screen 0 "$2x$3x24" -nolisten tcp -noreset 3>"$dir/x11-display" >"$dir/xvfb.log" 2>&1 &
  x11_pid=$!
  for i in $(seq 100); do [ ! -s "$dir/x11-display" ] && kill -0 "$x11_pid" 2>/dev/null || break; sleep 0.1; done
  [ -s "$dir/x11-display" ] || { echo "x11: Xvfb did not start" >&2; cat "$dir/xvfb.log" >&2; return 1; }
  x11_env=(env -u WAYLAND_DISPLAY DISPLAY=":$(<"$dir/x11-display")")
}

x11_stop() {
  [ -n "$x11_pid" ] || return 0
  kill "$x11_pid" 2>/dev/null || true
  wait "$x11_pid" 2>/dev/null || true
  x11_pid=
}

live_spawn() { "${x11_env[@]}" bash -c "$1" & }
live_window() { pointer_send window 2>/dev/null; }

pointer_start() { [ -n "$pointer_live" ] || pointer_open "${x11_env[@]}" python3 "$drive_lib/x11-input.py"; }

capture() {
  local out
  out=$(realpath -m "${1:?capture <out.png>}")
  mkdir -p "$(dirname "$out")" && pointer_start && pointer_wait=20 pointer_send picture "$out"
}
