# Part shells: commands left running in the background: the chat's line, the fan's count, the list, a window with the
# output as it comes, Stop, Claude told by itself, "Tell Claude" after a Stop, and a branch deleted by `u` while one of its commands still runs.
if [ -n "$real" ]; then
  skipped "background shells: a file of the fake says when each of them ends (the real CLI: tests/real)"
  exit 0
fi
bash_turn() { python3 "$root/dev/scripts/lib/fixture.py" shells "$1" "$live_work/tasks" "${@:2}"; }
bash_turn "$live_work/first.ndjson" b1 b2 b4
bash_turn "$live_work/branch.ndjson" b3
export FAKE_CLAUDE_SHELLS=$live_work/tasks FAKE_CLAUDE_FIXTURE=$live_work/first.ndjson
python3 "$root/dev/scripts/lib/fixture.py" reply "$live_work/long.ndjson" --words 400
export FAKE_CLAUDE_LATER_FIXTURE=$live_work/long.ndjson FAKE_CLAUDE_RESUMED_FIXTURE=$live_work/branch.ndjson
shells() { q shell.list "{\"node_id\":$chat0}"; }
shell_is() {
  shells | jq -e --argjson id "$1" --arg s "$2" 'any(.[]; .id == $id and .status == $s)' >/dev/null
}
new_chat() { seed_project && chat0=$(q branch.create '{"project_id":1}' | jq -e .id); }
live_start new_chat
open_canvas || fail "the canvas did not open from the Hub"
w0=win-$chat0

send "start three"
three_run() { shells | jq -e 'length == 3 and all(.[]; .status == "running")' >/dev/null; }
until_ok 15 three_run || fail "the turn did not leave three shells running: $(shells)"
until_ok 15 last_reply_done || fail "the turn did not end while its shells run"
s1=$(shells | jq '.[0].id') s2=$(shells | jq '.[1].id') s4=$(shells | jq '.[2].id')
keys -k Escape
wait_ui '.typing == null' || fail "Esc did not leave the composer"
park
wait_still
line=$(ui_names "/tool-$chat0-[0-9]+-0\$" | head -1)
[ -n "$line" ] || fail "no line of the first command: $(ui_names "^$w0/")"
until_ok $patience reads "$line" 'running .. background' || fail "the command's line does not say that it runs"
open_fan() { pointer_hover $(at "$w0" 0 0.5 -16 0) && wait_for radial-shells; }
open_fan || fail "fan: no Shells button left of the chat"
wait_rest radial-shells
wait_for radial-shells/badge-3 || fail "fan: the Shells button does not count 3"
shot fan
click_on radial-shells
wait_for side-row-2 || fail "the Shells button did not open the list of three"
wait_still
until_ok $patience reads side-panel '3 running' || fail "the list does not say \"3 running\""
shot list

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

ends() { echo 0 >"$live_work/tasks/$1.tmp" && mv "$live_work/tasks/$1.tmp" "$live_work/tasks/$1.end"; }
is_told() { shells | jq -e --argjson id "$1" 'any(.[]; .id == $id and .told)' >/dev/null; }
mine=$(messages_in "$w0" msg) nodes_before=$(list | jq length)
[[ $mine == */msg-$chat0-0 ]] || fail "the window does not show the one message: $(ui_names "^$w0/")"
body_now() { ui_jq -c --arg body "/body-$chat0/" '[.marks[] | select(.path | contains($body)) | [.name, .bounds]]'; }
body_moved() { [ "$(body_now)" != "$body_was" ]; }
walk_up_to_mine() {
  bubbles=$(messages_in "$w0" msg)
  pointer_hover $(at "$w0" 0.5 0.4)
  local i
  for i in $(seq 60); do
    ! grep -qxF "$mine" <<<"$bubbles" || return 0
    body_was=$(body_now)
    pointer_wheel -15 4 && until_ok $patience body_moved || return
    bubbles=$(printf '%s\n' "$bubbles" "$(messages_in "$w0" msg)" | sort -u | sed '/^$/d')
  done
  return 1
}
ends b2
until_ok $patience shell_is "$s2" done || fail "the second shell did not end by itself: $(shells)"
told_alone() { is_told "$s2" && node_count_is $((nodes_before + 2)); }
until_ok 15 told_alone || fail "Claude was not told by itself: $(shells); nodes: $(nodes)"
[ -z "$(ui_names "tell-$s1\$")" ] || fail "\"Tell Claude\" for the shell the user stopped"
wait_gone "tell-$s2" || fail "\"Tell Claude\" is still offered after Claude was told by itself"
q turn.cancel "{\"node_id\":$chat0}" >/dev/null
until_ok 15 nodes_ok '[.[] | select(.role == "assistant")] | last | .content.end == "cancelled"' || fail "the reply was not stopped: $(nodes)"

ends b4
until_ok $patience shell_is "$s4" done || fail "the last shell did not end by itself: $(shells)"
wait_for "tell-$s4" 10 || fail "no \"Tell Claude\" for the shell that ended after a Stop"
wait_still
shot tell
node_count_is $((nodes_before + 2)) || fail "Claude was told after a Stop without a click: $(nodes)"
click_on "tell-$s4"
told() { is_told "$s4" && node_count_is $((nodes_before + 4)) && last_reply_done; }
until_ok $patience told || fail "Claude was not told once: $(shells); nodes: $(nodes)"
wait_gone "tell-$s4" || fail "\"Tell Claude\" is still offered after it was said"
wait_still
shot told
walk_up_to_mine || fail "scrolled up, the window does not show the first message: $(ui_names "^$w0/")"
[ "$bubbles" = "$mine" ] || fail "a message that told Claude is drawn as one of yours: $bubbles"
shot told-from-the-top
park

reply1=$(last_reply)
keys k -s 300 k -s 300 b
wait_ui '[.windows[] | select(.kind == "Branch")] | length == 1' || fail "b opened no draft tile"
wait_still
send "start one"
s3=
third_runs() { s3=$(q shell.running '{}' | jq -e 'select(length == 1) | .[0] | select(.command == "run b3") | .id'); }
until_ok 15 third_runs || fail "the branch left no shell running: $(q shell.running '{}')"
until_ok 15 last_reply_done || fail "the branch's turn did not end"
branch1=$(asked "start one")
nodes_ok "[.[] | select(.role == \"assistant\")][0].id as \$first | any(.[]; .id == $branch1 and .parent_id == \$first)" ||
  fail "two k did not go from the last reply to the first: $(nodes)"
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
