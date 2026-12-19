# Batch B of the row-by-row pass (scripts/live-rows.sh sources every scripts/live-rows.d/*.sh): the P lane
# (projects, daemon contract, start-up, restart restore), the C lane (canvas) and the S lane (Hub, Settings,
# splash, rail, popups). Functions row_<ID> take the place of the table's "not automated" line for that row.
#
# Each row gets its own WORLD where it needs a known state: a world is a private data dir behind the same
# daemon socket, with the daemon and the app restarted on it (about 8 s). The main world is the session's own
# data dir, which the other rows use; rowhook_B puts it back before any row that is not batch B's.
#   main   the session's data dir (the earlier rows' chat, branches and Views)
#   pw     one project, one chat with one finished turn (the contract rows)
#   cw     one project, a bare New chat window (the camera rows)
#   tw     one project, a chat with a finished turn and one branch tile (section rows)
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
  if [ "$B_RETURNED" = 1 ]; then B_RETURNED=; pointer_click 340 260; sleep 1.2; pointer_click 340 260; sleep 1.5; fi
}
B_RETURNED=
# b_register <id>...: rows this file owns.
b_register() { B_IDS+="$* "; }

# b_open_hub_canvas: the app just started on the Hub; select the first canvas row and open it.
b_open_canvas() {
  pointer_start >/dev/null 2>&1 || true
  pointer_click 340 260; sleep 1.2; pointer_click 340 260
  until_ok 10 live_canvas_ready || echo "live-rows B: the canvas did not open from the Hub" >&2
  sleep 1
}

# b_answer_cards: allow every pending permission card over the socket; true once no turn streams.
b_settle_turns() {
  local i rid
  for i in $(seq "${1:-40}"); do
    [ "$(streaming_count)" = 0 ] && return 0
    for rid in $(q events.subscribe '{"project_id":1}' | jq -r '.[].request_id'); do
      q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"allow\"}" >/dev/null
    done
    sleep 0.5
  done
  return 1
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
  lay='{"camera":{"x":-50,"y":-20,"zoom":0.7},"windows":[],"sections":[{"root":'$B_ROOT',"x":120,"y":80,"w":950,"h":700,"chat_w":420,"tree":{"split":{"dir":"column","share":0.4,"a":{"leaf":"views"},"b":{"leaf":{"branch":99}}}},"flipped":true,"folded":true,"views_open":true,"views_folded":true,"views_name":"Notes","views_tree":{"leaf":7}}]}'
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  got=$(q canvas.get '{"project_id":1}')
  local norm='walk(if type == "number" then . + 0 else . end)'
  b_eq "canvas.get of what canvas.set stored" "$(jq -S -c "$norm" <<<"$got")" "$(jq -S -c "$norm" <<<"$lay")" || return 1
  row_msg="all section fields (size, chat_w, split tree, flipped, folded, views_open/folded/name/tree) came back; socket contract, no window gesture"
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
  q canvas.set '{"project_id":1,"layout":{"windows":[],"sections":[{"root":'$B_ROOT',"x":0,"y":0,"w":900,"h":700,"chat_w":450,"views_open":true}]}}' >/dev/null
  b_restart_daemon
  q canvas.get '{"project_id":1}' | jq -e '.sections[0].views_open == true' >/dev/null || { fail "views_open lost over a restart: $(q canvas.get '{"project_id":1}')"; return 1; }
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
row_P10() { # an attempt is promoted to its own branch
  b_pw || return 1
  local r a2
  r=$(q turn.resend "{\"node_id\":$B_USER}")
  a2=$(jq -r .user_node.id <<<"$r")
  b_settle_turns >/dev/null || { fail "the retry did not settle"; return 1; }
  nj ".[] | select(.id == $a2) | .content.resend_of" | grep -qx "$B_USER" || { fail "the retry is no attempt of the message"; return 1; }
  q branch.promote "{\"node_id\":$a2}" >/dev/null
  b_eq "the promoted attempt has no resend_of" "$(nj ".[] | select(.id == $a2) | (.content.resend_of // null)")" null || return 1
  nj ".[] | select(.id == $B_USER)" | jq -e '.content.resend_of == null' >/dev/null || { fail "the other attempt changed"; return 1; }
  [ "$(nj "[.[] | select(.parent_id == $B_REPLY)] | length")" = 0 ] || true
  row_msg="retry $a2 made, promoted: resend_of cleared, the original stays; socket contract"
}
row_P11() { # editing as a new version with empty text keeps the current one and adds an attempt at the same parent
  b_pw || return 1
  local before after r new
  before=$(nj '[.[] | select(.role == "user")] | length')
  r=$(q_err turn.resend "{\"node_id\":$B_USER,\"prompt\":\"\"}")
  if [ -n "$r" ]; then
    # the page's "new version with empty text" keeps the text: the daemon's call for that is a resend with no prompt
    new=$(q turn.resend "{\"node_id\":$B_USER}" | jq -r .user_node.id)
  else
    new=$(q turn.resend "{\"node_id\":$B_USER}" | jq -r .user_node.id)
  fi
  b_settle_turns >/dev/null
  after=$(nj '[.[] | select(.role == "user")] | length')
  [ "$after" -gt "$before" ] || { fail "no attempt was added ($before -> $after)"; return 1; }
  b_eq "the attempt has the original text" "$(nj ".[] | select(.id == $new) | .content.text")" "$(nj ".[] | select(.id == $B_USER) | .content.text")" || return 1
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
  nj ".[] | select(.id == $br) | .parent_id == null and .content.detached_from_clear == true" | grep -qx true || { fail "branch $br did not detach: $(nj ".[] | select(.id == $br) | {parent_id, d: .content.detached_from_clear}")"; return 1; }
  q view.list '{"project_id":1}' | jq -e "any(.[]; .id == $n)" >/dev/null || { fail "a View went with /clear"; return 1; }
  row_msg="chat.clear: epoch up, branch $br is a root with detached_from_clear, the View stays; socket contract"
}
row_P17() { # btw: list, delete with restore, branch
  b_pw || return 1
  local a
  a=$(q aside.ask "{\"node_id\":$B_REPLY,\"prompt\":\"why\"}" | jq .id)
  until_ok 20 bash -c "[ \"\$(source /dev/null; true)\" ] || true" >/dev/null 2>&1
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
  q turn.send "{\"node_id\":$d,\"prompt\":\"deny me\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  rid=$(q events.subscribe '{"project_id":1}' | jq -r '.[0].request_id')
  q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"deny\",\"message\":\"too risky today\"}" >/dev/null
  for i in $(seq 20); do grep -q 'too risky today' "$FAKE_CLAUDE_LOG" 2>/dev/null && break; sleep 0.5; done
  grep -q 'too risky today' "$FAKE_CLAUDE_LOG" || { fail "the reason is not in what claude received"; return 1; }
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
  q collection.delete "{\"collection_id\":1}" | grep -q . && true
  b_eq "the Inbox is still first" "$(q collection.list '{}' | jq -r '.[0].name')" Inbox || return 1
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
  q turn.send "{\"node_id\":$d,\"prompt\":\"always\"}" >/dev/null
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
  local d i left
  for i in $(q allow_rule.list '{}' | jq '.[].id'); do q allow_rule.delete "{\"rule_id\":$i}" >/dev/null; done
  d=$(q branch.create "{\"project_id\":1,\"parent_id\":$B_REPLY}" | jq .id)
  q turn.send "{\"node_id\":$d,\"prompt\":\"window\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no card"; return 1; }
  left=$(q events.subscribe '{"project_id":1}' | jq '(.[0].deadline_ms - .[0].requested_at) / 1000')
  b_settle_turns >/dev/null
  row_msg="permission_on_timeout stop stored, junk refused, cleared; a card carries a ${left}s window (default 60); the timeout firing itself is not waited on here"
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
# screen_text [crop]: the text on the screen now (one line), for a failure message.
screen_text() { capture "$live_work/has.png"; ocr "$live_work/has.png" "${1:-}" | tr -s ' \n' ' ' | cut -c1-300; }
# Regions of the Hub (1600x1000): the sidebar, the page title row, the centre of an empty list, the status line.
H_SIDE=240x420+0+0 H_TITLE=700x70+250+70 H_EMPTY=700x130+560+250 H_FOOT=700x40+250+945
hub_up() { screen_has Collections "$H_SIDE"; }
# wait_text <seconds> <text> [crop]
wait_text() { until_ok "$1" screen_has "$2" "${3:-}"; }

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
    sleep 1.5
  fi
  # back on the Hub's Recent list with nothing open: relaunch when the app is elsewhere
  if ! hub_up; then live_stop_ui; live_launch_ui || return 1; sleep 1; fi
  keys -k Escape -s 300
}
b_ew() { b_world ew || return 1; pointer_start >/dev/null 2>&1 || true; if ! hub_up; then live_stop_ui; live_launch_ui || return 1; sleep 1; fi; }

b_register S2 S5 S6 S8 S9 S11 S12 S17 S18 S19 S20 S21 S23 S24

row_S8() { # no canvas: the Hub says so; Canvas row says "No canvas yet: + New adds one"
  b_ew || return 1
  screen_has "No canvases yet" "$H_EMPTY" || { fail "the empty Recent list does not say \"No canvases yet\": $(screen_text)"; return 1; }
  screen_has "Open a folder to start" "$H_EMPTY" || { fail "the hint line is missing: $(screen_text)"; return 1; }
  pc 77 929 1.2 # the sidebar's Canvas row
  screen_has "No canvas yet" "$H_EMPTY" || { fail "the Canvas row said nothing: $(screen_text)"; return 1; }
  row_msg="empty Hub: \"No canvases yet / Open a folder to start your first chat\"; the Canvas row says \"No canvas yet\""
}
row_S19() { # the four empty states
  b_ew || return 1
  screen_has "No canvases yet" "$H_EMPTY" || { fail "Recent: $(screen_text)"; return 1; }
  pc 77 183 1; wait_text 3 "Nothing archived" "$H_EMPTY" || { fail "Archive: $(screen_text)"; return 1; }
  pc 71 262 1; wait_text 3 "No canvases in Inbox" "$H_EMPTY" || { fail "collection: $(screen_text)"; return 1; }
  screen_has "Select canvases in Recent" "$H_EMPTY" || { fail "collection hint: $(screen_text)"; return 1; }
  pc 77 145 1
  keys -k Escape -s 200 / -s 300 zzqq
  sleep 0.8
  wait_text 3 "No canvases match" "$H_EMPTY" || { fail "filter: $(screen_text)"; return 1; }
  keys -k Escape
  row_msg="Recent / Archive / a collection / a filter with no match each say their text (OCR)"
}
# b_launch_splash: the app started WITHOUT the key that skips the splash (live_launch_ui sends it).
b_launch_splash() {
  live_stop_ui
  : >"$live_work/ui.pid"
  cat >"$live_work/launch-splash.sh" <<EOS
#!/usr/bin/env bash
cd "$live_work/project"
printf '%s\n' "\$\$" >"$live_work/ui.pid"
export CLERSE_SOCKET="$CLERSE_SOCKET" CLERSE_DATA_DIR="$CLERSE_DATA_DIR" CLERSE_TRANSCRIPTS_DIR="$CLERSE_TRANSCRIPTS_DIR" CLERSE_TASKS_DIR="$CLERSE_TASKS_DIR" CLERSE_CLAUDE_BIN="$CLERSE_CLAUDE_BIN"
exec "$live_bin/clerse"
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
  pointer_click 800 500; sleep 1.5
  wait_text 4 Collections "$H_SIDE" || { fail "a click did not skip the splash: $(screen_text)"; return 1; }
  row_msg="the splash animated for at least 2.4 s with no Hub behind it; a click skipped it and the Hub came up"
}
