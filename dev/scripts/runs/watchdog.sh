#!/usr/bin/env bash
# Watchdog for the overnight run (rules: docs/plans/autonomous-runs.md). It watches the orchestrator session's own
# usage limit and resumes that session headless when it has gone quiet with nothing running.
#   start: systemd-run --user --unit=run-watchdog --on-calendar='*:0/5' "$PWD/dev/scripts/runs/watchdog.sh"
#   stop:  systemctl --user stop run-watchdog.timer
# Files (.runs/run3/): session-id (written by the orchestrator), heartbeat (touched by the
# orchestrator on every step), session-pct (this script: the 5-hour window's percent used), near-limit
# (present at 90% or more: the orchestrator then stops using its own subagents; an unknown use leaves it as it is), pause-builds (present when disk or
# memory is low: .runs/bin/cap-build waits), stuck (names of jobs whose log has been silent for 45 minutes: the
# orchestrator looks at them; this script never kills a job), watchdog.log.
# The run creates its state file (docs/status/overnight-run-state.md) at its start; with no such file this script
# does nothing. A line "until: YYYY-MM-DD HH:MM" in it is the end of the run: nothing is resumed after it.
# It resumes only when: the state file exists and is not DONE, the heartbeat is over 15 minutes old, no builder or
# registered job is alive and writing (logs/*.pid), and the session's window is known to be under 97%
# (session-pct "?" = the use could not be read). One resume at a time (flock).
set -u
root=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$root/.runs/run3 logs=$root/.runs/logs
state=$root/docs/status/overnight-run-state.md
mkdir -p "$dir"
say() { echo "$(date '+%F %T') $*" >> "$dir/watchdog.log"; }
if [ -f "$state" ]; then  # before the lock: a resume holds it for hours, and the guard must go on
  free() { df --output=avail -BG "$root" | tail -1 | tr -dc 0-9; }
  disk=$(free)
  # Old build caches go before builds have to pause (the run's own script; it skips folders where cargo works).
  if [ "$disk" -lt 30 ] && [ -x "$dir/clean-caches" ]; then
    timeout 120 "$dir/clean-caches" > /dev/null 2>&1; say "disk ${disk}G: old caches deleted, now $(free)G"; disk=$(free)
  fi
  mem=$(awk '/^MemAvailable/ {print int($2/1048576)}' /proc/meminfo)
  if [ "$disk" -lt 25 ] || [ "$mem" -lt 6 ]; then
    : > "$dir/pause-builds"; say "PAUSE builds: disk ${disk}G, memory ${mem}G"
  else rm -f "$dir/pause-builds"; fi
fi
exec 9>"$dir/watchdog.lock"; flock -n 9 || exit 0
cd "$root" || exit 1
if [ ! -f "$state" ]; then
  say "no state file: a run creates $state at its start; not resuming"
  echo "watchdog: no state file $state (a run creates it at its start); not resuming" >&2
  exit 0
fi
grep -q '^status: DONE' "$state" 2>/dev/null && exit 0
until=$(sed -n 's/^until: *//p' "$state" | head -1)
if [ -n "$until" ]; then
  end=$(date -d "$until" +%s 2>/dev/null) || { say "unreadable until: '$until'; not resuming"; exit 1; }
  [ "$(date +%s)" -lt "$end" ] || { say "past the end of the run ($until); not resuming"; exit 0; }
fi

[ -s "$dir/session-id" ] || { say "no session-id yet"; exit 0; }

pct=$(timeout 90 claude -p "/usage" --no-session-persistence < /dev/null 2>/dev/null | grep -oP 'Current session: \K[0-9]+' | head -1)
echo "${pct:-?}" > "$dir/session-pct"
if [ -z "$pct" ]; then say "the session's use is unknown: /usage gave no number"
elif [ "$pct" -ge 90 ]; then : > "$dir/near-limit"
else rm -f "$dir/near-limit"; fi

age=$(( ( $(date +%s) - $(stat -c %Y "$dir/heartbeat" 2>/dev/null || echo 0) ) / 60 ))
alive=0; : > "$dir/stuck"
for p in "$logs"/*.pid; do
  [ -s "$p" ] && kill -0 "$(cat "$p")" 2>/dev/null || continue
  name=$(basename "$p" .pid)
  # a retry wrapper counts only while it waits for a reset; while its job runs, the job's own log decides
  [ "$name" != "${name%.retry}" ] && [ -s "$logs/${name%.retry}.pid" ] && continue
  newest=$(stat -c %Y "$logs/$name".*ndjson "$logs/$name".log 2>/dev/null | sort -rn | head -1)
  if [ -n "$newest" ] && [ $(( $(date +%s) - newest )) -gt 2700 ]; then echo "$name" >> "$dir/stuck"
  else alive=$((alive + 1)); fi
done
[ -s "$dir/stuck" ] && say "STUCK: $(tr '\n' ' ' < "$dir/stuck")"
if [ "$age" -le 15 ] || [ "$alive" -gt 0 ]; then say "ok pct=${pct:-?} beat=${age}m jobs=$alive"; exit 0; fi
if [ -z "$pct" ]; then say "quiet, but the session's use is unknown: not resuming"; exit 0; fi
if [ "$pct" -ge 97 ]; then say "quiet, but the session is at ${pct}%: waiting for its reset"; exit 0; fi

max=10800; [ -n "$until" ] && [ $((end - $(date +%s))) -lt $max ] && max=$((end - $(date +%s)))
say "RESUME pct=$pct beat=${age}m jobs=0"
touch "$dir/heartbeat"
timeout "$max" claude -p --resume "$(cat "$dir/session-id")" --permission-mode bypassPermissions \
  "Watchdog resume. You are headless now: nobody sees this terminal. Read docs/status/overnight-run-state.md, the run plan it names and docs/plans/autonomous-runs.md (section Headless mode), look at the jobs named in .runs/run3/stuck, then continue the run from the state file." \
  < /dev/null >> "$dir/resume.log" 2>&1
say "resume ended (exit $?)"
