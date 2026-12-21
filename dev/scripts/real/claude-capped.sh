#!/usr/bin/env bash
# The capped `claude` of the real tier. A run's wrapper (written by crates/clerse-daemon/tests/real/run.rs or
# dev/scripts/lib/realrun.py) is one line that runs this with bash; the daemon spawns it, and this then
# - claims process number n (1..max) by creating <run-dir>/claude-<n>.ndjson (noclobber, O_EXCL), so
#   parallel spawns never share a number and a run can never start more than <max> processes;
# - execs the official binary with --max-budget-usd <cap>, so the CLI stops a process that overspends;
# - copies the process's stdout into claude-<n>.ndjson: the run's real spend is summed from those
#   files afterwards (the last `result`'s total_cost_usd per process, the cap if a turn was in flight).
# The daemon scrubs the env before it spawns the wrapper; this adds none.
# Usage: bash claude-capped.sh <claude, absolute> <cap-usd> <max> <run-dir> <claude args...>
set -euo pipefail
claude=$1 cap=$2 max=$3 dir=$4
shift 4
case $claude in
  /*) ;;
  *) echo "claude-capped.sh: claude must be an absolute path, got '$claude'" >&2; exit 2 ;;
esac
for ((n = 1; n <= max; n++)); do
  if (set -C; : >"$dir/claude-$n.ndjson") 2>/dev/null; then
    # exec: the daemon's child is `claude` itself (its exit status, its stdin). tee is in the same
    # process group, so the daemon's group kill stops it too; the daemon reads stdout to EOF, which
    # comes when tee has passed everything on.
    exec "$claude" --max-budget-usd "$cap" "$@" > >(exec tee -a "$dir/claude-$n.ndjson")
  fi
done
echo "claude-capped.sh: this run may start at most $max claude processes" >&2
exit 1
