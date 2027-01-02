#!/usr/bin/env bash
# Performance of the release build in a private headless sway with the fake claude, motion on: the median of some runs.
#   dev/scripts/tools/perf.sh [--cpu | --gpu-i-am-here | --intel | --intel-i-am-here] <out.json> [scenario...]      default: all six
#     idle       a small project, no input            stream   a reply of ~4000 tokens
#     long-chat  400 messages, k/j end -> top -> end   drag     one of three long chats dragged across the canvas
#     tiles-20   20 chats, 10 Views, a pan             zoom     two long replies, zoom keys to 200 % and back, twice
# A build with new drawing code is refused (status 3; docs/DEVELOPING.md, "Graphics chips") until it passed with --cpu, then once
# with --gpu-i-am-here (NVIDIA), then --intel-i-am-here. Those two are for a person who sits at this laptop, has saved their work
# and can switch it off when the screen freezes: never for a script, a night run or an agent. --intel is for the runs after that.
# <out.json>, for each scenario: gpu (the driver of the chip that drew), ui_rss_kb and daemon_rss_kb {end, peak} (the daemon's
# null for a fixture), frame_ms {p50, p95, max, count}, startup_ms (process start to first frame), gap_ms, cpu_ms_per_frame,
# counts_per_frame. Two tables on stdout.
# Env: PERF_RUNS (3); PERF_NO_BUILD=1 uses the binaries there are (0 allocations unless they were built with --features
# clerse-ui/perf-counters); PERF_BUILD=1 builds in any case; PERF_CAP_RUN, the wrapper to run through (.runs/bin/cap-run);
# CARGO_TARGET_DIR (<repo>/.target); PERF_BIN_DIR, a folder with the three binaries, never built; VK_ADD_LAYER_PATH, for --cpu.
set -euo pipefail

mode=
case ${1:-} in --cpu | --gpu-i-am-here | --intel | --intel-i-am-here) mode=$1; shift ;; esac
if [ $# -lt 1 ]; then
  echo "usage: dev/scripts/tools/perf.sh [--cpu | --gpu-i-am-here | --intel | --intel-i-am-here] <out.json> [scenario...]" >&2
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
bin_dir=${PERF_BIN_DIR:-${CARGO_TARGET_DIR:-$root/.target}/release}
perf_run="$root/dev/scripts/lib/perf-run.sh"
perf_py="$root/dev/scripts/lib/perf.py"
source "$root/dev/scripts/lib/sway.sh"
runs_dir=$(python3 "$root/dev/scripts/lib/realrun.py" runs-dir)
runs_bin=$runs_dir/bin
if [ "$mode" = --cpu ]; then
  export CLERSE_GPU_LAYERS=${VK_ADD_LAYER_PATH:-$runs_dir/vulkan-layers/layer.d}
  gpu_layer "$CLERSE_GPU_LAYERS" || exit
  runs=2
fi
cap_build=${PERF_CAP_BUILD:-}
[ -n "$cap_build" ] || [ ! -x "$runs_bin/cap-build" ] || cap_build=$runs_bin/cap-build
cap_run=${PERF_CAP_RUN:-}
[ -n "$cap_run" ] || [ ! -x "$runs_bin/cap-run" ] || cap_run=$runs_bin/cap-run

need_build=0
if [ -n "${PERF_BIN_DIR:-}" ]; then
  :
elif [ "${PERF_BUILD:-0}" = 1 ]; then
  need_build=1
else
  for b in clerse clerse-daemon clerse-fake-claude; do
    [ -x "$bin_dir/$b" ] || need_build=1
  done
fi

if [ "$need_build" = 1 ] && [ "${PERF_NO_BUILD:-0}" != 1 ]; then
  echo "perf.sh: building release binaries (clerse-ui, clerse-daemon, clerse-shells)..." >&2
  build_cmd=(cargo build --manifest-path "$root/Cargo.toml" --release -j 6 -p clerse-ui -p clerse-daemon -p clerse-shells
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

sum=$(gpu_sum "$bin_dir/clerse")

work=$(mktemp -d)
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

agg_args=()
for s in "${scenarios[@]}"; do
  run_files=()
  for r in $(seq 1 "$runs"); do
    run_out="$work/${s}-r${r}.json"
    echo "perf.sh: [$s] run $r/$runs..." >&2
    run_mode=$mode
    [ "$mode$r" != --cpu1 ] || run_mode=--cpu-checked
    if [ -n "$cap_run" ]; then
      run=("$cap_run" "perf-${s}-r${r}-$$" 120)
    else
      run=(timeout 120)
    fi
    "${run[@]}" bash "$perf_run" "$s" "$bin_dir" "$run_out" "$run_mode" || {
      rc=$?
      [ "$rc" = 3 ] || [ "$mode" = --cpu ] || gpu_log_ok || rc=3
      exit "$rc"
    }
    run_files+=("$run_out")
  done
  csv=$(IFS=,; echo "${run_files[*]}")
  agg_args+=("${s}:${csv}")
done

python3 "$perf_py" aggregate "$out_json" "${agg_args[@]}"

[ "$mode" = --cpu ] || exit 0
[ "$(gpu_sum "$bin_dir/clerse")" = "$sum" ] || { gpu_refuse "$bin_dir/clerse was changed meanwhile: no pass"; exit 3; }
if [ "$(printf '%s\n' "${scenarios[@]}" | sort -u | wc -l)" = 6 ]; then
  gpu_pass cpu "$sum"
  echo "perf.sh: passed on the CPU: $bin_dir/clerse"
else
  echo "perf.sh: no pass, only all six scenarios together are one"
fi
