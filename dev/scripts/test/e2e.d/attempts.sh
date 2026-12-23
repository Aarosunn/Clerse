# Part attempts: a chat's agents, their list and window, a message asked again, a reply hidden.
if [ -n "$real" ]; then
  skipped "agents list and window, retry / attempts, hide a reply: they rest on the subagent and plan fixtures' replies (asserted text)"
  exit 0
fi
export FAKE_CLAUDE_FIXTURE=$fixtures/plan_tasks.ndjson
agents_of() { q agent.list "{\"node_id\":$chat0}"; }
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
w0=win-$chat0

send agents
agent_done() { agents_of | jq -e 'length == 1 and .[0].status == "done" and .[0].tool_call_count > 0' >/dev/null; }
until_ok 30 agent_done || fail "agents: no finished subagent after the message; list: $(agents_of)"
until_ok 30 last_reply_done || fail "agents: the reply did not finish"
reads() { # reads <name> <regex>: the text drawn in what shows of <name>
  local x y w h
  read -r x y w h < <(ui_box "$1") && capture "$live_work/reads.png" || return
  magick "$live_work/reads.png" -crop "$(printf '%.0fx%.0f+%.0f+%.0f' "$w" "$h" "$x" "$y")" +repage -resize 400% \
    -colorspace Gray -negate -sharpen 0x1 "$live_work/reads-c.png" || return
  read_text=$(tesseract "$live_work/reads-c.png" - --psm 6 2>/dev/null)
  grep -qiE "$2" <<<"$read_text"
}
chip=agents-chip-$chat0
wait_for "$chip" || fail "agents: no chip in the chat's head"
wait_still
until_ok $patience reads "$chip" '1 done' || fail "agents: the chip does not count one finished agent; it reads: $read_text"
click_on "$chip"
wait_for side-row-0 || fail "agents: the chip did not open the list"
wait_still
[ "$(ui_names 'side-row-[0-9]+$' | wc -l)" = 1 ] || fail "agents: the list does not have one row: $(ui_names side-row)"
shot agents-list
click_on side-row-0
agent_win() { ui_jq -r '.windows[] | select(.kind == "Agent") | .mark'; }
one_agent_win() { [ "$(agent_win | wc -l)" = 1 ]; }
until_ok $patience one_agent_win || fail "agents: the row did not open one window: $(ui_jq -c .windows)"
wait_still
agent_id=$(agents_of | jq '.[0].id')
aw=$(agent_win)
wait_for "$aw/agent-tab-$agent_id" || fail "agents: the window has no tab for the agent"
stored=$(q agent.nodes "{\"agent_id\":$agent_id}")
rows_drawn() { [ "$(ui_names "^$aw/(msg|reply)-[0-9]+-[0-9]+\$" | wc -l)" -ge "$(jq length <<<"$stored")" ]; }
[ "$(jq length <<<"$stored")" -ge 2 ] || fail "agents: the daemon has no conversation of the agent: $stored"
jq -e '.[0].content.text | startswith("First create one task")' <<<"$stored" >/dev/null || fail "agents: its first message is not its task: $stored"
until_ok $patience rows_drawn || fail "agents: the window does not show the agent's messages: $(ui_names "^$aw/")"
until_ok $patience reads "$aw" 'create one task' || fail "agents: the window does not show the task; it reads: $read_text"
until_ok $patience reads "$aw" 'a\.txt.*' || fail "agents: the window does not show what the agent read; it reads: $read_text"
shot agent-window
click_on side-close
wait_gone side-panel || fail "agents: the x did not close the list"
click_on "$aw/win-close-frame-${aw#win-}"
no_agent_win() { [ -z "$(agent_win)" ]; }
until_ok $patience no_agent_win || fail "agents: the x did not close the agent's window: $(ui_jq -c .windows)"
wait_still
full_screen "$chat0" || fail "the chat's arrows did not expand it"
shot agents-closed

# Retry: ADR 0024.
agents_id=$(asked agents)
resent_once() { nodes_ok "[.[] | select(.content.resend_of == $agents_id)] | length == 1"; }
windows_before=$(ui_jq -c '[.windows[].id]')
row() { ui_names "^$w0/$1-$chat0-[0-9]+\$" | sed -n "$2"; }   # row <msg | reply> <first (1p) or last ($p)>
message=$(row msg '$p')
retry=$message/retry-${message##*/msg-}
hover_on "$message" 0.98 0.5
wait_for "$retry" || fail "attempts: no buttons under the message with the pointer on it"
sleep 0.4
shot retry-hover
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
shot retried
count=$(list | jq length)
q turn.restore "{\"node_id\":$agents_id}" >/dev/null
until_ok $patience stands "$agents_id" || fail "attempts: turn.restore did not bring the first turn back"
park
wait_still
shot first-attempt
[ "$(row msg p | wc -l)" = 2 ] || fail "attempts: after the restore the window does not show two messages: $(row msg p)"
node_count_is "$count" || fail "attempts: a restore ran something"

hidden_replies() { list | jq -c '[.[] | select(.role == "assistant" and .content.hidden == true) | .content.text[0:11]]'; }
hidden_are() { [ "$(hidden_replies)" = "$1" ]; }
reply=$(row reply 1p)
height_of() { ui_box "$1" | awk '{ printf "%d", $4 }'; }
full_height=$(height_of "$reply")
hover_on "$reply" 0.3 0.9
hide=$reply/rhide-${reply##*/reply-}
wait_for "$hide" || fail "hide: no buttons under the reply with the pointer on it"
sleep 0.4
shot reply-hover
click_on "$hide"
until_ok $patience hidden_are '["All 3 tasks"]' || fail "hide: the reply's hide button did not mark it hidden; hidden: $(hidden_replies)"
wait_for "$w0/hidden-reply-${reply##*-}" || fail "hide: the window does not show the reply as one line"
wait_still
shot reply-hidden
undo_until hidden_are '[]' || fail "hide: u did not show the reply again; hidden: $(hidden_replies)"
shown_again() { [ "$(height_of "$reply")" -ge "$full_height" ]; }
until_ok $patience shown_again || fail "hide: the reply is not drawn whole again"
