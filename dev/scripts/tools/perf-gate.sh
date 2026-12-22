#!/usr/bin/env bash
# Fails when drawing costs more work than before. Runs the five scenarios of perf.sh for a fixed
# number of frames in the debug test build (crates/clerse-ui/src/app/workbench/tests/work.rs) and
# compares counts (views rendered, element layouts, text shapes, primitives, allocations), not
# times: a loaded machine gives the same answer as an idle one.
#
# Usage:
#   dev/scripts/tools/perf-gate.sh            compare with the baseline; exit 1 if a count rose >2%
#   dev/scripts/tools/perf-gate.sh --update   write the counts of this tree as the new baseline
#
# Baseline: dev/scripts/lib/perf-gate.json, totals over all frames of a scenario. Update it in the
# commit that changes the counts, and say in its message why they rose.
#
# Environment:
#   CARGO_TARGET_DIR          Target directory (default: <repo>/.target).
#   PERF_CAP_BUILD, PERF_CAP_RUN  Wrappers to build and to run through (found under .runs/bin).
set -euo pipefail

root=$(cd "$(dirname "$0")/../../.." && pwd)
baseline=$root/dev/scripts/lib/perf-gate.json
update=${1:-}
case "$update" in "" | --update) ;; *) echo "usage: perf-gate.sh [--update]" >&2; exit 2 ;; esac

wrapper() {
  local name=$1 cand
  for cand in "$root/../bin/$name" "$root/.runs/bin/$name"; do
    [ -x "$cand" ] && { echo "$cand"; return; }
  done
}
cap_build=${PERF_CAP_BUILD-$(wrapper cap-build)}
cap_run=${PERF_CAP_RUN-$(wrapper cap-run)}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export CLERSE_WORK_COUNTS=$work CLERSE_NO_MOTION=1

cd "$root"
tests=(cargo nextest run -p clerse-ui --run-ignored only app::workbench::tests::work::)
$cap_build "${tests[@]}" --no-run -j 6 >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }
${cap_run:+$cap_run "perf-gate-$$" 120} "${tests[@]}" >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }

python3 - "$work" "$baseline" "$update" <<'PY'
import json, sys
from pathlib import Path

work, baseline, update = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
now = {f.stem: json.loads(f.read_text()) for f in sorted(work.glob("*.json"))}
if len(now) != 5:
    sys.exit(f"PERF counted {len(now)} scenarios instead of 5: {', '.join(now)}")
if update:
    baseline.write_text(json.dumps(now, indent=2) + "\n")
    print(f"PERF baseline written: {baseline}")
    sys.exit()

before = json.loads(baseline.read_text())
worse = better = 0
for scenario, counts in now.items():
    for name, count in counts.items():
        # A view that is reused instead of rendered is the point of it all.
        if name == "reused_views":
            continue
        was = before[scenario][name]
        if count > was * 1.02:
            worse += 1
            print(f"PERF WORSE {scenario} {name}: {was} -> {count}")
        elif count < was * 0.98:
            better += 1
            print(f"PERF better {scenario} {name}: {was} -> {count}")
if better:
    print("PERF run perf-gate.sh --update to keep what got better")
if worse:
    sys.exit(f"PERF {worse} counts rose by more than 2%")
print("PERF ok")
PY
