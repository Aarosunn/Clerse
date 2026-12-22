# Part attempts: a chat's subagent strip, a message asked again, a reply hidden.
if [ -n "$real" ]; then
  skipped "subagent strip, retry / attempts, hide a reply: they rest on the subagent and plan fixtures' replies (asserted text)"
  exit 0
fi
export FAKE_CLAUDE_FIXTURE=$fixtures/plan_tasks.ndjson
# The subagent strip (C24b): one plan turn, then the daemon starts again on the real subagent capture (an `Agent` spawn
# whose own lines carry `parent_tool_use_id`).
agents_of() { q subagent.list "{\"node_id\":$chat0}"; }
none_listed() { [ "$(agents_of | jq length)" = 0 ]; }
seed_and_restart() {
  seed_chat "$p_third" || return
  live_stop_daemon
  export FAKE_CLAUDE_FIXTURE=$fixtures/subagent.ndjson FAKE_CLAUDE_RESUMED_FIXTURE=$fixtures/subagent.ndjson
  live_start_daemon
}
live_start seed_and_restart
none_listed || fail "agents: the restarted daemon already lists subagents: $(agents_of)"
open_canvas || fail "the canvas did not open from the Hub"
full_screen "$chat0" || fail "the chat's arrows did not expand it"
w0=win-$chat0

# A message in the chat, and the daemon's list for it has one finished agent (`subagent.list`). The strip stands above
# the chat's head; the UI only ever reads this list, so nothing else is sent.
send agents
agent_done() { agents_of | jq -e 'length == 1 and .[0].status == "done" and .[0].tool_call_count > 0' >/dev/null; }
until_ok 30 agent_done || fail "agents: no finished subagent after the message; list: $(agents_of)"
until_ok 30 last_reply_done || fail "agents: the reply did not finish"
wait_for "agents-bar-$chat0" || fail "agents: no strip on the chat's window"
wait_still
shot agents                                        # the chat with its subagent strip above the head

# Retry (C18, ADR 0024): the pointer on the last message shows retry / edit / copy / branch under it; retry asks it
# again: the daemon stores one sibling user node with `resend_of` = that message and answers it. The window shows the new
# turn in the old one's place, no window opens for the old one and no counter shows; `turn.restore` of the old message
# brings it back and runs nothing.
agents_id=$(asked agents)
resent_once() { nodes_ok "[.[] | select(.content.resend_of == $agents_id)] | length == 1"; }
windows_before=$(ui_jq -c '[.windows[].id]')
row() { ui_names "^$w0/$1-$chat0-[0-9]+\$" | sed -n "$2"; }   # row <msg | reply> <first (1p) or last ($p)>
message=$(row msg '$p')                             # the "agents" message
retry=$message/retry-${message##*/msg-}
hover_on "$message" 0.98 0.5
wait_for "$retry" || fail "attempts: no buttons under the message with the pointer on it"
sleep 0.4                                          # they fade in
shot retry-hover                                   # retry / edit / copy / branch under the message
click_on "$retry"
until_ok 15 resent_once || fail "attempts: retry did not resend \"agents\""
until_ok 30 last_reply_done || fail "attempts: the new attempt's answer did not finish"
stands() { nodes_ok ".[] | select(.id == $1) | (.content.replaced // false) | not"; }
! stands "$agents_id" || fail "attempts: the retry did not replace the first turn"
again_id=$(list | jq ".[] | select(.content.resend_of == $agents_id) | .id")
stands "$again_id" || fail "attempts: the new turn does not stand"
wait_still
[ "$(ui_jq -c '[.windows[].id]')" = "$windows_before" ] || fail "attempts: a window opened for the old turn: $(ui_jq -c .windows)"
[ "$(row msg p | wc -l)" = 2 ] || fail "attempts: the window does not show two messages: $(row msg p)"
[ -z "$(ui_names '/att-')" ] || fail "attempts: a counter shows beside the message: $(ui_names '/att-')"
shot retried                                       # the same window, the new turn in the old one's place
count=$(list | jq length)
q turn.restore "{\"node_id\":$agents_id}" >/dev/null
until_ok 5 stands "$agents_id" || fail "attempts: turn.restore did not bring the first turn back"
park
wait_still
shot first-attempt                                 # the first turn's answer again
[ "$(row msg p | wc -l)" = 2 ] || fail "attempts: after the restore the window does not show two messages: $(row msg p)"
node_count_is "$count" || fail "attempts: a restore ran something"

# Hide a reply (M25): the pointer on the chat's earlier reply ("All 3 tasks done") shows copy / hide / edit under it; hide
# sends `reply.update` hidden: the stored reply is marked `hidden` and its text is kept (the window collapses it to a
# line).
hidden_replies() { list | jq -c '[.[] | select(.role == "assistant" and .content.hidden == true) | .content.text[0:11]]'; }
hidden_are() { [ "$(hidden_replies)" = "$1" ]; }
reply=$(row reply 1p)
height_of() { ui_box "$1" | awk '{ printf "%d", $4 }'; }
full_height=$(height_of "$reply")
hover_on "$reply" 0.3 0.9
hide=$reply/rhide-${reply##*/reply-}
wait_for "$hide" || fail "hide: no buttons under the reply with the pointer on it"
sleep 0.4
shot reply-hover                                   # copy / hide / edit under the reply's text
click_on "$hide"
until_ok 5 hidden_are '["All 3 tasks"]' || fail "hide: the reply's hide button did not mark it hidden; hidden: $(hidden_replies)"
wait_for "$w0/hidden-reply-${reply##*-}" || fail "hide: the window does not show the reply as one line"
wait_still
shot reply-hidden                                  # the reply is one line now
undo_until hidden_are '[]' || fail "hide: u did not show the reply again; hidden: $(hidden_replies)"
shown_again() { [ "$(height_of "$reply")" -ge "$full_height" ]; }
until_ok 5 shown_again || fail "hide: the reply is not drawn whole again"
