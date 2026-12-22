#!/usr/bin/env bash
# Headless performance measurement harness for Clerse (release build, median of 3 runs).
#
# Usage:
#   dev/scripts/tools/perf.sh <out.json> [scenario...]
#
# Scenarios (default: all 6):
#   idle       Live app + daemon on a small project, no input (~10 s).
#   long-chat  One chat with 400 messages, tool rows and code blocks; k/j scroll end -> top -> end.
#   tiles-20   20 chat tiles with 10 open Views; middle-button pan across the canvas.
#   stream     Live app + daemon streaming ~4000 tokens from clerse-fake-claude.
#   drag       Live app + daemon, three chats with long replies; one is dragged across the canvas (~10 s).
#   zoom       Live app + daemon, one chat of two 800-chunk replies; zoom keys to 200%, back to 100%, twice.
#
# Output:
#   - Writes <out.json> with per-scenario medians across PERF_RUNS (default 3) runs:
#       ui_rss_kb.{end,peak}     (VmRSS at end and VmHWM peak of clerse, kB)
#       daemon_rss_kb.{end,peak} (same for clerse-daemon, or null for fixture-only scenarios)
#       frame_ms.{p50,p95,max,count} (render_ms spread + frame count from CLERSE_FRAME_STATS)
#       startup_ms               (process start to first rendered frame, ms)
#       gap_ms, cpu_ms_per_frame (additional FrameStats diagnostics)
#       counts_per_frame         (views rendered, layouts, text shapes, primitives, allocations:
#                                 unlike the times, they do not depend on the machine or its load)
#   - Prints two tables to stdout, one line per scenario: times, then counts.
#   dev/scripts/tools/perf-gate.sh compares such counts with a baseline, without a GPU or a daemon.
#
# Environment:
#   PERF_RUNS       Runs per scenario for the median (default: 3).
#   PERF_NO_BUILD   Set to 1 to skip `cargo build --release` when binaries already exist (they
#                   report 0 allocations unless built with `--features clerse-ui/perf-counters`).
#   PERF_BUILD      Set to 1 to force `cargo build --release` even if binaries exist.
#   PERF_CAP_RUN    Path to cap-run wrapper (auto-detected under .runs/bin/cap-run).
#   CARGO_TARGET_DIR Target directory for release binaries (default: <repo>/.target).
#
# Motion is kept ON (CLERSE_NO_MOTION is never set). Every scenario runs in a private headless
# sway with private CLERSE_SOCKET / CLERSE_DATA_DIR / CLERSE_TRANSCRIPTS_DIR and fake claude only.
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
