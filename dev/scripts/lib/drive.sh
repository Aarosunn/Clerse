# Drive clerse inside a private headless sway (lib/sway.sh: tools/shot.sh, test/e2e.sh, lib/live.sh,
# lib/perf-run.sh): capture the screen, type keys, move and press the pointer. Sourced (bash), not run.
#   source "$root/dev/scripts/lib/drive.sh"; drive_init <scratch-dir>   (after sway_start has exported SWAYSOCK)
# grim needs that sway's Wayland socket, so it runs inside it (`swaymsg exec`) and a marker file in the scratch dir says when it
# has finished. The keyboard and the pointer are one coprocess of the script (python3 3.10+, given sway's WAYLAND_DISPLAY)
# that answers each command; it needs jq too. Every helper returns non-zero with a message on stderr when it fails.
# By name, not by pixel (at, click_on, wait_for ...): names.sh. On X11: x11.sh after live.sh; x11_start <dir> <w> <h>, x11_stop.

drive_lib=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$drive_lib/names.sh"
drive_dir=

drive_init() { drive_dir=${1:?drive_init <scratch-dir>}; }

drive_wait() {
  local i
  for i in $(seq "$2"); do [ -e "$1" ] && return 0; sleep 0.1; done
  return 1
}

capture() {
  local out
  out=$(realpath -m "${1:?capture <out.png>}")
  mkdir -p "$(dirname "$out")" && rm -f "$out" "$drive_dir/shot.done" "$drive_dir/shot.png" || return
  swaymsg -q exec "grim $drive_dir/shot.png && touch $drive_dir/shot.done" || return
  drive_wait "$drive_dir/shot.done" 100 || { echo "drive: grim did not finish" >&2; return 1; }
  mv "$drive_dir/shot.png" "$out"
}

film() {
  drive_film=$(realpath -m "${1:?film <out.png> [X Y W H]}")
  mkdir -p "$(dirname "$drive_film")" && rm -f "$drive_film" "$drive_dir"/film.* || return
  swaymsg -q exec "python3 $drive_lib/film.py $drive_dir/film.png $drive_dir/film.stop ${*:2} >$drive_dir/film.log 2>&1 && touch $drive_dir/film.done" || return
  sleep 0.3
}

film_end() {
  touch "$drive_dir/film.stop"
  drive_wait "$drive_dir/film.done" 300 && mv "$drive_dir/film.png" "$drive_film" || { echo "drive: the film did not end" >&2; cat "$drive_dir/film.log" >&2; return 1; }
  cat "$drive_dir/film.log"
}

keys() {
  local words w prev='' pause_ms=0 all="$*"
  read -ra words <<<"$all"
  for w in "${words[@]}"; do
    if [ "$prev" = -s ] && [[ $w =~ ^[0-9]+$ ]]; then pause_ms=$((pause_ms + 10#$w)); fi
    prev=$w
  done
  pointer_start && pointer_wait=$((10 + pause_ms / 1000 + ${#all} / 10)) pointer_send keys "$all"
}

pointer_x=0
pointer_y=0
pointer_live=
pointer_wait=5

pointer_start() {
  [ -z "$pointer_live" ] || return 0
  local display="$drive_dir/wayland-display" size
  swaymsg -q exec "printf %s \"\$WAYLAND_DISPLAY\" >$display.tmp && mv $display.tmp $display" || return
  drive_wait "$display" 50 || { echo "drive: sway did not say its WAYLAND_DISPLAY" >&2; return 1; }
  size=$(swaymsg -t get_tree | jq -r '.rect | "\(.width) \(.height)"') || return
  # shellcheck disable=SC2086
  pointer_open env WAYLAND_DISPLAY="$(<"$display")" python3 "$drive_lib/virtual-input.py" $size
}

pointer_open() {
  local from reply
  coproc POINTER { exec "$@" 2>"$drive_dir/pointer.log"; }
  from=${POINTER[0]:-}
  { [ -n "$from" ] && read -r -t 5 -u "$from" reply && [ "$reply" = ready ]; } ||
    { echo "drive: the virtual pointer did not start" >&2; cat "$drive_dir/pointer.log" >&2; return 1; }
  pointer_live=1
  sleep 0.5
}

pointer_send() {
  local to=${POINTER[1]:-} from=${POINTER[0]:-} reply sent=1
  if [ -n "$pointer_live" ] && [ -n "$to" ]; then
    trap '' PIPE
    echo "$*" 2>/dev/null >&"$to" || sent=
    trap - PIPE
  else
    sent=
  fi
  if [ -z "$sent" ] || ! read -r -t "$pointer_wait" -u "$from" reply; then
    echo "drive: the virtual pointer did not answer ($*)" >&2
    cat "$drive_dir/pointer.log" >&2
    pointer_live=
    [ -z "${POINTER_PID:-}" ] || kill "$POINTER_PID" 2>/dev/null || true
    return 1
  fi
  [ "$reply" = ok ] || { echo "drive: virtual pointer: $reply" >&2; return 1; }
}

pointer_xy() {
  [[ ${2-} =~ ^[0-9]+$ && ${3-} =~ ^[0-9]+$ ]] ||
    { echo "drive: $1 needs X Y in px (non-negative integers), got '${2-}' '${3-}'" >&2; return 1; }
}

pointer_move() {
  pointer_xy move "$@" || return
  pointer_send move "$1" "$2" || return
  pointer_x=$1 pointer_y=$2
}

pointer_hover() {
  pointer_xy hover "$@" || return
  pointer_move $(($1 > 1 ? $1 - 1 : $1 + 1)) "$2" || return
  pointer_move "$1" "$2"
}

pointer_down() { pointer_send down "${1:-left}"; }
pointer_up() { pointer_send up "${1:-left}"; }

pointer_glide() {
  pointer_xy glide "$@" || return
  local x0=$pointer_x y0=$pointer_y n=${3:-12} i
  [[ $n =~ ^[1-9][0-9]*$ ]] || { echo "drive: glide steps must be positive integer, got '$n'" >&2; return 1; }
  for i in $(seq "$n"); do
    pointer_move $((x0 + ($1 - x0) * i / n)) $((y0 + ($2 - y0) * i / n)) || return
    sleep 0.016
  done
}

pointer_click() {
  pointer_hover "${1-}" "${2-}" || return
  pointer_down "${3:-left}" || return
  pointer_up "${3:-left}"
}

pointer_dblclick() {
  pointer_click "${1-}" "${2-}" || return
  sleep 0.08
  pointer_down || return
  pointer_up
}

pointer_wheel() {
  [[ ${1-} =~ ^-?[0-9]+$ && ${2:-1} =~ ^[0-9]+$ ]] ||
    { echo "drive: wheel needs DY (integer) [N], got '${1-}' '${2-}'" >&2; return 1; }
  local i
  for i in $(seq "${2:-1}"); do
    pointer_send wheel "$1" || return
    sleep 0.016
  done
}

pointer_drag() {
  pointer_xy "drag (to)" "${3-}" "${4-}" || return
  pointer_hover "${1-}" "${2-}" || return
  pointer_down "${5:-left}" || return
  pointer_glide "$3" "$4" || return
  pointer_up "${5:-left}"
}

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
      film) film "${words[@]:1}" ;;
      cut) film_end ;;
      shot) [ -n "${words[1]-}" ] && capture "${words[1]}" ;;
      *) echo "drive: unknown step" >&2; false ;;
    esac || { echo "drive: step failed: ${words[*]}" >&2; return 1; }
  done
}
