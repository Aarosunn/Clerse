# Part push: a chat dragged by its title over another follows the hand and glides back, and nothing is stored
# (docs/spec/CANVAS.md, "Open, the owner decides later"); and a chat goes to full screen and back.
live_start seed_chat "$p_hello"
open_canvas || fail "the canvas did not open from the Hub"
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
wait_ui "(.moving | not) and any(.marks[]; (.path | endswith(\"$w2/composer-box/composer-send\")) and .h > 0)" ||
  fail "push: the camera did not follow to chat 2"
wait_still
section1=chat-section-$chat0 section2=chat-section-$chat2
is_whole() {
  ui_is --arg s "$1" --argjson bar "$(ui_box bar-ZoomOut | jq -Rc 'split(" ") | map(tonumber)')" '
    [.marks[] | select(.name == $s)][0] | .bounds == [.x, .y, .w, .h] and .y > 60 and .y + .h < $bar[1]'
}
both_seen() { is_whole "$section1" && is_whole "$section2"; }
for _ in 1 2 3 4 5 6 7; do
  both_seen 2>/dev/null && break
  was_zoom=$(drawn_zoom)
  click_on bar-ZoomOut
  wait_ui ".zoom < $was_zoom - 0.01 and (.moving | not)" || fail "push: the bar's - did not zoom out from $was_zoom"
done
both_seen || { pointer_move 300 500; pointer_wheel -15 4; wait_still; }
both_seen || fail "push: zoomed out and scrolled up, the two chats are still not whole on the screen: $(ui_box "$section1"), $(ui_box "$section2")"
wait_still
shot push-before
stored=$(sections_now)
read -r x1 y1 < <(at "$section1" 0 0)
read -r x2 y2 < <(at "$section2" 0 0)
hold "$section2/section-title"
from_x=$pointer_x from_y=$pointer_y
hold_to "$section1" 0.4 0.5
hold_to "$section1" 0.5 0.3
moved_x=$((pointer_x - from_x)) moved_y=$((pointer_y - from_y))
[ $((moved_x * moved_x + moved_y * moved_y)) -gt 10000 ] || fail "push: the two chats are too close for a drag: $moved_x, $moved_y"
until_ok $patience drawn_at "$section2" $((x2 + moved_x)) $((y2 + moved_y)) ||
  fail "push: held, chat 2 is not ($moved_x, $moved_y) px from its place $x2 $y2: $(ui_box "$section2")"
drawn_at "$section1" "$x1" "$y1" || fail "push: chat 1 gave way to the held chat; it was at $x1 $y1, now $(ui_box "$section1")"
shot push-held
pointer_up
park
until_ok $patience drawn_at "$section2" "$x2" "$y2" || fail "push: let go, chat 2 did not come back to $x2 $y2: $(ui_box "$section2")"
wait_still
shot push-after
drawn_at "$section2" "$x2" "$y2" || fail "push: chat 2 did not stay at its place $x2 $y2: $(ui_box "$section2")"
drawn_at "$section1" "$x1" "$y1" || fail "push: the drag moved chat 1 from $x1 $y1 to $(ui_box "$section1")"
sections_are "$stored" || fail "push: the drag was stored; was $stored, now $(sections_now)"

wait_ui "any(.windows[]; .id == $chat2 and .selected)" || fail "expand: chat 2 is not selected before the click"
arrows=$w2/win-max-frame-$chat2
marks_now() {
  ui_jq -c '[.marks[] | select((.path | test("^(chat-section|win)-")) and (.name | startswith("cwsb-") | not)) | [.path, .x, .y, .w, .h]]'
}
hover_on "$w2" 0.5 0.6
sleep 0.5
capture "$live_work/exp-before.png"
marks_before=$(marks_now) box=$(ui_box "$w2") controls=$(ui_box "$w2/win-mode-frame-$chat2")
click_on "$arrows"
wait_ui "any(.windows[]; .id == $chat2 and .expanded)" || fail "expand: chat 2's arrows did not expand it"
wait_still
shot expanded
ui_is '[.marks[] | select(.name | test("^(chat-section-|win-[0-9]+$)")) | .name] == ["'"$w2"'"]' ||
  fail "expand: something else than chat 2 is drawn: $(ui_names '^(chat-section|win)-[0-9]+$')"
awk -v z="$(drawn_zoom)" 'NR == 1 { exit !($3 > 1200 && $4 > 800) }' <<<"$(ui_box "$w2")" ||
  fail "expand: chat 2 does not fill the canvas: $(ui_box "$w2")"
click_on "$arrows"
wait_ui 'all(.windows[]; .expanded | not)' || fail "expand: the expanded window's arrows did not put it back"
wait_still
hover_on "$w2" 0.5 0.6
marks_back() { [ "$(marks_now)" = "$marks_before" ]; }
until_ok $patience marks_back || fail "expand: the windows are not where they were (< before, > now):
$(diff <(jq -c '.[]' <<<"$marks_before") <(marks_now | jq -c '.[]'))"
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
until_ok $patience sections_are "$stored" ||
  fail "expand: the layout changed (a click sent canvas.set?); was $stored, now $(sections_now)"
