# Part views: a tool row's View opens in the section's Views window, which is dragged by its tab to another place.
live_start seed_branch
open_canvas || fail "the canvas did not open from the Hub"
w1=win-$branch0
click_on "$w1/composer-box/note-field"             # the branch is the window the keys go to
wait_ui "any(.windows[]; .id == $branch0 and .selected)" || fail "a press in the branch's composer did not select it"
drag_to "chat-section-$chat0/gutter-0" -100,0      # the first arrangement: from here on the section is saved
arranged() { [ "$(section_now)" != null ]; }
until_ok $patience arranged || fail "gutter drag: the section was not saved"
wait_still

keys -k Escape -s 300 o                            # the cursor's reply: its Write row opens a View
until_ok $patience views_are 1 || fail "o: no View from the tool row; views: $(q view.list '{"project_id":1}')"
view_id=$(q view.list '{"project_id":1}' | jq '.[0].id')
views=chat-section-$chat0/views-win-$chat0-1
card=win-$(((1 << 60) | view_id))                  # a View card's window (state::chats `attachment id`)
# The View is the section's Views window, a new tile, and the camera glides to fit the wider section.
wait_for "$views" || fail "o: the section's Views window is not drawn"
wait_for "$card" || fail "o: the View's card is not drawn in the Views window"
wait_still
shot view
section_before=$(section_now)

# Drag the Views window by its tab (one card in it): held with the pointer past the slop, dropped on the left edge of
# the branch tile, it takes the place left of the branch. The drop is one canvas.set (one undo step): the section's
# tree is a row of the Views window and the branch, the Views window holds the View. `u` puts the section back.
views_left_of_branch() {
  section_now | jq -e --argjson b "$branch0" --argjson v "$view_id" \
    '. != null and .tree.split.dir == "row" and .tree.split.a == {"leaf": {"views": 1}} and .tree.split.b == {"leaf": {"branch": $b}}
      and .windows[0].tree == {"leaf": $v}' >/dev/null
}
hold "$views/views-win-label"
hold_to "$w1" 0.5 0.3
hold_to "$w1" 0.05 0.5
box_at_left_of "$w1" || fail "views drag: no box shows where the Views window would land: $(ui_box landing-box)"
shot view-held                                     # the Views window dims in place, a see-through box where it would land
pointer_up
park
until_ok $patience views_left_of_branch || fail "views drag: the Views window was not saved left of the branch: $(section_now)"
until_ok $patience is_left_of "$views" "$w1" || fail "views drag: the Views window is not drawn left of the branch"
wait_still
shot view-dropped                                  # the Views window between the chat and the branch
undo_until section_is "$section_before" ||
  fail "views drag undo: u did not put the section back; was $section_before, now $(section_now)"
until_ok $patience is_left_of "$w1" "$views" || fail "views drag undo: the Views window is not drawn right of the branch"
