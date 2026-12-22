# Part tiles: a section of four tiles (the chat, two branches, the Views window): closed and opened again, then arranged
# by its gutters, a tile's head and its title, and a branch docked; each saved, each undone.
seed_tiles() { # branch0, a btw of chat0 turned into a branch (aside_branch), and one View
  seed_branch || return
  local aside
  aside=$(q aside.ask "{\"node_id\":$reply0,\"prompt\":\"why\"}" | jq .id)
  aside_done() { q aside.list '{"project_id":1}' | jq -e '.[0].status == "done"' >/dev/null; }
  wait_ok 15 aside_done || return
  aside_branch=$(q aside.branch "{\"aside_id\":$aside}" | jq -e .branch_node_id) || return
  q view.create "{\"project_id\":1,\"node_id\":$reply0,\"item\":{\"kind\":\"note\",\"title\":\"A note\",\"text\":\"one\"}}" | jq -e .id >/dev/null
}
live_start seed_tiles
open_canvas || fail "the canvas did not open from the Hub"
w0=win-$chat0 w1=win-$branch0 w2=win-$aside_branch
section=chat-section-$chat0
views=$section/views-win-$chat0-1
for w in "$w0" "$w1" "$w2" "$views"; do wait_for "$w" || fail "the section does not show its four tiles"; done

q chat.canvas "{\"node_id\":$chat0,\"off_canvas\":true}" | jq -e '.content.off_canvas == true' >/dev/null ||
  fail "chat.canvas did not close the chat"
wait_gone "$w0" || fail "close: the chat is still drawn"
wait_ui '.windows | length == 1 and .[0].title == "New chat"' || fail "close: the New chat window did not take its place"
wait_still
shot closed                                        # the chat left the canvas: the "New chat" window, fitted
# A chat that comes back keeps a held zoom of 70 % or more (C8, UX page `camFit(r, true)`), and closing the only chat
# fitted the "New chat" window at 83 %: the bar's `-` takes the camera under 70 % first, one step per click, so the
# reopened section is fitted whole.
zoom_is() { jq -en --argjson z "$(drawn_zoom)" "$1" >/dev/null; }
zoom_is '$z >= 0.7' || fail "close: the New chat window was not fitted at 70 % or more: $(drawn_zoom)"
for _ in 1 2 3; do                                 # 83 % to 80, 70 and 60 %
  was_zoom=$(drawn_zoom)
  click_on bar-ZoomOut
  wait_ui ".zoom < $was_zoom - 0.01 and (.moving | not)" || fail "close: the bar's - did not zoom out from $was_zoom"
done
zoom_is '$z < 0.65' || fail "close: the bar's - did not take the camera under 70 %: $(drawn_zoom)"
park
q chat.canvas "{\"node_id\":$chat0,\"off_canvas\":false}" >/dev/null
nodes_ok "[.[] | select(.id == $chat0)][0].content.off_canvas | not" || fail "chat did not reopen"
wait_for "$views" || fail "reopen: the section is not drawn with its Views window"
wait_still
# Fitted: the whole section stands inside the canvas (right of the rail, under the crumb, over the bar) and fills most
# of its width or height.
section_fits() {
  ui_is --argjson bar "$(at bar-ZoomOut 0 0 | jq -Rc 'split(" ") | map(tonumber)')" --arg s "$section" '
    ([.marks[] | select(.name == $s)][0]) as $b
      | $b.x > 64 and $b.x + $b.w < .size[0] - 10 and $b.y > 40 and $b.y + $b.h < $bar[1]
        and ($b.w > 0.8 * .size[0] or $b.h > 0.7 * .size[1])'
}
section_fits || fail "reopen: the camera did not fit the reopened section: $(ui_box "$section") at zoom $(drawn_zoom)"
shot reopened                                      # back in its row with its branches

section_until() { until_ok $patience "$@"; }
leaves() { section_now | jq -c '[.tree | .. | .leaf? // empty]'; }
leaves_are() { [ "$(leaves)" = "$1" ]; }
inner_share() { section_now | jq '.tree.split.a.split.share'; }
share_is() { jq -en --argjson s "$(inner_share)" "$1" >/dev/null; }

# Gutter between the two branch tiles (C23 `gutV`): each drag saves the section with the new split; the first one
# saves the row as it stands. The split is a share of the pair's room, so the pointer's move is checked by symmetry:
# 60 px right widens "second", 60 px back narrows it by the same share, 60 px right again is the first share again;
# `u` takes the drags back one by one, exactly.
tile_row="[{\"branch\":$branch0},{\"branch\":$aside_branch},{\"views\":1}]"
gutter=$section/gutter-1
gutter_by() { # gutter_by <DX> [shot]: drag it DX px; it must be drawn that much further
  local x0
  wait_rest "$gutter" && x0=$(left_of "$gutter") && hold "$gutter" 0.5 0.2 && hold_to "$1,0" || return
  if [ -n "${2:-}" ]; then sleep 0.3; shot "$2"; fi
  pointer_up && park || return
  until_ok $patience drawn_at "$gutter" $((x0 + $1)) || fail "gutter: dragged $1 px, but it went from $x0 to $(left_of "$gutter")"
  wait_still
}
left_of() { at "$1" 0 0 | cut -d' ' -f1; }
drawn_at() { # drawn_at <name> <x>: its left edge is there, to 2 px
  local x
  x=$(left_of "$1") && [ $((x - $2)) -ge -2 ] && [ $((x - $2)) -le 2 ]
}
gutter_x=$(left_of "$gutter")
gutter_by 60 gutter-held
section_until leaves_are "$tile_row" || fail "gutter: dragging right did not save the four tiles in a row: $(section_now)"
share_wide=$(inner_share) section_1=$(section_now)
shot gutter-wide                                   # "second" wider, the btw's branch narrower
gutter_by -60
narrower() { share_is "$share_wide - \$s > 0.04 and $share_wide - \$s < 0.15"; }
section_until narrower || fail "gutter: dragging 60 px back did not narrow \"second\" (share was $share_wide, now $(inner_share))"
section_2=$(section_now)
gutter_by 60
wide_again() { share_is "($share_wide - \$s | fabs) < 0.005"; }
section_until wide_again || fail "gutter: dragging 60 px right again did not bring back the share $share_wide (now $(inner_share))"
undo_until section_is "$section_2" || fail "gutter undo: u did not take the third drag back; was $section_2, now $(section_now)"
undo_until section_is "$section_1" || fail "gutter undo: a second u did not take the second drag back; was $section_1, now $(section_now)"
until_ok $patience drawn_at "$gutter" $((gutter_x + 60)) || fail "gutter undo: it is not drawn where the first drag left it"
wait_still

# A branch tile by its head to another side of a tile (C34, `tMove`): the btw's branch dropped on the left edge of
# "second" takes the place left of it; one canvas.set, one undo step.
hold "$w2/win-head-frame-$aside_branch" 0.6 0.5
hold_to "$w1" 0.6 0.4
hold_to "$w1" 0.05 0.5
box_at_left_of "$w1" || fail "tile drag: no box shows where the tile would land: $(ui_box landing-box)"
shot tile-held                                     # the tile dims in place, a see-through box where it would land
pointer_up
park
section_until leaves_are "[{\"branch\":$aside_branch},{\"branch\":$branch0},{\"views\":1}]" ||
  fail "tile drag: the btw's branch was not saved left of \"second\": $(section_now)"
until_ok $patience is_left_of "$w2" "$w1" || fail "tile drag: the btw's branch is not drawn left of \"second\""
wait_still
shot tile-dropped
undo_until section_is "$section_1" || fail "tile drag undo: u did not put the tiles back; was $section_1, now $(section_now)"
until_ok $patience is_left_of "$w1" "$w2" || fail "tile drag undo: the tiles are not drawn as before"
wait_still

# The whole section by its title (C21): the saved x / y move by the pointer's move over the zoom, one undo step.
section_x=$(left_of "$section")
hold "$section/section-title"
hold_to 50,50
hold_to 50,50
sleep 0.3
shot section-held                                  # the whole section follows the held title
pointer_up
park
section_dragged() { # by (100, 100) px over the drawn zoom, nothing else changed
  section_now | jq -e --argjson from "$section_1" --argjson z "$(drawn_zoom)" \
    '((.x - $from.x) * $z - 100 | fabs) <= 1 and ((.y - $from.y) * $z - 100 | fabs) <= 1
      and .w == $from.w and .h == $from.h and .tree == $from.tree' >/dev/null
}
section_until section_dragged ||
  fail "section drag: the section did not move by (+100, +100) px at the zoom; was $section_1, now $(section_now)"
wait_still
shot section-dropped
undo_until section_is "$section_1" || fail "section drag undo: u did not put the section back; was $section_1, now $(section_now)"
until_ok $patience drawn_at "$section" "$section_x" || fail "section drag undo: the section is not drawn where it was"
wait_still

# Dock (M52): the `-` of the branch "second" folds it onto its message's version switcher (`branch.dock`, the head's
# `content.docked`) instead of closing it, and `u` opens it as a tile again.
docked_is() { nodes_ok ".[] | select(.id == $branch0) | (.content.docked // false) == $1"; }
click_on "$w1/win-min-frame-$branch0"
until_ok $patience docked_is true || fail "dock: the branch's - did not dock it onto its message"
wait_gone "$w1" || fail "dock: the docked branch is still a tile"
park
wait_still
shot docked                                        # the branch is not a tile any more; its message carries the switcher
undo_until docked_is false || fail "dock undo: u did not open the docked branch as a tile again"
wait_for "$w1" || fail "dock undo: the branch is not drawn as a tile"
section_is "$section_1" || fail "dock: docking and undoing changed the saved section; was $section_1, now $(section_now)"
wait_still
shot undocked
