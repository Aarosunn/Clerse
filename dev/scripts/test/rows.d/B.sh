# Batch B of the row-by-row pass (dev/scripts/test/rows.sh sources every dev/scripts/test/rows.d/*.sh): the P lane
# (projects, daemon contract, start-up, restart restore), the C lane (canvas) and the S lane (Hub, Settings,
# splash, rail, popups). Functions row_<ID> take the place of the table's "not automated" line for that row.
#
# Each row gets its own WORLD where it needs a known state: a world is a private data dir behind the same
# daemon socket, with the daemon and the app restarted on it (about 8 s). The main world is the session's own
# data dir, which the other rows use; rowhook_B puts it back before any row that is not batch B's.
#   main   the session's data dir (the earlier rows' chat, branches and Views)
#   pw     one project, one chat with one finished turn (the contract rows)
#   cw     one project, a bare New chat window (the camera rows)
#   sw     one project, one chat with a finished turn (section rows)
#   hw     one project with a chat, a finished turn and a pending permission card (Hub, Settings rows)
#   ew     no project at all (the empty Hub, the splash)
# Rows that touch the daemon only (the P lane) say so in their note: there is no window gesture to drive; their
# outcome is read over the socket, and the shot shows the window followed.

B_WORLD=main
B_IDS=" "

# b_world <name>: enter that world (a no-op when already in it). The app comes up on the Hub, the splash skipped.
b_world() {
  local w=$1
  [ "$B_WORLD" = "$w" ] && return 0
  live_stop_ui
  live_stop_daemon term
  sleep 0.5
  if [ "$w" = main ]; then export CLERSE_DATA_DIR=$live_work/data; else export CLERSE_DATA_DIR=$live_work/data-$w; mkdir -p "$CLERSE_DATA_DIR"; fi
  [ "$w" = main ] && B_RETURNED=1
  B_WORLD=$w
  live_start_daemon || return 1
  live_launch_ui || return 1
  sleep 1
}
# rowhook_B <id>: called by row() before every row; a row that is not batch B's finds the main world.
rowhook_B() {
  case "$B_IDS" in *" $1 "*) return 0 ;; esac
  b_world main
  # The app starts on the Hub: open the canvas of project 1 as reset_view does.
  if [ "$B_RETURNED" = 1 ]; then B_RETURNED=; hub_open; fi
}
B_RETURNED=
# b_register <id>...: rows this file owns.
b_register() { B_IDS+="$* "; }

# hub_open: the Hub's first canvas. A press opens the row that is lit and lights another one, so it takes one press or two:
# which, is seen before the first (an app that just started may have any row lit).
# tokens.rs: ACCENT, or PILL while the sidebar has the keys
ws_lit() { local at; at=$(a_box ws-row-0) && { a_colour_has "$at" 8a4a3b 20000 5 || a_colour_has "$at" 2d2826 20000 5; }; }
hub_open() {
  live_canvas_ready && return 0
  wait_rest ws-row-0 && live_still || not_ready "the Hub shows no canvas, or does not come to rest" || return
  ws_lit || { click_on ws-row-0 && until_ok 5 ws_lit; } || not_ready "a press on the Hub's first canvas did not light it" || return
  click_on ws-row-0 && until_ok 10 live_canvas_ready || not_ready "a press on the Hub's first canvas, which was lit, did not open it"
}
b_open_canvas() { hub_open && b_canvas_settled; }
# b_canvas_settled: the chat's head stands at its fresh place and the dissolve from the Hub has ended.
# With the motion on the mark of an empty chat never rests, so only the places of things are compared.
b_canvas_settled() { until_ok 8 live_canvas_ready && if [ -n "${LIVE_NO_MOTION:-}" ]; then live_still; else wait_still; fi || not_ready "the canvas is not on the screen, or does not come to rest"; }

# b_answer_cards: allow every pending permission card over the socket; true once no turn streams.
b_settle_turns() {
  local i rid n=${1:-40}
  [ -z "$real" ] || [ -n "${1:-}" ] || n=160 # a real model answers in seconds
  for i in $(seq "$n"); do
    [ "$(streaming_count)" = 0 ] && return 0
    for rid in $(q events.subscribe '{"project_id":1}' | jq -r '.[].request_id'); do
      q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"allow\"}" >/dev/null
    done
    sleep 0.5
  done
  return 1
}
# b_claude_saw <text>: the fake claude's stdin log holds the text; with --real the text is in what the real claude printed
# (its tool_result echoes the denial message), which the capped wrapper keeps in <out>/claude/claude-N.ndjson.
b_claude_saw() {
  if [ -n "$real" ]; then grep -qs -- "$1" "$live_out"/claude/claude-*.ndjson; else grep -q -- "$1" "$FAKE_CLAUDE_LOG" 2>/dev/null; fi
}
# b_cardp <word>: the prompt of a turn the row needs a permission card from. The fake replays one Write card for any text;
# with --real the prompt has to name the tool. Words use _ for spaces (no quotes inside the JSON).
b_cardp() {
  if [ -n "$real" ]; then echo "Use the Write tool to create card-$RANDOM.txt containing the word ${1//_/ }, then say done."; else echo "${1//_/ }"; fi
}
# b_turn <node_id> <prompt>: turn.send over the socket and settle it; prints the user node id.
b_turn() {
  local r u
  r=$(q turn.send "{\"node_id\":$1,\"prompt\":\"$2\"}")
  u=$(jq -r '.user_node.id // empty' <<<"$r")
  [ -n "$u" ] || { echo "turn.send gave: $r" >&2; return 1; }
  b_settle_turns >/dev/null || return 1
  echo "$u"
}
# b_reply_of <user node id>: the assistant node under it.
b_reply_of() { q node.list '{"project_id":1}' | jq ".[] | select(.parent_id == $1 and .role == \"assistant\") | .id" | head -1; }
b_restart_daemon() { live_stop_daemon kill; sleep 1; live_start_daemon; sleep 3; }
nj() { q node.list '{"project_id":1}' | jq -c "$1"; } # a jq expression over the project's nodes
# b_eq <what> <got> <want>: fail with both values when they differ.
b_eq() { [ "$2" = "$3" ] || { fail "$1: got $2, want $3"; return 1; }; }

# b_pw: the contract world: one project, one chat with one finished turn ("hello"); B_ROOT / B_USER / B_REPLY.
b_pw() {
  b_world pw || return 1
  if ! projects_are 1; then
    live_add_project || return 1
    # A new project shows a placeholder New chat; the root node exists once something is sent: make it here.
    B_ROOT=$(q branch.create '{"project_id":1}' | jq .id)
    B_USER=$(b_turn "$B_ROOT" hello) || { fail "the first turn did not settle"; return 1; }
  fi
  B_ROOT=$(root_id)
  B_USER=$(nj '[.[] | select(.role == "user")][0].id')
  B_REPLY=$(b_reply_of "$B_USER")
  [ -n "$B_REPLY" ] || { fail "no reply under the first message"; return 1; }
}

# ---------------------------------------------------------------- P lane: the daemon contract against the live daemon
b_register P1 P2 P3 P4 P5 P6 P7 P8 P9 P10 P11 P12 P13 P14 P15 P17 P18 P19 P20 P21 P22 P24

row_P1() { # a section layout is stored and returned whole
  b_pw || return 1
  local lay got
  lay='{"camera":{"x":-50,"y":-20,"zoom":0.7},"windows":[],"sections":[{"root":'$B_ROOT',"x":120,"y":80,"w":1250,"h":900,"chat_w":420,"col":{"split":{"dir":"column","share":0.4,"a":{"leaf":"chat"},"b":{"leaf":{"branch":99}}}},"tree":{"leaf":{"views":2}},"widths":[{"tile":"chat","w":420},{"tile":{"views":2},"w":620}],"windows":[{"id":1,"number":1,"name":"Notes","empty":false,"minimised":true,"used":1,"cards":[7],"tree":{"leaf":7}},{"id":2,"number":2,"name":"","empty":true,"minimised":false,"used":2}],"stacks":[{"tabs":[1,2],"shown":2}]}]}'
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  got=$(q canvas.get '{"project_id":1}')
  local norm='walk(if type == "number" then . + 0 else . end)'
  b_eq "canvas.get of what canvas.set stored" "$(jq -S -c "$norm" <<<"$got")" "$(jq -S -c "$norm" <<<"$lay")" || return 1
  row_msg="all section fields (size, chat_w, both trees, own widths, Views windows, stacks) came back; socket contract, no window gesture"
}
row_P2() { # a View holds one item; the same kind+title is one View; a newer diff replaces the older
  b_pw || return 1
  local a b c n
  a=$(q view.create '{"project_id":1,"node_id":'$B_REPLY',"item":{"kind":"file","title":"a.txt","path":"a.txt","text":"one"}}' | jq .id)
  b=$(q view.create '{"project_id":1,"node_id":'$B_REPLY',"item":{"kind":"file","title":"a.txt","path":"a.txt","text":"two"}}' | jq .id)
  b_eq "the same file twice is one View" "$b" "$a" || return 1
  c=$(q view.list '{"project_id":1}' | jq "[.[] | select(.id == $a)][0].item.text")
  b_eq "the newer edit replaces the content" "$c" '"two"' || return 1
  q view.create '{"project_id":1,"item":{"kind":"note","title":"n","text":"x"}}' >/dev/null
  q view.create '{"project_id":1,"item":{"kind":"note","title":"n","text":"x"}}' >/dev/null
  n=$(q view.list '{"project_id":1}' | jq '[.[] | select(.item.kind == "note")] | length')
  [ "$n" -ge 2 ] || { fail "two equal notes merged into $n View"; return 1; }
  q view.list '{"project_id":1}' | jq -e 'all(.[]; .item | type == "object")' >/dev/null || { fail "a View holds something other than one item"; return 1; }
  row_msg="same file twice = View $a with the newer text; two notes stay two Views; socket contract"
}
row_P3() { # a View records where it sits: in its chat's window or loose with x,y,w,h
  b_pw || return 1
  local id placed back
  id=$(q view.create '{"project_id":1,"node_id":'$B_REPLY',"item":{"kind":"note","title":"loose","text":"l"}}' | jq .id)
  placed=$(q view.update "{\"view_id\":$id,\"place\":{\"x\":300,\"y\":200,\"w\":400,\"h\":300}}" | jq -c .place)
  b_eq "place after view.update" "$placed" '{"x":300.0,"y":200.0,"w":400.0,"h":300.0}' || b_eq "place after view.update" "$placed" '{"x":300,"y":200,"w":400,"h":300}' || return 1
  b_restart_daemon
  q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $id) | .place.x == 300 and .place.w == 400" >/dev/null || { fail "the loose place did not survive a restart"; return 1; }
  back=$(q view.update "{\"view_id\":$id,\"tile\":true}" | jq -c '.place')
  b_eq "tile:true puts it back in the Views window" "$back" null || return 1
  row_msg="place {300,200,400,300} survived a daemon restart; tile:true cleared it; socket contract"
}
row_P4() { # an empty Views window persists
  b_pw || return 1
  q canvas.set '{"project_id":1,"layout":{"windows":[],"sections":[{"root":'$B_ROOT',"x":0,"y":0,"w":900,"h":700,"chat_w":450,"windows":[{"id":1,"empty":true}]}]}}' >/dev/null
  b_restart_daemon
  q canvas.get '{"project_id":1}' | jq -e '.sections[0].windows[0].empty == true' >/dev/null || { fail "the empty window was lost over a restart: $(q canvas.get '{"project_id":1}')"; return 1; }
  row_msg="an open, empty Views window persisted over a daemon restart; socket contract"
}
row_P5() { # closed and minimised Views stay listed with their state; reopening restores one
  b_pw || return 1
  local id st
  id=$(q view.create '{"project_id":1,"node_id":'$B_REPLY',"item":{"kind":"note","title":"states","text":"s"}}' | jq .id)
  for st in minimised closed; do
    q view.update "{\"view_id\":$id,\"state\":\"$st\"}" >/dev/null
    b_eq "view state $st listed" "$(q view.list '{"project_id":1}' | jq -r ".[] | select(.id == $id) | .state")" "$st" || return 1
  done
  q view.update "{\"view_id\":$id,\"state\":\"open\"}" >/dev/null
  b_eq "reopened" "$(q view.list '{"project_id":1}' | jq -r ".[] | select(.id == $id) | .state")" open || return 1
  q view.delete "{\"view_id\":$id}" >/dev/null
  q view.list '{"project_id":1}' | jq -e "all(.[]; .id != $id)" >/dev/null || { fail "a deleted View is still listed"; return 1; }
  q view.restore "{\"view_id\":$id}" >/dev/null
  q view.list '{"project_id":1}' | jq -e "any(.[]; .id == $id)" >/dev/null || { fail "view.restore did not bring it back"; return 1; }
  row_msg="minimised, closed, open listed in turn; delete hid it, restore brought it back; socket contract"
}
row_P6() { # an image View is created empty and filled later
  b_pw || return 1
  local id png='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='
  id=$(q view.create '{"project_id":1,"item":{"kind":"image","title":"pic"}}' | jq .id)
  [ -n "$id" ] && [ "$id" != null ] || { fail "an empty image View was refused: $(q_err view.create '{"project_id":1,"item":{"kind":"image","title":"pic"}}')"; return 1; }
  q view.update "{\"view_id\":$id,\"item\":{\"kind\":\"image\",\"title\":\"pic\",\"media_type\":\"image/png\",\"data\":\"$png\"}}" >/dev/null
  q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $id) | .item.data == \"$png\" and .item.media_type == \"image/png\"" >/dev/null || { fail "view.update did not fill the image"; return 1; }
  row_msg="empty image View $id created, then filled with media_type + data; socket contract"
}
row_P7() { # a reply's hidden flag is set and cleared; history sent to Claude unchanged
  b_pw || return 1
  local text
  text=$(nj ".[] | select(.id == $B_REPLY) | .content.text")
  q reply.update "{\"node_id\":$B_REPLY,\"hidden\":true}" >/dev/null
  b_eq "hidden set" "$(nj ".[] | select(.id == $B_REPLY) | .content.hidden")" true || return 1
  b_eq "reply text while hidden" "$(nj ".[] | select(.id == $B_REPLY) | .content.text")" "$text" || return 1
  q reply.update "{\"node_id\":$B_REPLY,\"hidden\":false}" >/dev/null
  b_eq "hidden cleared" "$(nj ".[] | select(.id == $B_REPLY) | (.content.hidden // false)")" false || return 1
  row_msg="hidden true then false; the reply text is byte-identical throughout; socket contract"
}
row_P8() { # an owner display edit; the original stays
  b_pw || return 1
  local text
  text=$(nj ".[] | select(.id == $B_REPLY) | .content.text")
  q reply.update "{\"node_id\":$B_REPLY,\"display_text\":\"my edit\"}" >/dev/null
  b_eq "display_text" "$(nj ".[] | select(.id == $B_REPLY) | .content.display_text")" '"my edit"' || return 1
  b_eq "original text kept" "$(nj ".[] | select(.id == $B_REPLY) | .content.text")" "$text" || return 1
  q reply.update "{\"node_id\":$B_REPLY,\"display_text\":\"\"}" >/dev/null
  b_eq "display_text cleared" "$(nj ".[] | select(.id == $B_REPLY) | (.content.display_text // null)")" null || return 1
  row_msg="display_text set and cleared; content.text unchanged; socket contract"
}
# b_branch: a branch under the first reply (draft filled by a turn); prints the branch user node.
b_branch() {
  local d
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
  b_turn "$d" "branch turn $RANDOM" >/dev/null || return 1
  echo "$d"
}
row_P9() { # a branch is docked or its own tile; the flag persists and undocks
  b_pw || return 1
  local br
  br=$(b_branch) || { fail "no branch"; return 1; }
  q branch.dock "{\"node_id\":$br,\"docked\":true}" >/dev/null
  b_restart_daemon
  b_eq "docked after a restart" "$(nj ".[] | select(.id == $br) | .content.docked")" true || return 1
  q branch.dock "{\"node_id\":$br,\"docked\":false}" >/dev/null
  b_eq "undocked" "$(nj ".[] | select(.id == $br) | (.content.docked // false)")" false || return 1
  q_err branch.dock "{\"node_id\":$B_ROOT,\"docked\":true}" | jq -e '.code == "bad_request"' >/dev/null || { fail "docking a root chat was not refused"; return 1; }
  row_msg="branch $br docked, still docked after a daemon restart, undocked; a root refused; socket contract"
}
row_P10() { # a retry replaces the turn; turn.restore brings the old one back, then the new one
  b_pw || return 1
  local a2 replaced=".content.replaced // false"
  a2=$(q turn.resend "{\"node_id\":$B_USER}" | jq -r .user_node.id)
  b_settle_turns >/dev/null || { fail "the retry did not settle"; return 1; }
  nj ".[] | select(.id == $a2) | .content.resend_of" | grep -qx "$B_USER" || { fail "the retry is no attempt of the message"; return 1; }
  b_eq "the first attempt is replaced" "$(nj ".[] | select(.id == $B_USER) | ($replaced)")" true || return 1
  q turn.restore "{\"node_id\":$B_USER}" >/dev/null
  b_eq "undo: the first attempt stands" "$(nj ".[] | select(.id == $B_USER) | ($replaced)")" false || return 1
  b_eq "undo: the retry is replaced" "$(nj ".[] | select(.id == $a2) | ($replaced)")" true || return 1
  q turn.restore "{\"node_id\":$a2}" >/dev/null
  b_eq "redo: the retry stands" "$(nj ".[] | select(.id == $a2) | ($replaced)")" false || return 1
  q turn.restore "{\"node_id\":$B_USER}" >/dev/null
  row_msg="retry $a2 replaced message $B_USER, undone, redone and undone again; socket contract"
}
row_P11() { # editing as a new version with empty text keeps the current one and adds an attempt at the same parent
  b_pw || return 1
  local before after r new
  before=$(nj '[.[] | select(.role == "user")] | length')
  r=$(q_err turn.resend "{\"node_id\":$B_USER,\"prompt\":\"\"}")
  jq -e '.code == "bad_request"' <<<"$r" >/dev/null || { b_settle_turns >/dev/null; fail "an empty prompt was not refused: ${r:-no error}"; return 1; }
  # the page's "new version with empty text" keeps the text: the daemon's call for that is a resend with no prompt
  new=$(q turn.resend "{\"node_id\":$B_USER}" | jq -r .user_node.id)
  b_settle_turns >/dev/null
  after=$(nj '[.[] | select(.role == "user")] | length')
  [ "$after" -gt "$before" ] || { fail "no attempt was added ($before -> $after)"; return 1; }
  b_eq "the attempt has the original text" "$(nj ".[] | select(.id == $new) | .content.text")" "$(nj ".[] | select(.id == $B_USER) | .content.text")" || return 1
  q turn.restore "{\"node_id\":$B_USER}" >/dev/null # the next rows send under the first attempt's reply; a replaced one refuses that
  row_msg="an empty prompt is refused ($r); a resend without prompt adds an attempt $new with the same text; socket contract"
}
row_P12() { # titles: a chat takes its first message, a user rename always wins
  b_pw || return 1
  local t
  t=$(nj ".[] | select(.id == $B_ROOT) | .content.title")
  [ -n "$t" ] && [ "$t" != null ] || { fail "the chat has no auto title after a turn: $t"; return 1; }
  [ "$(jq -r 'length' <<<"$t")" -le 80 ] || { fail "auto title over 80 chars"; return 1; }
  q chat.update "{\"node_id\":$B_ROOT,\"title\":\"Mine\",\"by\":\"owner\"}" >/dev/null
  b_turn "$B_REPLY" "another one" >/dev/null || return 1
  b_eq "the owner's title after another turn" "$(nj ".[] | select(.id == $B_ROOT) | .content.title")" '"Mine"' || return 1
  q chat.update "{\"node_id\":$B_ROOT,\"title\":\"Agent\",\"by\":\"agent\"}" >/dev/null
  b_eq "an agent write does not replace the owner's" "$(nj ".[] | select(.id == $B_ROOT) | .content.title")" '"Mine"' || return 1
  row_msg="auto title $t; owner rename survived a later turn and an agent write; socket contract"
}
row_P13() { # description: owner writes; the agent may not replace it; a branch takes one from its first message
  b_pw || return 1
  local br d
  q chat.update "{\"node_id\":$B_ROOT,\"description\":\"owner words\",\"by\":\"owner\"}" >/dev/null
  q chat.update "{\"node_id\":$B_ROOT,\"description\":\"agent words\",\"by\":\"agent\"}" >/dev/null
  b_eq "owner description kept" "$(nj ".[] | select(.id == $B_ROOT) | .content.description")" '"owner words"' || return 1
  br=$(b_branch) || { fail "no branch"; return 1; }
  d=$(nj ".[] | select(.id == $br) | .content.description")
  [ -n "$d" ] && [ "$d" != null ] || { fail "the new branch has no description"; return 1; }
  row_msg="owner description not replaced by an agent write; new branch $br described: $d; socket contract"
}
row_P14() { # a closed chat is stored closed (and its window leaves the canvas); reopened it comes back
  b_pw || return 1
  b_open_canvas
  local a b
  a=$(snap p14-a)
  q chat.canvas "{\"node_id\":$B_ROOT,\"off_canvas\":true}" >/dev/null
  sleep 2
  b_restart_daemon
  b_eq "off_canvas after a daemon restart" "$(nj ".[] | select(.id == $B_ROOT) | .content.off_canvas")" true || return 1
  sleep 3
  b=$(snap p14-b)
  [ "$(ae "$a" "$b")" -gt 2000 ] || { fail "the chat window is still on the canvas after chat.canvas true ($(ae "$a" "$b") px differ)"; return 1; }
  q chat.canvas "{\"node_id\":$B_ROOT,\"off_canvas\":false}" >/dev/null
  b_eq "reopened" "$(nj ".[] | select(.id == $B_ROOT) | (.content.off_canvas // false)")" false || return 1
  sleep 2
  row_msg="closed chat stayed closed over a restart and its window left the screen ($(ae "$a" "$b" || true) px); reopened"
}
row_P15() { # /clear: branches detach as their own chats; Views stay; title reset
  b_pw || return 1
  local br n
  br=$(b_branch) || { fail "no branch"; return 1; }
  n=$(q view.create '{"project_id":1,"node_id":'$B_REPLY',"item":{"kind":"note","title":"stays","text":"s"}}' | jq .id)
  q chat.clear "{\"node_id\":$B_ROOT}" | jq -e '.session_epoch >= 1' >/dev/null || { fail "chat.clear gave no new epoch"; return 1; }
  nj ".[] | select(.id == $br) | .parent_id == null and .content.detached_from == $B_ROOT" | grep -qx true || { fail "branch $br did not detach: $(nj ".[] | select(.id == $br) | {parent_id, d: .content.detached_from}")"; return 1; }
  q view.list '{"project_id":1}' | jq -e "any(.[]; .id == $n)" >/dev/null || { fail "a View went with /clear"; return 1; }
  row_msg="chat.clear: epoch up, branch $br is a root with detached_from = $B_ROOT, the View stays; socket contract"
}
row_P17() { # btw: list, delete with restore, branch
  b_pw || return 1
  local a
  a=$(q aside.ask "{\"node_id\":$B_REPLY,\"prompt\":\"why\"}" | jq .id)
  local i
  for i in $(seq 40); do [ "$(q aside.list '{"project_id":1}' | jq -r ".[] | select(.id == $a) | .status")" = done ] && break; sleep 0.5; done
  b_eq "the aside finished" "$(q aside.list '{"project_id":1}' | jq -r ".[] | select(.id == $a) | .status")" done || return 1
  q aside.delete "{\"aside_id\":$a}" >/dev/null
  q aside.list '{"project_id":1}' | jq -e "all(.[]; .id != $a)" >/dev/null || { fail "a deleted aside is still listed"; return 1; }
  q aside.restore "{\"aside_id\":$a}" >/dev/null
  q aside.list '{"project_id":1}' | jq -e "any(.[]; .id == $a)" >/dev/null || { fail "restore did not bring it back"; return 1; }
  q aside.branch "{\"aside_id\":$a}" | jq -e '.branch_node_id != null' >/dev/null || { fail "aside.branch made no branch"; return 1; }
  b_settle_turns >/dev/null
  row_msg="aside $a: listed, deleted, restored, turned into a branch; socket contract"
}
row_P18() { # deny with a written reason reaches claude as the tool's denial message
  b_pw || return 1
  local rid d i
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
  q turn.send "{\"node_id\":$d,\"prompt\":\"$(b_cardp deny_me)\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  rid=$(q events.subscribe '{"project_id":1}' | jq -r '.[0].request_id')
  q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"deny\",\"message\":\"too risky today\"}" >/dev/null
  for i in $(seq 20); do b_claude_saw 'too risky today' && break; sleep 0.5; done
  b_claude_saw 'too risky today' || { fail "the reason is not in what claude received"; return 1; }
  b_settle_turns >/dev/null
  row_msg="deny with message: the fake CLI's stdin holds the reason; socket contract"
}
row_P19() { # collections: Inbox first, add, delete (canvases go to Inbox), reorder
  b_pw || return 1
  local c1 c2
  c1=$(q collection.add '{"name":"Alpha"}' | jq .id)
  c2=$(q collection.add '{"name":"Beta"}' | jq .id)
  b_eq "list order" "$(q collection.list '{}' | jq -c '[.[].name]')" '["Inbox","Alpha","Beta"]' || return 1
  q collection.move "{\"collection_id\":$c2,\"to\":1}" >/dev/null
  b_eq "after >>/<<" "$(q collection.list '{}' | jq -c '[.[].name]')" '["Inbox","Beta","Alpha"]' || return 1
  q project.update "{\"project_id\":1,\"collection_id\":$c1}" >/dev/null
  q collection.delete "{\"collection_id\":$c1}" >/dev/null
  b_eq "the canvas went to the Inbox" "$(q project.list '{}' | jq '.[0].collection_id // 1')" 1 || return 1
  local kept; kept=$(q collection.list '{}')
  q_err collection.delete '{"collection_id":1}' | jq -e '.code == "inbox_locked"' >/dev/null || { fail "deleting the Inbox was not refused"; return 1; }
  b_eq "the collections after that" "$(q collection.list '{}')" "$kept" || return 1
  b_eq "the first one" "$(jq -r '.[0].name' <<<"$kept")" Inbox || return 1
  row_msg="add, reorder, delete moved the canvas to Inbox; Inbox first and not deletable; socket contract"
}
row_P20() { # sending in an archived canvas restores it; opening does not
  b_pw || return 1
  q project.update '{"project_id":1,"state":"archived"}' >/dev/null
  q node.list '{"project_id":1}' >/dev/null
  b_eq "archived after update" "$(q project.list '{}' | jq -r '.[0].state')" archived || return 1
  b_turn "$B_REPLY" "wake up" >/dev/null || return 1
  b_eq "a send restores the canvas" "$(q project.list '{}' | jq -r '.[0].state // "active"')" active || return 1
  row_msg="archived canvas stayed archived until a send, then active; socket contract"
}
row_P21() { # always-allow rules: listed, removed, restored
  b_pw || return 1
  local d rid id
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
  q turn.send "{\"node_id\":$d,\"prompt\":\"$(b_cardp always)\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  rid=$(q events.subscribe '{"project_id":1}' | jq -r '.[0].request_id')
  q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"allow_always\"}" >/dev/null
  b_settle_turns >/dev/null
  id=$(q allow_rule.list '{}' | jq '.[0].id')
  [ -n "$id" ] && [ "$id" != null ] || { fail "allow_always stored no rule"; return 1; }
  q allow_rule.delete "{\"rule_id\":$id}" >/dev/null
  q allow_rule.list '{}' | jq -e "all(.[]; .id != $id)" >/dev/null || { fail "the rule is still listed after delete"; return 1; }
  q allow_rule.restore "{\"rule_id\":$id}" >/dev/null
  q allow_rule.list '{}' | jq -e "any(.[]; .id == $id)" >/dev/null || { fail "restore did not bring the rule back"; return 1; }
  q allow_rule.delete "{\"rule_id\":$id}" >/dev/null # leave no rule: later rows want their cards
  row_msg="allow_always made rule $id for $(q allow_rule.list '{}' | jq -r '.[0].tool'); delete removed, restore brought it back with the same id; socket contract"
}
row_P22() { # cost report over 30 days
  b_pw || return 1
  local r
  r=$(q usage.cost '{"days":30}')
  jq -e '(.days | length) == 30 and (.total_usd | type == "number") and (.by_canvas | type == "array") and (.by_model | type == "array") and (.by_chat | type == "array")' <<<"$r" >/dev/null || { fail "cost report shape: $(jq -c 'keys' <<<"$r")"; return 1; }
  q_err usage.cost '{"days":0}' | jq -e '.code == "bad_request"' >/dev/null || { fail "days 0 was not refused"; return 1; }
  row_msg="30 day entries, by_canvas / by_chat / by_model arrays, total $(jq .total_usd <<<"$r"); days 0 refused; socket contract"
}
row_P24() { # approval timeout and the on-timeout action
  b_pw || return 1
  q settings.set '{"scope":"global","key":"permission_on_timeout","value":"stop"}' >/dev/null
  b_eq "stored" "$(q settings.get '{"scope":"global","key":"permission_on_timeout"}')" '"stop"' || return 1
  q_err settings.set '{"scope":"global","key":"permission_on_timeout","value":"maybe"}' | jq -e '.code == "bad_request"' >/dev/null || { fail "an unknown action was accepted"; return 1; }
  q settings.set '{"scope":"global","key":"permission_on_timeout","value":null}' >/dev/null
  local d i left r end ends=
  for i in $(q allow_rule.list '{}' | jq '.[].id'); do q allow_rule.delete "{\"rule_id\":$i}" >/dev/null; done
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
  q turn.send "{\"node_id\":$d,\"prompt\":\"$(b_cardp window)\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  left=$(q events.subscribe '{"project_id":1}' | jq '(.[0].deadline_ms - .[0].requested_at) / 1000')
  b_settle_turns >/dev/null
  # and it fires: with 2 s, once as told to stop, once as told to go on
  for i in '"stop"' null; do
    end='["done","completed","timed_out"]'; [ "$i" = null ] || end='["error","cancelled","timed_out"]'
    q settings.set "{\"scope\":\"global\",\"key\":\"permission_on_timeout\",\"value\":$i}" >/dev/null
    q settings.set '{"scope":"global","key":"permission_timeout_secs","value":2}' >/dev/null
    d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
    r=$(q turn.send "{\"node_id\":$d,\"prompt\":\"$(b_cardp window)\"}" | jq .assistant_node.id)
    until_ok 15 streaming_is0; pending_is 0 && streaming_is0; local over=$?
    q settings.set '{"scope":"global","key":"permission_timeout_secs","value":null}' >/dev/null
    q settings.set '{"scope":"global","key":"permission_on_timeout","value":null}' >/dev/null
    [ "$over" = 0 ] || { b_settle_turns >/dev/null; fail "with a timeout of 2 s ($i) the turn still waited after 15 s"; return 1; }
    b_eq "the turn whose card ran out ($i)" "$(nj ".[] | select(.id == $r) | [.status, .content.end, .content.tools[0].permission.outcome]")" "$end" || return 1
    ends+=" $i: $end"
  done
  row_msg="junk refused; a card carries a ${left}s window (default 60); a timeout of 2 s fired:$ends"
}

# ---------------------------------------------------------------- text on the screen
# ocr <png> [WxH+X+Y]: the text of a shot (or a crop of it), upscaled and inverted for tesseract (light text on dark).
ocr() {
  local png=$1 crop=${2:-} tmp=$live_work/ocr.png
  if [ -n "$crop" ]; then magick "$png" -crop "$crop" +repage -resize 300% -colorspace Gray -negate -normalize "$tmp"
  else magick "$png" -resize 200% -colorspace Gray -negate -normalize "$tmp"; fi
  tesseract "$tmp" - --psm 6 2>/dev/null
}
# screen_has <text> [crop]: a shot taken now holds the text (case ignored, spaces squeezed).
screen_has() {
  local png=$live_work/has.png
  capture "$png" || return 1
  ocr "$png" "${2:-}" | tr -s ' \n' ' ' | grep -qiF -- "$1"
}
# screen_match <ERE> [crop]: the same with a regular expression (the OCR drops spaces now and then).
screen_match() {
  local png=$live_work/has.png
  capture "$png" || return 1
  ocr "$png" "${2:-}" | tr -s ' \n' ' ' | grep -qiE -- "$1"
}
b_match() { b_wiggle; sleep 0.2; screen_match "$@"; }
# screen_text [crop]: the text on the screen now (one line), for a failure message.
screen_text() { capture "$live_work/has.png"; ocr "$live_work/has.png" "${1:-}" | tr -s ' \n' ' ' | cut -c1-300; }
# Regions of the Hub (1600x1000): the sidebar, the page title row, the centre of an empty list, the status line.
H_SIDE=240x420+0+0 H_TITLE=700x70+250+70 H_EMPTY=700x130+560+250 H_FOOT=700x40+250+945
hub_up() { screen_has Collections "$H_SIDE"; }
# wait_text <seconds> <text> [crop]
# A frame is drawn only while input comes (headless sway), so each try wiggles the pointer first.
b_wiggle() { pointer_move 700 700 >/dev/null 2>&1; pointer_move 720 700 >/dev/null 2>&1; }
b_has() { b_wiggle; sleep 0.2; screen_has "$@"; }
wait_text() { until_ok "$1" b_has "$2" "${3:-}"; }
# toast_says <text>: a shot taken at once (a toast stays 3.2 s, reading it takes longer) holds the text.
H_TOAST=360x46+620+894 # centred, 62 px up
toast_says() {
  capture "$live_work/toast.png" || return 1
  ocr "$live_work/toast.png" "$H_TOAST" | tr -s ' \n' ' ' | grep -qiF -- "$1"
}
# hclick <x> <y> <check...>: one click, and the check passes.
hclick() { local x=$1 y=$2; shift 2; gesture "$@" -- pc "$x" "$y" 0.6; }

# ---------------------------------------------------------------- worlds for the Hub and Settings rows
# b_hw: three canvases (project 1 holds a chat with a finished turn), the Collections Alpha, the app on the Hub.
b_hw() {
  b_world hw || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 3; then
    local n
    for n in alpha beta gamma; do mkdir -p "$live_work/canvas-$n"; q project.add "{\"path\":\"$live_work/canvas-$n\"}" >/dev/null; done
    B_ROOT=$(q branch.create '{"project_id":1}' | jq .id)
    b_turn "$B_ROOT" hello >/dev/null || { fail "the hub world's first turn did not settle"; return 1; }
  fi
  local id
  for id in $(q project.list '{}' | jq '.[] | select(.state == "archived") | .id'); do # what an earlier row archived
    q project.update "{\"project_id\":$id,\"state\":\"active\"}" >/dev/null
  done
  # A fresh app starts on the Hub: the previous row may have left a canvas or a sheet. It also reads the canvas
  # list when it connects, and the daemon sends no event for a canvas another client adds.
  live_stop_ui; live_launch_ui || return 1; sleep 1
  live_still || { fail "the Hub never stood still"; return 1; }
  wait_text 6 Collections "$H_SIDE" || { fail "the Hub is not up: $(screen_text)"; return 1; }
  keys -k Escape -s 300
}
b_ew() { b_world ew || return 1; pointer_start >/dev/null 2>&1 || true; if ! hub_up; then live_stop_ui; live_launch_ui || return 1; sleep 1; fi; }

b_register S2 S5 S6 S8 S9 S11 S12 S17 S18 S19 S20 S21 S23 S24

row_S8() { # no canvas: the Hub says so; Canvas row says "No canvas yet: + New adds one"
  b_ew || return 1
  screen_has "No canvases yet" "$H_EMPTY" || { fail "the empty Recent list does not say \"No canvases yet\": $(screen_text)"; return 1; }
  screen_has "Open a folder to start" "$H_EMPTY" || { fail "the hint line is missing: $(screen_text)"; return 1; }
  hclick 77 929 toast_says "No canvas yet" || { fail "the Canvas row said nothing: $(ocr "$live_work/toast.png" "$H_TOAST")"; return 1; }
  row_msg="empty Hub: \"No canvases yet / Open a folder to start your first chat\"; the Canvas row says \"No canvas yet\""
}
row_S19() { # the four empty states
  b_ew || return 1
  screen_has "No canvases yet" "$H_EMPTY" || { fail "Recent: $(screen_text)"; return 1; }
  hclick 77 183 wait_text 2 "Nothing archived" "$H_EMPTY"; wait_text 3 "Nothing archived" "$H_EMPTY" || { fail "Archive: $(screen_text)"; return 1; }
  hclick 71 262 wait_text 2 "No canvases in" "$H_EMPTY"; wait_text 3 "No canvases in Inbox" "$H_EMPTY" || { fail "collection: $(screen_text)"; return 1; }
  screen_has "Select canvases in Recent" "$H_EMPTY" || { fail "collection hint: $(screen_text)"; return 1; }
  pc 77 145 1
  row_msg="Recent, Archive and a collection each say their empty text (OCR); the filter state is in S18"
}
# b_launch_splash: the app started WITHOUT the key that skips the splash (live_launch_ui sends it).
b_launch_splash() {
  live_stop_ui
  pointer_start || return 1
  : >"$live_work/ui.pid"
  cat >"$live_work/launch-splash.sh" <<EOS
#!/usr/bin/env bash
cd "$live_work/project"
printf '%s\n' "\$\$" >"$live_work/ui.pid"
export CLERSE_SOCKET="$CLERSE_SOCKET" CLERSE_DATA_DIR="$CLERSE_DATA_DIR" CLERSE_TRANSCRIPTS_DIR="$CLERSE_TRANSCRIPTS_DIR" CLERSE_TASKS_DIR="$CLERSE_TASKS_DIR" CLERSE_CLAUDE_BIN="$CLERSE_CLAUDE_BIN" CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none
exec "$live_bin/clerse" --home
EOS
  swaymsg -q exec "bash $live_work/launch-splash.sh >>$live_work/ui.log 2>&1"
  until_ok 15 bash -c "swaymsg -t get_tree | grep -q '\"app_id\": \"clerse\"'" || return 1
  live_ui_pid=$(<"$live_work/ui.pid")
}
row_S6() { # after the splash the app shows the Hub
  b_ew || return 1
  b_launch_splash || { fail "no window"; return 1; }
  sleep 1
  hub_up && { fail "the Hub was already up 1 s after launch (no splash)"; return 1; }
  keys -k space; sleep 2
  wait_text 4 Collections "$H_SIDE" || { fail "no Hub after the splash was skipped: $(screen_text)"; return 1; }
  row_msg="1 s after launch the splash covers the Hub; a key skips it and the Hub (Search Recent) shows"
}
row_S5() { # the splash: still up after 1 s, skipped by a key; also skipped by a click
  b_ew || return 1
  b_launch_splash || { fail "no window"; return 1; }
  sleep 1.2
  local a b
  a=$(snap sp-a); sleep 1.2; b=$(snap sp-b)
  [ "$(ae "$a" "$b")" -gt 100 ] || { fail "the splash did not animate between 1.2 s and 2.4 s ($(ae "$a" "$b") px)"; return 1; }
  hub_up && { fail "the Hub showed during the splash"; return 1; }
  pointer_click 800 500; sleep 0.5
  wait_text 6 Collections "$H_SIDE" || { fail "a click did not skip the splash: $(screen_text)"; return 1; }
  row_msg="the splash animated for at least 2.4 s with no Hub behind it; a click skipped it and the Hub came up"
}

# ---------------------------------------------------------------- Hub list rows (world hw: canvases alpha, beta, gamma + the first project)
b_register S9 S11 S12 S17 S18 S20 S21 S22 S23 S24
H_FIRST_ROW_Y=262
row_S9() { # the sidebar: New, Recent, Archive, Collections with Inbox, Waiting, Canvas, the daemon line with counts
  b_hw || return 1
  local t
  wait_text 4 Collections "$H_SIDE" || { fail "no Hub: $(screen_text)"; return 1; }
  for t in Recent Archive Inbox "New collection"; do screen_has "$t" "$H_SIDE" || { fail "the sidebar has no \"$t\": $(screen_text "$H_SIDE")"; return 1; }; done
  screen_has "Waiting" "240x120+0+860" && screen_has "Canvas" "240x120+0+860" || { fail "no Waiting / Canvas row: $(screen_text 240x120+0+860)"; return 1; }
  screen_has "Daemon running" "240x80+0+940" || { fail "no daemon line: $(screen_text 240x80+0+940)"; return 1; }
  screen_has "3 canvases" "240x80+0+940" || { fail "the daemon line does not count 3 canvases: $(screen_text 240x80+0+940)"; return 1; }
  row_msg="sidebar rows by OCR: Recent, Archive, Inbox, New collection, Waiting, Canvas and 'Daemon running, 3 canvases'"
}
row_S11() { # [ collapses the sidebar and the choice is saved; [ again opens it
  b_hw || return 1
  keys '[' ; sleep 1
  wait_text 3 Collections "$H_SIDE" && { fail "the sidebar did not collapse after ["; return 1; }
  live_shot rows/S11-collapsed.png
  keys '[' ; sleep 1
  wait_text 4 Collections "$H_SIDE" || { fail "[ again did not open the sidebar"; return 1; }
  row_msg="[ hid the sidebar (no 'Collections' text), [ showed it again"
}
row_S12() { # ctrl h / ctrl l: the sidebar and the list take the keys
  b_hw || return 1
  keys -M ctrl h -m ctrl -s 300 j -s 300 -k Return; sleep 1
  wait_text 4 "Archive" "$H_TITLE" || { fail "ctrl h, j, Enter did not open Archive: $(screen_text "$H_TITLE")"; return 1; }
  keys -M ctrl h -m ctrl -s 300 k -s 300 -k Return; sleep 1
  wait_text 4 "Recent" "$H_TITLE" || { fail "ctrl h, k, Enter did not go back to Recent: $(screen_text "$H_TITLE")"; return 1; }
  keys -M ctrl l -m ctrl -s 300; sleep 0.5
  row_msg="ctrl h + j + Enter opened Archive, ctrl h + k + Enter went back to Recent (title row by OCR)"
}
row_S17() { # click selects, click again opens the canvas
  b_hw || return 1
  local a b
  wait_rest ws-row-1 || { fail "the Hub lists no second canvas"; return 1; }
  keys -k k -k k -k k -k k; sleep 0.5 # the first row is lit: a click on a lit row opens it
  a=$(snap s17-a)
  click_on ws-row-1; sleep 1
  b=$(snap s17-b)
  [ "$(ae "$a" "$b")" -gt 200 ] || { fail "the first click changed nothing ($(ae "$a" "$b") px)"; return 1; }
  hub_up || { fail "the first click already left the Hub"; return 1; }
  click_on ws-row-1; sleep 1.5
  live_still
  hub_up && { fail "the second click left the Hub up"; return 1; }
  screen_has "canvas-" "500x50+573+12" || { fail "no canvas crumb after the second click: $(screen_text 500x50+573+12)"; return 1; }
  row_msg="one click selected the row (screen changed, Hub stays), the second opened the canvas"
  keys -k Tab -s 600 # back to the Hub for the next rows
}
row_S18() { # / filters the list by name
  b_hw || return 1
  local f0 f1 f2
  keys -k Escape -s 300; f0=$(screen_text "$H_FOOT")
  keys / -s 400 beta; sleep 1
  until_ok 4 b_match "1 ?of ?[0-9]" "$H_FOOT" || { fail "filter beta: footer says $(screen_text "$H_FOOT"); was $f0"; return 1; }
  f1=$(screen_text "$H_FOOT")
  keys -k Escape -s 400; sleep 1; b_wiggle; sleep 0.5
  f2=$(screen_text "$H_FOOT")
  [ "$f2" = "$f0" ] || { fail "Esc did not clear the filter: footer was '$f0', now '$f2'"; return 1; }
  keys / -s 400 zzqq; sleep 1
  wait_text 4 "No canvases match" "$H_EMPTY" || { fail "a filter with no match: $(screen_text "$H_EMPTY")"; return 1; }
  keys -k Escape -s 400
  row_msg="/ beta: footer '$f1' (was '$f0'); Esc restored it; / zzqq shows No canvases match (OCR)"
}
row_S20() { # space marks, v a range, x cuts, Esc clears
  b_hw || return 1
  keys -k Escape -s 200 j -s 200 -k space -s 400; sleep 0.8
  wait_text 3 "marked" "$H_FOOT" || { fail "space marked nothing: footer $(screen_text "$H_FOOT")"; return 1; }
  keys v -s 300 j -s 300 -k space -s 300; sleep 0.5
  keys x -s 300; sleep 0.8
  wait_text 3 "cut" "$H_FOOT" || { fail "x cut nothing: footer $(screen_text "$H_FOOT")"; return 1; }
  keys -k Escape -s 300; sleep 0.8
  wait_text 3 "Recent" "$H_FOOT" || { fail "the status line cannot be read: $(screen_text "$H_FOOT")"; return 1; }
  screen_has "marked" "$H_FOOT" && { fail "Esc left marks: $(screen_text "$H_FOOT")"; return 1; }
  row_msg="space showed 'marked', x showed 'cut', Esc cleared both from the status line (OCR)"
}
row_S21() { # d d archives the cursor's canvas (a running chat refuses)
  b_hw || return 1
  keys -k Escape -s 300 j j -s 300 -k space -s 300 d -s 200 d; sleep 1.5
  local n
  n=$(q project.list '{}' | jq '[.[] | select(.state == "archived")] | length')
  [ "$n" -ge 1 ] || { fail "d d archived nothing; states: $(q project.list '{}' | jq -c '[.[] | .state]')"; return 1; }
  row_msg="d d archived $n canvas(es); states $(q project.list '{}' | jq -c '[.[] | .state // "active"]')"
}
row_S22() { # u in the Hub takes the archive back
  b_hw || return 1
  keys -k Escape -s 300 j j -s 300 -k space -s 300 d -s 200 d; sleep 1.5
  [ "$(q project.list '{}' | jq '[.[] | select(.state == "archived")] | length')" -ge 1 ] || { fail "d d archived nothing, so there is nothing for u to take back"; return 1; }
  keys u; sleep 1.5
  [ "$(q project.list '{}' | jq '[.[] | select(.state == "archived")] | length')" = 0 ] || { fail "u did not restore: $(q project.list '{}' | jq -c '[.[] | .state]')"; return 1; }
  row_msg="d d archived a canvas, u un-archived it"
}
row_S23() { # on a collection: < < / > > reorder, d d deletes (canvases go to Inbox)
  b_hw || return 1
  q collection.add '{"name":"Alpha"}' >/dev/null; q collection.add '{"name":"Beta"}' >/dev/null
  sleep 1
  keys -M ctrl h -m ctrl -s 300 j j j -s 300; sleep 0.5 # Recent, Archive, Inbox, Alpha; no Enter: it hands the keys back to the list
  keys -k greater -s 200 -k greater; sleep 1.2
  [ "$(q collection.list '{}' | jq -c '[.[].name]')" = '["Inbox","Beta","Alpha"]' ] || { fail "> > did not move Alpha down: $(q collection.list '{}' | jq -c '[.[].name]')"; return 1; }
  keys -k less -s 200 -k less; sleep 1.2
  [ "$(q collection.list '{}' | jq -c '[.[].name]')" = '["Inbox","Alpha","Beta"]' ] || { fail "< < did not move it back: $(q collection.list '{}' | jq -c '[.[].name]')"; return 1; }
  keys d -s 200 d; sleep 1.2
  [ "$(q collection.list '{}' | jq -c '[.[].name]')" = '["Inbox","Beta"]' ] || { fail "d d did not delete Alpha: $(q collection.list '{}' | jq -c '[.[].name]')"; return 1; }
  row_msg="> > moved Alpha down, < < back, d d deleted it; the list stayed Inbox-first"
}
row_S24() { # drag a row onto a collection
  b_hw || return 1
  q collection.add '{"name":"Dropbox"}' >/dev/null
  sleep 1.5
  local cid before
  cid=$(q collection.list '{}' | jq '.[] | select(.name == "Dropbox") | .id')
  keys -k Escape -s 300
  local y
  for y in 338 300 376; do
    pointer_drag 340 $((H_FIRST_ROW_Y + 40)) 60 $y; sleep 1.2
    [ "$(q project.list '{}' | jq "[.[] | select((.collection_id // 1) == $cid)] | length")" -ge 1 ] && break
  done
  [ "$(q project.list '{}' | jq "[.[] | select((.collection_id // 1) == $cid)] | length")" -ge 1 ] || { fail "no canvas moved into Dropbox by the drag"; return 1; }
  row_msg="a row dragged onto the Dropbox collection was moved there (collection_id $cid)"
}

# ---------------------------------------------------------------- canvas rows (world cw: one project, the bare New chat window)
b_register C1 C3 C6 C7 C10 C12 C13 C14 C18 C11 C19 C20 C32
B_CAM='{"project_id":1,"layout":{"camera":{"x":-102.4444580078125,"y":-11.333333015441896,"zoom":0.8999999761581421},"windows":[]}}'
# b_cw [fresh]: the project's bare canvas at the home camera. `fresh` resets the saved layout and relaunches the app.
b_cw() {
  b_world cw || return 1
  pointer_start >/dev/null 2>&1 || true
  projects_are 1 || live_add_project || return 1
  if [ "${1:-}" = fresh ] || hub_up; then
    live_stop_ui # first: the app saves its own camera when it goes, over what is set here
    q canvas.set "$B_CAM" >/dev/null
    live_launch_ui || return 1; sleep 1
    b_open_canvas
  else
    b_canvas_settled || return 1
  fi
}
zoom_now() { cvs | jq '.camera.zoom'; }
zoom_within() { awk -v z="$(zoom_now)" -v a="$1" -v b="$2" 'BEGIN { exit !(z >= a && z <= b) }'; }
b_clicks() { # b_clicks <x> <y> <n>: n quick clicks at one spot
  local i
  pointer_hover "$1" "$2"; sleep 0.4
  for i in $(seq "$3"); do pointer_down; pointer_up; sleep 0.35; done
}
row_C1() { # zoom stays within 0.2 - 2.0
  b_cw fresh || return 1
  local hz
  hz=$(zoom_now)
  zoom_within 0.78 0.92 || { fail "home zoom of a fresh canvas: got $hz, want ~0.83 (fit on open)"; return 1; }
  b_clicks 942 966 26; sleep 2
  local top bottom
  top=$(zoom_now)
  b_clicks 841 966 36; sleep 2
  bottom=$(zoom_now)
  zoom_within 0.2 0.2001 || { fail "the + button stopped at zoom $top (row: 2.0) and - at $bottom (row: 0.2); camera.rs ZOOM_MAX/MIN say 2.0/0.2 but Camera::zoom_about in canvas/paint.rs clamps to 0.25..3.0"; return 1; }
  [ "$top" = 2 ] || [ "$top" = 2.0 ] || { fail "+ stopped at $top, not 2.0"; return 1; }
  row_msg="home zoom $hz; + stopped at 2.0 and - at 0.2 (bottom-bar clicks, saved zoom from canvas.get); ctrl+wheel not driven"
}
row_C3() { # the bottom bar holds Focus and the zoom only
  b_cw fresh || return 1
  local t
  t=$(screen_text 460x50+570+940); local t2; t2=$(screen_text 120x40+700+942); t="$t $t2"
  grep -qiE 'f.?o?cus|focu' <<<"$t" || { fail "no Focus in the bar: $t"; return 1; }
  grep -q '%' <<<"$t" || { fail "no zoom % in the bar: $t"; return 1; }
  grep -qiE 'section|tidy' <<<"$t" && { fail "the bar still holds Section or Tidy: $t"; return 1; }
  row_msg="bar text (OCR): $t"
}
row_C6() { # the 24 px dot grid: the dots repeat every 24 x zoom px
  b_cw fresh || return 1
  sleep 1
  capture "$live_work/c6.png"
  local r
  r=$(python3 -I - "$live_work/c6.png" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("L")
w = [sum(im.getpixel((x, y)) for y in range(200, 700, 1)) / 500 for x in range(90, 400)]
m = sum(w) / len(w)
v = [a - m for a in w]
c = {L: sum(v[i] * v[i + L] for i in range(len(v) - L)) / (len(v) - L) for L in range(10, 60)}
# 21.6 px falls between two whole lags, so twice it (43.2) can score higher: take the first lag near the best.
top = max(c.values())
first = next(L for L in sorted(c) if c[L] > 0.6 * top)
lag = max(range(first, first + 3), key=c.get)
spread = max(w) - min(w)
print(lag, round(spread, 2))
PY
  )
  read -r lag spread <<<"$r"
  local z exp
  z=$(zoom_now)
  exp=$(awk -v z="$z" 'BEGIN { printf "%.1f", 24 * z }')
  awk -v l="$lag" -v z="$z" -v s="$spread" 'BEGIN { d = l - 24 * z; if (d < 0) d = -d; exit !(d <= 1.5 && s > 0.3) }' || { fail "the dot grid repeats every $lag px (spread $spread); 24 x $z = $exp expected"; return 1; }
  row_msg="dot columns repeat every $lag px (24 x $z = $exp), contrast $spread levels (autocorrelation of the bare canvas strip)"
}
row_C7() { # the pointer leaves a dot stream that fades in about 0.7 s
  b_cw || return 1
  local LIVE_NO_MOTION= # no dot stream with motion off: this row's app runs with it
  b_cw fresh || return 1
  row_C7_trail
  local rc=$?
  LIVE_NO_MOTION=1
  live_stop_ui; live_launch_ui && b_open_canvas
  return $rc
}
row_C7_trail() {
  # The stroke stays in the bare strip left of the chat's section (the section fits the canvas on open, so
  # its tab starts about x 190): a window under the pointer lets the stream go.
  pointer_move 100 800; sleep 3
  local a b c strip=130x620+80+240 d_at_once d_later # px of that strip: the mark of the empty chat moves too
  a=$(snap c7-rest)
  pointer_move 110 800; pointer_glide 170 560 14; pointer_glide 100 300 14
  pointer_move 103 303; pointer_move 106 306; pointer_move 102 300
  b=$(snap c7-trail)
  cp "$a" "$live_out/rows/C7-rest.png"; cp "$b" "$live_out/rows/C7-trail.png"
  d_at_once=$(crop_ae "$a" "$b" "$strip")
  [ "$d_at_once" -gt 60 ] || { fail "no trail after the pointer crossed the bare canvas ($d_at_once px)"; return 1; }
  sleep 1.6; pointer_move 102 300; sleep 0.3
  c=$(snap c7-later)
  d_later=$(crop_ae "$a" "$c" "$strip")
  [ "$d_later" -lt "$d_at_once" ] || { fail "the trail did not fade ($d_at_once px at once, $d_later px 1.9 s later)"; return 1; }
  row_msg="trail $d_at_once px at once, $d_later px 1.9 s later (fading); the splash on click is not driven"
}
row_C10() { # camera persists per workspace: a relaunch shows the same canvas
  b_cw fresh || return 1
  keys -M shift l -m shift; sleep 1.5; keys -M shift j -m shift; sleep 2
  local cam a b
  cam=$(cvs | jq -c '.camera')
  a=$(snap c10-a)
  live_stop_ui; live_launch_ui || return 1; sleep 1
  b_open_canvas; sleep 2
  b=$(snap c10-b)
  b_eq "saved camera after the relaunch" "$(cvs | jq -c '.camera')" "$cam" || return 1
  [ "$(ae "$a" "$b")" -lt 3000 ] || { fail "the canvas looks different after the relaunch ($(ae "$a" "$b") px)"; return 1; }
  row_msg="panned camera $cam stored; after an app relaunch the daemon still has it and the screen matches ($(ae "$a" "$b" || true) px apart)"
}
row_C12() { # the Map starts folded to a tab; the tab opens it
  b_cw fresh || return 1
  local a b
  capture "$live_work/c12.png"
  # the tab's fill is lighter than the bare canvas (its corner of the screen holds nothing else)
  [ "$(magick "$live_work/c12.png" -format '%[fx:(p{1550,950}.r - p{1300,850}.r) * 255 > 8 ? 1 : 0]' info:)" = 1 ] || { fail "nothing drawn at the Map tab spot (1550,950)"; return 1; }
  a=$(snap c12-a)
  pc 1543 965 0.8
  b=$(snap c12-b)
  [ "$(ae "$a" "$b")" -gt 500 ] || { fail "pressing the Map tab changed nothing ($(ae "$a" "$b") px)"; return 1; }
  row_msg="the Map tab shows at the bottom right and a press opens the map ($(ae "$a" "$b" || true) px)"
}
row_C13() { # a press on the map pans the canvas
  b_cw fresh || return 1
  pc 1543 965 1
  local c0 c1
  c0=$(cvs | jq -c '.camera')
  pc 1390 910 1.5; sleep 1.5 # inside the open map (1332-1582 x 840-988), left of its middle
  c1=$(cvs | jq -c '.camera')
  [ "$c0" != "$c1" ] || { fail "a press on the open map left the camera at $c0"; return 1; }
  row_msg="camera $c0 -> $c1 after a press on the map"
}
row_C14() { # a new chat is min(860, W-140) x min(900, H-200) canvas px at home zoom, its section stands 28 px round it
  b_cw fresh || return 1
  wait_still
  capture "$live_work/c14.png"
  local z drawn want
  z=$(ui_jq .zoom) # as drawn: to the whole percent
  # what the names say: the window's width and height, the section's width; the canvas shows 976 of the 1000 px, and a new
  # chat is made for the home zoom, 0.9, whatever the camera shows it at
  drawn=$(ui_jq -r '[(.marks[] | select(.name == "win-0") | .bounds[2, 3]), (.marks[] | select(.name == "chat-section-0") | .bounds[2])] | map(round) | join(" ")')
  want=$(awk -v z="$z" 'BEGIN { h = 976 / 0.9 - 200; if (h > 900) h = 900; printf "%.0f %.0f %.0f", 860 * z, h * z, (860 + 2 * 28) * z }')
  awk -v d="$drawn" -v w="$want" 'BEGIN { n = split(d, a, " "); split(w, b, " "); if (n != 3) exit 1; for (i in b) if (a[i] - b[i] > 1 || b[i] - a[i] > 1) exit 1 }' ||
    { fail "the new chat is drawn (window w h, section w) $drawn px, expected $want at zoom $z"; return 1; }
  # and what the picture shows: the outline of the selected chat's section from end to end
  local w
  w=$(python3 -I - "$live_work/c14.png" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
y = 500
bg = im.getpixel((300, y))
xs = [x for x in range(380, 1300) if sum(abs(a - b) for a, b in zip(im.getpixel((x, y)), bg)) > 45]
print(xs[-1] - xs[0] + 1 if xs else 0)
PY
  )
  awk -v w="$w" -v e="${want##* }" 'BEGIN { d = w - e; if (d < 0) d = -d; exit !(d <= 2) }' || { fail "the section's outline is $w px wide in the picture, ${want##* } expected"; return 1; }
  row_msg="window and section $drawn px at zoom $z (expected $want); $w px between the outlines in the picture"
}
# b_sw: a canvas holding one real chat (a finished turn) at the fresh layout, for the rows that arrange a section.
# Not world cw: the New chat window of an empty project has no node, so the app stores no section for it
# (canvas/drag.rs `hold_section`) and a drag on its tab row pans the canvas.
b_sw() {
  b_world sw || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 1; then
    live_add_project || return 1
    B_ROOT=$(q branch.create '{"project_id":1}' | jq .id)
    b_turn "$B_ROOT" hello >/dev/null || { fail "the section world's first turn did not settle"; return 1; }
  fi
  B_ROOT=$(root_id)
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "$B_CAM" >/dev/null
  live_launch_ui || return 1; sleep 1
  b_open_canvas
}
# the section rows: the chat's tab row, its corner, the arrows and the section's `-`, at the fresh layout
sections_at() { cvs | jq -c '[.sections[]? | [.x,.y]]'; }
sections_not() { [ "$(sections_at)" != "$1" ]; }
# b_moved <from> <to> <DX> <DY>: the one section went by DX,DY screen px (to 2 px)
b_moved() {
  jq -en --argjson a "$1" --argjson b "$2" --argjson z "$(zoom_now)" --argjson dx "$3" --argjson dy "$4" \
    '[($b[0][0] - $a[0][0]) * $z - $dx, ($b[0][1] - $a[0][1]) * $z - $dy] | all(fabs <= 2)' >/dev/null
}
row_C18() { # drag the chat's tab, and the section's title: the section is saved at the new place
  b_sw || return 1
  local a b
  a=$(sections_at)
  drag_to "win-$B_ROOT/win-tab-frame-$B_ROOT" -100,60 && until_ok "$ui_wait" sections_not "$a" || { fail "a drag on the chat's tab saved no move ($a)"; return 1; }
  b=$(sections_at)
  drag_to "chat-section-$B_ROOT/section-title" 50,-20 && until_ok "$ui_wait" sections_not "$b" || { fail "a drag on the section's title saved no move ($b)"; return 1; }
  S_MOVED=$(sections_at)
  b_moved "$b" "$S_MOVED" 50 -20 || { fail "the title was dragged by 50,-20 px, the section went $b -> $S_MOVED at zoom $(zoom_now)"; return 1; }
  row_msg="section $a -> $b by the chat's tab, -> $S_MOVED by its title (50,-20 px)"
}
row_C11() { # u puts the chat back, ctrl+r moves it again
  [ "$B_WORLD" = sw ] && [ -n "${S_MOVED:-}" ] || row_C18 || return 1 # the move to undo
  local a
  keys -k Escape -s 300 u; sleep 1.5
  a=$(cvs | jq -c '[.sections[]? | [.x,.y]]')
  [ "$a" != "${S_MOVED:-x}" ] || { fail "u did not undo the move (${a}; C18 moved it to ${S_MOVED:-nothing})"; return 1; }
  keys -M ctrl r -m ctrl; sleep 1.5
  b_eq "ctrl+r redoes the move" "$(cvs | jq -c '[.sections[]? | [.x,.y]]')" "${S_MOVED:-x}" || return 1
  row_msg="u took the move back, ctrl+r did it again"
}
row_C19() { # the corner handle resizes the chat
  b_sw || return 1
  local w0 h0 w1 h1
  c19_size() { ui_jq -r --arg s "chat-section-$B_ROOT" '.zoom as $z | [.marks[] | select(.name == $s)][0].bounds | "\(.[2] / $z) \(.[3] / $z)"'; }
  wait_still
  read -r w0 h0 < <(c19_size)
  local by=$(ui_jq -r '"\(78 / .zoom) \(29 / .zoom)"') # what 78,29 screen px are on the canvas
  drag_to "chat-section-$B_ROOT/section-Corner" 78,29 && until_ok "$ui_wait" sec_saved || { fail "a drag on the corner saved no size"; return 1; }
  wait_still
  read -r w1 h1 < <(c19_size)
  awk -v dw="$w0 $w1" -v dh="$h0 $h1" -v by="$by" 'function off(p, d) { split(p, a, " "); d = a[2] - a[1] - d; return d < -3 || d > 3 }
    BEGIN { split(by, b, " "); exit off(dw, b[1]) || off(dh, b[2]) }' || { fail "the corner was dragged by $by canvas px, the section went from $w0 x $h0 to $w1 x $h1"; return 1; }
  row_msg="section $w0 x $h0 -> $w1 x $h1 by the corner; saved $(cvs | jq -c '[.sections[]?][0] | [.w,.h]')"
}
row_C20() { # expand fills the screen; the same button restores
  b_sw || return 1
  local a b c
  local arrows=win-$B_ROOT/win-max-frame-$B_ROOT
  a=$(snap c20-a)
  click_on "$arrows" && wait_ui "any(.windows[]; .id == $B_ROOT and .expanded)" || { fail "the expand arrows did not expand the chat"; return 1; }
  live_still; b=$(snap c20-b)
  [ "$(ae "$a" "$b")" -gt 3000 ] || { fail "expanding changed $(ae "$a" "$b") px"; return 1; }
  click_on "$arrows" && wait_ui 'all(.windows[]; .expanded | not)' || { fail "the arrows did not put the chat back"; return 1; }
  live_still; c=$(snap c20-c)
  [ "$(ae "$a" "$c")" -lt 3000 ] || { fail "the arrows did not restore the canvas ($(ae "$a" "$c") px differ)"; return 1; }
  row_msg="expand changed $(ae "$a" "$b" || true) px, the same button put it back ($(ae "$a" "$c" || true) px apart)"
}
row_C32() { # a section has no fold: a press where its - was changes nothing
  b_sw || return 1
  local before drawn
  before=$(cvs | jq -c '.sections')
  live_focus_composer || return 1
  drawn=$(ui_names '^(win|chat-section)-[0-9]+$')
  pointer_click $(at "chat-section-$B_ROOT" 1 0 -20 -10) || return 1 # above the section's right end, beside its title
  wait_ui '.typing == null' || { fail "the press did not arrive: the text box still has the keyboard"; return 1; }
  sleep 1.2
  b_eq "the sections after the press" "$(cvs | jq -c '.sections')" "$before" || return 1
  b_eq "what is drawn after the press" "$(ui_names '^(win|chat-section)-[0-9]+$')" "$drawn" || return 1
  row_msg="the press took the keyboard from the text box and changed nothing else"
}

# ---------------------------------------------------------------- Waiting and Settings rows (world hw)
b_register S2 S27 S29 S30 S32 S33 S34 S35 S36 S37 S38
# b_card: a branch turn that asks for permission and waits on the card; prints nothing, sets B_RID.
b_card() {
  local d i rr
  for i in $(q allow_rule.list '{}' | jq '.[].id'); do q allow_rule.delete "{\"rule_id\":$i}" >/dev/null; done
  # a request an earlier row left waiting would be the one that is answered
  for i in $(q events.subscribe '{"project_id":1}' | jq -r '.[].request_id'); do q permission.respond "{\"request_id\":\"$i\",\"decision\":\"deny\"}" >/dev/null; done
  until_ok 10 pending_is 0 || return 1
  rr=$(nj '[.[] | select(.role == "assistant")][0].id')
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$rr}" | jq .id)
  q turn.send "{\"node_id\":$d,\"prompt\":\"$(b_cardp card_$RANDOM)\"}" >/dev/null
  until_ok 15 pending_is 1 || return 1
  B_RID=$(q events.subscribe '{"project_id":1}' | jq -r '.[0].request_id')
}
# Where the sheets stand over the Hub: the dimmed Hub beside a sheet spoils the OCR of a whole shot.
W_SHEET=800x500+400+72 W_EMPTY=400x50+600+152 SET_NAV=236x200+240+90 SET_PAGE=880x800+478+88 SET_CARD=200x250+520+172 SET_KEYS=700x550+450+430 COST_HEAD=300x36+514+786
b_open_waiting() { hclick 77 885 b_has "allow once" "$W_SHEET"; }
b_open_settings() { hclick 1566 32 b_has "Permissions" "$SET_NAV" && sleep 0.5; }
row_S2() { # the Waiting badge shows with a pending request and is gone at 0
  b_hw || return 1
  keys -k Escape -s 300
  local a b c box # the Waiting button alone: the list's "32 min ago" goes on by itself
  wait_rest menu-waiting || { fail "the sidebar has no Waiting button"; return 1; }
  box=$(ui_box menu-waiting | awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }')
  a=$(snap s2-a)
  b_card || { fail "no pending card"; return 1; }
  s2_badge() { b_wiggle; b=$(snap s2-b); [ "$(crop_ae "$a" "$b" "$box")" -gt 40 ]; } # a whole badge measures 71
  until_ok 5 s2_badge || { fail "the Waiting button did not change with a request waiting ($(crop_ae "$a" "$b" "$box") px)"; return 1; }
  q permission.respond "{\"request_id\":\"$B_RID\",\"decision\":\"allow\"}" >/dev/null
  b_settle_turns >/dev/null; sleep 1.5; b_wiggle; sleep 0.5
  c=$(snap s2-c)
  [ "$(crop_ae "$a" "$c" "$box")" -lt 10 ] || { fail "the badge stayed after the request was answered ($(crop_ae "$a" "$c" "$box") px from the start)"; return 1; }
  row_msg="with one request waiting the Waiting button changed $(crop_ae "$a" "$b" "$box" || true) px (badge), after the answer it was as at the start"
}
row_S27() { # Waiting lists the request with its tool and canvas
  b_hw || return 1
  b_card || { fail "no pending card"; return 1; }
  b_open_waiting || { fail "Waiting did not open: $(screen_text "$W_SHEET")"; return 1; }
  sleep 1
  screen_has "Write" "$W_SHEET" || { fail "the request's tool (Write) is not on screen: $(screen_text "$W_SHEET")"; return 1; }
  row_msg="Waiting sheet shows the pending Write request (OCR)"
  live_shot rows/S27-sheet.png
}
row_S29() { # y allows once, a always allows, n denies, in the Waiting sheet
  b_hw || return 1
  local k n0
  for k in y n a; do
    b_card || { fail "no card for $k"; return 1; }
    b_open_waiting || { fail "Waiting did not open for $k"; return 1; }
    sleep 1
    n0=$(allows)
    keys "$k"
    until_ok 10 pending_is 0 || { fail "key $k did not answer the request in the Waiting sheet"; return 1; }
    case $k in
      y) sleep 1; [ "$(allows)" -gt "$n0" ] || { fail "y was not an allow at claude"; return 1; } ;;
      n) sleep 1; [ "$(allows)" = "$n0" ] || { fail "n let the tool run"; return 1; } ;;
      a) q allow_rule.list '{}' | jq -e 'length >= 1' >/dev/null || { fail "a made no always-allow rule"; return 1; } ;;
    esac
    b_settle_turns >/dev/null
    keys -k Escape -s 400; keys -k Escape -s 300
  done
  row_msg="in the Waiting sheet: y allowed (claude got it), n denied (no allow), a stored an always-allow rule"
}
row_S30() { # an answered row leaves; the empty sheet says Nothing waiting
  b_hw || return 1
  b_card || { fail "no card"; return 1; }
  b_open_waiting || { fail "Waiting did not open"; return 1; }
  sleep 1; keys y
  until_ok 10 pending_is 0 || { fail "y did not answer"; return 1; }
  b_settle_turns >/dev/null
  sleep 1.5
  screen_has "Nothing waiting" "$W_EMPTY" || { keys -k Escape -s 300; hclick 77 885 b_has "Nothing waiting" "$W_EMPTY"; } || { fail "no 'Nothing waiting' after the answer: $(screen_text "$W_EMPTY")"; return 1; }
  row_msg="after y the request left; the Waiting sheet (open or reopened) says Nothing waiting (OCR)"
}
row_S32() { # Settings, Daemon page: Status, Canvases and chats, Socket, Data
  b_hw || return 1
  b_open_settings || return 1
  local t
  t=$(screen_text "$SET_CARD")
  for w in Status "Canvases and chats" Socket Data; do grep -qi "$w" <<<"$t" || { fail "Daemon page lacks \"$w\": $t"; return 1; }; done
  row_msg="Daemon page shows Status, Canvases and chats, Socket, Data (OCR)"
}
settings_to() { # <section index 0-3>: from the first section
  keys -M ctrl h -m ctrl -s 200; local i; for i in $(seq "$1"); do keys j -s 200; done; sleep 0.8
}
row_S33() { # Permissions page: h / l step the timeout by 5 inside 10-120
  b_hw || return 1
  b_open_settings || return 1
  settings_to 1
  keys l -s 300 l -s 300; sleep 0.5
  local v0 v1
  v0=$(q settings.get '{"scope":"global","key":"permission_timeout_secs"}')
  keys l -s 300; sleep 1
  v1=$(q settings.get '{"scope":"global","key":"permission_timeout_secs"}')
  [ -n "$v1" ] && [ "$v1" != null ] && [ "$v1" != "$v0" ] || { fail "l did not step the timeout ($v0 -> $v1); screen: $(screen_text)"; return 1; }
  [ $((v1 - v0)) = 5 ] || { fail "a step was $((v1 - v0)), not 5"; return 1; }
  keys h -s 300; sleep 1
  b_eq "h steps back by 5" "$(q settings.get '{"scope":"global","key":"permission_timeout_secs"}')" "$v0" || return 1
  row_msg="l stepped permission_timeout_secs $v0 -> $v1, h back to $v0"
}
row_S34() { # the always-allowed list: d d removes, u puts it back
  b_hw || return 1
  b_card || { fail "no card"; return 1; }
  q permission.respond "{\"request_id\":\"$B_RID\",\"decision\":\"allow_always\"}" >/dev/null
  b_settle_turns >/dev/null
  q allow_rule.list '{}' | jq -e 'length == 1' >/dev/null || { fail "no rule to remove"; return 1; }
  b_open_settings || return 1
  settings_to 1
  keys l -s 300
  local j
  for j in 1 2 3; do
    keys j -s 250
    keys d -s 200 d; sleep 1.2
    [ "$(q allow_rule.list '{}' | jq length)" = 0 ] && break
  done
  [ "$(q allow_rule.list '{}' | jq length)" = 0 ] || { fail "d d removed no rule: $(screen_text)"; return 1; }
  keys u; sleep 1.2
  [ "$(q allow_rule.list '{}' | jq length)" = 1 ] || { fail "u did not put the rule back"; return 1; }
  row_msg="d d removed the always-allow rule (allow_rule.list empty), u brought it back"
}
row_S35() { # Usage page: with no plan report the empty text shows
  b_hw || return 1
  b_open_settings || return 1
  settings_to 2
  if [ -n "$real" ]; then # the real CLI has reported its plan limits by now: the page shows that report, not the empty text
    wait_text 4 "reports them" "$SET_PAGE" || { fail "Usage page: $(screen_text "$SET_PAGE")"; return 1; }
    row_msg="Usage page shows the real CLI's rate-limit report (OCR); bars and fold not driven"
    return 0
  fi
  wait_text 4 "No report yet" "$SET_PAGE" || { fail "Usage page: $(screen_text "$SET_PAGE")"; return 1; }
  row_msg="Usage page says \"No report yet\" with no rate-limit report from the fake (OCR); bars and fold not driven"
}
row_S36() { # Cost page: 30-day total
  b_hw || return 1
  b_open_settings || return 1
  settings_to 3
  local from t
  from=$(date -d '29 days ago' '+%b %-d') # 30 days with today
  s36_page() { t=$(screen_text 500x80+500+110); grep -qi "cost" <<<"$t" && grep -qF "$from" <<<"$t"; }
  until_ok 5 s36_page || { fail "Cost page: no Cost title with a range from $from: $t"; return 1; }
  row_msg="Cost page open with its 30 day range from $from (OCR: $t)"
}
row_S37() { # c cycles Where it went: Canvas, Section, Model
  b_hw || return 1
  b_open_settings || return 1
  settings_to 3
  local a b
  a=$(snap s37-a)
  keys c -s 400; sleep 1; b=$(snap s37-b)
  [ "$(ae "$a" "$b")" -gt 50 ] || { fail "c changed nothing on the Cost page ($(ae "$a" "$b") px)"; return 1; }
  screen_has "Section" "$COST_HEAD" || { fail "after c the grouping is not Section: $(screen_text "$COST_HEAD")"; return 1; }
  keys c -s 400; sleep 1
  screen_has "Model" "$COST_HEAD" || { fail "after a second c the grouping is not Model: $(screen_text "$COST_HEAD")"; return 1; }
  row_msg="c took Where it went from Canvas to Section to Model (OCR)"
}
row_S38() { # Settings ?
  b_hw || return 1
  b_open_settings || return 1
  keys '?' -s 500; sleep 1
  screen_has "Keys" "$SET_KEYS" || { fail "no keys sheet over Settings: $(screen_text "$SET_KEYS")"; return 1; }
  screen_has "Pick a section" "$SET_KEYS" || { fail "the keys sheet lacks the Settings rows: $(screen_text "$SET_KEYS")"; return 1; }
  row_msg="? over Settings shows the Settings keys sheet (OCR)"
}
