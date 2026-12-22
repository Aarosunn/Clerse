# Part push: a second chat's section is dropped onto the first's (C10, `canvas::relax`: overlap push with mover
# precedence), and a chat goes to full screen and back.
live_start seed_chat "$p_hello"
open_canvas || fail "the canvas did not open from the Hub"
w0=win-$chat0
drag_to "chat-section-$chat0/section-title" 0,30   # the first arrangement: chat 1's section is saved
one_saved() { [ "$(sections_now | jq length)" = 1 ]; }
until_ok $patience one_saved || fail "push: dragging chat 1's section did not save it"
park

# A second root chat is made over the socket (the rail's Add drawer makes the same call); the crumb's chat switcher
# selects it and the camera follows. Chat 2's section is dragged by its title onto chat 1's window:
# - chat 2 (the mover) is saved where it was dropped, exactly the pointer's move from its row start;
# - chat 1's section is pushed clear: the saved boxes do not overlap and chat 1's moved;
# - it is one undo step "move section": one `u` puts both back (chat 1 as it was, chat 2 where it stood below it).
chat2=$(q branch.create '{"project_id":1}' | jq .id)
w2=win-$chat2
until_ok $patience root_count_is 2 || fail "push: branch.create did not create a second root chat"
wait_ui "any(.windows[]; .id == $chat2)" || fail "push: the app does not know the second chat"
wait_still
click_on crumb-title
wait_for chat-switcher || fail "push: the crumb's title opened no chat switcher"
until_ok $patience reads chat-switcher/switcher-row-1 "New" || fail "push: the switcher's second row is not the New chat"
click_on chat-switcher/switcher-row-1
wait_ui "any(.windows[]; .id == $chat2 and .selected)" || fail "push: the chat switcher did not select chat 2"
# The camera follows to chat 2, which stood below the screen's end.
wait_ui "(.moving | not) and any(.marks[]; (.path | endswith(\"$w2/composer-box/composer-send\")) and .h > 0)" ||
  fail "push: the camera did not follow to chat 2"
wait_still
# Both sections whole on the screen, clear of the crumb (it takes the pointer's moves from a drag that goes under it).
both_seen() { [ "$(at "chat-section-$chat0" 0 0 | cut -d' ' -f2)" -gt 60 ]; }
for _ in 1 2 3 4 5 6; do
  both_seen 2>/dev/null && break
  was_zoom=$(drawn_zoom)
  click_on bar-ZoomOut
  wait_ui ".zoom < $was_zoom - 0.01 and (.moving | not)" || fail "push: the bar's - did not zoom out from $was_zoom"
done
both_seen || fail "push: zoomed out, chat 1's section is still not whole on the screen"
wait_still
shot push-before                                   # chat 2's section below chat 1's
push_from=$(sections_now)
[ "$(jq length <<<"$push_from")" = 1 ] || fail "push: only chat 1's section should be saved before the drop: $push_from"
hold "chat-section-$chat2/section-title"
from_x=$pointer_x
hold_to "$w0" 0.4 0.5
hold_to "$w0" 0.5 0.3
moved_x=$((pointer_x - from_x))
sleep 0.3
shot push-held                                     # chat 2 follows the held title over chat 1's section
pointer_up
park
disjoint_after_push() {
  canvas_now | jq -e --argjson c "$chat2" --argjson from "$push_from" '
    ([.sections[] | select(.root == $c)][0]) as $m
    | ([.sections[] | select(.root != $c)][0]) as $o
    | $m != null and $o != null and $o != $from[0]
      and ($m.x + $m.w <= $o.x or $o.x + $o.w <= $m.x or $m.y + $m.h <= $o.y or $o.y + $o.h <= $m.y)' >/dev/null
}
until_ok $patience disjoint_after_push ||
  fail "push: dropping chat 2 onto chat 1 did not save chat 2 and push chat 1 clear; was $push_from, now $(sections_now)"
canvas_now | jq -e --argjson c "$chat2" --argjson x "$(jq '.[0].x' <<<"$push_from")" --argjson z "$(drawn_zoom)" --argjson dx "$moved_x" \
  '[.sections[] | select(.root == $c)][0].x | (. - ($x + $dx / $z) | fabs) <= 1' >/dev/null ||
  fail "push: chat 2 is not $moved_x px right of its row start where it was dropped: $(sections_now)"
wait_still
shot push-after                                    # chat 2 stayed where dropped, chat 1's section pushed clear
pushed_back() { # chat 1's box exactly as it was, chat 2's where it stood below it (saved from here on)
  canvas_now | jq -e --argjson c "$chat2" --argjson from "$push_from" '
    ([.sections[] | select(.root == $c)][0]) as $m
    | [.sections[] | select(.root != $c)] == $from
      and $m != null and $m.x == $from[0].x and $m.y >= $from[0].y + $from[0].h' >/dev/null
}
undo_until pushed_back || fail "push undo: u did not put chat 1 back and chat 2 below it; was $push_from, now $(sections_now)"

# Full screen (C12): chat 2's arrows fill the canvas with it (between the crumb and the bar) and the expanded window's
# arrows put it back. UI-only: no `canvas.set`, so the saved sections stay as they are, and once the camera's glide back
# has landed everything on the canvas is where it was and chat 2 looks as before (the pointer rests on the same spot
# for both captures).
wait_ui "any(.windows[]; .id == $chat2 and .selected)" || fail "expand: chat 2 is not selected before the click"
arrows=$w2/win-max-frame-$chat2
in_a_row() { [ "$(at "$w0" 0 0 | cut -d' ' -f1)" = "$(at "$w2" 0 0 | cut -d' ' -f1)" ]; }
until_ok $patience in_a_row || fail "push undo: chat 2 is not drawn below chat 1"
wait_still
push_done=$(sections_now)
marks_now() { # every named thing of the sections and windows, but the floating scrollbars: they fade with time
  ui_jq -c '[.marks[] | select((.path | test("^(chat-section|win)-")) and (.name | startswith("cwsb-") | not)) | [.path, .x, .y, .w, .h]]'
}
hover_on "$w2" 0.5 0.6
sleep 0.5
capture "$live_work/exp-before.png"
marks_before=$(marks_now) box=$(ui_box "$w2") controls=$(ui_box "$w2/win-mode-frame-$chat2")
click_on "$arrows"
wait_ui "any(.windows[]; .id == $chat2 and .expanded)" || fail "expand: chat 2's arrows did not expand it"
wait_still
shot expanded                                      # chat 2 full screen; nothing else
ui_is '[.marks[] | select(.name | test("^(chat-section-|win-[0-9]+$)")) | .name] == ["'"$w2"'"]' ||
  fail "expand: something else than chat 2 is drawn: $(ui_names '^(chat-section|win)-[0-9]+$')"
awk -v z="$(drawn_zoom)" 'NR == 1 { exit !($3 > 1200 && $4 > 800) }' <<<"$(ui_box "$w2")" ||
  fail "expand: chat 2 does not fill the canvas: $(ui_box "$w2")"
click_on "$arrows"                                 # the expanded window's own arrows
wait_ui 'all(.windows[]; .expanded | not)' || fail "expand: the expanded window's arrows did not put it back"
wait_still
hover_on "$w2" 0.5 0.6
marks_back() { [ "$(marks_now)" = "$marks_before" ]; }
until_ok $patience marks_back || fail "expand: the windows are not where they were (< before, > now):
$(diff <(jq -c '.[]' <<<"$marks_before") <(marks_now | jq -c '.[]'))"
# Chat 2's box as pixels, with what changes by itself painted over: the head's buttons (hover), the composer's status
# line (it names the last action) and the empty chat's mark in the middle (its eye looks around).
masked_sum() {
  magick "$1" -crop "$(awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }' <<<"$box")" +repage -fill black \
    -draw "$(awk -v c="$controls" '{ split(c, m, " "); printf "rectangle %d,0 %d,%d ", m[1] - $1 - 4, $3, m[2] + m[4] - $2 + 6
        printf "rectangle 0,%d %d,%d ", $4 * 0.76, $3, $4 * 0.82
        printf "rectangle %d,%d %d,%d", $3 * 0.35, $4 * 0.2, $3 * 0.65, $4 * 0.45 }' <<<"$box")" -format '%#' info:
}
looks_as_before() {
  capture "$live_work/exp-back.png"
  [ "$(masked_sum "$live_work/exp-back.png")" = "$(masked_sum "$live_work/exp-before.png")" ]
}
until_ok $patience looks_as_before || {
  cp "$live_work/exp-before.png" "$live_work/exp-back.png" "$live_out/"
  fail "expand: chat 2 does not look as it did before (captures kept in $live_out)"
}
until_ok $patience sections_are "$push_done" ||
  fail "expand: the layout changed (a click sent canvas.set?); was $push_done, now $(sections_now)"
