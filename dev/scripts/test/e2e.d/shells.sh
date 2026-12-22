# Part shells: commands left running in the background: the chat's line, the fan's count, the list, a window with the
# output as it comes, Stop, "Tell Claude", and a branch deleted by `u` while one of its commands still runs.
if [ -n "$real" ]; then
  skipped "background shells: a file of the fake says when each of them ends (the real CLI: tests/real)"
  exit 0
fi
# bash_turn <fixture> <task...>: a turn that leaves the tasks running; `run <task>` writes to $live_work/tasks/<task>.output.
bash_turn() {
  local to=$1 t
  shift
  {
    jq -nc '{type: "system", subtype: "init", session_id: "s", model: "m"}'
    for t in "$@"; do
      printf 'said by %s\n' "$t" >"$live_work/tasks/$t.output"
      jq -nc --arg t "$t" --arg out "$live_work/tasks/$t.output" '
        {type: "assistant", parent_tool_use_id: null, session_id: "s", message: {content: [{type: "tool_use", id: "toolu_\($t)",
          name: "Bash", input: {command: "run \($t)", run_in_background: true}}]}},
        {type: "system", subtype: "task_started", task_id: $t, tool_use_id: "toolu_\($t)", description: "Wait",
          is_backgrounded: true, task_type: "local_bash"},
        {type: "user", parent_tool_use_id: null, session_id: "s", message: {role: "user", content: [{type: "tool_result",
          tool_use_id: "toolu_\($t)", is_error: false, content: "Command running in background"}]},
          tool_use_result: {backgroundTaskId: $t, backgroundOutputPath: $out}}'
    done
    jq -nc '{type: "result", subtype: "success", is_error: false, result: "started", session_id: "s", total_cost_usd: 0.01}'
  } >"$to"
}
bash_turn "$live_work/first.ndjson" b1 b2
bash_turn "$live_work/branch.ndjson" b3
export FAKE_CLAUDE_SHELLS=$live_work/tasks FAKE_CLAUDE_FIXTURE=$live_work/first.ndjson
export FAKE_CLAUDE_LATER_FIXTURE=$fixtures/resume.ndjson FAKE_CLAUDE_RESUMED_FIXTURE=$live_work/branch.ndjson
shells() { q shell.list "{\"node_id\":$chat0}"; }
shell_is() { # shell_is <id> <status>
  shells | jq -e --argjson id "$1" --arg s "$2" 'any(.[]; .id == $id and .status == $s)' >/dev/null
}
new_chat() { seed_project && chat0=$(q branch.create '{"project_id":1}' | jq -e .id); }
live_start new_chat
open_canvas || fail "the canvas did not open from the Hub"
w0=win-$chat0

# The turn ends and both commands run on: the line of each says so, and the fan's Shells button counts two.
send "start two"
two_run() { shells | jq -e 'length == 2 and all(.[]; .status == "running")' >/dev/null; }
until_ok 15 two_run || fail "the turn did not leave two shells running: $(shells)"
until_ok 15 last_reply_done || fail "the turn did not end while its shells run"
s1=$(shells | jq '.[0].id') s2=$(shells | jq '.[1].id')
keys -k Escape
wait_ui '.typing == null' || fail "Esc did not leave the composer"
park  # else the pointer may rest on the line, and its tooltip covers the words read below
wait_still
line=$(ui_names "/tool-$chat0-[0-9]+-0\$" | head -1)
[ -n "$line" ] || fail "no line of the first command: $(ui_names "^$w0/")"
until_ok $patience reads "$line" 'running .. background' || fail "the command's line does not say that it runs"
open_fan() { pointer_hover $(at "$w0" 0 0.5 -16 0) && wait_for radial-shells; }
open_fan || fail "fan: no Shells button left of the chat"
wait_rest radial-shells
wait_for radial-shells/badge-2 || fail "fan: the Shells button does not count 2"
shot fan
click_on radial-shells
wait_for side-row-1 || fail "the Shells button did not open the list of two"
wait_still
until_ok $patience reads side-panel '2 running' || fail "the list does not say \"2 running\""
shot list

# A row opens the shell's window: what it wrote, then what it writes. Stop ends it; nothing else is stopped.
click_on side-row-0
shell_win() { ui_jq -r '.windows[] | select(.kind == "Shell") | .mark'; }
one_shell_win() { [ "$(shell_win | wc -l)" = 1 ]; }
until_ok $patience one_shell_win || fail "the row did not open one window: $(ui_jq -c .windows)"
sw=$(shell_win)
wait_still
until_ok $patience reads "$sw" 'said by b[1l]' || fail "the window does not show what the command wrote"
printf 'second line arrives\n' >>"$live_work/tasks/b1.output"
until_ok $patience reads "$sw" 'second line arrives' || fail "the window does not show what the command wrote since"
shot window
click_on "$sw/shell-stop"
until_ok $patience shell_is "$s1" stopped || fail "Stop did not end the shell: $(shells)"
shell_is "$s2" running || fail "Stop ended the other shell too: $(shells)"
wait_gone "$sw/shell-stop" || fail "Stop still shows on a shell that was stopped"
until_ok $patience reads "$sw" 'stopped' || fail "the window does not say that the shell was stopped"
shot stopped
click_on side-close
wait_gone side-panel || fail "the x did not close the list"
click_on "$sw/win-close-frame-${sw#win-}"
no_shell_win() { [ -z "$(shell_win)" ]; }
until_ok $patience no_shell_win || fail "the x did not close the shell's window"
wait_still

# The other one ends by itself: a quiet line offers to tell Claude. Once: the answer comes, the message is not drawn.
echo 0 >"$live_work/tasks/b2.tmp" && mv "$live_work/tasks/b2.tmp" "$live_work/tasks/b2.end"
until_ok $patience shell_is "$s2" done || fail "the second shell did not end by itself: $(shells)"
wait_for "tell-$s2" 10 || fail "no \"Tell Claude\" for the shell that ended by itself"
[ -z "$(ui_names "tell-$s1\$")" ] || fail "\"Tell Claude\" for the shell the user stopped"
wait_still
shot tell
bubbles() { ui_names "^$w0/msg-$chat0-[0-9]+\$" | wc -l; }
bubbles_before=$(bubbles) nodes_before=$(list | jq length)
click_on "tell-$s2"
told() { shells | jq -e --argjson id "$s2" 'any(.[]; .id == $id and .told)' >/dev/null && node_count_is $((nodes_before + 2)) && last_reply_done; }
until_ok 15 told || fail "Claude was not told once: $(shells); nodes: $(nodes)"
wait_gone "tell-$s2" || fail "\"Tell Claude\" is still offered after it was said"
wait_still
[ "$(bubbles)" = "$bubbles_before" ] || fail "the message that told Claude is drawn as one of yours"
shot told

# A branch whose command still runs is deleted by `u`: it asks first. Esc keeps the branch; "leave" deletes it and the
# command runs on, listed under Settings, Daemon, with a Stop.
# From the first reply: a branch of the newest one goes on in the same process, this one gets its own. One `k` goes there,
# past the message that told Claude, which is not drawn.
reply1=$(last_reply)
keys k -s 300 b
wait_ui '[.windows[] | select(.kind == "Branch")] | length == 1' || fail "b opened no draft tile"
wait_still
send "start one"
s3=
third_runs() { s3=$(q shell.running '{}' | jq -e 'select(length == 1) | .[0] | select(.command == "run b3") | .id'); }
until_ok 15 third_runs || fail "the branch left no shell running: $(q shell.running '{}')"
until_ok 15 last_reply_done || fail "the branch's turn did not end"
branch1=$(asked "start one")
nodes_ok "[.[] | select(.role == \"assistant\")][0].id as \$first | any(.[]; .id == $branch1 and .parent_id == \$first)" ||
  fail "one k did not go from the last reply to the first: $(nodes)"
keys -k Escape
wait_ui '.typing == null' || fail "Esc did not leave the branch's composer"
wait_still
keys u
wait_for question-sheet || fail "u did not ask about the running shell"
shot question
until_ok $patience reads question-sheet '1 command still runs' || fail "the question does not say how many run"
has_branch() { nodes_ok "any(.[]; .id == $branch1)"; }
keys -k Escape
wait_gone question-sheet || fail "Esc did not close the question"
has_branch || fail "Esc on the question deleted the branch"
keys u
wait_for question-sheet || fail "u did not ask a second time"
click_on question-sheet/shells-leave
branch_gone() { ! has_branch; }
until_ok $patience branch_gone || fail "\"leave them running\" did not delete the branch: $(nodes)"
third_runs || fail "deleting the branch stopped its shell: $(q shell.running '{}')"
[ "$(last_reply)" = "$reply1" ] || fail "more than the branch was deleted: $(nodes)"
wait_gone question-sheet || fail "the question stayed after its answer"
wait_still
click_on rail-Settings
wait_for "settings-shell-$s3" || fail "Settings, Daemon does not list the shell of the deleted branch"
until_ok $patience reads "settings-shell-$s3" 'branch was deleted' || fail "Settings does not say that its branch is gone"
shot settings
click_on "settings-shell-stop-$s3"
none_runs() { [ "$(q shell.running '{}')" = "[]" ]; }
until_ok $patience none_runs || fail "Stop in Settings did not end the shell: $(q shell.running '{}')"
wait_gone "settings-shell-$s3" || fail "Settings still lists the stopped shell"
