# Part plan: a turn that makes its plan with the task tools, a btw and its branch, and the rail's Add drawer.
export FAKE_CLAUDE_FIXTURE=$fixtures/plan_tasks.ndjson FAKE_CLAUDE_ASIDE_FIXTURE=$fixtures/btw_tasks.ndjson
live_start seed_chat "$p_third"
open_canvas || fail "the canvas did not open from the Hub"
w0=win-$chat0

plan_has() { [ "$(q plan.get "{\"node_id\":$(last_reply)}" | jq length)" = "$1" ]; }
send "$p_plan"                                     # a turn that makes its plan with TaskCreate / TaskUpdate
wait_ok 15 asked "$p_plan" >/dev/null || fail "plan: the prompt was not sent"
wait_ok 15 plan_has 3 || fail "no 3-task plan from the task tools; plan: $(q plan.get "{\"node_id\":$(last_reply)}")"
wait_ok 15 last_reply_done || fail "plan turn did not finish"
wait_for "$w0/plan-pill" || fail "plan: the window shows no plan"
wait_still
# That its card shows on screen is gated by the gpui tests in crates/clerse-ui/src/app/workbench/tests: stream.rs (the
# window follows the reply) and items.rs (the card under a long reply is drawn); this shot is for a human look.
shot plan                                          # the plan turn's reply with its plan card

asides_done() { q aside.list '{"project_id":1}' | jq -e 'length == 1 and .[0].status == "done"' >/dev/null; }
keys -k Escape -s 300 B -s 600 why -k Return       # B: the btw panel; ask on the side
wait_for btw-panel || fail "btw: B opened no panel"
wait_ok 15 asides_done || fail "btw: no finished aside; asides: $(q aside.list '{"project_id":1}')"
sleep 0.5
shot btw
aside=$(q aside.list '{"project_id":1}' | jq '.[0].id')
count=$(list | jq length)
aside_branch=$(q aside.branch "{\"aside_id\":$aside}" | jq '.branch_node_id')
[ "$aside_branch" != null ] && [ -n "$aside_branch" ] || fail "aside.branch gave no branch"
until_ok $patience nodes_n_gt "$count" || fail "btw -> branch: no new nodes"
wait_for "win-$aside_branch" || fail "btw -> branch: its window is not drawn"
wait_still
until_ok $patience is_left_of "$w0" "win-$aside_branch" ||
  fail "btw -> branch: its window is not right of the chat"
shot btw-branch                                    # its branch window opens right of the chat, with its own plan card

# The rail's Add drawer (V7, UX `C.addView`): + opens it with Chat and View. Chat makes a new root chat
# (`branch.create`, the same call as over the socket) and selects it; View then opens an empty Views window in the
# selected chat's section, saved. (A View row for a chat that has Views only lights the window; the gpui tests cover it.)
root_count_is 1 || fail "drawer: there is more than one root chat before the drawer's Chat row"
from_drawer() { # from_drawer <row>: + , then that row (0 Chat, 1 View)
  click_on rail-New && wait_for "add-drawer/add-row-$1" || return
  [ "$1" = 1 ] || shot drawer
  click_on "add-drawer/add-row-$1"
}
from_drawer 0
until_ok $patience root_count_is 2 || fail "drawer: the Chat row did not make a root chat"
chat1=$(root_id 2)
wait_ui "any(.windows[]; .id == $chat1 and .selected)" || fail "drawer: the new chat is not drawn as the selected one"
chat1_views_open() { canvas_now | jq -e --argjson c "$chat1" '[.sections[]? | select(.root == $c)][0].windows[0].empty == true' >/dev/null; }
! chat1_views_open || fail "drawer: the new chat's Views window is open before View was picked"
from_drawer 1
until_ok $patience chat1_views_open || fail "drawer: the View row did not open the new chat's Views window: $(sections_now)"
wait_for "chat-section-$chat1/views-win-$chat1-1" || fail "drawer: the empty Views window is not drawn"
wait_still
shot drawer-view                                   # the new chat with its empty Views window
