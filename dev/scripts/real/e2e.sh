#!/usr/bin/env bash
# dev/scripts/test/e2e.sh's flow with the real claude (haiku, capped) instead of the fake. SPENDS QUOTA.
#
#   CLERSE_REAL=1 dev/scripts/real/e2e.sh <out-dir>      (needs `cargo build` first; test/e2e.sh builds too)
#
# Runs test/e2e.sh with E2E_REAL=1 under dev/scripts/lib/realrun.py: CLERSE_REAL=1 is required; the run holds
# the ledger lock, is refused when its reserve could pass the $50 cap, and its spend (the sum of
# <out>/claude/claude-*.ndjson) replaces a provisional row in docs/status/cost-ledger.csv at exit. The daemon's
# claude is the guard's wrapper: $0.50 per process, at most LIVE_REAL_MAX processes (default 60). The flow, its
# private sway / socket / data dir and its checks are those of test/e2e.sh; what rests on the fake's fixed reply
# text is adapted there (see its header) and the skipped stages are listed in <out>/skipped.txt. The parts run one after
# another, so one session at a time spends. Screenshots: <out>/<part>/NN-*.png. A global/claude_bin setting would bypass the cap: test/e2e.sh refuses it.
# Exit status: that of test/e2e.sh (1 on the first failed check, which it names on stderr), or 1 when refused.
set -uo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=$(realpath -m "${1:?usage: real/e2e.sh <out-dir>}")
exec python3 "$root/dev/scripts/lib/realrun.py" run --test real/e2e.sh --cap 0.50 --max "${LIVE_REAL_MAX:-60}" \
  --dir "$out/claude" -- env E2E_REAL=1 "$root/dev/scripts/test/e2e.sh" "$out"
