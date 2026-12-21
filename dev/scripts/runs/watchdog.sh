#!/usr/bin/env bash
# Watchdog for the overnight run (rules: docs/plans/autonomous-runs.md). It watches the orchestrator session's own
# usage limit and resumes that session headless when it has gone quiet with nothing running.
#   start: systemd-run --user --unit=run-watchdog --on-calendar='*:0/5' "$PWD/dev/scripts/runs/watchdog.sh"
#   stop:  systemctl --user stop run-watchdog.timer
# Files (.runs/run3/): session-id (written by the orchestrator), heartbeat (touched by the
# orchestrator on every step), session-pct (this script: the 5-hour window's percent used), near-limit
# (present at 90% or more: the orchestrator then stops using its own subagents), watchdog.log.
# The run creates its state file (docs/status/overnight-run-state.md) at its start; with no such file this script
# does nothing. It resumes only when: the state file exists and is not DONE, the heartbeat is over 15 minutes old,
# no builder or registered job is alive (logs/*.pid), and the session's window is under 97%. One resume at a time
# (flock).
set -u
root=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$root/.runs/run3 logs=$root/.runs/logs
state=$root/docs/status/overnight-run-state.md
mkdir -p "$dir"
exec 9>"$dir/watchdog.lock"; flock -n 9 || exit 0
say() { echo "$(date '+%F %T') $*" >> "$dir/watchdog.log"; }
cd "$root" || exit 1
if [ ! -f "$state" ]; then
  say "no state file: a run creates $state at its start; not resuming"
  echo "run-watchdog: no state file $state (a run creates it at its start); not resuming" >&2
  exit 0
fi
grep -q '^status: DONE' "$state" 2>/dev/null && exit 0
[ -s "$dir/session-id" ] || { say "no session-id yet"; exit 0; }

pct=$(timeout 90 claude -p "/usage" --no-session-persistence < /dev/null 2>/dev/null | grep -oP 'Current session: \K[0-9]+' | head -1)
echo "${pct:-?}" > "$dir/session-pct"
if [ "${pct:-0}" -ge 90 ]; then : > "$dir/near-limit"; else rm -f "$dir/near-limit"; fi

age=$(( ( $(date +%s) - $(stat -c %Y "$dir/heartbeat" 2>/dev/null || echo 0) ) / 60 ))
alive=0
for p in "$logs"/*.pid; do
  [ -s "$p" ] && kill -0 "$(cat "$p")" 2>/dev/null && alive=$((alive + 1))
done
if [ "$age" -le 15 ] || [ "$alive" -gt 0 ]; then say "ok pct=${pct:-?} beat=${age}m jobs=$alive"; exit 0; fi
if [ "${pct:-0}" -ge 97 ]; then say "quiet, but the session is at ${pct}%: waiting for its reset"; exit 0; fi

say "RESUME pct=${pct:-?} beat=${age}m jobs=0"
touch "$dir/heartbeat"
timeout 3h claude -p --resume "$(cat "$dir/session-id")" --permission-mode bypassPermissions \
  "Watchdog resume. You are headless now: nobody sees this terminal. Read docs/status/overnight-run-state.md and docs/plans/autonomous-runs.md (section Headless mode), then continue the run from the state file." \
  < /dev/null >> "$dir/resume.log" 2>&1
say "resume ended (exit $?)"
