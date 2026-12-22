# Drive clerse inside a private headless sway (lib/sway.sh: tools/shot.sh, test/e2e.sh, lib/live.sh,
# lib/perf-run.sh): capture the screen, type keys, move and press the pointer. Sourced (bash), not run.
#   source "$root/dev/scripts/lib/drive.sh"; drive_init <scratch-dir>   (after sway_start has exported SWAYSOCK)
# grim and wtype need that sway's Wayland socket, so they run inside it (`swaymsg exec`) and a
# marker file in the scratch dir says when they have finished. The pointer is a coprocess of the
# script (python3 3.10+, given sway's WAYLAND_DISPLAY) that answers each command; it needs jq too.
# Every helper returns non-zero with a message on stderr when it fails, with or without `set -e`.
# To point at things by name, not by pixel (at, click_on, drag_to, wait_for ...): names.sh.

drive_lib=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$drive_lib/names.sh"
drive_dir=

drive_init() { drive_dir=${1:?drive_init <scratch-dir>}; }

# drive_wait <file> <tries>: wait for a marker file, 0.1 s per try.
drive_wait() {
  local i
  for i in $(seq "$2"); do [ -e "$1" ] && return 0; sleep 0.1; done
  return 1
}

# capture <out.png>: the whole output as it is now (the cursor is not drawn).
capture() {
  local out
  out=$(realpath -m "${1:?capture <out.png>}")
  mkdir -p "$(dirname "$out")" && rm -f "$out" "$drive_dir/shot.done" "$drive_dir/shot.png" || return
  swaymsg -q exec "grim $drive_dir/shot.png && touch $drive_dir/shot.done" || return
  drive_wait "$drive_dir/shot.done" 100 || { echo "drive: grim did not finish" >&2; return 1; }
  mv "$drive_dir/shot.png" "$out"
}

# keys <wtype args>: type into the focused window; returns when wtype has finished. Each wtype
# run brings a new virtual keyboard and keymap, and the first key or two after it are dropped
# while the client switches keymaps (seen in the UI log: the Shift and the next key never
# arrive), so two bare Shifts go first; a last pause keeps the keyboard until the client has the
# final key (the key before wtype exits and its keyboard goes was now and then lost). Not while a
# pointer button is held: the keyboard coming and going changes the seat, gpui gets a fresh pointer and forgets the held button.
# The wait is capped at 10 s plus the args' `-s` pauses plus 0.1 s per character of the args
# (wtype itself takes 30 ms a key), so a long sequence gets the time it needs; past the cap the
# helper fails rather than shoot a half-typed state.
keys() {
  local words w prev='' pause_ms=0 all="$*" tries
  read -ra words <<<"$all"
  for w in "${words[@]}"; do
    if [ "$prev" = -s ] && [[ $w =~ ^[0-9]+$ ]]; then pause_ms=$((pause_ms + 10#$w)); fi
    prev=$w
  done
  tries=$((100 + pause_ms / 100 + ${#all}))
  rm -f "$drive_dir/keys.done" || return
  swaymsg -q exec "wtype -d 30 -k Shift_L -s 300 -k Shift_L -s 300 $all -s 300 && touch $drive_dir/keys.done" || return
  drive_wait "$drive_dir/keys.done" "$tries" ||
    { echo "drive: wtype did not finish in $((tries / 10)) s: $all" >&2; return 1; }
}

# ---- pointer
# A headless sway has no input devices, so its seat has no pointer and clients never bind one.
# pointer_start runs virtual-pointer.py (beside this file) as a coprocess: it adds a virtual
# pointer device to seat0 and turns each `move X Y` / `down B` / `up B` line into pointer events,
# answering `ok` once sway has handled them (the events are then on their way to the client, which
# may not have drawn the result yet: wait or `sleep` before a shot). Not `swaymsg seat seat0 cursor
# set|press|release`: `cursor set` warps without a motion event, so while a button is held the
# window gets no motion and a drag never moves (seen in gpui's WAYLAND_DEBUG log).
# Coordinates are logical window px: sway's layout px, the same at any output scale (SHOT_SCALE);
# the clerse window fills the output from (0, 0). Non-negative integers; anything else fails.
# Buttons: left (default), middle, right.
pointer_x=0
pointer_y=0
pointer_live= # 1 while the coprocess answers; cleared for good once it does not

# pointer_start: start the device on this sway (once: a second call does nothing), then give the
# client time to bind its wl_pointer. It does so when it reads seat0's new capabilities, which
# nothing outside the client can see, so this waits 0.5 s; a press sent before the bind is lost.
pointer_start() {
  [ -z "$pointer_live" ] || return 0
  local display="$drive_dir/wayland-display" size from reply
  # The device must join this sway, so ask it for its WAYLAND_DISPLAY.
  swaymsg -q exec "printf %s \"\$WAYLAND_DISPLAY\" >$display.tmp && mv $display.tmp $display" || return
  drive_wait "$display" 50 || { echo "drive: sway did not say its WAYLAND_DISPLAY" >&2; return 1; }
  # The layout's size in logical px (the root rect): the space absolute motion is mapped onto.
  size=$(swaymsg -t get_tree | jq -r '.rect | "\(.width) \(.height)"') || return
  # shellcheck disable=SC2086 # $size is the two arguments WIDTH HEIGHT
  coproc POINTER {
    WAYLAND_DISPLAY=$(<"$display") exec python3 "$drive_lib/virtual-pointer.py" $size 2>"$drive_dir/pointer.log"
  }
  # bash unsets POINTER as soon as the coprocess has exited, hence `:-` wherever it is read.
  from=${POINTER[0]:-}
  { [ -n "$from" ] && read -r -t 5 -u "$from" reply && [ "$reply" = ready ]; } ||
    { echo "drive: the virtual pointer did not start" >&2; cat "$drive_dir/pointer.log" >&2; return 1; }
  pointer_live=1
  sleep 0.5
}

# pointer_send <command>: one line to the virtual pointer; returns once sway has handled it.
pointer_send() {
  local to=${POINTER[1]:-} from=${POINTER[0]:-} reply sent=1
  if [ -n "$pointer_live" ] && [ -n "$to" ]; then
    # A coprocess that died since the last command: the write fails instead of killing the script.
    trap '' PIPE
    echo "$*" 2>/dev/null >&"$to" || sent=
    trap - PIPE
  else
    sent=
  fi
  if [ -z "$sent" ] || ! read -r -t 5 -u "$from" reply; then
    # Stop it for good: an answer arriving late must never be taken for the next command's.
    echo "drive: the virtual pointer did not answer ($*)" >&2
    cat "$drive_dir/pointer.log" >&2
    pointer_live=
    [ -z "${POINTER_PID:-}" ] || kill "$POINTER_PID" 2>/dev/null || true
    return 1
  fi
  [ "$reply" = ok ] || { echo "drive: virtual pointer: $reply" >&2; return 1; }
}

# pointer_xy <verb> X Y: fail unless X and Y are non-negative integers (checked before any
# arithmetic, which would read a word as a variable or run code in an index).
pointer_xy() {
  [[ ${2-} =~ ^[0-9]+$ && ${3-} =~ ^[0-9]+$ ]] ||
    { echo "drive: $1 needs X Y in px (non-negative integers), got '${2-}' '${3-}'" >&2; return 1; }
}

# pointer_move X Y: put the pointer at X Y (one motion event; none if it is already there).
pointer_move() {
  pointer_xy move "$@" || return
  pointer_send move "$1" "$2" || return
  pointer_x=$1 pointer_y=$2
}

# pointer_hover X Y: arrive at X Y from 1 px away, so the client gets a motion there even when
# the pointer already was at X Y (wlroots sends no motion to the same spot, and gpui recomputes
# hover only on a motion; it does nothing when the pointer merely enters the window).
pointer_hover() {
  pointer_xy hover "$@" || return
  pointer_move $(($1 > 1 ? $1 - 1 : $1 + 1)) "$2" || return
  pointer_move "$1" "$2"
}

# pointer_down [B] / pointer_up [B]: press / release a button where the pointer is.
pointer_down() { pointer_send down "${1:-left}"; }
pointer_up() { pointer_send up "${1:-left}"; }

# pointer_glide X Y [N]: from where the pointer is to X Y in N (default 12) even steps ~16 ms apart,
# so a held button drags through the points between (drag thresholds, drop targets under the way).
pointer_glide() {
  pointer_xy glide "$@" || return
  local x0=$pointer_x y0=$pointer_y n=${3:-12} i
  [[ $n =~ ^[1-9][0-9]*$ ]] || { echo "drive: glide steps must be positive integer, got '$n'" >&2; return 1; }
  for i in $(seq "$n"); do
    pointer_move $((x0 + ($1 - x0) * i / n)) $((y0 + ($2 - y0) * i / n)) || return
    sleep 0.016
  done
}

# pointer_click X Y [B]: hover X Y, then press and release.
pointer_click() {
  pointer_hover "${1-}" "${2-}" || return
  pointer_down "${3:-left}" || return
  pointer_up "${3:-left}"
}

# pointer_dblclick X Y: two left clicks 80 ms apart, on one spot (gpui counts a press within
# 400 ms and 5 px of the last one as the next click of a double click).
pointer_dblclick() {
  pointer_click "${1-}" "${2-}" || return
  sleep 0.08
  pointer_down || return
  pointer_up
}

# pointer_wheel DY [N]: N (default 1) vertical wheel steps of DY px where the pointer is, ~16 ms apart.
pointer_wheel() {
  [[ ${1-} =~ ^-?[0-9]+$ && ${2:-1} =~ ^[0-9]+$ ]] ||
    { echo "drive: wheel needs DY (integer) [N], got '${1-}' '${2-}'" >&2; return 1; }
  local i
  for i in $(seq "${2:-1}"); do
    pointer_send wheel "$1" || return
    sleep 0.016
  done
}

# pointer_drag X1 Y1 X2 Y2 [B]: press at X1 Y1, glide to X2 Y2, release there.
pointer_drag() {
  pointer_xy "drag (to)" "${3-}" "${4-}" || return
  pointer_hover "${1-}" "${2-}" || return
  pointer_down "${5:-left}" || return
  pointer_glide "$3" "$4" || return
  pointer_up "${5:-left}"
}

# pointer_run "<steps>": run the steps, separated by `;` or new lines, each a verb and its
# arguments:
#   move X Y | hover X Y | down [B] | up [B] | glide X Y | click X Y [B] | dblclick X Y
#   drag X1 Y1 X2 Y2 [B] | wheel DY [N] | sleep S | keys <wtype args> | shot PATH
# `shot PATH` captures right then (PATH is relative to the current directory), so one run can
# shoot mid-drag with the button still down, then release:
#   "hover 700 400; down; glide 900 500; shot mid.png; up"
# A semicolon is a step separator, so `keys` types one with `-k semicolon`. The first failing
# step stops the run (non-zero).
pointer_run() {
  local script=${1-} steps step words
  IFS=';' read -ra steps <<<"${script//$'\n'/;}"
  for step in "${steps[@]}"; do
    read -ra words <<<"$step"
    [ ${#words[@]} -gt 0 ] || continue
    case ${words[0]} in
      move | hover | down | up | glide | click | dblclick | drag | wheel) "pointer_${words[0]}" "${words[@]:1}" ;;
      sleep) sleep "${words[1]-}" ;;
      keys) keys "${words[@]:1}" ;;
      shot) [ -n "${words[1]-}" ] && capture "${words[1]}" ;;
      *) echo "drive: unknown step" >&2; false ;;
    esac || { echo "drive: step failed: ${words[*]}" >&2; return 1; }
  done
}
