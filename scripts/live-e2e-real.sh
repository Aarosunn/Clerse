#!/usr/bin/env bash
# scripts/e2e-fake.sh's flow with the real claude (haiku, second account, capped) instead of the fake.
#
#   scripts/live-e2e-real.sh <out-dir>
#
# Runs e2e-fake.sh with E2E_REAL=1 and E2E_CLAUDE_BIN = <out>/real-claude, a copy of
# target-port-run/bin/real-claude whose run dir is <out>/claude (so this run's spend is the sum of
# <out>/claude/claude-*.ndjson), at most LIVE_REAL_MAX processes (default 60) of $0.50 each. The flow, its
# private sway / socket / data dir and its checks are those of e2e-fake.sh; what rests on the fake's fixed
# reply text is adapted there (see its header) and the skipped stages are listed in <out>/skipped.txt.
# At the end the spend is appended to docs/status/cost-ledger.csv. Screenshots: <out>/e2e-*.png.
# Exit status: that of e2e-fake.sh (1 on the first failed check, which it names on stderr).
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "${1:?usage: live-e2e-real.sh <out-dir>}")
mkdir -p "$out/claude" || exit 1
max=${LIVE_REAL_MAX:-60}
cat >"$out/real-claude" <<WRAP
#!/usr/bin/env bash
# Copy of target-port-run/bin/real-claude with this run's own run dir.
set -euo pipefail
exec bash $root/scripts/claude-capped.sh \\
  /home/aaron/Dev/Projects/Clerse/target-port-run/bin/c2-claude 0.50 $max \\
  $out/claude "\$@"
WRAP
chmod +x "$out/real-claude"
E2E_REAL=1 E2E_CLAUDE_BIN=$out/real-claude "$root/scripts/e2e-fake.sh" "$out"
rc=$?
# live.sh's ledger writer (sourced for it only; its init/start are not used)
source "$root/scripts/lib/live.sh"
live_out=$out
live_root=$root
live_real=1
live_ledger "live-e2e-real (e2e-fake.sh flow, exit $rc)"
exit $rc
