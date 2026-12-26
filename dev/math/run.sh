#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p clerse-math-window
bin=${CARGO_TARGET_DIR:-.target}/debug/math
source dev/scripts/lib/gpu-guard.sh
gpu_guard "$bin"
code=0
"${gpu_box[@]}" "$bin" "$@" || code=$?
gpu_after "$code"
