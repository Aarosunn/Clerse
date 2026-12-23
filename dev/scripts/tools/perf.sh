#!/usr/bin/env bash
# Performance of the release build in a private headless sway with the fake claude, motion on: the median of some runs.
#
#   dev/scripts/tools/perf.sh <out.json> [scenario...]      default: all six
#     idle       a small project, no input            stream   a reply of ~4000 tokens
#     long-chat  400 messages, k/j end -> top -> end   drag     one of three long chats dragged across the canvas
#     tiles-20   20 chats, 10 Views, a pan             zoom     two long replies, zoom keys to 200 % and back, twice
#
# <out.json>, for each scenario: ui_rss_kb and daemon_rss_kb {end, peak} (the daemon's null for a fixture), frame_ms {p50, p95,
# max, count}, startup_ms (process start to first frame), gap_ms, cpu_ms_per_frame, counts_per_frame. Two tables on stdout.
# Env: PERF_RUNS (3); PERF_NO_BUILD=1 uses the binaries there are (0 allocations unless they were built with
# --features clerse-ui/perf-counters); PERF_BUILD=1 builds in any case; PERF_CAP_RUN, the wrapper to run through
# (.runs/bin/cap-run); CARGO_TARGET_DIR (<repo>/.target).
set -euo pipefail

if [ $# -lt 1 ]; then
  echo "usage: dev/scripts/tools/perf.sh <out.json> [scenario...]" >&2
  exit 2
fi

out_json=$1
shift
if [ $# -gt 0 ]; then
  scenarios=("$@")
else
  scenarios=(idle long-chat tiles-20 stream drag zoom)
fi

for s in "${scenarios[@]}"; do
  case "$s" in
    idle | long-chat | tiles-20 | stream | drag | zoom) ;;
    *)
      echo "perf.sh: unknown scenario '$s' (valid: idle long-chat tiles-20 stream drag zoom)" >&2
      exit 2
      ;;
  esac
done

root=$(cd "$(dirname "$0")/../../.." && pwd)
runs=${PERF_RUNS:-3}
bin_dir=${CARGO_TARGET_DIR:-$root/.target}/release
perf_run="$root/dev/scripts/lib/perf-run.sh"
perf_py="$root/dev/scripts/lib/perf.py"

cap_build=${PERF_CAP_BUILD:-}
if [ -z "$cap_build" ]; then
  for cand in "$root/../../bin/cap-build" "$root/.runs/bin/cap-build"; do
    if [ -x "$cand" ]; then cap_build=$cand; break; fi
  done
fi

cap_run=${PERF_CAP_RUN:-}
if [ -z "$cap_run" ]; then
  for cand in "$root/../../bin/cap-run" "$root/.runs/bin/cap-run"; do
    if [ -x "$cand" ]; then cap_run=$cand; break; fi
  done
fi

need_build=0
if [ "${PERF_BUILD:-0}" = 1 ]; then
  need_build=1
else
  for b in clerse clerse-daemon clerse-fake-claude; do
    [ -x "$bin_dir/$b" ] || need_build=1
  done
fi

if [ "$need_build" = 1 ] && [ "${PERF_NO_BUILD:-0}" != 1 ]; then
  echo "perf.sh: building release binaries (clerse-ui, clerse-daemon)..." >&2
  build_cmd=(cargo build --manifest-path "$root/Cargo.toml" --release -j 6 -p clerse-ui -p clerse-daemon
    --features clerse-ui/perf-counters)
  if [ -n "$cap_build" ]; then
    "$cap_build" "${build_cmd[@]}"
  else
    "${build_cmd[@]}"
  fi
fi

for b in clerse clerse-daemon clerse-fake-claude; do
  [ -x "$bin_dir/$b" ] || { echo "perf.sh: missing release binary $bin_dir/$b" >&2; exit 1; }
done

work=$(mktemp -d)
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

agg_args=()
for s in "${scenarios[@]}"; do
  run_files=()
  for r in $(seq 1 "$runs"); do
    run_out="$work/${s}-r${r}.json"
    echo "perf.sh: [$s] run $r/$runs..." >&2
    if [ -n "$cap_run" ]; then
      "$cap_run" "perf-${s}-r${r}-$$" 120 bash "$perf_run" "$s" "$bin_dir" "$run_out"
    else
      timeout 120 bash "$perf_run" "$s" "$bin_dir" "$run_out"
    fi
    run_files+=("$run_out")
  done
  csv=$(IFS=,; echo "${run_files[*]}")
  agg_args+=("${s}:${csv}")
done

python3 "$perf_py" aggregate "$out_json" "${agg_args[@]}"
