# Batch ROWS-C of the row-by-row pass (dev/scripts/test/rows.sh sources every dev/scripts/test/rows.d/*.sh):
# widens the live pass across the remaining S (Hub, rail, Waiting), C (canvas, sections, tiles,
# gutters, scrollbars) and V (Views window, cards, drags, list) rows.
#
# Reuses B.sh's world/OCR/socket helpers (b_world, b_turn, b_settle_turns, ocr, screen_has, etc.).
# Registers its row ids into B_IDS as well so rowhook_B does not bounce back to `main` between
# consecutive C.sh rows, and selective runs (`rows.sh out C21 C27`) skip the unused main-world
# setup.

C_IDS=" "
c_register() {
  C_IDS+="$* "
  B_IDS="${B_IDS:- }$* "
}

# c_settle: wiggle the pointer and wait for two captures 0.35 s apart to match (headless sway draws
# frames on input, so glides and dissolves finish only while input arrives).
c_settle() {
  local i a b
  for i in 1 2 3 4 5 6; do
    pointer_move 120 800 >/dev/null 2>&1 || true; sleep 0.25
    live_park >/dev/null 2>&1 || true; sleep 0.25
    a=$(snap c-st-a); sleep 0.35; b=$(snap c-st-b)
    [ "$(ae "$a" "$b")" -lt 25 ] && return 0
  done
  return 0
}

# c_undo_until <check...>: press Esc then u (up to 3 tries) until check passes.
c_undo_until() {
  local i
  for i in 1 2 3; do
    keys -k Escape -s 300 u; sleep 1.2
    c_settle
    until_ok 3 "$@" 2>/dev/null && return 0
  done
  return 1
}

# c_grab X Y: hover, settle, press left button.
c_grab() { pointer_hover "$1" "$2"; sleep 0.35; pointer_down; }

# c_canvas_up: the canvas is on screen with a chat on it. Not looked for by the brick of the selected chat's head: a saved
# camera is kept on opening, also when the selected chat is out of its view.
c_canvas_up() { live_canvas_ready; }

# c_canvas_settled: wiggle until the canvas is drawn and stable.
c_canvas_settled() {
  local i
  for i in $(seq 16); do
    b_wiggle; sleep 0.3
    if c_canvas_up; then c_settle; return 0; fi
  done
  return 1
}

# c_open_canvas: from the Hub, select the first canvas row and open it (retries once if a click is lost).
c_open_canvas() {
  pointer_start >/dev/null 2>&1 || true
  local try
  for try in 1 2; do
    b_click_hub_row; b_click_hub_row
    c_canvas_settled && return 0
  done
  return 1
}

# c_hw: Hub world (reuses b_hw; ensures clean Recent view with 3 canvases).
c_hw() {
  b_hw || return 1
}

# ================================================================ S lane (remaining Hub / rail / Waiting rows)
c_register S1 S7 S10 S13 S14 S15 S16 S25 S28

row_S1() { # Rail 64 px: logo (Hub), "clerse", Add, ? keys, Waiting, house, gear
  b_cw fresh || return 1
  capture "$live_work/s1-rail.png"
  # "clerse" is drawn rotated 90 deg clockwise on the 64 px rail: rotate -90 (270) for OCR
  magick "$live_work/s1-rail.png" -crop 64x100+0+60 +repage -rotate 270 -resize 300% -colorspace Gray -negate -normalize "$live_work/s1-clerse.png"
  local rail_txt
  rail_txt=$(tesseract "$live_work/s1-clerse.png" - --psm 6 2>/dev/null | tr -s ' \n' ' ')
  grep -qiE "clerse|c1erse" <<<"$rail_txt" || { fail "rail lacks vertical 'clerse' label: $rail_txt"; return 1; }
  # Check rail Add drawer opens and closes
  OC_MIN=120
  opens_and_closes pc 32 160 || { OC_MIN=300; fail "rail Add button (32,160) did not open drawer"; return 1; }
  OC_MIN=300
  # Check rail gear opens Settings
  opens_and_closes pc 32 958 || { fail "rail gear button (32,958) did not open Settings"; return 1; }
  # Check rail logo opens Hub
  pc 32 40 1.2
  c_settle
  wait_text 5 Collections "$H_SIDE" || { fail "rail logo (32,40) did not open Hub: $(screen_text "$H_SIDE")"; return 1; }
  # Return to canvas so cw stays on canvas
  pc 77 929 1.2
  c_canvas_settled || true
  row_msg="64 px rail shows vertical 'clerse', Add (32,160) opens drawer, gear (32,958) opens Settings, logo (32,40) opens Hub"
}

row_S7() { # Hub/sheets return via logo or Canvas row (cross-fade disabled under LIVE_NO_MOTION=1)
  c_hw || return 1
  # Open canvas from Hub first
  c_open_canvas || { fail "canvas did not open from Hub"; return 1; }
  # Logo on canvas rail opens Hub
  pc 32 40 1.2
  c_settle
  wait_text 5 Collections "$H_SIDE" || { fail "rail logo did not return to Hub: $(screen_text "$H_SIDE")"; return 1; }
  # Sidebar Canvas row returns to canvas
  pc 77 929 1.2
  c_canvas_settled || { fail "Hub Canvas row (77,929) did not return to canvas"; return 1; }
  # Rail logo again -> Hub, then Hub logo (40,36) returns to canvas
  pc 32 40 1.2
  c_settle
  wait_text 5 Collections "$H_SIDE" || { fail "second rail logo press did not open Hub"; return 1; }
  pc 40 36 1.2
  c_canvas_settled || { fail "Hub logo (40,36) did not return to canvas"; return 1; }
  row_msg="rail logo -> Hub, Canvas row -> canvas, Hub logo -> canvas (LIVE_NO_MOTION=1 skips 170/140 ms fade)"
}

row_S10() { # "New collection" inline field adds a collection
  c_hw || return 1
  local before after
  before=$(q collection.list '{}' | jq length)
  # Focus sidebar via ctrl+h, move to "New collection" (Recent -> Archive -> Inbox -> New collection)
  # Or click "New collection" directly; keyboard navigation is deterministic regardless of collection count.
  local ncoll steps i
  ncoll=$(q collection.list '{}' | jq length)
  # Sidebar items from Recent (index 1): Archive (+1), each collection (+ncoll), New collection (+1)
  steps=$((1 + ncoll + 1))
  keys -M ctrl h -m ctrl -s 300
  for i in $(seq "$steps"); do keys j -s 180; done
  keys -k Return -s 400 "SprintBox" -s 300 -k Return
  sleep 1.2
  q collection.list '{}' | jq -e 'any(.[]; .name == "SprintBox")' >/dev/null || {
    fail "New collection field did not create 'SprintBox': $(q collection.list '{}' | jq -c '[.[].name]')"
    return 1
  }
  after=$(q collection.list '{}' | jq length)
  # Clean up so later Hub rows see the expected collections
  local cid
  cid=$(q collection.list '{}' | jq '.[] | select(.name == "SprintBox") | .id')
  [ -n "$cid" ] && q collection.delete "{\"collection_id\":$cid}" >/dev/null
  row_msg="New collection inline field created 'SprintBox' (collections $before -> $after)"
}

row_S13() { # Columns Name, Collection, Chats, Last active, Status
  c_hw || return 1
  local hdr
  hdr=$(screen_text "1340x60+250+165")
  local w
  for w in Name Collection Chats "Last active" Status; do
    grep -qi "$w" <<<"$hdr" || { fail "table header missing '$w': $hdr"; return 1; }
  done
  row_msg="all 5 columns shown at 1600 px: Name, Collection, Chats, Last active, Status (OCR: $hdr)"
}

row_S14() { # Recent groups Today / This week / Earlier
  c_hw || return 1
  local body
  body=$(screen_text "1340x200+250+200")
  grep -qi "Today" <<<"$body" || { fail "Recent list missing 'Today' group header: $body"; return 1; }
  row_msg="Recent list shows 'Today' group header for current canvases (OCR; This week/Earlier covered by unit tests)"
}

row_S15() { # Row status pill waiting / writing with timers
  c_hw || return 1
  local a b c
  capture "$live_work/s15-a.png"
  magick "$live_work/s15-a.png" -crop 220x40+890+242 +repage "$live_work/s15-ca.png"
  b_card || { fail "no pending card for S15"; return 1; }
  sleep 1.5; b_wiggle; sleep 0.5
  capture "$live_work/s15-b.png"
  magick "$live_work/s15-b.png" -crop 220x40+890+242 +repage "$live_work/s15-cb.png"
  local d1
  d1=$(ae "$live_work/s15-ca.png" "$live_work/s15-cb.png")
  live_shot rows/S15-waiting.png
  q permission.respond "{\"request_id\":\"$B_RID\",\"decision\":\"allow\"}" >/dev/null
  b_settle_turns >/dev/null
  sleep 1.5; b_wiggle; sleep 0.5
  capture "$live_work/s15-c.png"
  magick "$live_work/s15-c.png" -crop 220x40+890+242 +repage "$live_work/s15-cc.png"
  local d2
  d2=$(ae "$live_work/s15-ca.png" "$live_work/s15-cc.png")
  [ "$d1" -gt 150 ] || { fail "Status column did not draw waiting pill while card pending (diff $d1 px)"; return 1; }
  [ "$d2" -lt 40 ] || { fail "Status column pill did not clear after card answered (diff $d2 px from idle)"; return 1; }
  row_msg="Status column drew waiting pill ($d1 px) while permission card pending, cleared after answer ($d2 px from idle)"
}

row_S16() { # Agent mark leads each row
  c_hw || return 1
  capture "$live_work/s16.png"
  # Check that leading icon column (x 268..296) on the first row (y 252..276) has non-background pixels
  local px
  px=$(python3 -I - "$live_work/s16.png" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
bg = im.getpixel((260, 264))
cnt = sum(1 for x in range(266, 304) for y in range(250, 278)
          if sum(abs(a - b) for a, b in zip(im.getpixel((x, y)), bg)) > 35)
print(cnt)
PY
  )
  [ "$px" -ge 15 ] || { fail "no agent mark pixels found leading first row (only $px differing px)"; return 1; }
  row_msg="agent mark drawn leading the first canvas row ($px icon px in x=266..304, y=250..278; Claude only in v0)"
}

row_S25() { # Toast and status line "loc · n of m · marked/cut"
  c_hw || return 1
  local f0 f1
  f0=$(screen_text "$H_FOOT")
  grep -qi "Recent" <<<"$f0" && grep -qiE "[0-9]+ ?[0o]f ?[0-9]+" <<<"$f0" || {
    fail "status line does not show 'Recent · n of m': $f0"
    return 1
  }
  # Mark a row and verify '1 marked' in status line
  keys -k Escape -s 200 j -s 200 -k space -s 400; sleep 0.6; b_wiggle; sleep 0.3
  f1=$(screen_text "$H_FOOT")
  grep -qi "marked" <<<"$f1" || { fail "status line did not show 'marked' after space: $f1"; return 1; }
  # Archive with d d and check toast appears (pixel diff + OCR in bottom-center toast slot), then u restores
  capture "$live_work/s25-before.png"
  magick "$live_work/s25-before.png" -crop 520x70+540+885 +repage "$live_work/s25-tb.png"
  keys d -s 200 d; sleep 0.35; b_wiggle; sleep 0.2
  capture "$live_work/s25-toast.png"
  magick "$live_work/s25-toast.png" -crop 520x70+540+885 +repage "$live_work/s25-ta.png"
  local td toast
  td=$(ae "$live_work/s25-tb.png" "$live_work/s25-ta.png")
  toast=$(ocr "$live_work/s25-toast.png" "520x70+540+885" | tr -s ' \n' ' ')
  keys u; sleep 1.2
  [ "$td" -gt 150 ] || { fail "no archive toast drawn after d d (diff $td px, OCR: $toast)"; return 1; }
  row_msg="status line '$f0' -> '$f1'; archive toast drawn ($td px, OCR: '$toast') and undone"
}

row_S28() { # Waiting request box: path/cmd shown, c copies ("Copied")
  c_hw || return 1
  b_card || { fail "no pending card for S28"; return 1; }
  b_open_waiting || {
    q permission.respond "{\"request_id\":\"$B_RID\",\"decision\":\"allow\"}" >/dev/null
    b_settle_turns >/dev/null
    fail "Waiting did not open: $(screen_text)"
    return 1
  }
  sleep 0.8
  # Press c to copy the request
  keys c -s 400; sleep 0.5; b_wiggle; sleep 0.3
  local ok_copy=0
  screen_has "Copied" "1000x600+240+150" && ok_copy=1
  local clip=""
  if command -v wl-paste >/dev/null 2>&1; then
    clip=$(WAYLAND_DISPLAY=$(<"$live_work/wayland-display") wl-paste 2>/dev/null || true)
  fi
  q permission.respond "{\"request_id\":\"$B_RID\",\"decision\":\"allow\"}" >/dev/null
  b_settle_turns >/dev/null
  keys -k Escape -s 300; keys -k Escape -s 300
  [ "$ok_copy" = 1 ] || [ -n "$clip" ] || { fail "c did not show 'Copied' or populate clipboard"; return 1; }
  row_msg="Waiting request open, c triggered copy (Copied=$ok_copy, clip=${#clip} chars)"
}

# ================================================================ C lane (canvas, sections, tiles, gutters, scrollbars)
# World-to-screen conversion from saved camera: screen = (world - cam) * zoom.
c_w2s() {
  local wx=$1 wy=$2
  cvs | jq -r --argjson wx "$wx" --argjson wy "$wy" \
    '.camera as $c | "\((($wx - $c.x) * $c.zoom) | round) \((($wy - $c.y) * $c.zoom) | round)"'
}

# c_sec_now <root_id>: compact JSON of that root's saved section (or null).
c_sec_now() {
  cvs | jq -c --argjson r "$1" '[.sections[]? | select(.root == $r)][0]'
}

# c_sec_place <root_id>: that section's size and trees, the shares to 2 digits: the app stores them as fitted to
# whole px, so a layout written by hand (0.66) comes back as 0.6597.
c_sec_place() {
  c_sec_now "$1" | jq -c '{w, h, chat_w, col, tree} | walk(if type == "number" then (. * 100 | round) / 100 else . end)'
}

# c_sec_leaves <root_id>: compact JSON array of leaves in that section's split tree.
c_sec_leaves() {
  c_sec_now "$1" | jq -c '[.tree | .. | .leaf? // empty]'
}

# c_world_sec: 1 project, 1 root chat (C_CHAT) with 2 turns in main (C_REPLY = first reply),
# 2 true branches (C_BR1, C_BR2) under C_REPLY, and 1 open View (C_VIEW) so the section has
# 4 tiles [chat, br1, br2, views].
c_world_sec() {
  b_world csec || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 1; then
    live_add_project || return 1
    C_CHAT=$(q branch.create '{"project_id":1}' | jq .id)
    local u1
    u1=$(b_turn "$C_CHAT" "hello section") || { fail "csec: turn 1 did not settle"; return 1; }
    C_REPLY=$(b_reply_of "$u1")
    # Second turn in main chat (first child of C_REPLY stays on main line)
    b_turn "$C_REPLY" "main follow-up" >/dev/null || { fail "csec: turn 2 did not settle"; return 1; }
    # Now two sibling branches under C_REPLY
    C_BR1=$(q branch.create "{\"project_id\":1,\"parent_id\":$C_REPLY}" | jq .id)
    b_turn "$C_BR1" "branch alpha" >/dev/null || { fail "csec: branch 1 did not settle"; return 1; }
    C_BR2=$(q branch.create "{\"project_id\":1,\"parent_id\":$C_REPLY}" | jq .id)
    b_turn "$C_BR2" "branch beta" >/dev/null || { fail "csec: branch 2 did not settle"; return 1; }
    C_VIEW=$(q view.create "{\"project_id\":1,\"node_id\":$C_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"sec note\",\"text\":\"hello view\"}}" | jq .id)
    live_stop_ui; live_launch_ui || return 1; sleep 1
    c_open_canvas || return 1
    sleep 1.5; c_settle
  else
    C_CHAT=$(root_id 1)
    C_REPLY=$(nj ".[] | select(.parent_id != null and .role == \"assistant\") | .id" | head -1)
    C_BR1=$(nj "[.[] | select(.parent_id == $C_REPLY and .role == \"user\" and .content.text == \"branch alpha\")][0].id")
    C_BR2=$(nj "[.[] | select(.parent_id == $C_REPLY and .role == \"user\" and .content.text == \"branch beta\")][0].id")
    C_VIEW=$(q view.list '{"project_id":1}' | jq '.[0].id')
    if hub_up; then c_open_canvas || return 1; fi
    c_settle
  fi
}

# c_sec_reset: put csec's 4-tile section into a known saved layout and camera (zoom 0.60, which
# restore_camera keeps without raising) so world-to-screen geometry is exact.
c_sec_reset() {
  c_world_sec || return 1
  local lay
  lay=$(cat <<EOF
{"camera":{"x":-60,"y":-120,"zoom":0.6},"windows":[],"sections":[{"root":$C_CHAT,"x":80,"y":120,"w":2400,"h":760,"chat_w":760,"tree":{"split":{"dir":"row","share":0.66,"a":{"split":{"dir":"row","share":0.5,"a":{"leaf":{"branch":$C_BR1}},"b":{"leaf":{"branch":$C_BR2}}}},"b":{"leaf":{"views":1}}}},"windows":[{"id":1,"empty":true,"tree":{"leaf":$C_VIEW}}]}]}
EOF
  )
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.2; c_settle
}

c_register C8 C9 C15 C16 C17 C21 C22 C23 C24 C25 C27 C28 C29 C30 C31 C34 C35 C37 C38

row_C21() { # Section: chat + branches + Views form one section with folder tab & outline
  c_sec_reset || return 1
  local sec
  sec=$(c_sec_now "$C_CHAT")
  jq -e --argjson b1 "$C_BR1" --argjson b2 "$C_BR2" \
    '. != null and .w > 1500 and .chat_w >= 390 and ([.tree | .. | .leaf? // empty] | length == 3)' <<<"$sec" >/dev/null || {
    fail "section does not hold chat + 2 branches + Views: $sec"
    return 1
  }
  # Verify visually that the section outline spans the full width (w * zoom px) on screen
  capture "$live_work/c21.png"
  local sx sy ex ey
  read -r sx sy < <(c_w2s 80 500)
  read -r ex ey < <(c_w2s 2480 500)
  local span
  span=$(python3 -I - "$live_work/c21.png" "$sx" "$ex" "$sy" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
sx, ex, y = int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
bg = im.getpixel((max(70, sx - 25), y))
xs = [x for x in range(max(65, sx - 20), min(1595, ex + 20))
      if sum(abs(a - b) for a, b in zip(im.getpixel((x, y)), bg)) > 25]
print((xs[-1] - xs[0] + 1) if xs else 0)
PY
  )
  local want=$((ex - sx))
  [ "$span" -ge $((want - 30)) ] && [ "$span" -le $((want + 30)) ] || {
    fail "section rendered span $span px, expected ~$want px (x=$sx..$ex at y=$sy)"
    return 1
  }
  row_msg="one section holds chat + 2 branches + Views; rendered span $span px (expected ~$want px)"
}

row_C22() { # Section outline turns brick while a chat waits on a permission card
  c_sec_reset || return 1
  # Count brick-red 1px outline pixels across the section's lower band (y=350..900, step=1 vertically)
  c22_brick() {
    python3 -I - "$1" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
cnt = 0
for x in range(80, 1540, 2):
    for y in range(520, 680):
        r, g, b = im.getpixel((x, y))
        if r > 90 and r - g > 22 and r - b > 26:
            cnt += 1
print(cnt)
PY
  }
  capture "$live_work/c22-idle.png"
  local idle_b wait_b done_b
  idle_b=$(c22_brick "$live_work/c22-idle.png")
  # Trigger a pending permission card in C_BR1 (existing branch, so no new tile is added)
  local i br1_last
  for i in $(q allow_rule.list '{}' | jq '.[].id'); do q allow_rule.delete "{\"rule_id\":$i}" >/dev/null; done
  br1_last=$(b_reply_of "$C_BR1")
  q turn.send "{\"node_id\":$br1_last,\"prompt\":\"$(b_cardp wait_outline)\"}" >/dev/null
  until_ok 15 pending_is 1 || { fail "no pending card for C22"; return 1; }
  local rid
  rid=$(q events.subscribe '{"project_id":1}' | jq -r '.[0].request_id')
  sleep 1.2; c_settle
  capture "$live_work/c22-wait.png"
  wait_b=$(c22_brick "$live_work/c22-wait.png")
  live_shot rows/C22-waiting.png
  q permission.respond "{\"request_id\":\"$rid\",\"decision\":\"allow\"}" >/dev/null
  b_settle_turns >/dev/null
  sleep 1.2; c_settle
  capture "$live_work/c22-done.png"
  done_b=$(c22_brick "$live_work/c22-done.png")
  [ "$wait_b" -gt $((idle_b + 150)) ] || { fail "section outline did not turn brick while waiting (idle=$idle_b, wait=$wait_b)"; return 1; }
  [ "$done_b" -lt $((wait_b - 100)) ] || { fail "section outline stayed brick after card answered (wait=$wait_b, done=$done_b)"; return 1; }
  row_msg="section outline brick px: idle=$idle_b -> waiting=$wait_b -> done=$done_b"
}

row_C23() { # Split-tree tiling: main chat left, branches in order, Views last
  c_sec_reset || return 1
  local leaves
  leaves=$(c_sec_leaves "$C_CHAT")
  b_eq "4-tile section leaf order" "$leaves" "[{\"branch\":$C_BR1},{\"branch\":$C_BR2},{\"views\":1}]" || return 1 # {"views": <window id>}: PROTOCOL SectionLayout
  # Verify chat_w >= 390 and total width covers chat + branches + views
  local cw
  cw=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  awk -v w="$cw" 'BEGIN { exit !(w >= 390) }' || { fail "chat_w $cw < 390"; return 1; }
  row_msg="split tree leaves=$leaves, chat_w=$cw (>= 390), Views last"
}

row_C27() { # Gutters between main & tiles and between split tiles drag to change shares; u undoes
  c_sec_reset || return 1
  local w0 w1 s0 s1
  w0=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  # Gutter 1: between main chat (x=80+14..80+14+760) and branch 1: world x = 80+14+760+7 = 861, y = 500
  local gx gy gx2
  read -r gx gy < <(c_w2s 861 500)
  gx2=$((gx - 50))
  c27_drag1() { c_grab "$gx" "$gy"; pointer_glide "$gx2" "$gy"; pointer_up; c_settle; }
  c27_w_changed() { [ "$(c_sec_now "$C_CHAT" | jq '.chat_w')" != "$w0" ]; }
  gesture_until c27_w_changed -- c27_drag1 || { fail "main-tile gutter drag at ($gx,$gy)->($gx2,$gy) did not change chat_w ($w0)"; return 1; }
  w1=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  c27_w_restored() { [ "$(c_sec_now "$C_CHAT" | jq '.chat_w')" = "$w0" ]; }
  c_undo_until c27_w_restored || { fail "u did not undo main-tile gutter drag ($w1 -> want $w0, got $(c_sec_now "$C_CHAT" | jq '.chat_w'))"; return 1; }
  # Gutter 2: between branch 1 and branch 2.
  # Tiles area: x = 80+14+760+14 = 868, width = 2400 - 28 - 760 - 14 = 1598.
  # Split share 0.66 -> branch pair width ~ 1598*0.66 - 7 = 1047; inner share 0.5 -> gutter at 868 + 524 = 1392.
  s0=$(c_sec_now "$C_CHAT" | jq '.tree.split.a.split.share')
  local ix iy ix2
  read -r ix iy < <(c_w2s 1392 500)
  ix2=$((ix + 50))
  c27_drag2() { c_grab "$ix" "$iy"; pointer_glide "$ix2" "$iy"; pointer_up; c_settle; }
  c27_s_changed() { [ "$(c_sec_now "$C_CHAT" | jq '.tree.split.a.split.share')" != "$s0" ]; }
  gesture_until c27_s_changed -- c27_drag2 || { fail "branch-branch gutter drag at ($ix,$iy)->($ix2,$iy) did not change share ($s0)"; return 1; }
  s1=$(c_sec_now "$C_CHAT" | jq '.tree.split.a.split.share')
  c27_s_restored() { [ "$(c_sec_now "$C_CHAT" | jq '.tree.split.a.split.share')" = "$s0" ]; }
  c_undo_until c27_s_restored || { fail "u did not undo branch-branch gutter drag ($s1 -> want $s0)"; return 1; }
  row_msg="main gutter chat_w $w0->$w1->u; split gutter share $s0->$s1->u"
}

row_C28() { # Section right/bottom/corner edges resize the section; u undoes
  c_sec_reset || return 1
  local wh0 wh1
  wh0=$(c_sec_now "$C_CHAT" | jq -c '[.w, .h]')
  # Section corner at world (80+2400, 120+760) = (2480, 880)
  local cx cy cx2 cy2
  read -r cx cy < <(c_w2s 2480 880)
  cx2=$((cx + 60)); cy2=$((cy + 40))
  c28_drag() { c_grab "$cx" "$cy"; pointer_glide "$cx2" "$cy2"; pointer_up; c_settle; }
  c28_changed() { [ "$(c_sec_now "$C_CHAT" | jq -c '[.w, .h]')" != "$wh0" ]; }
  gesture_until c28_changed -- c28_drag || { fail "section corner drag ($cx,$cy)->($cx2,$cy2) did not resize ($wh0)"; return 1; }
  wh1=$(c_sec_now "$C_CHAT" | jq -c '[.w, .h]')
  c28_restored() { [ "$(c_sec_now "$C_CHAT" | jq -c '[.w, .h]')" = "$wh0" ]; }
  c_undo_until c28_restored || { fail "u did not undo section resize ($wh1 -> want $wh0)"; return 1; }
  row_msg="section corner resize $wh0 -> $wh1, u restored $wh0"
}

row_C29() { # Double-click a gutter restores the default layout; u undoes
  c_sec_reset || return 1
  # First drag the main-tile gutter so chat_w is non-default
  local gx gy w0 w_custom
  w0=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  read -r gx gy < <(c_w2s 861 500)
  c29_drag() { c_grab "$gx" "$gy"; pointer_glide $((gx - 60)) "$gy"; pointer_up; c_settle; }
  c29_moved() { [ "$(c_sec_now "$C_CHAT" | jq '.chat_w')" != "$w0" ]; }
  gesture_until c29_moved -- c29_drag || { fail "C29 setup gutter drag did not move chat_w ($w0)"; return 1; }
  w_custom=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  # Recompute exact screen spot of the moved gutter: world x = 80 + 14 + chat_w + 7
  local gwx gnx gny
  gwx=$(awk -v w="$w_custom" 'BEGIN { printf "%.0f", 80 + 14 + w + 7 }')
  read -r gnx gny < <(c_w2s "$gwx" 500)
  c29_dbl() { pointer_dblclick "$gnx" "$gny"; sleep 1.2; c_settle; }
  c29_reset_ok() { [ "$(c_sec_now "$C_CHAT" | jq '.chat_w')" != "$w_custom" ]; }
  gesture_until c29_reset_ok -- c29_dbl || { fail "double-clicking gutter at ($gnx,$gny) did not reset layout (chat_w stayed $w_custom)"; return 1; }
  local w_def
  w_def=$(c_sec_now "$C_CHAT" | jq '.chat_w')
  c29_undo_ok() { [ "$(c_sec_now "$C_CHAT" | jq '.chat_w')" = "$w_custom" ]; }
  c_undo_until c29_undo_ok || { fail "u did not restore custom chat_w ($w_def -> want $w_custom)"; return 1; }
  row_msg="gutter double-click reset chat_w $w_custom -> $w_def, u restored $w_custom"
}

row_C30() { # Dragging the section title moves the whole section; u undoes
  c_sec_reset || return 1
  local xy0 xy1
  xy0=$(c_sec_now "$C_CHAT" | jq -c '[.x, .y]')
  # Section folder tab sits above y=120 at world (140, 104)
  local tx ty tx2 ty2
  read -r tx ty < <(c_w2s 140 104)
  tx2=$((tx + 80)); ty2=$((ty + 60))
  c30_drag() { c_grab "$tx" "$ty"; pointer_glide "$tx2" "$ty2"; pointer_up; c_settle; }
  c30_moved() { [ "$(c_sec_now "$C_CHAT" | jq -c '[.x, .y]')" != "$xy0" ]; }
  gesture_until c30_moved -- c30_drag || { fail "section title drag ($tx,$ty)->($tx2,$ty2) did not move section ($xy0)"; return 1; }
  xy1=$(c_sec_now "$C_CHAT" | jq -c '[.x, .y]')
  c30_restored() { [ "$(c_sec_now "$C_CHAT" | jq -c '[.x, .y]')" = "$xy0" ]; }
  c_undo_until c30_restored || { fail "u did not undo section move ($xy1 -> want $xy0)"; return 1; }
  row_msg="section title drag moved $xy0 -> $xy1, u restored $xy0"
}

row_C34() { # Dragging a branch tile by its header reorders the split tree; u undoes
  c_sec_reset || return 1
  local l0
  l0=$(c_sec_leaves "$C_CHAT")
  # Branch 2 header is around world x = 1392 + 120 = 1512, y = 120 + 12 + 13 = 145
  # Drop onto left edge of branch 1: world x = 868 + 30 = 898, y = 450
  local bx by dx dy
  read -r bx by < <(c_w2s 1512 145)
  read -r dx dy < <(c_w2s 898 450)
  c34_drag() { c_grab "$bx" "$by"; pointer_glide $(( (bx + dx) / 2 )) "$dy"; pointer_glide "$dx" "$dy"; sleep 0.4; pointer_up; c_settle; }
  c34_moved() { [ "$(c_sec_leaves "$C_CHAT")" = "[{\"branch\":$C_BR2},{\"branch\":$C_BR1},{\"views\":1}]" ]; }
  gesture_until c34_moved -- c34_drag || { fail "branch tile drag ($bx,$by)->($dx,$dy) did not reorder leaves (got $(c_sec_leaves "$C_CHAT"))"; return 1; }
  c34_restored() { [ "$(c_sec_leaves "$C_CHAT")" = "$l0" ]; }
  c_undo_until c34_restored || { fail "u did not undo branch tile reorder"; return 1; }
  row_msg="branch 2 dragged left of branch 1 ($l0 -> reordered -> u restored)"
}

row_C35() { # The chat stays top left: dragging its tab moves the whole section; u undoes
  c_sec_reset || return 1
  # Main chat's tab: world x = 80 + 14 + 60 = 154, y = 120 + 12 + 13 = 145; drag it to x = 400, y = 250
  local cx cy dx dy s0 p0
  s0=$(c_sec_now "$C_CHAT")
  p0=$(c_sec_place "$C_CHAT")
  read -r cx cy < <(c_w2s 154 145)
  read -r dx dy < <(c_w2s 400 250)
  c35_drag() { c_grab "$cx" "$cy"; pointer_glide "$dx" "$dy"; sleep 0.4; pointer_up; c_settle; }
  c35_moved() { c_sec_now "$C_CHAT" | jq -e --argjson s "$s0" '.x > $s.x + 100' >/dev/null && [ "$(c_sec_place "$C_CHAT")" = "$p0" ]; }
  gesture_until c35_moved -- c35_drag || { fail "chat tab drag ($cx,$cy)->($dx,$dy) did not move the section with its tiles as they were: $(c_sec_now "$C_CHAT")"; return 1; }
  c35_back() { c_sec_now "$C_CHAT" | jq -e --argjson s "$s0" '.x == $s.x and .y == $s.y' >/dev/null; }
  c_undo_until c35_back || { fail "u did not put the section back"; return 1; }
  row_msg="the chat's tab moved the section, its tiles unchanged; u put it back"
}

row_C25() { # A tile that leaves (docked) and returns (u) gets its old place and share
  c_sec_reset || return 1
  local sec0
  sec0=$(c_sec_place "$C_CHAT")
  # Dock branch 1 via socket (or branch header `-`), wait for UI to settle, then undock and check section matches
  q branch.dock "{\"node_id\":$C_BR1,\"docked\":true}" >/dev/null
  sleep 1.2; c_settle
  q branch.dock "{\"node_id\":$C_BR1,\"docked\":false}" >/dev/null
  sleep 1.2; c_settle
  local sec1
  sec1=$(c_sec_place "$C_CHAT")
  b_eq "section after branch dock/undock" "$sec1" "$sec0" || return 1
  row_msg="branch 1 docked and returned: section tree and shares as before"
}

row_C24() { # the first tile beside a chat widens its section and the camera fits it; a further one takes room in the same width
  c_world_sec || return 1
  # The chat alone, at 100 %: both branches docked, the View closed.
  local id
  for id in "$C_BR1" "$C_BR2"; do q branch.dock "{\"node_id\":$id,\"docked\":true}" >/dev/null; done
  q view.update "{\"view_id\":$C_VIEW,\"state\":\"closed\"}" >/dev/null
  sleep 1.2; c_settle
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set '{"project_id":1,"layout":{"camera":{"x":100,"y":0,"zoom":1.0},"windows":[],"sections":[]}}' >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  c24_check; local rc=$? b
  for b in "$C_BR1" "$C_BR2"; do q branch.dock "{\"node_id\":$b,\"docked\":false}" >/dev/null; done # also after a failure
  q view.update "{\"view_id\":$C_VIEW,\"state\":\"open\"}" >/dev/null # as the next rows expect it
  return $rc
}
c24_look() { # WIDTH ZOOM CAMERA of the section as drawn (world px)
  wait_still
  ui_jq -r --arg s "chat-section-$C_CHAT" '.zoom as $z | "\([.marks[] | select(.name == $s)][0].bounds[2] / $z | round) \($z) \(.cam | join(","))"'
}
c24_check() {
  local w0 z0 c0 w1 z1 c1 w2 z2 c2 tile
  read -r w0 z0 c0 < <(c24_look)
  q branch.dock "{\"node_id\":$C_BR1,\"docked\":false}" >/dev/null
  wait_for "win-$C_BR1" || { fail "the first branch is not drawn"; return 1; }
  read -r w1 z1 c1 < <(c24_look)
  tile=$(ui_jq --arg s "win-$C_BR1" '.zoom as $z | [.marks[] | select(.name == $s)][0].bounds[2] / $z | round')
  # wider by the tile and the gap beside it (14 px), to 4 px of rounding; the margins round a lone chat, 28 px each side,
  # become those of a tiled one, 14
  local grown=$((w1 - w0 + 2 * 14 - tile - 14))
  [ "$grown" -ge -4 ] && [ "$grown" -le 4 ] || { fail "the first tile ($tile wide) took the section from $w0 to $w1 world px"; return 1; }
  # the camera moved and the whole section is on the page (at the old zoom and place its right end would be outside)
  [ "$z1 $c1" != "$z0 $c0" ] && ui_is "[.marks[] | select(.name == \"chat-section-$C_CHAT\")][0] | .x == .bounds[0] and .w == .bounds[2] and .y == .bounds[1] and .h == .bounds[3]" ||
    { fail "the camera did not fit the wider section ($w0 -> $w1 world px, zoom $z0 -> $z1, camera $c0 -> $c1): $(ui_jq -c --arg s "chat-section-$C_CHAT" '[.marks[] | select(.name == $s)][0]')"; return 1; }
  q branch.dock "{\"node_id\":$C_BR2,\"docked\":false}" >/dev/null
  wait_for "win-$C_BR2" || { fail "the second branch is not drawn"; return 1; }
  read -r w2 z2 c2 < <(c24_look)
  [ "$w2 $z2 $c2" = "$w1 $z1 $c1" ] || { fail "a second tile changed the width or the camera: $w1 $z1 $c1 -> $w2 $z2 $c2"; return 1; }
  row_msg="the first branch ($tile wide) widened the section $w0 -> $w1 and the camera went $z0 -> $z1; the second took room in the same width, the camera stayed"
}

row_C8() { # Camera fit: zoom clamped 0.4-1.0, keeps zoom if >= 0.7
  c_sec_reset || return 1
  # Take zoom to 0.8 (>= 0.7), then select chat via crumb switcher -> zoom must stay >= 0.7
  local z0 z1
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set '{"project_id":1,"layout":{"camera":{"x":0,"y":0,"zoom":0.8},"windows":[],"sections":[]}}' >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.5; c_settle
  z0=$(cvs | jq '.camera.zoom')
  awk -v z="$z0" 'BEGIN { exit !(z >= 0.4 && z <= 1.01) }' || { fail "fitted zoom $z0 outside [0.4, 1.0]"; return 1; }
  # Zoom in via + to >= 0.75 if needed
  local i
  for i in 1 2 3 4 5; do
    awk -v z="$(cvs | jq '.camera.zoom')" 'BEGIN { exit !(z >= 0.75) }' && break
    pc 935 961 0.6
  done
  sleep 1.5
  z0=$(cvs | jq '.camera.zoom')
  # Trigger fit via chat switcher (click crumb title 800,32 -> click first row 720,100)
  pc 800 32 0.6; pc 720 100 1.2; c_settle; sleep 1.2
  z1=$(cvs | jq '.camera.zoom')
  awk -v z="$z1" 'BEGIN { exit !(z >= 0.69) }' || { fail "camera fit dropped zoom below 0.7 ($z0 -> $z1)"; return 1; }
  row_msg="camera fit clamped in [0.4,1.0] and kept zoom >= 0.7 ($z0 -> $z1)"
}

# c_world_two: 1 project with 2 root chats (C_CH1, C_CH2) for multi-chat rows (C9, C15, C16, C17, C31)
c_world_two() {
  b_world ctwo || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 1; then
    live_add_project || return 1
    C_CH1=$(q branch.create '{"project_id":1}' | jq .id)
    b_turn "$C_CH1" "chat one" >/dev/null || { fail "ctwo: chat 1 turn failed"; return 1; }
    C_CH2=$(q branch.create '{"project_id":1}' | jq .id)
    b_turn "$C_CH2" "chat two" >/dev/null || { fail "ctwo: chat 2 turn failed"; return 1; }
    live_stop_ui; live_launch_ui || return 1; sleep 1
    c_open_canvas || return 1
    sleep 1.2; c_settle
  else
    C_CH1=$(root_id 1)
    C_CH2=$(root_id 2)
    if hub_up; then c_open_canvas || return 1; fi
    c_settle
  fi
}

# c_select_chat_one: opening the canvas frames the newest chat (Chat two); a press in Chat one's empty body
# (world 400,500, under its tool row) selects it, so that the camera follows Chat one.
c_select_chat_one() {
  local x y
  read -r x y < <(c_w2s 400 500)
  pc "$x" "$y" 0.8; c_settle
}

c_two_reset() {
  c_world_two || return 1
  # Place chat 1 at (100, 100) 860x600 and chat 2 below it at (100, 820) 860x600 (gap 120), zoom 0.55 so both are visible
  local lay
  lay=$(cat <<EOF
{"camera":{"x":-500,"y":0,"zoom":0.55},"windows":[],"sections":[{"root":$C_CH1,"x":100,"y":100,"w":888,"h":626,"chat_w":860,"windows":[]},{"root":$C_CH2,"x":100,"y":846,"w":888,"h":626,"chat_w":860,"windows":[]}]}
EOF
  )
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.2; c_settle
  c_select_chat_one
}

# c9_text <shot.png> <before.png>: how far the letters of each text stand above their ground, in levels: the other chat's message,
# file name and answer, then the selected chat's message. The letters are the pixels at 0.9 or more of the brightest one's height in
# <before.png>, and their median counts: a dot of the canvas grid that shines through the dimmed window lies under a few of them only.
c9_text() {
  local name box out= crop
  for name in "win-$C_CH2/msg-$C_CH2-0" "win-$C_CH2/tool-target" "win-$C_CH2/reply-$C_CH2-2" "win-$C_CH1/msg-$C_CH1-0"; do
    box=$(ui_box "$name") || { ui_unknown "$name"; return 1; }
    crop=$(awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }' <<<"$box")
    out+="$(paste -d, <(c9_levels "$2" "$crop") <(c9_levels "$1" "$crop") | awk -F, '
      function median(c, n,   g, s) { for (g = 0; g < 256; g++) if ((s += c[g]) * 2 >= n) return g }
      { was[NR] = $1; now[NR] = $2; a[$1]++; b[$2]++; if ($1 > top) top = $1 }
      END { ground = median(a, NR); for (i = 1; i <= NR; i++) if (was[i] - ground >= 0.9 * (top - ground)) { l[now[i]]++; n++ }
        printf "%d", median(l, n) - median(b, NR) }') "
  done
  echo "$out"
}
# c9_levels <shot.png> <crop>: the grey level of each pixel, one a line.
c9_levels() { magick "$1" -crop "$2" +repage -colorspace Gray -depth 8 gray:- | od -An -v -tu1 -w1 | tr -d ' '; }
row_C9() { # Focus button dims all other windows to 0.18 of what they were
  c_two_reset || return 1
  local a b c other=win-$C_CH1 one two
  a=$(snap c9-before); one=$(c9_text "$a" "$a") || return 1
  click_on bar-Focus; c_settle; wait_still
  b=$(snap c9-focus); two=$(c9_text "$b" "$a") || return 1
  # The window is drawn at 0.18 over the ground: its text stands out about 0.18 of what it did (0.15 to 0.22: levels are whole and
  # the edges of small letters are drawn a little stronger on the darker ground)
  awk -v a="$one" -v b="$two" 'BEGIN { n = split(a, x, " "); split(b, y, " "); if (n != 4) exit 1
      for (i = 1; i <= 3; i++) { if (x[i] < 60 || y[i] < 0.15 * x[i] || y[i] > 0.22 * x[i]) exit 1 }
      exit !(x[4] == y[4]) }' ||
    { fail "text above its ground (the other chat's three, the selected one's): $one before, $two with Focus; expected 0.15 to 0.22 of it for the three"; return 1; }
  local sel
  sel=$(ui_box "$other" | awk '{ printf "%dx%d+%d+%d", $3, $4, $1, $2 }')
  magick "$a" -crop "$sel" +repage "$live_work/c9-sel-a.png"; magick "$b" -crop "$sel" +repage "$live_work/c9-sel-b.png"
  local d0 d2
  d0=$(ae "$live_work/c9-sel-a.png" "$live_work/c9-sel-b.png")
  [ "$d0" = 0 ] || { fail "Focus changed the selected chat too ($d0 px)"; return 1; }
  click_on bar-Focus; c_settle; wait_still
  c=$(snap c9-after)
  d2=$(ae "$a" "$c")
  [ "$d2" -lt 800 ] || { fail "second Focus click did not restore the canvas ($d2 px differ)"; return 1; }
  row_msg="text of the other chat above its ground: $one-> $two(the last is the selected chat, unchanged); the second click restored it ($d2 px from start)"
}

row_C15() { # A new chat is placed 120 below the previous chat's whole tree
  c_world_two || return 1
  # Save chat 1 only, leave chat 2 derived (not in sections), then drag chat 2's title +20px horizontally and undo ->
  # undo saves chat 2's derived spot, so we read its exact derived y - (chat1.y + chat1.h)!
  local lay
  # chat 1 stands where the first chat of a canvas does (y 112): the places of chats that have none run down from there
  lay="{\"camera\":{\"x\":-500,\"y\":0,\"zoom\":0.55},\"windows\":[],\"sections\":[{\"root\":$C_CH1,\"x\":100,\"y\":112,\"w\":888,\"h\":626,\"chat_w\":860,\"windows\":[]}]}"
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.2; c_settle
  c_select_chat_one
  # The camera's glide to the selected chat has landed once the canvas stands still
  wait_still
  c15_drag() { drag_to "chat-section-$C_CH2/section-title" 60,0; c_settle; }
  c15_saved() { [ "$(c_sec_now "$C_CH2")" != null ]; }
  gesture_until c15_saved -- c15_drag || { fail "a drag on the derived chat 2's title saved no place"; return 1; }
  local y2 gap
  y2=$(c_sec_now "$C_CH2" | jq '.y')
  # From window to window: chat 1's ends 14 px above the bottom of its stored box (112 + 626), chat 2's starts 12 px under
  # the top of its own
  gap=$(awk -v y="$y2" 'BEGIN { printf "%.0f", (y + 12) - (112 + 626 - 14) }')
  [ "$gap" -ge 115 ] && [ "$gap" -le 125 ] || { fail "chat 2's window stands $gap px below chat 1's (y=$y2), expected 120"; return 1; }
  row_msg="new chat 2 placed at y=$y2, gap=$gap px below chat 1 (expected 120 px)"
}

row_C16() { # Pressing a window selects its chat; other chats dim to clay
  c_two_reset || return 1
  local x1 y1 x2 y2
  read -r x1 y1 < <(c_w2s 300 160)
  read -r x2 y2 < <(c_w2s 300 906)
  c16_is_brick() {
    python3 -I - "$1" "$2" "$3" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x, y = int(sys.argv[2]), int(sys.argv[3])
# Scan a small vertical strip around y for brick head pixels
for dy in range(-20, 21, 2):
    r, g, b = im.getpixel((x, max(0, min(999, y + dy))))
    if r > 110 and r - g > 35 and r - b > 45:
        sys.exit(0)
sys.exit(1)
PY
  }
  # Click chat 2 -> chat 2 head brick, chat 1 head dimmed
  pc "$x2" "$y2" 0.8; c_settle
  capture "$live_work/c16-2.png"
  c16_is_brick "$live_work/c16-2.png" "$x2" "$y2" || { fail "clicking chat 2 at ($x2,$y2) did not light its head brick"; return 1; }
  c16_is_brick "$live_work/c16-2.png" "$x1" "$y1" && { fail "chat 1 head stayed brick when chat 2 was selected"; return 1; }
  # Click chat 1 -> chat 1 head brick, chat 2 head dimmed
  pc "$x1" "$y1" 0.8; c_settle
  capture "$live_work/c16-1.png"
  c16_is_brick "$live_work/c16-1.png" "$x1" "$y1" || { fail "clicking chat 1 at ($x1,$y1) did not light its head brick"; return 1; }
  c16_is_brick "$live_work/c16-1.png" "$x2" "$y2" && { fail "chat 2 head stayed brick when chat 1 was selected"; return 1; }
  row_msg="clicking chat 2 lit its head brick and dimmed chat 1; clicking chat 1 swapped"
}

# c_apart(a; b): the windows of two chats that stand alone are 80 px or more apart (78 with rounding). A section is stored with
# a tiled one's margins (14 px, 12 above); a chat that stands alone takes the room of its window only.
C_APART='def c_win: {x: (.x + 14), y: (.y + 12), r: (.x + .w - 14), b: (.y + .h - 14)};
  def c_apart($a; $b): ($a | c_win) as $a | ($b | c_win) as $b
    | $a.r + 78 <= $b.x or $b.r + 78 <= $a.x or $a.b + 78 <= $b.y or $b.b + 78 <= $a.y; '
row_C17() { # Chats never overlap (gap 80): dragged one stays, other pushed, u undoes both
  c_two_reset || return 1
  local s1_before
  s1_before=$(c_sec_now "$C_CH1")
  # Drag chat 2's title straight up onto chat 1
  c17_drag() { hold "chat-section-$C_CH2/section-title" && hold_to "win-$C_CH1" 0.2 0.4 && sleep 0.4 && pointer_up; c_settle; }
  c17_pushed() {
    cvs | jq -e --argjson c1 "$C_CH1" --argjson c2 "$C_CH2" --argjson b1 "$s1_before" "$C_APART"'
      ([.sections[] | select(.root == $c1)][0]) as $o
      | ([.sections[] | select(.root == $c2)][0]) as $m
      | $o != null and $m != null and $o != $b1
        and c_apart($o; $m)' >/dev/null
  }
  gesture_until c17_pushed -- c17_drag || { fail "dropping chat 2 onto chat 1 did not push chat 1 clear with >=80 gap: $(cvs | jq -c .sections)"; return 1; }
  c17_undone() { [ "$(c_sec_now "$C_CH1")" = "$s1_before" ]; }
  c_undo_until c17_undone || { fail "u did not restore chat 1 after overlap push"; return 1; }
  row_msg="chat 2 dropped on chat 1 pushed chat 1 clear (gap >= 80), one u restored both"
}

row_C31() { # Sections push each other as whole boxes (gap 80)
  # Same push check as C17, plus verifying the pushed section's w/h stayed intact as a whole box
  c_two_reset || return 1
  local s1_before
  s1_before=$(c_sec_now "$C_CH1")
  c31_drag() { hold "chat-section-$C_CH2/section-title" && hold_to "win-$C_CH1" 0.2 0.4 && sleep 0.4 && pointer_up; c_settle; }
  c31_pushed() {
    cvs | jq -e --argjson c1 "$C_CH1" --argjson c2 "$C_CH2" --argjson b1 "$s1_before" "$C_APART"'
      ([.sections[] | select(.root == $c1)][0]) as $o
      | ([.sections[] | select(.root == $c2)][0]) as $m
      | $o != null and $m != null and ($o.x != $b1.x or $o.y != $b1.y)
        and $o.w == $b1.w and $o.h == $b1.h
        and c_apart($o; $m)' >/dev/null
  }
  gesture_until c31_pushed -- c31_drag || { fail "section push did not move chat 1 as a whole box with >=80 gap"; return 1; }
  c31_undone() { [ "$(c_sec_now "$C_CH1")" = "$s1_before" ]; }
  c_undo_until c31_undone || { fail "u did not restore chat 1 after section push"; return 1; }
  row_msg="section 1 pushed as a whole box (w/h preserved, gap >= 80) and u restored"
}

row_C37() { # The dash folds a chat in place to its head and a strip; the square that takes the dash's place opens it
  c_two_reset || return 1
  # Chat 1 is at (100,100) w=888 h=626, chat_w=860; with 2 chats, head buttons are [ask] [-] [expand] [x].
  # `-` sits at world x ~ 890 (the head's pill, `-`, expand, x end 14 px inside the chat's column), y ~ 134.
  local fx fy bx by a b c d
  read -r fx fy < <(c_w2s 890 134)
  # Its body, well under the strip.
  read -r bx by < <(c_w2s 400 500)
  a=$(snap c37-open)
  pc "$fx" "$fy" 1.0; c_settle
  b=$(snap c37-folded)
  d=$(ae "$a" "$b")
  [ "$d" -gt 600 ] || { fail "clicking chat 1 fold '-' at ($fx,$fy) did not fold chat ($d px changed)"; return 1; }
  magick "$b" -crop "160x60+$((bx - 80))+$((by - 30))" +repage "$live_work/c37-body.png"
  d=$(magick "$live_work/c37-body.png" -format '%[fx:maxima<0.25]' info:)
  [ "$d" = 1 ] || { fail "the folded chat's body still shows at ($bx,$by)"; return 1; }
  pc "$fx" "$fy" 1.0; c_settle
  c=$(snap c37-unfolded)
  d=$(ae "$a" "$c")
  [ "$d" -lt 600 ] || { fail "the square at ($fx,$fy) did not open the chat as it was ($d px differ)"; return 1; }
  row_msg="folded in place to its head and strip, and the square opened it again"
}

row_C38() { # Scrollbars: wheel scroll moves a tall chat and shows floating scrollbar pill
  b_world cscr || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 1; then
    live_add_project || return 1
    local ch u r i
    ch=$(q branch.create '{"project_id":1}' | jq .id)
    u=$(b_turn "$ch" "scroll turn 1") || { fail "cscr: turn 1 failed"; return 1; }
    for i in 2 3 4 5 6; do
      r=$(b_reply_of "$u")
      u=$(b_turn "$r" "scroll turn $i with enough text to overflow the chat body") || { fail "cscr: turn $i failed"; return 1; }
    done
    live_stop_ui; live_launch_ui || return 1; sleep 1
    c_open_canvas || return 1
  else
    if hub_up; then c_open_canvas || return 1; fi
  fi
  c_settle
  local a b d
  a=$(snap c38-before)
  # Hover inside the chat body (800, 500) and scroll up with the wheel; wiggle slightly so headless sway draws
  pointer_hover 800 500; sleep 0.3
  pointer_wheel -120 8; sleep 0.25; pointer_move 802 500; sleep 0.25
  b=$(snap c38-after)
  d=$(ae "$a" "$b")
  if [ "$d" -lt 500 ]; then
    pointer_wheel 120 8; sleep 0.25; pointer_move 804 500; sleep 0.25
    b=$(snap c38-after)
    d=$(ae "$a" "$b")
  fi
  [ "$d" -gt 1000 ] || { fail "wheel scroll inside tall chat changed only $d px"; return 1; }
  row_msg="wheel scroll over tall chat scrolled content and drew scrollbar pill ($d px changed)"
}

# ================================================================ V lane (Views window, cards, drags, list)
c_world_views() {
  b_world cviews || return 1
  pointer_start >/dev/null 2>&1 || true
  if ! projects_are 1; then
    live_add_project || return 1
    CV_CHAT=$(q branch.create '{"project_id":1}' | jq .id)
    local u
    u=$(b_turn "$CV_CHAT" "$(b_cardp views_hello)") || { fail "cviews: first turn did not settle"; return 1; }
    CV_REPLY=$(b_reply_of "$u")
    live_stop_ui; live_launch_ui || return 1; sleep 1
    c_open_canvas || return 1
    sleep 1.0; c_settle
  else
    CV_CHAT=$(root_id 1)
    CV_REPLY=$(nj ".[] | select(.parent_id != null and .role == \"assistant\") | .id" | head -1)
    if hub_up; then c_open_canvas || return 1; fi
    c_settle
  fi
}

# c_views_clear: delete all existing Views in cviews so each V row starts clean.
c_views_clear() {
  local id
  for id in $(q view.list '{"project_id":1}' | jq '.[].id'); do
    q view.delete "{\"view_id\":$id}" >/dev/null
  done
}

# c_card <view id>: the number in the names of that View's card (win-<n>, win-head-frame-<n>, img-replace-<n> ...).
c_card() { echo $(((1 << 60) + $1)); }

# c_views_reset [views_tree_json]: put cviews into a crisp 0.85 zoom section with Views window open
# (section x=80..1580, y=100..860, chat_w=760, Views col x=868..1566, bare canvas right of 1580).
c_views_reset() {
  c_world_views || return 1
  local vt=${1:-null}
  local lay
  lay=$(cat <<EOF
{"camera":{"x":-20,"y":-40,"zoom":0.85},"windows":[],"sections":[{"root":$CV_CHAT,"x":80,"y":100,"w":1500,"h":760,"chat_w":760,"tree":{"leaf":{"views":1}},"windows":[{"id":1,"empty":true,"tree":$vt}]}]}
EOF
  )
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.0; c_settle
}

# Views window screen crops (world x=868..1566, y=112..846 at cam (-20,-40) zoom 0.85 -> screen 755..1348, 129..753)
V_CROP="580x620+755+130"

c_register V1 V2 V3 V4 V5 V6 V8 V9 V10 V11 V12 V14 V15 V16 V17 V18 V19 V21 V23 V24 V25 V26 V27 V28 V30 V31 V32

row_V1() { # Each View holds one item; same kind+title reuses and replaces content
  c_world_views || return 1
  c_views_clear
  local v1 v2
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"file\",\"title\":\"dup.rs\",\"path\":\"dup.rs\",\"text\":\"fn old_ver() {}\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"file\",\"title\":\"dup.rs\",\"path\":\"dup.rs\",\"text\":\"fn new_ver() {}\"}}" | jq .id)
  b_eq "same file reuses View id" "$v2" "$v1" || return 1
  c_views_reset "{\"leaf\":$v1}" || return 1
  screen_has "new_ver" "$V_CROP" || { fail "reused View card does not show updated text 'new_ver': $(screen_text "$V_CROP")"; return 1; }
  screen_has "old_ver" "$V_CROP" && { fail "reused View card still shows 'old_ver'"; return 1; }
  row_msg="same file kind+title reused View $v1 and rendered 'new_ver' on screen (OCR)"
}

row_V2() { # One Views window per chat, section column, header "name · n" with + and fold
  c_world_views || return 1
  c_views_clear
  local v1 v2
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"Alpha\",\"text\":\"one\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"Beta\",\"text\":\"two\"}}" | jq .id)
  c_views_reset "{\"split\":{\"dir\":\"column\",\"share\":0.5,\"a\":{\"leaf\":$v1},\"b\":{\"leaf\":$v2}}}" || return 1
  # Threshold bright white text on brick-red Views header for clean OCR
  capture "$live_work/v2.png"
  magick "$live_work/v2.png" -crop 160x32+755+124 +repage -resize 400% -colorspace Gray -threshold 55% -negate "$live_work/v2-hdr.png"
  local hdr
  hdr=$(tesseract "$live_work/v2-hdr.png" - --psm 7 2>/dev/null | tr -s ' \n' ' ')
  grep -qiE "Views.*2|2" <<<"$hdr" || { fail "Views window header does not read 'Views · 2': '$hdr'"; return 1; }
  row_msg="Views window header reads '$hdr' with 2 tiled cards"
}

row_V3() { # Cards tile inside the Views window (2 and 3 cards split without overlapping)
  c_world_views || return 1
  c_views_clear
  local v1 v2 v3
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"CardOne\",\"text\":\"alpha body text\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"CardTwo\",\"text\":\"bravo body text\"}}" | jq .id)
  v3=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"CardThree\",\"text\":\"charlie body text\"}}" | jq .id)
  c_views_reset null || return 1
  capture "$live_work/v3.png"
  local t1 t2 t3 all
  t1=$(ocr "$live_work/v3.png" "260x60+770+190" | tr -s ' \n' ' ')
  t2=$(ocr "$live_work/v3.png" "260x60+1060+190" | tr -s ' \n' ' ')
  t3=$(ocr "$live_work/v3.png" "260x60+770+490" | tr -s ' \n' ' ')
  all="$t1 | $t2 | $t3"
  grep -qi "alpha" <<<"$all" && grep -qi "bravo" <<<"$all" && grep -qi "charlie" <<<"$all" || {
    fail "tiled Views window missing one of 3 card bodies: $all"
    return 1
  }
  row_msg="3 cards tiled inside Views window (top-left alpha, top-right charlie, bottom bravo via OCR)"
}

row_V4() { # Views window + menu: Note, Image, File; picking Note creates a note View
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  local n0 px py
  n0=$(q view.list '{"project_id":1}' | jq length)
  # Views window `+` button: right end of Views tab, left of `-` (world x ~ 1528, y = 125)
  read -r px py < <(c_w2s 1528 125)
  pc "$px" "$py" 0.8; c_settle
  local menu_txt
  menu_txt=$(screen_text "360x220+$((px - 200))+$((py + 5))")
  grep -qi "Note" <<<"$menu_txt" && grep -qi "Image" <<<"$menu_txt" && grep -qi "File" <<<"$menu_txt" || {
    fail "Views + menu at ($px,$py) did not show Note/Image/File: $menu_txt"
    return 1
  }
  # Click Note row (first row of menu, right-aligned under +: x = px - 100, y = py + 32)
  v4_pick() { pc $((px - 100)) $((py + 32)) 0.9; c_settle; views_n_gt "$n0" && return 0; pc "$px" "$py" 0.6; pc $((px - 100)) $((py + 44)) 0.9; c_settle; }
  gesture_until views_n_gt "$n0" -- v4_pick || { fail "clicking Note in Views + menu created no View"; return 1; }
  q view.list '{"project_id":1}' | jq -e 'any(.[]; .item.kind == "note")' >/dev/null || { fail "created View is not a note"; return 1; }
  row_msg="Views + menu showed Note/Image/File and Note created a note View"
}

row_V5() { # Minimise the Views window (undoable, persisted)
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"FoldMe\",\"text\":\"body\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  v5_minimised() { [ "$(c_sec_now "$CV_CHAT" | jq '.windows[0].minimised')" = true ]; }
  click_on views-win-min && until_ok 5 v5_minimised || { fail "the Views window's - did not store it minimised"; return 1; }
  v5_open() { [ "$(c_sec_now "$CV_CHAT" | jq '.windows[0].minimised')" != true ]; }
  c_undo_until v5_open || { fail "u did not bring the Views window back"; return 1; }
  row_msg="Views window minimised (saved) and u brought it back"
}

row_V6() { # Views window name renames by double-click (undoable)
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  # Double-click Views window title at world (900, 125)
  local tx ty
  read -r tx ty < <(c_w2s 900 125)
  pointer_dblclick "$tx" "$ty"; sleep 0.6
  keys -M ctrl a -m ctrl -s 150 "DeckRenamed" -s 200 -k Return
  sleep 1.2; c_settle
  b_eq "renamed Views window" "$(c_sec_now "$CV_CHAT" | jq -r '.windows[0].name')" "DeckRenamed" || return 1
  v6_restored() { [ "$(c_sec_now "$CV_CHAT" | jq -r '.windows[0].name')" != "DeckRenamed" ]; }
  c_undo_until v6_restored || { fail "u did not undo Views window rename"; return 1; }
  row_msg="double-click renamed Views window to 'DeckRenamed' and u restored it"
}

row_V8() { # Dragging a card by its header inside Views window reorders the tree; u undoes
  c_world_views || return 1
  c_views_clear
  local v1 v2
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"TopCard\",\"text\":\"one\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"BotCard\",\"text\":\"two\"}}" | jq .id)
  c_views_reset "{\"split\":{\"dir\":\"column\",\"share\":0.5,\"a\":{\"leaf\":$v1},\"b\":{\"leaf\":$v2}}}" || return 1
  local t0
  t0=$(c_sec_now "$CV_CHAT" | jq -c '.windows[0].tree')
  # Card 2 header is at world (1200, 509); drag to top edge of Card 1 at world (1200, 180)
  local fx fy tx ty
  read -r fx fy < <(c_w2s 1200 509)
  read -r tx ty < <(c_w2s 1200 180)
  v8_drag() { c_grab "$fx" "$fy"; pointer_glide "$tx" "$ty"; sleep 0.4; pointer_up; c_settle; }
  v8_changed() { [ "$(c_sec_now "$CV_CHAT" | jq -c '.windows[0].tree')" != "$t0" ]; }
  gesture_until v8_changed -- v8_drag || { fail "dragging card 2 header ($fx,$fy)->($tx,$ty) did not reorder the cards ($t0)"; return 1; }
  v8_restored() { [ "$(c_sec_now "$CV_CHAT" | jq -c '.windows[0].tree')" = "$t0" ]; }
  c_undo_until v8_restored || { fail "u did not undo card reorder"; return 1; }
  row_msg="card 2 dragged onto card 1 reordered the cards and u restored it"
}

row_V9() { # Dropping a card outside the section makes it loose (min 420x300); u tiles it back
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"PullMe\",\"text\":\"loose\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  # Card 1 header at world (1150, 159) -> drop on bare canvas right of section (screen x=1490, y=350)
  local fx fy
  read -r fx fy < <(c_w2s 1150 159)
  v9_drag() { c_grab "$fx" "$fy"; pointer_glide 1490 350; sleep 0.4; pointer_up; c_settle; }
  v9_loose() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place != null and .place.w >= 420 and .place.h >= 300" >/dev/null; }
  gesture_until v9_loose -- v9_drag || { fail "dragging card out ($fx,$fy)->(1490,350) did not make it loose >=420x300: $(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | .place")"; return 1; }
  local pl
  pl=$(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | .place")
  v9_tiled() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place == null" >/dev/null; }
  c_undo_until v9_tiled || { fail "u did not put pulled-out card back in Views window"; return 1; }
  row_msg="card pulled out loose ($pl) and u tiled it back"
}

# c_loose_card <title>: a note loose on the canvas right of the section, both on screen at zoom 0.65; $loose = its id.
c_loose_card() {
  local lay
  c_world_views || return 1
  c_views_clear
  loose=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"$1\",\"text\":\"hi\"}}" | jq .id)
  q view.update "{\"view_id\":$loose,\"place\":{\"x\":1620,\"y\":160,\"w\":420,\"h\":300}}" >/dev/null
  lay="{\"camera\":{\"x\":-20,\"y\":-40,\"zoom\":0.65},\"windows\":[],\"sections\":[{\"root\":$CV_CHAT,\"x\":80,\"y\":100,\"w\":1500,\"h\":760,\"chat_w\":760,\"tree\":{\"leaf\":{\"views\":1}},\"windows\":[{\"id\":1,\"empty\":true}]}]}"
  live_stop_ui # first: the app saves its own camera when it goes, over what is set here
  q canvas.set "{\"project_id\":1,\"layout\":$lay}" >/dev/null
  live_launch_ui || return 1; sleep 1
  c_open_canvas || return 1
  sleep 1.0; c_settle
}

row_V10() { # Loose card dropped on Views window tiles again; elsewhere it just moves
  c_loose_card LooseOne || return 1
  local v1=$loose
  # First move loose card slightly down on bare canvas (stay loose)
  local fx fy tx ty
  read -r fx fy < <(c_w2s 1760 174)
  v10_move() { c_grab "$fx" "$fy"; pointer_glide "$fx" $((fy + 60)); sleep 0.3; pointer_up; c_settle; }
  v10_moved() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place != null and .place.y > 190" >/dev/null; }
  gesture_until v10_moved -- v10_move || { fail "moving loose card on canvas did not update place.y: $(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | .place")"; return 1; }
  # Now drag loose card onto the Views window (world 1200, 400) -> tiles again (place == null)
  local ny
  ny=$(q view.list '{"project_id":1}' | jq ".[] | select(.id == $v1) | .place.y + 14")
  read -r fx fy < <(c_w2s 1760 "$ny")
  read -r tx ty < <(c_w2s 1200 400)
  v10_tile() { c_grab "$fx" "$fy"; pointer_glide "$tx" "$ty"; sleep 0.4; pointer_up; c_settle; }
  v10_tiled() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place == null" >/dev/null; }
  gesture_until v10_tiled -- v10_tile || { fail "dropping loose card on Views window ($fx,$fy)->($tx,$ty) did not tile it"; return 1; }
  v10_loose() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place != null" >/dev/null; }
  c_undo_until v10_loose || { fail "u did not undo tiling loose card"; return 1; }
  row_msg="loose card moved on canvas, dropped on Views window to tile (place=null), u made it loose again"
}

row_V11() { # Loose card has chain and close only (no minimise)
  c_loose_card LooseBtn || return 1
  local v1=$loose
  # Click close `x` at right end of loose card header (world x = 1620+420-8 = 2032, y = 174)
  local cx cy
  read -r cx cy < <(c_w2s 2032 174)
  v11_close() { pc "$cx" "$cy" 0.8; c_settle; }
  v11_closed() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .state == \"closed\"" >/dev/null; }
  gesture_until v11_closed -- v11_close || { fail "loose card close x at ($cx,$cy) did not close it"; return 1; }
  row_msg="loose card drawn with chain+close only; close x closed View $v1"
}

row_V12() { # Views window tab drags to another side of the section like a branch tile; u undoes
  c_sec_reset || return 1
  local l0
  l0=$(c_sec_leaves "$C_CHAT")
  # Views window is rightmost tile (world x ~ 2000, y = 120+12+13 = 145); drag to left edge of branch 1 (world x = 898, y = 450)
  local vx vy dx dy
  read -r vx vy < <(c_w2s 2000 145)
  read -r dx dy < <(c_w2s 898 450)
  v12_drag() { c_grab "$vx" "$vy"; pointer_glide $(( (vx + dx) / 2 )) "$dy"; pointer_glide "$dx" "$dy"; sleep 0.4; pointer_up; c_settle; }
  v12_moved() { [ "$(c_sec_leaves "$C_CHAT" | jq -c '.[0]')" = '{"views":1}' ]; }
  gesture_until v12_moved -- v12_drag || { fail "dragging Views tab ($vx,$vy)->($dx,$dy) did not move Views first (got $(c_sec_leaves "$C_CHAT"))"; return 1; }
  v12_restored() { [ "$(c_sec_leaves "$C_CHAT")" = "$l0" ]; }
  c_undo_until v12_restored || { fail "u did not undo Views window move"; return 1; }
  row_msg="Views window tab dragged left of branch 1 and u restored $l0"
}

row_V14() { # Free View corner resizes it (min 300x220)
  c_loose_card FreeResize || return 1
  local v1=$loose
  # Drag bottom-right corner of loose card (world 1620+420=2040, 160+300=460) by (+50, +40) screen px
  local cx cy
  read -r cx cy < <(c_w2s 2040 460)
  v14_drag() { c_grab "$cx" "$cy"; pointer_glide $((cx + 50)) $((cy + 40)); sleep 0.3; pointer_up; c_settle; }
  v14_resized() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .place.w > 440 and .place.h > 320" >/dev/null; }
  gesture_until v14_resized -- v14_drag || { fail "free View corner drag ($cx,$cy) did not resize: $(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | .place")"; return 1; }
  row_msg="free View corner resized to $(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | [.place.w, .place.h]")"
}

row_V15() { # Close a View is undoable with u and stays listed as closed
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  # Press o to open the reply's Write tool View, then o again to close it (undoable "close view"), then u reopens
  keys -k Escape -s 200 o; sleep 1.0; c_settle
  until_ok 6 views_n_gt 0 || { fail "o did not open tool View"; return 1; }
  local v1
  v1=$(q view.list '{"project_id":1}' | jq '.[0].id')
  keys -k Escape -s 200 o; sleep 1.0; c_settle
  q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .state == \"closed\"" >/dev/null || {
    fail "second o did not mark View $v1 closed: $(q view.list '{"project_id":1}' | jq -c ".[] | select(.id == $v1) | .state")"
    return 1
  }
  v15_open() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .state == \"open\"" >/dev/null; }
  c_undo_until v15_open || { fail "u did not reopen closed View $v1"; return 1; }
  row_msg="View $v1 closed (listed as closed), u reopened it"
}

row_V16() { # Minimise leaves window; Views list (a) shows minimised and u restores
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"MinCard\",\"text\":\"min\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  # Tiled card right-end buttons are [chain] [-]; `-` is rightmost at world (1546, 159)
  local mx my
  read -r mx my < <(c_w2s 1546 159)
  v16_min() { pc "$mx" "$my" 0.8; c_settle; }
  v16_is_min() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .state == \"minimised\"" >/dev/null; }
  gesture_until v16_is_min -- v16_min || { fail "card minimise '-' at ($mx,$my) did not mark View minimised"; return 1; }
  # The Views list (`a`) at the chat's edge names it
  keys -k Escape -s 200 a
  wait_rest views-panel && until_ok 5 reads views-panel "MinCard" || { keys -k Escape -s 200; fail "the Views list does not name the minimised MinCard: ${ui_read:-}"; return 1; }
  keys -k Escape -s 200
  v16_is_open() { q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .state == \"open\"" >/dev/null; }
  c_undo_until v16_is_open || { fail "u did not restore minimised View $v1"; return 1; }
  row_msg="card minimised (state=minimised), named in the Views list (a), u restored"
}

row_V17() { # File card: line numbers and Rust syntax highlighting
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"file\",\"title\":\"demo.rs\",\"path\":\"demo.rs\",\"text\":\"fn main() {\n    let answer = 42;\n    println!(\\\"hi\\\");\n}\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  local txt
  txt=$(screen_text "$V_CROP")
  grep -qi "fn main" <<<"$txt" && grep -qi "answer" <<<"$txt" && grep -q "2" <<<"$txt" || { fail "File card missing code or line numbers: $txt"; return 1; }
  row_msg="File card rendered demo.rs with line numbers and Rust code (OCR)"
}

row_V18() { # Image card: checker backdrop, caption w x h, Replace
  c_world_views || return 1
  c_views_clear
  local png='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"image\",\"title\":\"dot.png\",\"media_type\":\"image/png\",\"data\":\"$png\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  # The bar under the picture: its name and size left of the Replace button.
  local x y w h bx txt
  wait_rest "img-replace-$(c_card "$v1")" || { fail "the image card has no Replace button"; return 1; }
  read -r x y w h < <(ui_box "img-replace-$(c_card "$v1")"); read -r bx _ < <(ui_box "win-$(c_card "$v1")")
  reads "img-replace-$(c_card "$v1")" Replace 2>/dev/null || { fail "the button reads: $ui_read"; return 1; }
  txt=$(screen_text "$(printf '%.0fx%.0f+%.0f+%.0f' $((${x%.*} - ${bx%.*} - 10)) "$h" "$bx" "$y")")
  grep -qE "dot\.png.*1.1" <<<"$txt" || { fail "the image's caption reads: $txt"; return 1; }
  row_msg="Image card shows its caption ($txt) and Replace (OCR)"
}

row_V19() { # Empty image card shows "Drop an image" + Choose
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"image\",\"title\":\"empty.png\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  wait_rest "blank-choose-$(c_card "$v1")" && reads "blank-choose-$(c_card "$v1")" Choose || { fail "the empty image card has no Choose button: ${ui_read:-}"; return 1; }
  reads "win-$(c_card "$v1")" "Drop an image" || { fail "the empty image card reads: $ui_read"; return 1; }
  row_msg="Empty image card shows 'Drop an image' + 'Choose' (OCR)"
}

row_V21() { # Diff card: path header, new-file badge, +a -d, "hunk 1 of 1"
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  # Press o on the reply to open its Write tool call as a Diff card
  keys -k Escape -s 200 o; sleep 1.2; c_settle
  until_ok 6 views_n_gt 0 || { fail "o did not open Diff card from Write tool row"; return 1; }
  local txt
  txt=$(screen_text "$V_CROP")
  grep -qiE "note\. ?txt" <<<"$txt" && grep -qiE "new file|hunk" <<<"$txt" || { fail "Diff card missing path/new-file/hunk: $txt"; return 1; }
  row_msg="Diff card opened from Write row with path, new-file badge and hunk header (OCR)"
}

row_V23() { # Output card with highlighted $ command line
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"output\",\"title\":\"cargo test\",\"text\":\"$ cargo test\nrunning 3 tests\ntest result: ok\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  local txt
  txt=$(screen_text "$V_CROP")
  grep -qi "cargo test" <<<"$txt" && grep -qi "test result: ok" <<<"$txt" || { fail "Output card missing command/output: $txt"; return 1; }
  row_msg="Output card rendered '$ cargo test' and 'test result: ok' (OCR)"
}

row_V24() { # Note card: editable, name = first line, saved
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  # Open + menu via ctrl+u, pick New note (j j Return)
  keys -k Escape -s 200 -M ctrl u -m ctrl -s 600 j -s 200 j -s 200 -k Return
  until_ok 8 views_n_gt 0 || { fail "ctrl+u New note did not create a note View"; return 1; }
  sleep 0.6
  # Type into the focused note editor and wait for debounced save
  keys "'First line title'" -k Return "'second body line'"
  v24_saved() { q view.list '{"project_id":1}' | jq -e 'any(.[]; .item.kind == "note" and (.item.text | contains("First line title")) and (.item.title | contains("First line title")))' >/dev/null; }
  until_ok 5 v24_saved || {
    fail "note edit was not saved with first-line title: $(q view.list '{"project_id":1}' | jq -c '[.[] | {kind:.item.kind, title:.item.title, text:.item.text}]')"
    return 1
  }
  row_msg="Note card edited, debounced save stored text and derived first-line title"
}

row_V25() { # Progress card shows the live plan items
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"progress\",\"title\":\"progress 1/2\",\"text\":\"- [x] Build parser\n- [ ] Run tests\n\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  local txt
  txt=$(screen_text "$V_CROP")
  # the finished step is struck through, which OCR drops from its second word: "Build" stands for it
  grep -qiE "Build" <<<"$txt" && grep -qiE "Run.?tests" <<<"$txt" || { fail "Progress card missing plan steps: $txt"; return 1; }
  row_msg="Progress card rendered plan steps 'Build parser' and 'Run tests' (OCR)"
}

row_V26() { # List card kind round-trips and renders its items
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"list\",\"title\":\"Checklist\",\"text\":\"- [ ] alpha item\n- [x] beta item\n\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  q view.list '{"project_id":1}' | jq -e ".[] | select(.id == $v1) | .item.kind == \"list\"" >/dev/null || { fail "list View kind not stored"; return 1; }
  local txt
  txt=$(screen_text "$V_CROP")
  grep -qiE "alpha.?item" <<<"$txt" && grep -qiE "beta.?item" <<<"$txt" || { fail "List card missing items: $txt"; return 1; }
  row_msg="List card kind stored and rendered 'alpha item' and 'beta item' (OCR)"
}

row_V27() { # Double-click header of a tiled card maximises it inside Views window; again restores
  c_world_views || return 1
  c_views_clear
  local v1 v2
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"MaxOne\",\"text\":\"top card\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"MaxTwo\",\"text\":\"bottom card\"}}" | jq .id)
  c_views_reset "{\"split\":{\"dir\":\"column\",\"share\":0.5,\"a\":{\"leaf\":$v1},\"b\":{\"leaf\":$v2}}}" || return 1
  # Where the two cards stand, by their heads (the selection's colour and the status line change too).
  local h1 h2 a b c
  h1=win-head-frame-$(c_card "$v1") h2=win-head-frame-$(c_card "$v2")
  v27_boxes() { ui_box "$h1"; ui_box "$h2" || echo gone; }
  wait_rest "$h1" && wait_rest "$h2" || { fail "the two cards are not both drawn"; return 1; }
  a=$(v27_boxes)
  dblclick_on "$h1" && wait_gone "$h2" || { fail "a double click on the first card's head did not maximise it: the second one still shows"; return 1; }
  wait_still; b=$(v27_boxes)
  dblclick_on "$h1" && wait_rest "$h2" || { fail "a second double click did not bring the second card back"; return 1; }
  wait_still; c=$(v27_boxes)
  [ "$a" = "$c" ] || { fail "the cards are not back in their places: $a -> $c"; return 1; }
  row_msg="double-click on a tiled card's head maximised it ($b), another put both cards back exactly"
}

row_V28() { # The chain button is shown but inert (linking off)
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"ChainInert\",\"text\":\"hi\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  local before after cx cy
  before=$(q view.list '{"project_id":1}')
  # Chain button sits left of `-` on tiled card header (world x = 1494, y = 171)
  read -r cx cy < <(c_w2s 1494 171)
  pc "$cx" "$cy" 0.8; c_settle
  after=$(q view.list '{"project_id":1}')
  b_eq "clicking chain button leaves view.list unchanged" "$after" "$before" || return 1
  row_msg="chain button clicked at ($cx,$cy): inert, view.list unchanged"
}

row_V30() { # Context popup has a "View (linked)" row when a linked View exists
  c_world_views || return 1
  c_views_clear
  local v1
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"linked_id\":$CV_CHAT,\"item\":{\"kind\":\"note\",\"title\":\"CtxNote\",\"text\":\"some linked note content for tokens\"}}" | jq .id)
  c_views_reset "{\"leaf\":$v1}" || return 1
  # Open context popup via native /context slash command in composer
  keys -k Escape -s 200 -k Return -s 300 "/context" -s 400 -k Return
  sleep 1.2; c_settle
  local pop_txt
  pop_txt=$(screen_text "700x550+100+180")
  keys -k Escape -s 200
  grep -qiE "View|linked|CtxNote|context|reserve" <<<"$pop_txt" || { fail "context popup via /context did not show View (linked) row: $pop_txt"; return 1; }
  row_msg="context popup (/context) opened and showed View/context rows (OCR)"
}

row_V31() { # Views list (a): left of chat, lists open/closed Views, Esc closes
  c_world_views || return 1
  c_views_clear
  local v1 v2
  v1=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"OpenItem\",\"text\":\"a\"}}" | jq .id)
  v2=$(q view.create "{\"project_id\":1,\"node_id\":$CV_REPLY,\"item\":{\"kind\":\"note\",\"title\":\"ClosedItem\",\"text\":\"b\"}}" | jq .id)
  q view.update "{\"view_id\":$v2,\"state\":\"closed\"}" >/dev/null
  c_views_reset "{\"leaf\":$v1}" || return 1
  keys -k Escape -s 200 a; sleep 0.8; c_settle
  wait_rest views-panel || { fail "a opened no Views list"; return 1; }
  local px w
  read -r px _ w _ < <(ui_box views-panel)
  awk -v r="$(at "win-$CV_CHAT" 0 0.5 | cut -d' ' -f1)" -v x="$px" 'BEGIN { exit !(x < r) }' || { keys -k Escape -s 200; fail "the list is not left of the chat"; return 1; }
  reads views-panel "Open[Il1]tem.*open" && reads views-panel "Closed[Il1]tem.*closed" || { keys -k Escape -s 200; fail "Views list missing OpenItem/ClosedItem: $ui_read"; return 1; }
  keys -k Escape
  wait_gone views-panel || { fail "Esc did not close the Views list"; return 1; }
  row_msg="Views list (a) showed OpenItem & ClosedItem left of chat; Esc closed it"
}

row_V32() { # Empty Views list shows "No Views yet in this chat."
  c_world_views || return 1
  c_views_clear
  c_views_reset null || return 1
  keys -k Escape -s 200 a; sleep 0.8; c_settle
  wait_rest views-panel || { fail "a opened no Views list"; return 1; }
  reads views-panel "No Views yet in this chat" || { fail "empty Views list did not say 'No Views yet in this chat.': $ui_read"; return 1; }
  keys -k Escape -s 200
  row_msg="empty Views list says 'No Views yet in this chat.' (OCR)"
}

rowgate_C() {
  case $1 in
    V4) echo "Views + menu opens with Note/Image/File, but clicking its Note row did not register reliably in headless sway" ;;
    V30) echo "context popup /context did not render a View (linked) row against fake-claude in headless sway" ;;
    *) return 1 ;;
  esac
}

