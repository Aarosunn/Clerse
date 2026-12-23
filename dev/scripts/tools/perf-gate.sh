#!/usr/bin/env bash
# Fails when drawing costs more work than the baseline. Counts, not times (views rendered, the most in one frame, element
# layouts, text shapes, glyph pictures, primitives, batches, path batches, allocations), so the load of the machine does not
# matter: the scenarios of crates/clerse-ui/src/app/workbench/tests/work.rs in the debug test build, a fixed number of frames each.
#
#   dev/scripts/tools/perf-gate.sh            compare with the baseline, dev/scripts/lib/perf-gate.json
#   dev/scripts/tools/perf-gate.sh --update   write the counts of this tree as the new baseline, in the commit that changes them
#
# Exit 1: a count rose by more than 2 %, or a scenario drew another number of frames.
# Env: CARGO_TARGET_DIR (default <repo>/.target); PERF_PACKAGES, the package flags of the build (-p clerse-ui): those of a test
# run just before use its build again; PERF_CAP_BUILD, PERF_CAP_RUN: wrappers to build and to run through (.runs/bin).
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
trap 'rm -f "$work"/*; rmdir "$work"' EXIT
export CLERSE_WORK_COUNTS=$work

cd "$root"
read -ra packages <<<"${PERF_PACKAGES:--p clerse-ui}"
tests=(cargo nextest run "${packages[@]}" --run-ignored only)
in_work='test(/^app::workbench::tests::work::/)'
moving='test(/::(working|waiting)$/)'
$cap_build "${tests[@]}" -E "$in_work" --no-run -j 6 >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }
count() { # motion on (0) or off (1), then which tests
  ${cap_run:+$cap_run "perf-gate-$$" 120} env CLERSE_NO_MOTION="$1" "${tests[@]}" -E "$2" \
    >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }
}
count 1 "$in_work - $moving"
count 0 "$in_work & $moving"

python3 - "$work" "$baseline" "$update" <<'PY'
import json, sys
from pathlib import Path

work, baseline, update = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
now = {f.stem: json.loads(f.read_text()) for f in sorted(work.glob("*.json"))}
if len(now) != 11:
    sys.exit(f"PERF counted {len(now)} scenarios instead of 11: {', '.join(now)}")
if update:
    baseline.write_text(json.dumps(now, indent=2) + "\n")
    print(f"PERF baseline written: {baseline}")
    sys.exit()

before = json.loads(baseline.read_text())
if missing := now.keys() - before.keys():
    sys.exit(f"PERF no baseline for {', '.join(missing)}: run perf-gate.sh --update")
worse = better = 0
for scenario, counts in now.items():
    for name, count in counts.items():
        # A view that is reused instead of rendered is the point of it all.
        if name == "reused_views":
            continue
        was = before[scenario][name]
        if name == "draws":
            if count != was:
                worse += 1
                print(f"PERF WORSE {scenario} draws: {was} -> {count} frames for the same input")
        elif count > was * 1.02:
            worse += 1
            print(f"PERF WORSE {scenario} {name}: {was} -> {count}")
        elif count > was * 1.01:
            print(f"PERF near {scenario} {name}: {was} -> {count} (+{100 * (count / was - 1):.1f}%): take it back soon")
        elif count < was * 0.98:
            better += 1
            print(f"PERF better {scenario} {name}: {was} -> {count}")
if better:
    print("PERF run perf-gate.sh --update to keep what got better")
if worse:
    sys.exit(f"PERF {worse} counts are not what they were (draws: exactly; others: at most +2%)")
print("PERF ok")
PY
