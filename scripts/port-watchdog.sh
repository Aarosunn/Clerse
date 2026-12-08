#!/usr/bin/env bash
# Watchdog for the overnight port run (docs/plans/port-run.md). Read-only: it never edits tracked files,
# commits or stops anything. Each run appends one line to target-port-run/watchdog.log: "ok" or the alerts.
# Start (every 30 min, transient timer, no unit files):
#   systemd-run --user --unit=port-watchdog --on-calendar='*:0/30' "$PWD/scripts/port-watchdog.sh"
# Stop: systemctl --user stop port-watchdog.timer
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
dir=$root/target-port-run
mkdir -p "$dir"
beat=$dir/heartbeat.log
alerts=()

if [[ -f $beat ]]; then
  age_min=$(( ($(date +%s) - $(stat -c %Y "$beat")) / 60 ))
  (( age_min > 60 )) && alerts+=("heartbeat ${age_min} min old")
else
  age_min=-
  alerts+=("heartbeat missing")
fi

mem_gb=$(awk '/^MemAvailable:/ { printf "%d", $2 / 1048576 }' /proc/meminfo)
(( mem_gb < 6 )) && alerts+=("MemAvailable ${mem_gb} GB")

disk_gb=$(df -BG --output=avail "$root" | tail -1 | tr -dc '0-9')
(( disk_gb < 10 )) && alerts+=("disk free ${disk_gb} GB")

head=$(git -C "$root" log -1 --format='%h %s' 2>/dev/null | cut -c1-60)
status=ok
(( ${#alerts[@]} )) && status="ALERT: $(IFS=';'; echo "${alerts[*]}")"
echo "$(date '+%F %T') $status | beat ${age_min}m mem ${mem_gb}G disk ${disk_gb}G | $head" >> "$dir/watchdog.log"
