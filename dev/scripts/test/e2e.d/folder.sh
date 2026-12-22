# Part folder: a repo's own Claude settings (ADR 0032): the first message waits for the card, "Not now" gives it back,
# "Yes" sends it; no card for the next message, nor after both restarted.
if [ -n "$real" ]; then
  skipped "a repo's own settings: what the real CLI does with the answer is a run of its own (ADR 0032)"
  exit 0
fi
mkdir -p "$live_work/project/.claude"
jq -n '{hooks: {Stop: [{hooks: [{type: "command", command: "make lint"}]}]}}' >"$live_work/project/.claude/settings.json"
export FAKE_CLAUDE_FIXTURE=$fixtures/resume.ndjson
seed_empty_chat() { seed_project && chat0=$(q branch.create '{"project_id":1}' | jq -e .id); }
processes() { cat "$FAKE_CLAUDE_LOG" 2>/dev/null | grep -c '^argv ' || true; }
live_start seed_empty_chat
open_canvas || fail "the canvas did not open from the Hub"

send first
wait_for "folder-yes-$chat0" || fail "no card for the folder's settings"
wait_still
shot card
[ "$(sent_count)" = 0 ] || fail "the waiting message is stored already"
[ "$(processes)" = 0 ] || fail "a claude was started before the answer"

click_on "folder-later-$chat0"
wait_gone "folder-yes-$chat0" || fail "Not now: the card stays"
shot not-now                                       # the message is in the text box again
keys -k Return
wait_for "folder-yes-$chat0" || fail "the message sent again does not ask again"
sleep 0.7  # for 0.6 s after the card appears a click does not count (state::MODAL_GRACE_MS)
click_on "folder-yes-$chat0"
until_ok $patience answered first || fail "Yes: the message did not go out once"
wait_gone "folder-yes-$chat0" || fail "Yes: the card stays"

send second
until_ok $patience answered second || fail "the next message did not go through"
[ "$(q folder.list '{}' | jq -c .)" = '[{"project_id":1,"claude":"yes"}]' ] || fail "the answer is not kept"

live_stop_ui
live_stop_daemon term
live_start_daemon
live_launch_ui
open_canvas || fail "the canvas did not open after the restart"
send third
until_ok $patience answered third || fail "the message after the restart did not go through"
shot after-restart
