#!/usr/bin/env bash
# dev/scripts/test/e2e.sh's flow with the real claude (haiku, capped) instead of the fake. SPENDS QUOTA.
#
#   CLERSE_REAL=1 dev/scripts/real/e2e.sh <out-dir>
#
# Runs test/e2e.sh with E2E_REAL=1 (its header says what that changes) under dev/scripts/lib/realrun.py: ledger lock, refused
# when its reserve could pass the $50 cap, its spend (<out>/claude/claude-*.ndjson) in docs/status/cost-ledger.csv at exit;
# $0.50 per process, at most LIVE_REAL_MAX processes (60). The parts run one after another.
# Screenshots: <out>/<part>/NN-*.png. Exits as test/e2e.sh does, or 1 when refused.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=$(realpath -m "${1:?usage: real/e2e.sh <out-dir>}")
exec python3 "$root/dev/scripts/lib/realrun.py" run --test real/e2e.sh --cap 0.50 --max "${LIVE_REAL_MAX:-60}" \
  --dir "$out/claude" -- env E2E_REAL=1 "$root/dev/scripts/test/e2e.sh" "$out"
