# Part chat: a project and its first chat made in the window, its card, mode and commands, a branch of it, and a daemon
# that is killed and started again.
live_start
live_add_project || fail "project was not added"
wait_ui '.view == "Canvas" and (.windows | length == 1)' 10 || fail "project: the app did not draw the New chat window"
send "$p_hello"                                    # the first prompt, in the "New chat" window
first_asked() { nodes_ok 'any(.[]; .role == "assistant")' && asked "$p_hello" >/dev/null; }
wait_ok 10 first_asked || fail "first prompt: no user node \"$p_hello\" with a reply"
wait_ok 15 pending_is 1 || fail "no pending permission request after the first prompt"
chat0=$(root_id)
w0=win-$chat0
wait_for "$w0/perm-card" || fail "the permission card is not drawn"
wait_still
shot card                                          # the Write request waits on the permission card
live_answer_card y "$w0"                            # allow once
wait_ok 10 pending_is 0 || fail "request still pending after y"
wait_gone "$w0/perm-card" || fail "the card is still drawn after y"
[ -n "$real" ] || [ "$(allows)" = 1 ] || fail "claude did not receive an allow (allows: $(allows))"
wait_ok 15 streaming_is0 || fail "the first turn did not end"
# Real claude: the allowed Write really ran.
[ -z "$real" ] || [ "$(tr -d '\n ' <"$live_work/project/note.txt" 2>/dev/null)" = hello ] ||
  fail "real claude: note.txt was not written by the allowed Write: $(ls "$live_work/project")"
retitle "$chat0" hello
reply0=$(last_reply)
wait_for "$w0/reply-$chat0-2" || fail "the finished reply is not drawn"
wait_still
shot allowed                                       # card gone, turn done; the replayed deny.ndjson still reads "denied"

# The mode pill in the chat's head (C23u, ADR 0023): a click switches auto and bypass and the daemon stores each
# (chat.get_mode); the pill shows the stored mode. A branch keeps its chat's.
pill=$w0/win-mode-frame-$chat0
[ "$(mode_of "$chat0")" = auto ] || fail "mode pill: a new chat did not start in auto: $(mode_of "$chat0")"
click_on "$pill"
until_ok $patience mode_is "$chat0" bypass || fail "mode pill: the click did not store bypass: $(mode_of "$chat0")"
sleep 0.6                                          # the pill steps from the mode the UI holds: let the event reach it
park
shot mode-bypass                                   # the brick pill: approvals off
click_on "$pill"                                   # bypass -> auto: the later steps run in auto again
until_ok $patience mode_is "$chat0" auto || fail "mode pill: a second click did not come back to auto: $(mode_of "$chat0")"
park

# The composer's `/` list (C20b): `/` opens it over the chat's composer; `/mo` + Enter runs the lit /model (its picker
# opens, nothing sent as a turn).
type_in /
wait_for suggest-row-0 || fail "slash: / did not open the list"
shot slash                                         # the / list over the chat's composer, /clear first
keys "$slash_model" -s 300 -k Return
wait_gone suggest-row-0 || fail "slash: the list is still open after Enter"
wait_for picker-model-0 || fail "slash: /mo + Enter did not open the model picker"
shot slash-model                                   # the model picker, opened by /model
keys -k Escape -s 300 -k Escape -s 300
wait_gone picker-model-0 || fail "slash: Esc did not close the model picker"
nodes_ok '[.[] | select(.role == "user")] | length == 1' || fail "slash: a / command went out as a turn"

# Left of the chat the fan with btw history and Views opens under the pointer; right of it nothing does (the page hides
# that radial and its New branch button).
beside() { # beside <0 | 1> <DX>: the pointer rests DX px off the chat's left (0) or right (1) edge
  local xy
  xy=$(at "$w0" "$1" 0.5 "$2" 0) && pointer_hover $xy
}
beside 0 -16
{ wait_for radial-history && wait_for radial-views; } || fail "fan: its two buttons did not open left of the chat"
shot fan-left                                      # the bump and the two round buttons left of the chat
beside 1 16
wait_gone radial-views || fail "fan: the left fan stayed open"
sleep 1                                            # longer than a fan takes to open
[ -z "$(ui_names radial)" ] || fail "fan: something opened right of the chat: $(ui_names radial)"
shot fan-right-gone                                # nothing right of the chat
park

# `b` on the cursor's reply opens the branch draft tile, and the node exists once its prompt is sent.
# The branch is made from a chat in Bypass and keeps that mode (ADR 0023); a request the CLI still sends prompts all the
# same. The pill clicks above already cover the UI path; the socket sets it here.
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"bypass\"}" >/dev/null
until_ok $patience mode_is "$chat0" bypass || fail "branch mode: could not put the chat in bypass: $(mode_of "$chat0")"
sleep 0.6                                          # let the mode event reach the UI before branching
keys b
wait_ui '[.windows[] | select(.kind == "Branch")] | length == 1' || fail "branch: b opened no draft tile"
wait_still
shot branch-draft                                  # the branch draft tile beside the chat
send "$p_second"
second_forked() {
  list | jq -e --arg t "$p_second" '. as $n | any($n[]; .role == "user" and .content.text == $t and
     (.parent_id as $p | any($n[]; .id == $p and .role == "assistant")))' >/dev/null
}
wait_ok 10 second_forked || fail "fork: no user node \"$p_second\" under the assistant reply"
nodes_ok '[.[] | select(.role == "user")] | length == 2' || fail "expected exactly two prompts (command keys typed as text?)"
if [ -z "$real" ]; then
  wait_ok 15 pending_is 1 || fail "no permission request for the second prompt"
else
  turn_ended_or_card() { pending_is 1 || streaming_is0; }
  wait_ok 15 turn_ended_or_card || fail "the second prompt neither asked nor finished"
fi
branch0=$(asked "$p_second")
[ "$(mode_of "$branch0")" = bypass ] || fail "branch mode: a branch of a bypass chat is not in bypass: $(mode_of "$branch0")"
q chat.set_mode "{\"node_id\":$chat0,\"mode\":\"auto\"}" >/dev/null  # the later steps run in auto again
until_ok $patience mode_is "$chat0" auto || fail "branch mode: the chat did not come back to auto: $(mode_of "$chat0")"
mode_is "$branch0" bypass || fail "branch mode: the chat's mode changed its branch's: $(mode_of "$branch0")"
q chat.set_mode "{\"node_id\":$branch0,\"mode\":\"auto\"}" >/dev/null
# Sections (C21-C23): the chat and its open branches are one tiled box, the branch a tile right of the chat.
# Nothing about the box is saved until the owner arranges it: the gutter drag below saves it.
[ "$(sections_now)" = "[]" ] || fail "branch placement: a new branch saved a section before any arrangement: $(sections_now)"
# Fake: y allows. Real claude: n denies in the real window: the request is answered, the turn ends (done or error,
# never stuck) and the denied Write wrote nothing.
answer=y
[ -z "$real" ] || answer=n
if ! pending_is 0; then
  live_answer_card "$answer" "win-$branch0" || fail "the branch's card is not drawn"
fi
wait_ok 10 pending_is 0 || fail "second request still pending after $answer"
[ -n "$real" ] || [ "$(allows)" = 2 ] || fail "claude did not receive the second allow (allows: $(allows))"
wait_ok 15 streaming_is0 || fail "the second turn did not end"
[ -z "$real" ] || [ ! -e "$live_work/project/second.txt" ] || fail "real claude: second.txt exists, the denied Write ran"
nodes_ok '[.[] | select(.role == "assistant" and (.status == "done" or .status == "error"))] | length == 2' ||
  fail "a turn neither finished nor failed"
retitle "$branch0" second
wait_still
shot forked                                        # the chat and its branch: two tiles of one section

# The gutter between the two tiles: a drag of the pointer moves the chat's column by exactly its move over the zoom
# and is the section's first arrangement, so the section is saved now (canvas.set) with the branch as its one tile.
# Before that the chat is as wide as it is drawn (to a pixel of rounding).
gutter=chat-section-$chat0/gutter-0
chat_w=$(ui_box "$w0" | awk -v z="$(drawn_zoom)" '{ print $3 / z }')
hold_to_seen() { hold_to "$1" && sleep 0.5 && shot "$2"; }
hold "$gutter"
hold_to_seen -50,0 gutter-held                     # half-way: the chat's column follows the held gutter
hold_to -50,0
pointer_up
park
chat_w_is_narrower() { # by 100 px over the drawn zoom, the branch its one tile
  section_now | jq -e --argjson b "$branch0" --argjson w "$chat_w" --argjson z "$(drawn_zoom)" \
    '. != null and .tree == {"leaf": {"branch": $b}} and (.chat_w - ($w - 100 / $z) | fabs) <= 2' >/dev/null
}
until_ok $patience chat_w_is_narrower || fail "gutter drag: the chat's column ($chat_w wide) was not saved 100 px narrower: $(section_now)"
wait_still
shot gutter-dropped                                # the chat narrower, its branch wider

# The daemon dies and comes back: the tree, the fork's head and the section are as they were, and the app follows.
section_saved=$(section_now)
before=$(list | jq length)
live_stop_daemon
sleep 1
shot offline                                       # the rail shows the daemon offline
live_start_daemon
until_ok $patience node_count_is "$before" || fail "tree not recovered after restart"
q node.list '{"project_id":1}' | jq -e '[.[] | select(.content.branch_head)] | length == 1' >/dev/null ||
  fail "the branch is not marked as one after the restart"
section_is "$section_saved" || fail "restart: the arranged section did not come back; was $section_saved, now $(section_now)"
reconnected() { q chat.update "{\"node_id\":$chat0,\"title\":\"back\",\"by\":\"owner\"}" >/dev/null && ui_is '.sections[0].title == "back"'; }
until_ok 15 reconnected || fail "restart: the app does not follow the daemon any more: $(ui_jq -c .sections)"
ui_is "[.windows[].id] == [$chat0, $branch0]" || fail "restart: the chat and its branch are not drawn: $(ui_jq -c .windows)"
shot recovered                                     # reconnected: the tree reloads from SQLite
