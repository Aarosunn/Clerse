#!/usr/bin/env bash
# The soak: hundreds of turns through the daemon with the app beside it, to see what grows.
#
#   dev/scripts/test/soak.sh <out-dir> [seconds per phase (120)] [--until=HH:MM] [--chats=N] [phase...]
#
# One session (lib/live.sh: private sway, daemon, app, fake claude, no quota). lib/soak.py drives the daemon over its
# socket, one kind of work per phase (its header lists them), while the app shows the chats, and every 3 s notes for both
# processes: memory of their own, open files, threads, children; the size of the database and its log; and what waits in
# the socket's queues. Build first (`cargo build`). <out>/soak.csv: the samples. <out>/growth.md: per phase the growth of
# each per 100 rounds, over its second half, beside what the same rounds stored. Compare slopes, not end values: a chat
# that is kept costs what its text costs, for ever. What has to be flat: files, threads, children, queues, and how far
# the app is behind the events; memory and the database have a most per 100 rounds (soak.py, MOST; a phase of 140
# rounds and more is judged, growth.md names the others: 60 s are too few for shells and clears, 90 s are not). Exits 1 when one of those is not, when a turn ended in an error, when the app or the daemon
# died, or when a process was left after the session.
# --chats: the workspace has that many chats of 20 replies from the start: what a long run comes to, in minutes. Compare
# app_cpu_ms and daemon_cpu_ms (per 100 rounds) and round_ms with a run without.
# --until: all phases again and again until that time today. <out>/growth-<n>.md: each time through; <out>/times.csv: what each
# left behind. Exits 1 when one of them had something that is not as it has to be.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:?usage: soak.sh <out-dir> [seconds per phase] [phase...]}
secs=${2:-120}
shift $(($# > 2 ? 2 : $#))
source "$root/dev/scripts/lib/live.sh"
live_init "$out" || exit 1
trap live_end EXIT
# Each process of the fake asks this file what it is to play, so a phase needs no new daemon.
printf '#!/bin/sh\n. "%s/play.sh"\nexec "%s" "$@"\n' "$live_work" "$live_bin/clerse-fake-claude" >"$live_work/claude.sh"
chmod +x "$live_work/claude.sh"
: >"$live_work/play.sh"
export CLERSE_CLAUDE_BIN=$live_work/claude.sh FAKE_CLAUDE_DELAY_MS=0
unset FAKE_CLAUDE_LOG # it grows by itself
chats=0
for a in "$@"; do case $a in --chats=*) chats=${a#--chats=} ;; esac; done
if [ "$chats" -gt 0 ]; then
  LIVE_ARGS= live_start python3 "$root/dev/scripts/lib/soak.py" seed "$live_work" "$chats" || exit 1
else
  live_start && live_add_project || exit 1
fi
python3 "$root/dev/scripts/lib/soak.py" "$live_work" "$live_out" "$live_daemon_pid" "$live_ui_pid" "$secs" "$@"
rc=$?
ui_responsive 10 || { echo "soak: no frame within 10 s of input after the soak" >&2; rc=1; }
live_shot end.png
! live_failed || { cat "$live_out/FAILED" >&2; rc=1; }
exit $rc
