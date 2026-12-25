#!/usr/bin/env bash
# The graphics memory of a running Clerse, and what it is for: dev/scripts/tools/gpu-mem.sh <pid of clerse> [<file>]
# <file>: what the app was started with as CLERSE_GPU_MEMORY=<file>. In MB (1,000,000 bytes), by the kernel's counters
# (/proc/<pid>/fdinfo; none when it draws on the CPU):
#   driver     all the driver holds for the app
#   blocks     of that, what the app's allocator holds: its pictures and buffers, and room between them
#   asked      of that, what the pictures and buffers need
#   the rest   driver less blocks: the window's own pictures (3 or 4, 4 bytes a pixel) and what the driver keeps for itself
set -euo pipefail
pid=${1:?usage: gpu-mem.sh <pid of clerse> [<CLERSE_GPU_MEMORY file>]}
file=${2:-}

driver=$(cat "/proc/$pid/fdinfo/"* 2>/dev/null | awk '
  $1 == "drm-client-id:" { client = $2 }
  /^drm-resident-(system|vram|local)/ && !(client SUBSEP $1 in seen) {
    seen[client, $1]
    kib += $2 * ($3 == "MiB" ? 1024 : $3 == "GiB" ? 1048576 : $3 == "KiB" ? 1 : 1 / 1024)
  }
  END { printf "%d", kib }')
[ -z "$file" ] || line=$(grep 'Memory: ' "$file" | tail -n 1)
awk -v driver="$driver" -v line="${line:-}" 'BEGIN {
  mb = 1024 / 1e6
  printf "driver     %6.1f\n", driver * mb
  if (match(line, /[0-9]+ KiB asked/)) asked = substr(line, RSTART) + 0; else exit
  match(line, /[0-9]+ KiB held/)
  held = substr(line, RSTART) + 0
  printf "blocks     %6.1f  %s\n", held * mb, substr(line, RSTART + RLENGTH + 1)
  printf "asked      %6.1f\n", asked * mb
  if (driver) printf "the rest   %6.1f\n", (driver - held) * mb
}'
