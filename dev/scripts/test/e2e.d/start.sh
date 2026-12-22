# Part start: the folder the app is started in (ADR 0034) is on the canvas without a click, new or known; a named folder;
# --home; what ends with a line and no window.
app=$live_bin/clerse
none=$live_work/none
# ask <arguments...>: the app without a display, with a socket and data of its own that must not come to be: "<exit code>",
# what it said in $live_work/said and what was wrong in $live_work/wrong.
ask() {
  local rc=0
  (cd "$live_work/project" && env -u DISPLAY -u WAYLAND_DISPLAY CLERSE_SOCKET="$none/clerse.sock" CLERSE_DATA_DIR="$none/data" \
    timeout 20 "$app" "$@" >"$live_work/said" 2>"$live_work/wrong") || rc=$?
  echo "$rc"
}
for o in -h --help -V --version; do
  [ "$(ask $o)" = 0 ] && [ -s "$live_work/said" ] && [ ! -s "$live_work/wrong" ] || fail "$o: $(cat "$live_work/said" "$live_work/wrong")"
done
for o in --halp "$live_work/gone" "$live_work/project/hello.txt"; do
  [ "$(ask "$o")" = 2 ] && [ ! -s "$live_work/said" ] && [ "$(wc -l <"$live_work/wrong")" = 1 ] ||
    fail "$o: $(cat "$live_work/said" "$live_work/wrong")"
done
[ ! -e "$none" ] || fail "asking for help left files: $(find "$none")"

# on_canvas <windows>: the canvas shows, with so many windows, and its first one has the keys.
on_canvas() { wait_ui ".view == \"Canvas\" and (.windows | length == $1)" 20 && wait_still; }
projects() { q project.list '{}' | jq -c '[.[].path]'; }

# A new folder: its canvas, empty, with the keys in the text box.
real_path=$(realpath "$live_work/project")
LIVE_ARGS= live_start
on_canvas 1 || fail "a new folder: no canvas with its New chat window"
[ "$(projects)" = "[\"$real_path\"]" ] || fail "a new folder: the workspaces are $(projects)"
wait_ui '.typing != null' || fail "a new folder: the text box does not have the keys"
shot new-folder
if [ -z "$real" ]; then
  keys "'$p_hello'" -k Return                      # typed at once: no click, no Enter before it
  first_sent() { list | jq -e --arg t "$p_hello" 'any(.[]; .role == "user" and .content.text == $t)' >/dev/null; }
  wait_ok 10 first_sent || fail "a new folder: what was typed was not sent"
fi

# The same folder again: known now.
live_stop_ui
LIVE_ARGS= live_launch_ui
on_canvas 1 || fail "a known folder: no canvas"
[ "$(projects)" = "[\"$real_path\"]" ] || fail "a known folder: the workspaces are $(projects)"
shot known-folder

# A folder in it, named relative to where the app starts: a workspace of its own.
mkdir "$live_work/project/sub"
live_stop_ui
LIVE_ARGS=sub live_launch_ui
on_canvas 1 || fail "a named folder: no canvas"
[ "$(projects)" = "[\"$real_path\",\"$real_path/sub\"]" ] || fail "a named folder: the workspaces are $(projects)"
wait_ui '.typing != null' || fail "a named folder: the text box does not have the keys"
shot named-folder

# --home: the menu, with both.
live_stop_ui
live_launch_ui
wait_ui '.view == "Menu"' || fail "--home: no menu"
wait_for ws-row-1 || fail "--home: the two workspaces are not listed"
shot home

# No daemon can start: the canvas says why, with a button.
live_stop_ui
live_stop_daemon term
mv "$CLERSE_DATA_DIR" "$CLERSE_DATA_DIR.kept"
: >"$CLERSE_DATA_DIR"                               # a file where the data folder should be
LIVE_ARGS= live_launch_ui
wait_for canvas-restart 30 || fail "no daemon: the canvas does not say so"
wait_still
shot no-daemon
rm "$CLERSE_DATA_DIR"
mv "$CLERSE_DATA_DIR.kept" "$CLERSE_DATA_DIR"
live_start_daemon
click_on canvas-restart 2>/dev/null || true         # or it tried again by itself meanwhile
on_canvas 1 || fail "no daemon: the canvas did not open once there was one"
wait_gone canvas-no-daemon || fail "no daemon: the notice stays"
