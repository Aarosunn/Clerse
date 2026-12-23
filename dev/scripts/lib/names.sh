# Find what the app draws by name, and point at it. Sourced by lib/drive.sh, not run.
#
# With CLERSE_UI_MAP=<path> set (live.sh sets it) the app writes the names and boxes of the last drawn frame there
# (crates/clerse-ui/src/app/ui_map.rs): the `debug_selector` names its gpui tests use. A NAME here is
#   win-close-frame-1                 the one element of that name that shows
#   win-7/composer-box                the one inside the element win-7 (any number of names between)
#   views-win-tab#2                   the second of several, in paint order
# `ui_names` lists them. A name that is not there, or is there twice, fails with the names there are.

ui_jq() {
  [ -z "${live_ui_pid+known}" ] || kill -0 "$live_ui_pid" 2>/dev/null || return 3
  jq "$@" "${CLERSE_UI_MAP:?drive: the app runs without CLERSE_UI_MAP}"
}
ui_is() { ui_jq -e "$@" >/dev/null 2>&1; }
ui_names() { ui_jq -r --arg re "${1:-.}" '.marks[] | select(.w > 0 and .h > 0) | .path | select(test($re))'; }

ui_box() {
  local found
  found=$(ui_jq -r --arg name "${1:?ui_box NAME}" '
    def inside($have; $want): if $want == [] then true else ($have | index($want[0])) as $i
      | $i != null and inside($have[$i + 1:]; $want[1:]) end;
    ($name | capture("^(?<path>.*?)(#(?<nth>[0-9]+))?$")) as $q
    | ($q.path | split("/")) as $want
    | [.marks[] | select(.w > 0 and .h > 0 and .name == $want[-1])
        | select(inside(.path | split("/") | .[:-1]; $want[:-1])) | [.x, .y, .w, .h]]
    | if $q.nth then .[($q.nth | tonumber) - 1:($q.nth | tonumber)] else unique end
    | .[] | map(tostring) | join(" ")' 2>/dev/null) || return 3
  case $found in
    '') return 1 ;;
    *$'\n'*) return 2 ;;
    *) echo "$found" ;;
  esac
}

is_gone() { local rc=0; ui_box "$1" >/dev/null || rc=$?; [ "$rc" = 1 ]; }

ui_unknown() {
  local why="is not on the screen" rc=0
  ui_box "$1" >/dev/null || rc=$?
  [ "$rc" != 2 ] || why="is on the screen more than once: say inside what (outer/name) or which (name#2)"
  [ "$rc" != 3 ] || why="cannot be looked for: the app is dead or has written no map"
  { echo "drive: \"$1\" $why; the names there are:"; ui_names | sed 's/^/  /'; } >&2
}

wait_for() {
  local i
  for i in $(seq $((${2:-${DRIVE_WAIT:-5}} * 20))); do ui_box "$1" >/dev/null && return 0; sleep 0.05; done
  ui_unknown "$1"
  return 1
}

wait_gone() {
  local i
  for i in $(seq $((${2:-${DRIVE_WAIT:-5}} * 20))); do is_gone "$1" && return 0; sleep 0.05; done
  echo "drive: \"$1\" still shows, or the app is dead, after ${2:-${DRIVE_WAIT:-5}} s" >&2
  return 1
}

wait_ui() {
  local i
  for i in $(seq $((${2:-${DRIVE_WAIT:-5}} * 20))); do ui_is "$1" && return 0; sleep 0.05; done
  echo "drive: not so after ${2:-${DRIVE_WAIT:-5}} s: $1; there is: $(ui_jq -c '{view, moving, zoom, windows}')" >&2
  return 1
}

wait_still() {
  local i was='' now same=0
  for i in $(seq $((${1:-${DRIVE_STILL:-10}} * 10))); do
    now=$(ui_jq -c 'select(.moving | not)
      | [.view, .zoom, [.marks[] | select(.path | test("^(chat-section|win)-")) | [.x, .y, .w, .h]]]' 2>/dev/null)
    if [ -n "$now" ] && [ "$now" = "$was" ]; then same=$((same + 1)); else same=0; fi
    [ "$same" -lt 3 ] || return 0
    was=$now
    sleep 0.1
  done
  echo "drive: the canvas did not come to rest in ${1:-${DRIVE_STILL:-10}} s" >&2
  return 1
}

# ui_sum, then ui_moved_from SUM [seconds]: the app drew a frame whose names or boxes differ from that one
ui_sum() { ui_jq -c . 2>/dev/null | sha256sum; }
ui_moved_from() {
  local i
  for i in $(seq $((${2:-5} * 20))); do [ "$(ui_sum)" != "$1" ] && return 0; sleep 0.05; done
  echo "drive: the app drew nothing new in ${2:-5} s" >&2
  return 1
}

at() {
  local box
  box=$(ui_box "${1:?at NAME [FX FY [DX DY]]}") || { ui_unknown "$1"; return 1; }
  awk -v fx="${2:-0.5}" -v fy="${3:-0.5}" -v dx="${4:-0}" -v dy="${5:-0}" \
    '{ printf "%d %d\n", $1 + $3 * fx + dx, $2 + $4 * fy + dy }' <<<"$box"
}

wait_rest() {
  local i was='' now same=0
  wait_for "${1:?wait_rest NAME [seconds]}" || return
  for i in $(seq $((${2:-10} * 10))); do
    now=$(ui_is '.moving | not' && ui_box "$1")
    if [ -n "$now" ] && [ "$now" = "$was" ]; then same=$((same + 1)); else same=0; fi
    [ "$same" -lt 2 ] || return 0
    was=$now
    sleep 0.1
  done
  echo "drive: \"$1\" did not come to rest in ${2:-10} s" >&2
  return 1
}

hover_on() {
  local xy
  wait_rest "${1:?hover_on NAME [FX FY]}" && xy=$(at "$@") || return
  # shellcheck disable=SC2086
  pointer_hover $xy
}

click_on() { hover_on "$@" && pointer_down && pointer_up; }
dblclick_on() { hover_on "$@" && pointer_dblclick "$pointer_x" "$pointer_y"; }

hold() { hover_on "$@" && pointer_down; }

hold_to() {
  local xy
  if [[ ${1-} =~ ^(-?[0-9]+),(-?[0-9]+)$ ]]; then
    xy="$((pointer_x + BASH_REMATCH[1])) $((pointer_y + BASH_REMATCH[2]))"
  else
    xy=$(at "$@") || return
  fi
  # shellcheck disable=SC2086
  pointer_glide $xy
}

drag_to() { hold "${1-}" && hold_to "${2-}" && pointer_up; }

# ocr_text PNG [WxH+X+Y]: what tesseract reads in a crop of PNG, light on dark turned dark on light. Each caller tunes
# OCR_TURN (before the scale, e.g. -rotate 270), OCR_SCALE (300%), OCR_TONE (between grey and negate, e.g. -level 20%,80%),
# OCR_FINISH (after negate, e.g. -sharpen 0x1) and OCR_PSM (6).
ocr_text() {
  local png=${1:?ocr_text PNG [CROP]} out=${1%.png}-ocr.png crop=()
  [ -z "${2:-}" ] || crop=(-crop "$2" +repage)
  # shellcheck disable=SC2086
  magick "$png" "${crop[@]}" ${OCR_TURN-} -resize "${OCR_SCALE:-300%}" -colorspace Gray ${OCR_TONE-} \
    -negate ${OCR_FINISH-} "$out" || return 2
  tesseract "$out" - --psm "${OCR_PSM:-6}" 2>/dev/null
}

reads() {
  local box
  ui_read=
  box=$(ui_box "${1:?reads NAME REGEX}") || { ui_unknown "$1"; return 2; }
  capture "$drive_dir/reads.png" || return 2
  ui_read=$(OCR_TONE="-level ${reads_level:-20%,80%}" ocr_text "$drive_dir/reads.png" \
    "$(awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }' <<<"$box")") || return 2
  grep -qiE -- "$2" <<<"$ui_read" || { echo "drive: \"$1\" reads: $ui_read" >&2; return 1; }
}
