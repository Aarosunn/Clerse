# Part window: one chat in full screen, by its composer and its description row.
seed_empty() { seed_project && chat0=$(q branch.create '{"project_id":1}' | jq -e .id); }
export FAKE_CLAUDE_FIXTURE=$fixtures/plan_tasks.ndjson FAKE_CLAUDE_ASIDE_FIXTURE=$fixtures/btw_tasks.ndjson
live_start seed_empty
open_canvas || fail "the canvas did not open from the Hub"
full_screen "$chat0" || fail "the chat's arrows did not expand it"
w0=win-$chat0

# `/clear` (C21u, ADR 0015): a message, then `/clear` + Enter. The daemon's window epoch moves (the head's
# `window_session_epoch`), the window is empty again (shot), and the next message starts a fresh session: a new process whose
# argv has no `--resume`, its node in epoch 1.
epoch_is() { nodes_ok "[.[] | select(.id == $chat0)][0].content.window_session_epoch == $1"; }
spawns() { grep -c '^argv ' "$FAKE_CLAUDE_LOG"; }
send "$p_third"
wait_ok 15 answered "$p_third" || fail "clear: the message before /clear did not finish"
users=$(sent_count)
retitle "$chat0" third
type_in /clear
wait_for suggest-row-0 || fail "clear: /clear opened no list"
keys -k Return
until_ok $patience epoch_is 1 || fail "clear: /clear + Enter did not move the chat's window epoch to 1"
[ "$(sent_count)" = "$users" ] || fail "clear: /clear went out as a turn"
messages_now() { ui_names "^$w0/(msg|reply)-$chat0-"; }
no_messages() { [ -z "$(messages_now)" ]; }
until_ok $patience no_messages || fail "clear: the window still shows the old session: $(messages_now)"
wait_still
shot cleared                                       # the empty chat's welcome: the old session's messages are not drawn
[ -n "$real" ] || spawned=$(spawns)
send "$p_fourth"
wait_ok 15 answered "$p_fourth" || fail "clear: the message after /clear did not finish"
if [ -z "$real" ]; then
  [ "$(spawns)" -gt "$spawned" ] || fail "clear: the next message did not start a new claude process (the cleared one was kept)"
  last_argv=$(grep '^argv ' "$FAKE_CLAUDE_LOG" | tail -1)
  [[ $last_argv != *--resume* ]] || fail "clear: the first message after /clear resumed the old session: $last_argv"
else
  # No argv log: a session that did not resume has a new id.
  session_of() {
    list | jq -r --arg t "$1" '. as $n | ([$n[] | select(.content.text == $t)][0].id) as $u
      | [$n[] | select(.parent_id == $u and .role == "assistant")][0].claude_session_id // empty'
  }
  before_clear=$(session_of "$p_third") after_clear=$(session_of "$p_fourth")
  [ -n "$before_clear" ] && [ -n "$after_clear" ] && [ "$before_clear" != "$after_clear" ] ||
    fail "clear: the first message after /clear did not start a new session (before $before_clear, after $after_clear)"
fi
list | jq -e --arg t "$p_fourth" '[.[] | select(.content.text == $t)][0].content.session_epoch == 1' >/dev/null ||
  fail "clear: the message after /clear is not in epoch 1"
# The daemon has the turn before the app has drawn it: wait for the message and its reply, then for rest, and look again.
just_the_new() { [ "$(ui_names "^$w0/msg-$chat0-[0-9]+$" | wc -l)" = 1 ] && [ -n "$(ui_names "^$w0/reply-$chat0-")" ]; }
until_ok $patience just_the_new || fail "clear: the window does not show the new message and its reply: $(messages_now)"
wait_still
[ "$(ui_names "^$w0/msg-$chat0-" | wc -l)" = 1 ] || fail "clear: the window does not show just the new message: $(messages_now)"
shot cleared-next                                  # the new session only: its message and the reply

# `@file` completion (C22u): a file in the project folder; `see @mention-t` lists it (the daemon's `project.files`
# answered), Enter picks it (the composer reads `see @mention-target.txt `, nothing is sent), Enter again sends it as
# typed: the stored message holds `@mention-target.txt` and no file was attached.
echo mention >"$live_work/project/mention-target.txt"
users=$(sent_count)
type_in "see @mention-t"
wait_for suggest-row-0 || fail "mention: no file list over the composer"
wait_still
until_ok $patience reads suggest-row-0 "mention-target" || fail "mention: the list's first row is not mention-target.txt"
shot mention                                       # the file list over the composer, mention-target.txt in it
keys -k Return
wait_gone suggest-row-0 || fail "mention: the list is still open after Enter"
[ "$(sent_count)" = "$users" ] || fail "mention: picking the file sent a turn"
until_ok $patience reads "$w0/composer-box" "see @mention-target.txt" || fail "mention: the composer does not hold the picked file"
shot mention-picked                                # the composer reads "see @mention-target.txt "
sent_with_mention() { nodes_ok '[.[] | select(.role == "user" and (.content.text | contains("see @mention-target.txt")))] | length == 1'; }
keys -k Return
until_ok 15 sent_with_mention || fail "mention: no user message holding @mention-target.txt"
nodes_ok '[.[] | select(.role == "user" and (.content.text | contains("@mention-target.txt"))) | (.content.attachments // []) | length] == [0]' ||
  fail "mention: the file was attached to the message"
wait_ok 15 last_reply_done || fail "mention: the reply did not finish"
wait_still
shot mention-sent                                  # the message with the @path as typed

# The composer's `+` menu (C3): Upload a file / Add an image / New note / btw. New note makes a note View linked to the
# chat: made at its last turn, linked to its window (its head, as a View's chain links). The file and image rows open
# portal dialogs, so they are not driven here. ctrl-u opens the same menu.
views_before=$(q view.list '{"project_id":1}' | jq length)
keys -M ctrl u -m ctrl
wait_for popover-row-3 || fail "plus: the menu does not show its four rows"
shot plus                                          # the + menu over the composer, four rows with their notes
wait_still
until_ok $patience reads popover-row-2 "note" || fail "plus: the third row is not New note"
keys -k j -k j -k Return
note_view_linked() {
  q view.list '{"project_id":1}' | jq -e --argjson c "$chat0" --argjson b "$views_before" \
    'length == $b + 1 and (map(select(.item.kind == "note" and .linked_id == $c)) | length == 1)' >/dev/null
}
until_ok $patience note_view_linked || fail "plus: New note did not make one linked note View; views: $(q view.list '{"project_id":1}')"
linked=$(q view.list '{"project_id":1}' | jq '[.[] | select(.linked_id != null)][0].linked_id')
list | jq -e --argjson c "$chat0" --argjson v "$linked" \
  '(map({(.id | tostring): .parent_id}) | add) as $p | [$v | recurse(if $p[tostring] != null then $p[tostring] else empty end)] | index($c) != null' >/dev/null ||
  fail "plus: the note View is not linked to a node of the chat; views: $(q view.list '{"project_id":1}')"
wait_still
shot plus-note                                     # the new note View, its editor holding the keys

# The chat description (C19u, ADR 0014). The page draws the row only once the chat has a description (owner 2026-12-20:
# no "Add a description" line), so Claude's first one comes over the socket (what a chat message that asks for it
# makes). A click on the row opens its field; typing + Enter stores the owner's text (`described_by` "owner"); the row
# again, then "Let Claude write it", asks `chat.describe`: the fake answers with the btw fixture's text and the root
# node reads `described_by` "agent" with a new text.
desc_of() { list | jq -r --argjson c "$chat0" '[.[] | select(.id == $c)][0].content | "\(.description // "")|\(.described_by // "")"'; }
desc_is() { [ "$(desc_of)" = "$1" ]; }
described_by_claude() { [[ $(desc_of) == *"|agent" ]]; }
q chat.update "{\"node_id\":$chat0,\"description\":\"Seeded note\",\"by\":\"agent\"}" >/dev/null ||
  fail "description: chat.update could not seed Claude's description"
row_reads() { reads "$w0/about-text" "$1"; }
until_ok $patience row_reads "Seeded" || fail "description: the row with Claude's text is not under the chat's head"
click_on "$w0/about-text"
wait_for "$w0/about-form" || fail "description: a click on the row opened no field"
shot description-field                             # the field with its bar, "Let Claude write it" at the right
keys -M ctrl a -m ctrl -s 200 Timeouts -k Return   # the field opens holding Claude's text: select it, type over it
until_ok $patience desc_is "Timeouts|owner" || fail "description: typing + Enter did not store the owner's text; the chat reads $(desc_of)"
until_ok $patience row_reads "Timeouts" || fail "description: the row does not read the owner's text"
shot description                                   # the row now reads "Timeouts"
click_on "$w0/about-text"
wait_for "$w0/about-form/about-hand" || fail "description: the field has no \"Let Claude write it\" button"
shot description-field2
click_on "$w0/about-form/about-hand"               # "Let Claude write it"
wait_ok 20 described_by_claude || fail "description: Let Claude write it did not store Claude's text; the chat reads $(desc_of)"
[ "$(desc_of)" != "Timeouts|agent" ] || fail "description: Claude's text is the owner's old one"
wait_gone "$w0/about-form" || fail "description: the field stayed open after Claude wrote"
shot description-claude                            # the row reads Claude's sentence
