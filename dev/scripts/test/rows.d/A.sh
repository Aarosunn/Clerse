# Batch ROWS-A of dev/scripts/test/rows.sh: the M lane (chat) and the V lane (Views) of dev/scripts/test/rows.d/rows.txt.
# Sourced by rows.sh (bash), never run. It defines row_<ID> functions in the convention of rows.sh: row()
# runs the row_<ID> it finds for a row id, shoots and records it.
#
# Rows that need a special replay (a card for a command, a plan, a subagent, tool rows with no card, an API error)
# cannot share the main session, whose daemon replays the deny fixture: the daemon takes its fixture from the
# environment it starts with. Rows are therefore grouped by fixture. The first row of a group to be reached runs
# the whole group in its own short session (a subshell with its own sway, daemon, app and work dir: live.sh
# sessions are independent) with the group's FAKE_CLAUDE_* variables; each row's outcome and shot are kept under
# <out>/a-results and handed to row() by that row's row_<ID>. Fake claude only: with --real a group's rows are NOT-AUTOMATED.
#
#   a_define <group> "<ids>" "<VAR=value ...>"   the rows of a group and the replay it needs (@repo/x = dev/fixtures/claude/x,
#                                                @fx/x = a replay derived by dev/scripts/lib/rows-a-fixtures.py)
#   a_na <id> <reason>                           a row that stays NOT-AUTOMATED, with its own reason
# A group's steps are the functions a_<ID> (like s_<ID> of rows.sh) and the optional a_boot_<group>.

declare -gA A_IDS=() A_ENV=() A_RAN=() A_NA_REASON=() A_GROUP_OF=()

# row_<ID> is the step convention of rows.sh (return 0 / 1, row() records and shoots). A group's row_<ID> runs
# the group's session once, then hands back the result its session stored for that row: the message in row_msg, the
# shot it took in row_shot (row() files it as the row's shot), pass or fail as the return value.
a_define() {
  local g=$1 id
  A_IDS[$g]=$2
  A_ENV[$g]=$3
  row_units+=("$2")
  for id in $2; do A_GROUP_OF[$id]=$g; eval "row_$id() { a_row $g $id; }"; done
}
# a_na <id> <reason>: a row that stays NOT-AUTOMATED (rowgate_a hands the reason to row(); the step is never run)
a_na() {
  A_NA_REASON[$1]=$2
  eval "row_$1() { return 1; }"
}
rowgate_a() {
  if [ -n "${A_NA_REASON[$1]:-}" ]; then echo "${A_NA_REASON[$1]}"; return 0; fi
  # --real: a group's rows replay a captured fixture through the fake claude, which the real one cannot be made to repeat
  [ -n "$real" ] && [ -n "${A_GROUP_OF[$1]:-}" ] && echo "needs the replay of fixture group ${A_GROUP_OF[$1]} (a card for a command, a plan, a subagent, tool rows, an API error) through the fake claude; the real claude cannot be made to repeat it"
}

a_results() { echo "$live_out/a-results"; }

a_row() {
  local g=$1 id=$2 r st
  a_run_group "$g"
  r=$(a_results)
  if [ -r "$r/$id.status" ]; then
    st=$(<"$r/$id.status")
    row_msg=$(<"$r/$id.msg")
    row_shot=$r/$id.png
    [ "$st" = PASS ]
  else
    row_msg="the session of group $g left no result for $id (see $live_out/sess-$g)"
    return 1
  fi
}

a_run_group() {
  local g=$1 id any=
  [ -z "${A_RAN[$g]:-}" ] || return 0
  A_RAN[$g]=1
  for id in ${A_IDS[$g]}; do want "$id" && any=1; done
  [ -n "$any" ] || return 0
  mkdir -p "$(a_results)"
  if [ -n "$real" ]; then
    for id in ${A_IDS[$g]}; do
      printf 'FAIL' >"$(a_results)/$id.status"
      printf 'needs the fake claude replay of group %s; not run with --real' "$g" >"$(a_results)/$id.msg"
    done
    return 0
  fi
  ( a_session "$g" )
}

# a_step <id>: one row of a group inside its session; the outcome goes to the results dir for a_row.
a_step() {
  local id=$1 r st
  want "$id" || return 0
  r=$(a_results)
  row_msg=
  if live_failed; then
    st=FAIL row_msg="not run: the group's app or daemon crashed earlier (see sess FAILED)"
  elif "a_$id"; then
    st=PASS
  else
    st=FAIL
  fi
  sleep 0.3
  live_shot "$r/$id.png" 2>/dev/null
  [ "$st" = PASS ] || live_failed || row_clean
  printf '%s' "$st" >"$r/$id.status"
  printf '%s' "${row_msg:-${st/PASS/ok}}" >"$r/$id.msg"
  keys -k Escape -s 200 2>/dev/null
}

# a_session <group>: its own sway, daemon and app under <out>/sess-<group>.
a_session() {
  local g=$1 main_out=$live_out kv id
  pointer_live=
  unset POINTER POINTER_PID
  live_sway_pid= live_daemon_pid= live_ui_pid= live_sampler_pid= live_frames_pid=
  live_init "$main_out/sess-$g" || exit 1
  A_RESULTS_DIR=$main_out/a-results
  mkdir -p "$A_RESULTS_DIR"
  # The replays: @repo/ is the committed captures, @fx/ the ones derived for this session (rows-a-fixtures.py).
  mkdir -p "$live_work/fx"
  python3 -I "$live_root/dev/scripts/lib/rows-a-fixtures.py" "$live_root/dev/fixtures/claude" "$live_work/fx" || exit 1
  for kv in ${A_ENV[$g]}; do
    kv=${kv//@repo\//$live_root/dev/fixtures/claude/}
    kv=${kv//@fx\//$live_work/fx/}
    export "${kv%%=*}=${kv#*=}"
  done
  trap 'live_stop' EXIT
  live_start || exit 1
  a_results() { echo "$A_RESULTS_DIR"; }
  if declare -F "a_boot_$g" >/dev/null; then "a_boot_$g" || echo "rows A: boot of group $g failed" >&2; fi
  for id in ${A_IDS[$g]}; do a_step "$id"; done
  live_stop
  trap - EXIT
}

# ---------------------------------------------------------------- helpers
# a_ocr <WxH+X+Y>: sets OCR_TEXT to the text in a crop of a fresh capture (UI text is light on dark: negated and
# enlarged for tesseract). Runs in the calling shell: the virtual pointer must never be used from a subshell (a
# pipeline or $( ) closes bash's coprocess descriptors there and the failed write kills the pointer for good).
OCR_TEXT=
a_ocr() {
  local png=$live_work/ocr.png
  a_wake
  capture "$png" || return 1
  magick "$png" -crop "$1" +repage -resize 300% -colorspace Gray -level "${OCR_LEVEL:-0%,100%}" -negate -sharpen 0x1 "$live_work/ocr-c.png" || return 1
  OCR_TEXT=$(tesseract "$live_work/ocr-c.png" - --psm 6 2>/dev/null)
}
# a_ocr_has <crop> <egrep regex>: the crop's text matches (case ignored).
a_ocr_has() { a_ocr "$1" && grep -qiE "$2" <<<"$OCR_TEXT"; }
# a_ocr_want <seconds> <crop> <regex>: retried until it matches or the time is out; says what was read when it did not.
a_ocr_want() {
  until_ok "$1" a_ocr_has "$2" "$3" && return 0
  fail "the text /$3/ is not at $2; the crop reads: ${OCR_TEXT//$'\n'/ }"
  return 1
}

# a_reads <seconds> <name> <regex>: what is drawn in <name> matches; says what was read when it did not.
a_reads() {
  until_ok "$1" reads "$2" "$3" 2>/dev/null && return 0
  ui_box "$2" >/dev/null || { fail "$2 is not on the screen"; return 1; }
  fail "$2 does not read /$3/ but: ${ui_read//$'\n'/ }"
  return 1
}
# a_box <name>: WxH+X+Y of what shows of it, for a crop.
a_box() { ui_box "$1" | awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }'; }
# a_named <regex of names> <regex>: sets A_NAME to the first element of those names that reads so.
a_named() {
  for A_NAME in $(ui_names "$1"); do reads "$A_NAME" "$2" 2>/dev/null && return 0; done
  fail "no $1 on the screen reads /$2/"
  return 1
}

# ---------------------------------------------------------------- group cards: the deny replay (a Write card, then "denied")
a_define cards "M8 M4 M5 M1 M6 M40 M3 M63 M57" ""
a_boot_cards() { first_chat; pointer_start; }
chat_title() { q node.list '{"project_id":1}' | jq -r --argjson c "$(chat)" '.[] | select(.id == $c) | .content.title // ""'; }
chat_field() { q node.list '{"project_id":1}' | jq -r --argjson c "$(chat)" ".[] | select(.id == \$c) | .content.$1 // \"\""; }

a_M8() { # an empty chat: the mark, "What are we working on?", the composer's placeholder
  local win
  win=$(ui_jq -r '.windows[0].mark')
  a_reads 6 "$win" 'What are we working on\?' || return 1
  a_reads 10 "$win/composer-box" 'How can .? ?help you today' || return 1
  row_msg="empty chat reads \"What are we working on?\" and the placeholder"
}
# a_word_xy <WxH+X+Y> <word>: sets A_XY to the middle of the first line word of that crop that reads <word> (tesseract,
# light text on dark). The crumb is centred, so where its words sit depends on the chat's own title.
a_word_xy() {
  local png=$live_work/wx.png xy=${1#*+} x0 y0
  x0=${xy%%+*} y0=${xy#*+}
  a_wake
  capture "$png" || return 1
  magick "$png" -crop "$1" +repage -resize 300% -colorspace Gray -level 20%,80% -negate "$live_work/wx-c.png" || return 1
  A_XY=$(tesseract "$live_work/wx-c.png" - --psm 6 tsv 2>/dev/null |
    awk -F'\t' -v w="$2" -v x0="$x0" -v y0="$y0" 'NR > 1 && tolower($12) ~ tolower(w) { printf "%d %d\n", x0 + ($7 + $9 / 2) / 3, y0 + ($8 + $10 / 2) / 3; exit }')
  [ -n "$A_XY" ]
}
a_click_crumb() { a_word_xy 700x50+450+10 "$1" || { fail "the crumb shows no \"$1\""; return 1; }; pc ${A_XY% *} ${A_XY#* } 1; }
a_M4() { # the crumb's title opens the chat switcher, Esc closes it; the workspace opens the Hub
  OC_MIN=150
  local word
  word=$(chat_title); word=${word%% *}
  opens_and_closes a_click_crumb "${word:-New}"
  local rc=$?
  OC_MIN=300
  [ $rc = 0 ] || return 1
  local a b
  a=$(snap crumb-a)
  a_click_crumb project || return 1
  sleep 1.5
  b=$(snap crumb-b)
  [ "$(ae "$a" "$b")" -gt 800 ] || { fail "the workspace crumb did not open another screen ($(ae "$a" "$b") px)"; return 1; }
  local i
  for i in 1 2 3; do # back to the canvas: a click selects the Hub's chat row, the second opens it
    live_canvas_ready && break
    b_click_hub_row; b_click_hub_row
  done
  row_msg="title opens the switcher (Esc closes), the workspace crumb opens the Hub"
}
a_M5() { # a double click on the chat's tab renames it (Enter saves)
  a_hello || return 1
  dblclick_on "$(cw)/win-title" || return 1
  wait_for "$(cw)/rename-$(chat)" || { fail "a double click on the tab opened no field for its name"; return 1; } # else the canvas would take the name as keys
  keys -M ctrl a -m ctrl -s 200 Renamed -s 200 -k Return
  until_ok 6 a_title_is Renamed || { fail "the chat's title is \"$(chat_title)\", not Renamed"; return 1; }
  row_msg="double click on the tab, typed Renamed + Enter: the node's title is Renamed"
}
a_title_is() { [ "$(chat_title)" = "$1" ]; }
# a_hello: the first prompt, once; the Write card is then pending.
a_hello() {
  [ "$(user_count)" = 0 ] || return 0
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no card after hello"; return 1; }
  sleep 1
}
a_M6() { # the description row: click, type, Enter; stored as the owner's. The page draws the row only once the chat has a
  # description (owner 2026-12-20), so Claude's first one comes over the socket; the click and the typing are the window's.
  a_hello || return 1
  q chat.update "{\"node_id\":$(chat),\"description\":\"Seeded note\",\"by\":\"agent\"}" >/dev/null || { fail "chat.update could not seed a description"; return 1; }
  until_ok 8 a_word_xy 1000x120+200+120 Seeded || { fail "the description row does not show Claude's text under the head"; return 1; }
  pc ${A_XY% *} ${A_XY#* } 0.8
  keys -M ctrl a -m ctrl -s 200 "'my notes'" -k Return
  until_ok 6 a_desc_is "my notes|owner" || { fail "description reads \"$(chat_field description)|$(chat_field described_by)\""; return 1; }
  row_msg="description row written by the owner (over Claude's seeded text)"
}
a_desc_is() { [ "$(chat_field description)|$(chat_field described_by)" = "$1" ]; }
# a_colour_count <WxH+X+Y> <rrggbb> [tolerance]: sets A_COUNT to the pixels of that crop of a fresh capture within the
# tolerance (per channel) of the colour.
a_colour_count() {
  local png=$live_work/cc.png
  a_wake
  capture "$png" || return 1
  A_COUNT=$(python3 -I - "$png" "$1" "$2" "${3:-10}" <<'PY'
import re, sys
from PIL import Image
w, h, x, y = map(int, re.match(r"(\d+)x(\d+)\+(\d+)\+(\d+)", sys.argv[2]).groups())
want = [int(sys.argv[3][i:i + 2], 16) for i in (0, 2, 4)]
tol = int(sys.argv[4])
im = Image.open(sys.argv[1]).convert("RGB").crop((x, y, x + w, y + h))
print(sum(all(abs(a - b) <= tol for a, b in zip(p, want)) for p in im.getdata()))
PY
  )
}
a_colour_has() { a_colour_count "$1" "$2" "${4:-10}" && [ "${A_COUNT:-0}" -ge "$3" ]; }
a_waiting_dot() { a_colour_has "$(a_box "$(csec)/section-title")" d8a657 6; }
a_M1() { # a card waits: a tiled chat shows it as the section tab's orange dot and the window's frame (the page hides the
  # pill words of a chat inside a section: `.insec .ctab > span { display: none }`)
  a_card || return 1
  until_ok 10 a_waiting_dot || { fail "the section tab has no waiting dot (d8a657 pixels: ${A_COUNT:-0})"; return 1; }
  a_colour_has 1500x900+70+90 c27a4e 250 6 || { fail "the waiting chat's frame is not drawn in the waiting colour (c27a4e pixels: ${A_COUNT:-0})"; return 1; }
  row_msg="while the card is pending the section tab shows the waiting dot and the chat's frame the waiting outline"
}
crop_ae() { # crop_ae <a.png> <b.png> <WxH+X+Y>: pixels that differ inside the crop
  magick "$1" -crop "$3" +repage "$live_work/ca.png"
  magick "$2" -crop "$3" +repage "$live_work/cb.png"
  ae "$live_work/ca.png" "$live_work/cb.png"
}
# The app draws a frame when it gets input, not when a daemon event arrives (under the headless sway nothing else
# asks for one): a_wake moves the pointer over bare canvas so the window shows what the daemon already holds.
a_wake() {
  local y
  for y in 270 330 390 450; do pointer_move 760 "$y" 2>/dev/null || { a_pointer_restart; break; }; done
  sleep 0.2
  pointer_move 300 800 2>/dev/null
  sleep 0.5
}
# a_pointer_restart: the virtual pointer stopped answering (a slow sway): a new one takes its place.
a_pointer_restart() {
  [ -z "${POINTER_PID:-}" ] || kill "$POINTER_PID" 2>/dev/null || true
  unset POINTER POINTER_PID
  pointer_live=
  pointer_start && pointer_move 300 800
}
# a_settle [seconds]: the window has stopped changing: two captures after a wake agree inside the chat window.
a_still() { local a b; a_wake; a=$(snap st-a); a_wake; b=$(snap st-b); [ "$(crop_ae "$a" "$b" 780x760+440+150)" -lt 12 ]; }
a_settle() { until_ok "${1:-15}" a_still; }

# ---------------------------------------------------------------- group tools: one reply with reads, edits, commands (no card)
a_define tools "M29 M30 M31 M32" "FAKE_CLAUDE_FIXTURE=@fx/tools.ndjson"
a_boot_tools() {
  first_chat || return 1
  pointer_start
  prompt hello || return 1
  until_ok 20 streaming_is0
  a_settle 40
  sleep 3
}
# a_tool_rows: WxH+X+Y of the block of the reply that holds its tool rows.
a_tool_rows() {
  ui_jq -r '[.marks[] | select(.w > 0 and (.path | test("/tools?-[0-9-]+$")))]
    | (map(.x) | min) as $x | (map(.y) | min) as $y | "\((map(.x + .w) | max) - $x)x\((map(.y + .h) | max) - $y)+\($x)+\($y)"'
}
# rows_in_order <regex>...: the lines of OCR_TEXT match them top to bottom.
rows_in_order() {
  local at=0 n re
  for re in "$@"; do
    n=$(grep -niE "$re" <<<"$OCR_TEXT" | awk -F: -v at="$at" '$1 > at { print $1; exit }')
    [ -n "$n" ] || return 1
    at=$n
  done
}
a_M29() { # reads and searches fold to "Read N files · M search"; edits to "Edited N files +a -d", one entry per file
  a_ocr_want 10 "$(a_tool_rows)" 'Read 2 files' || return 1
  a_ocr_has "$(a_tool_rows)" 'Edited 3 files' || { fail "no Edited 3 files row: $OCR_TEXT"; return 1; }
  rows_in_order 'Read 2 files' 'Edited 3 files' || { fail "the rows are not in the order the tools ran: $OCR_TEXT"; return 1; }
  row_msg="Read 2 files · 1 search; Edited 3 files (four edits, hello.txt twice)"
}
a_M30() { # a command has its own $ row; a failed one opens nothing by itself
  a_ocr_want 6 "$(a_tool_rows)" 'cat hello' || return 1
  a_ocr_has "$(a_tool_rows)" '[$§] *false' || { fail "no \$ false row: $OCR_TEXT"; return 1; }
  rows_in_order 'Edited 3 files' 'cat hello' 'false' || { fail "the rows are not in the order the tools ran: $OCR_TEXT"; return 1; }
  views_are '[]' || { fail "a View opened by itself: $(view_kinds)"; return 1; }
  row_msg="\$ rows for both commands; no View opened for the failed one"
}
a_M31() { # the dash of a finished tool line minimises every tool to one chip; the chip brings them back
  a_named '/tools-[0-9]+-[0-9]+$' 'Read 2 files' || return 1
  click_on "$A_NAME/tools-min-${A_NAME##*/tools-}" || return 1
  tools_listed() { [ -n "$(ui_names '/tools?-[0-9]')" ]; }
  tools_folded() { ! tools_listed && [ "$(ui_names '/wrench-' | wc -l)" -ge 4 ]; }
  until_ok 20 tools_folded || { fail "the tool rows were still listed after the dash, or no wrench stands for them: $(ui_names '/(tools?-[0-9]|wrench-)' | tr '\n' ' ')"; return 1; }
  a_settle 20
  live_shot rows/M31-min.png
  # The folded tools are wrenches after the last word of the sentence before them, with their time, mark and a "+" at
  # that sentence's right end: the "+" shows while the pointer is on the sentence, and lists every line again.
  local said
  said=$(ui_names '/wrench-' | sed -n 1p); said=${said%/wrench-*}
  hover_on "$said" 0.95 0.5 && wait_for "$said/tools-unfold-${said##*/reply-}" && click_on "$said/tools-unfold-${said##*/reply-}" || { fail "no + on the sentence before the folded tools"; return 1; }
  until_ok 20 tools_listed || { fail "a click on the + did not list the tools again"; return 1; }
  wait_still
  a_named '/tools-[0-9]+-[0-9]+$' 'Edited 3 files' || return 1
  row_msg="the dash folded the tools to wrenches (the rows left the list); the sentence's + listed them again"
}
a_M32() { # a group of several items opens a panel on the chat's left edge; Esc closes and the chat is as it was
  local w=win-$(chat) row before
  # everything named in the chat, from its corner: the camera may move while the panel is open (not the scrollbar and
  # the composer's line of news, which come and go by themselves)
  m32_chat() { ui_jq -c --arg w "$w" '([.marks[] | select(.name == $w)][0].bounds) as $o | [.marks[] | select(.path | startswith($w + "/"))
    | select(.name | startswith("cwsb-") or . == "composer-status" | not) | [.path, .bounds[0] - $o[0], .bounds[1] - $o[1], .bounds[2], .bounds[3]] | map(if type == "number" then round else . end)]'; }
  row=$(ui_names "^$w/tools-[0-9]+-[0-9]+\$" | sed -n 1p)
  [ -n "$row" ] && reads "$row" 'Read 2 files' || { fail "the first group of the reply is not \"Read 2 files\": ${ui_read:-}"; return 1; }
  live_park; wait_still; before=$(m32_chat)
  click_on "$row" 0.2 0.5 && wait_rest tools-panel || { fail "a click on the group row opened no panel"; return 1; }
  # its right side is at the chat's left edge
  awk -v p="$(at tools-panel 1 0.5 | cut -d' ' -f1)" -v c="$(at "$w" 0 0.5 | cut -d' ' -f1)" 'BEGIN { d = p - c; exit !(d > -30 && d < 30) }' ||
    { fail "the panel is not at the chat's left edge: $(ui_box tools-panel) beside $(ui_box "$w")"; return 1; }
  keys -k Escape
  wait_gone tools-panel || { fail "Esc did not close the panel"; return 1; }
  live_park; wait_still
  [ "$(m32_chat)" = "$before" ] || { fail "the chat is not as it was after the panel closed: $before -> $(m32_chat)"; return 1; }
  row_msg="the group row opened a panel at the chat's left edge, Esc closed it and the chat is as it was"
}
view_kinds() { q view.list '{"project_id":1}' | jq -c '[.[] | "\(.item.kind):\(.item.title)"] | sort'; }
views_are() { [ "$(view_kinds)" = "$1" ]; }
click_until() { # click_until <check...> -- <x> <y> [settle]: a click on a spot of the screen, again if its effect is not there
  local check=()
  while [ "$1" != -- ]; do check+=("$1"); shift; done
  shift
  gesture_until "${check[@]}" -- pc "$@"
}
# a_card_win <title>: the card window of the View of that title
a_card_win() { echo "win-$(c_card "$(q view.list '{"project_id":1}' | jq --arg t "$1" '[.[] | select(.item.title == $t)][0].id')")"; }
# a_open_diffs: the "Edited 3 files" row lists its files in the panel, one row each (hello.txt's two edits are one), and
# opens nothing by itself; a click on each file's row opens that file's diff. Esc closes the panel.
a_open_diffs() {
  local row i file before
  before=$(view_kinds)
  row=$(ui_names '/tools-[0-9]+-[0-9]+$' | sed -n 2p)
  reads "$row" 'Edited 3 files' || { fail "the second group of the reply is not \"Edited 3 files\": $ui_read"; return 1; }
  click_on "$row" && wait_for tools-panel || { fail "the Edited row opened no list of its files"; return 1; }
  wait_rest tools-panel/tools-row-2 && ! ui_box tools-panel/tools-row-3 >/dev/null ||
    { fail "the panel does not list three files: $(ui_names tools-row)"; return 1; }
  views_are "$before" || { fail "the Edited row opened a View by itself: $(view_kinds)"; return 1; }
  for file in README hello notes; do # in any order: each row's own name says which diff it must open
    row=
    for i in 0 1 2; do reads "tools-panel/tools-row-$i" "$file" 2>/dev/null && row=tools-panel/tools-row-$i; done
    [ -n "$row" ] || { fail "no row for $file in the panel"; return 1; }
    click_on "$row" && until_ok 8 a_has_diff "$file" || { fail "the row of $file made: $(view_kinds)"; return 1; }
  done
  keys -k Escape -s 300
  wait_gone tools-panel || { fail "Esc did not close the panel"; return 1; }
  views_are '["diff:README.md","diff:hello.txt","diff:notes.md","output:cat hello.txt"]' || { fail "the file rows made: $(view_kinds)"; return 1; }
}
a_has_diff() { jq -e --arg f "diff:$1" 'any(.[]; startswith($f))' >/dev/null <<<"$(view_kinds)"; }

# ---------------------------------------------------------------- group plan: a turn that builds a plan; a btw on the side
a_define plan "M41 M42 M45 M46 M49 M47" "FAKE_CLAUDE_FIXTURE=@repo/plan_tasks.ndjson FAKE_CLAUDE_ASIDE_FIXTURE=@repo/btw_tasks.ndjson"
a_boot_plan() {
  first_chat || return 1
  pointer_start
  prompt plan || return 1
  until_ok 25 streaming_is0
  a_settle 40
}
# a_plan_open: the progress chip's card is open
a_plan_open() { ui_box plan-dismiss >/dev/null || { click_on plan-pill && wait_rest plan-dismiss; } || { fail "the progress chip opened no card"; return 1; }; }
a_M41() { # the progress chip opens the card: title, "All done", the steps with their marks
  a_plan_open || return 1
  a_reads 15 "$(cw)/plan-float" 'All? ?done' || return 1
  # the finished steps are struck through, which garbles their OCR: a word of two steps stands for them
  a_reads 1 "$(cw)/plan-float" 'hoose|xplain' || return 1
  q plan.get "{\"node_id\":$(q node.list '{"project_id":1}' | jq '[.[]|select(.role=="assistant")]|last|.id')}" | jq -e 'length == 3 and all(.[]; .status == "completed")' >/dev/null ||
    { fail "plan.get does not hold three completed steps"; return 1; }
  row_msg="chip opened the card: All done, three steps, as plan.get holds them"
}
a_M42() { # Dismiss closes the card and leaves a "Progress · 3/3" line; the line brings it back
  a_plan_open || return 1
  a_reads 6 plan-dismiss 'Dismiss' || return 1
  click_on plan-dismiss && wait_gone plan-float || { fail "Dismiss did not close the card and its chip"; return 1; }
  a_reads 12 "$(cw)/plan-note" 'Progress.*3/3' || return 1 # the line stands where the plan was made, above the reply's text
  click_on "$(cw)/plan-note" 0.1 0.5
  live_shot rows/M42-line.png
  wait_rest plan-dismiss || { fail "the Progress line did not open the card"; return 1; }
  a_reads 6 "$(cw)/plan-float" 'All? ?done' || return 1
  row_msg="Dismiss closed the card, the Progress line opened it again"
}
# fan_hover: the pointer rests in the 28 px zone at the chat's left edge, which opens the fan of round buttons
fan_hover() { wait_still && hover_on "$(cw)" 0 0.5 -12 0 && wait_rest radial-fan/radial-views; }
# a_right_quiet: the pointer at the chat's right edge opens and draws nothing there
a_right_quiet() {
  local a b x y
  read -r x y < <(at "$(cw)" 1 0.5 8 -120)
  pointer_move 300 800; sleep 1; a=$(snap rr-a)
  hover_on "$(cw)" 1 0.5 12 0; sleep 1.5; b=$(snap rr-b)
  ! ui_box radial-fan/radial-views >/dev/null && [ "$(crop_ae "$a" "$b" "120x240+$x+$y")" -lt 25 ] || { fail "something drew right of the chat"; return 1; }
}
a_M45() { # the left edge radial: round buttons appear on rest and go when the pointer leaves; none on the right
  pointer_move 300 800; wait_gone radial-fan/radial-views || return 1
  local a b name px=
  a=$(snap rad-a)
  fan_hover || { fail "no buttons came at the left edge of the chat"; return 1; }
  sleep 0.5
  b=$(snap rad-b)
  mkdir -p "$live_out/rows"; cp "$b" "$live_out/rows/M45-fan.png"
  for name in radial-views radial-history; do
    px=$(crop_ae "$a" "$b" "$(a_box "radial-fan/$name")")
    [ "$px" -gt 12 ] || { fail "$name is there and draws nothing ($px px)"; return 1; }
  done
  pointer_move 300 800; wait_gone radial-fan/radial-views || { fail "the buttons stay when the pointer has left"; return 1; }
  a_right_quiet || return 1
  row_msg="the Views and the btw history button drew at the left edge on rest and went again (M49 clicks the second); nothing on the right"
}
a_M49() { # btw history empty text
  fan_hover && click_on radial-fan/radial-history || { fail "no btw history button at the chat's edge"; return 1; }
  a_reads 12 btw-panel 'No btw yet in this chat' || return 1
}
asides_n() { [ "$(q aside.list '{"project_id":1}' | jq length)" = "$1" ]; }
a_M47() { # B opens the btw panel; Enter asks; the answer streams and the chat gets no node
  keys -k Escape -s 500
  local n
  n=$(q node.list '{"project_id":1}' | jq length)
  keys -k Escape -s 300 B -s 800 why -k Return
  until_ok 20 asides_n 1 || { fail "no aside after B + why"; return 1; }
  until_ok 20 aside_done || { fail "the btw never finished: $(q aside.list '{"project_id":1}' | jq -c '.[0].status')"; return 1; }
  [ "$(q node.list '{"project_id":1}' | jq length)" = "$n" ] || { fail "the btw added a node to the chat"; return 1; }
  row_msg="B + why asked an aside; it finished; the chat's nodes did not change"
}
aside_done() { [ "$(q aside.list '{"project_id":1}' | jq -r '.[0].status')" = done ]; }

# a_card: a Write card is pending (a new prompt makes one when an earlier card timed out or was answered).
a_card() {
  a_hello || return 1
  [ "$(q events.subscribe '{"project_id":1}' | jq length)" = 1 ] && return 0
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no card after a new prompt"; return 1; }
}
a_M40() { # Stop marks the tool it cut short "not run" (the turn waits on its card; the daemon cancels it)
  a_card || return 1
  q turn.cancel "{\"node_id\":$(chat)}" >/dev/null
  until_ok 8 streaming_is0 || { fail "the turn did not stop"; return 1; }
  q node.list '{"project_id":1}' | jq -e '[.[] | select(.role=="assistant")] | last | .content.tools[0].permission.outcome == "cancelled"' >/dev/null || { fail "the tool is not marked cancelled in the daemon"; return 1; }
  a_reads 20 "$(ui_names '/tool-[0-9]+-[0-9]+-[0-9]+$' | tail -n 1)" 'not ?[IlrTt1]un' || return 1
  row_msg="after turn.cancel the unfinished Write row reads not run (the window's own stop gesture is the known M69 finding)"
}
a_M63() { # a model change says the next message re-reads the chat
  keys -M ctrl m -m ctrl -s 800 k -s 300 -k Return # the picker opens on the chat's model (Haiku, last in the list): k is the one above
  a_reads 15 "$(cw)/composer-box" 'cache|re-read' || return 1
}

# ---------------------------------------------------------------- group slow: one command that runs for 5 s
a_define slow "M28" "FAKE_CLAUDE_FIXTURE=@fx/slow.ndjson FAKE_CLAUDE_DELAY_MS=2500"
a_boot_slow() { first_chat; pointer_start; }
a_M28() { # a running tool row ticks: its seconds change between two captures
  prompt hello || return 1
  sleep 3.5
  local a b d
  a_wake; a=$(snap tick-a); sleep 1.6; a_wake; b=$(snap tick-b)
  d=$(crop_ae "$a" "$b" 740x60+450+240)
  [ "$(streaming_count)" -ge 1 ] || { fail "the turn ended before the second shot"; return 1; }
  [ "$d" -gt 4 ] || { fail "the running tool row did not change in 1.6 s ($d px)"; return 1; }
  row_msg="the running Bash row changed by $d px in 1.6 s (ticking seconds)"
}

# ---------------------------------------------------------------- group cmd: a card for a Bash command
a_define cmd "M36 M37" "FAKE_CLAUDE_FIXTURE=@fx/bashcard.ndjson"
a_boot_cmd() { first_chat; pointer_start; }
a_M36() { # r = deny and tell Claude why: Enter sends the text as the reason
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  a_ocr_want 10 760x120+440+290 'run' || return 1
  sleep 1
  keys r -s 800 "'too risky'" -k Return
  until_ok 10 pending_is 0 || { fail "the card was still pending after r, text, Enter"; return 1; }
  sleep 1
  grep -q 'too risky' "$FAKE_CLAUDE_LOG" || { fail "claude never received the reason: $(grep -c . "$FAKE_CLAUDE_LOG") log lines"; return 1; }
  grep -q '"behavior":"deny"' "$FAKE_CLAUDE_LOG" || { fail "claude did not receive a deny"; return 1; }
  row_msg="r, 'too risky', Enter: claude got a deny carrying the reason"
}
a_M37() { # after the decision the row says "denied with a reply" and your words
  turn_done
  a_ocr_want 15 760x160+440+250 'reply|risky' || return 1
}

# ---------------------------------------------------------------- group ask: a question card
a_define ask "M38" "FAKE_CLAUDE_FIXTURE=@repo/ask.ndjson"
a_boot_ask() { first_chat; pointer_start; }
a_M38() { # 1-9 answers; the card becomes "You chose: X"
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no question card"; return 1; }
  q events.subscribe '{"project_id":1}' | jq -e '.[0].tool_name == "AskUserQuestion"' >/dev/null || { fail "the card is not the question"; return 1; }
  a_ocr_want 10 760x200+440+250 'red or blue' || return 1
  keys 2
  until_ok 10 pending_is 0 || { fail "the question was still pending after 2"; return 1; }
  a_ocr_want 15 760x240+440+230 'chose|Blue' || return 1
}

# ---------------------------------------------------------------- group apierr: a failed turn
a_define apierr "M39" "FAKE_CLAUDE_FIXTURE=@repo/api_error.ndjson"
a_boot_apierr() { first_chat; pointer_start; }
a_M39() { # a failed turn is a quiet row with its reason and Retry
  prompt hello || return 1
  until_ok 15 streaming_is0
  a_ocr_want 15 760x160+440+230 'Failed|issue|Retry' || return 1
  a_ocr_has 760x160+440+230 'Retry' || { fail "no Retry on the failed row: $OCR_TEXT"; return 1; }
}

# ---------------------------------------------------------------- group bigdiff: a Write of 20 lines behind a card
a_define bigdiff "M35" "FAKE_CLAUDE_FIXTURE=@fx/bigdiff.ndjson"
a_boot_bigdiff() { first_chat; pointer_start; }
a_M35() { # the card shows the first 9 lines of the diff, then "... N more lines"
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  a_wake; live_shot rows/M35-card.png
  local card
  wait_for perm-card/perm-file-0 && card=$(a_box perm-card/perm-file-0) || { fail "the card shows no diff"; return 1; }
  OCR_LEVEL=0%,60% a_ocr_want 15 "$card" '11 more line' || return 1
  OCR_LEVEL=0%,60% a_ocr_has "$card" 'line 9 of' || { fail "the card does not show its ninth line: $OCR_TEXT"; return 1; }
  grep -qi 'line 10 of' <<<"$OCR_TEXT" && { fail "the card shows a tenth line: $OCR_TEXT"; return 1; }
  row_msg="20-line Write: the card ends in \"... more lines\" and holds no tenth line"
}

# ---------------------------------------------------------------- group agents: a subagent strip
a_define agents "M43 M44" "FAKE_CLAUDE_FIXTURE=@repo/subagent.ndjson FAKE_CLAUDE_RESUMED_FIXTURE=@repo/subagent.ndjson"
a_boot_agents() { first_chat; pointer_start; }
agents_done() { q agent.list "{\"node_id\":$(chat)}" | jq -e 'length == 1 and .[0].status == "done"' >/dev/null; }
a_M43() { # one finished agent: the chip in the chat's head counts it
  [ "$(user_count)" = 0 ] && { prompt agents || return 1; }
  until_ok 40 agents_done || { fail "no finished agent: $(q agent.list "{\"node_id\":$(chat)}")"; return 1; }
  a_settle 30
  wait_for "agents-chip-$(chat)" || { fail "no chip in the chat's head"; return 1; }
  a_ocr_want 15 "$(a_crop "agents-chip-$(chat)")" '1 done' || return 1
  row_msg="the chip reads \"1 done\""
}
# a_crop <name>: WxH+X+Y of what shows of it, for a_ocr.
a_crop() { ui_box "$1" | awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }'; }
a_agent_win() { ui_jq -r '.windows[] | select(.kind == "Agent") | .mark'; }
a_no_agent_win() { [ -z "$(a_agent_win)" ]; }
a_an_agent_win() { [ -n "$(a_agent_win)" ]; }
a_M44() { # the chip opens the list, its row the agent's window (read only); Esc closes the list, x the window
  [ "$(user_count)" = 0 ] && { prompt agents || return 1; until_ok 40 agents_done || return 1; }
  until_ok 20 streaming_is0
  a_settle 20
  local before after aw
  before=$(snap agents-before)
  click_on "agents-chip-$(chat)" && wait_for side-row-0 || { fail "the chip did not open the list"; return 1; }
  click_on side-row-0
  until_ok 8 a_an_agent_win || { fail "the row did not open the agent's window"; return 1; }
  wait_still
  aw=$(a_agent_win)
  a_ocr_want 15 "$(a_crop "$aw")" 'create one task' || return 1
  grep -qi "agent is finished" <<<"$OCR_TEXT" || { fail "the text box is not off; the window reads: ${OCR_TEXT//$'\n'/ }"; return 1; }
  keys -k Escape -s 300
  wait_gone side-panel || { fail "Esc did not close the list"; return 1; }
  click_on "$aw/win-close-frame-${aw#win-}"
  until_ok 8 a_no_agent_win || { fail "x did not close the agent's window"; return 1; }
  a_settle 20
  after=$(snap agents-after)
  [ "$(crop_ae "$before" "$after" 1100x700+300+110)" -le 300 ] || { fail "the canvas did not come back ($(crop_ae "$before" "$after" 1100x700+300+110) px differ)"; return 1; }
  row_msg="the list and the agent's window opened with its conversation, and closed again; the canvas is as before"
}

# ---------------------------------------------------------------- hover rows
# The hover rows are painted a moment after the pointer arrives and only in part under the headless sway; a hover
# drew 6-22 px of them and the presses on their buttons did not land in 3 of 3 runs, so a pass or a fail from them
# would say nothing about the app. (rows.sh already records M14 and M17 as NOT-AUTOMATED for the same reason.)
a_na M24 "step written and run three times: the reply's hover row drew 6 px (the row is painted a moment after the pointer and only partly under the headless sway), so a pass or a fail would say nothing about the app"
a_na M25 "depends on M24's hover row: the hide button press did not land in 3 of 3 runs (the row was not drawn when the press came)"

views_have() { q view.list '{"project_id":1}' | jq -e --arg t "$1" 'any(.[]; tostring | contains($t))' >/dev/null; }
# a_rename_card <new name> <title>: double click on the title of that card in the Views window, type, Enter.
a_rename_card() {
  local card
  card=$(a_card_win "$2")
  dblclick_on "$card/win-title" || return 1
  sleep 1
  keys -M ctrl a -m ctrl -s 200 "'$1'" -s 200 -k Return
  until_ok 8 views_have "$1" || { fail "no View holds the new name $1: $(view_kinds)"; return 1; }
}

a_M3() { # a stopped turn leaves its own "stopped" row with the turn's time in the thread
  a_reads 15 "$(cw)" 'stopped.{1,4}[0-9lI]+ ?s' || return 1 # the tab says "stopped" without a time
  row_msg="the thread shows the stopped turn's own row (\"stopped\" with its time)"
}
# a_tag_fill: the fill colour of the composer's mode tag square (N / I / R), read from a fresh capture.
a_tag_fill() {
  a_wake
  capture "$live_work/tag.png" || return 1
  # the tag's square ends 8 screen px (at 90 %) left of the `+`; a spot inside its right edge, off the letter
  local xy
  xy=$(at "$(cw)/composer-attach" 0 0.5) || return 1
  magick "$live_work/tag.png" -crop "1x1+$((${xy% *} - 11))+${xy#* }" -depth 8 -format '%[hex:u.p{0,0}]' info: | cut -c1-6 | tr 'A-F' 'a-f'
}
a_M57() { # the composer's tag is N in the normal mode, I after i (typing), R while a request waits for an answer
  a_hello || return 1
  keys y; until_ok 10 pending_is 0; turn_done || return 1
  local n i r n2
  n=$(a_tag_fill)
  keys i -s 600; i=$(a_tag_fill)
  keys -k Escape -s 600; n2=$(a_tag_fill)
  prompt hello || return 1
  until_ok 15 pending_is 1 || { fail "no card for the request state"; return 1; }
  sleep 1; r=$(a_tag_fill) || r=$(a_tag_fill)
  keys y; until_ok 10 pending_is 0
  [ -n "$n$i$r$n2" ] && [ -n "$n" ] && [ -n "$i" ] && [ -n "$r" ] || { fail "a tag colour could not be read (n=$n i=$i r=$r)"; return 1; }
  [ "$n" != "$i" ] || { fail "the tag fill is $n in both normal and insert mode"; return 1; }
  [ "$n" = "$n2" ] || { fail "the tag did not go back to its normal fill after Esc ($n then $n2)"; return 1; }
  [ "$r" != "$n" ] && [ "$r" != "$i" ] || { fail "the request state fill $r is the same as normal $n or insert $i"; return 1; }
  row_msg="tag fill: normal $n, insert (after i) $i, request (card waiting) $r; Esc back to $n2"
}
a_M46() { # no radial on the right of the chat
  a_right_quiet
}
# a_click_text "<words>": clicks the first place on screen where those words read (tesseract's word boxes).
# a_text_xy "<words>": sets A_XY to the middle of the first word of that phrase as tesseract reads it on a fresh capture.
a_text_xy() {
  local png=$live_work/ct.png
  a_wake
  capture "$png" || return 1
  magick "$png" -colorspace Gray -level 0%,60% -negate -resize 200% "$live_work/ct-c.png" || return 1
  tesseract "$live_work/ct-c.png" "$live_work/ct" --psm 11 tsv >/dev/null 2>&1 || return 1
  A_XY=$(python3 -I - "$live_work/ct.tsv" "$1" <<'PY'
import csv, sys
rows = [r for r in csv.DictReader(open(sys.argv[1]), delimiter="\t", quoting=csv.QUOTE_NONE) if r["text"].strip()]
want = sys.argv[2].split()
for i in range(len(rows) - len(want) + 1):
    if all(rows[i + k]["text"].strip().lower().strip(".,") == w.lower() for k, w in enumerate(want)):
        r = rows[i]
        print(int(r["left"]) // 2 + int(r["width"]) // 4, int(r["top"]) // 2 + int(r["height"]) // 4)
        break
PY
  )
  [ -n "$A_XY" ]
}
a_click_text() { a_text_xy "$1" || return 1; pc ${A_XY% *} ${A_XY#* } 1; }
