#!/usr/bin/env bash
set -euo pipefail
usage='gpu-mem.sh <pid of clerse> [<file>]: its graphics memory in MB; <file>: what it was started with as CLERSE_GPU_MEMORY'
pid=${1:?$usage}
file=${2:-}

driver=$(cat "/proc/$pid/fdinfo/"* 2>/dev/null | awk '
  $1 == "drm-client-id:" { client = $2 }
  /^drm-resident-(system|vram|local)/ && !(client SUBSEP $1 in seen) {
    seen[client, $1]
    kib += $2 * ($3 == "MiB" ? 1024 : $3 == "GiB" ? 1048576 : $3 == "KiB" ? 1 : 1 / 1024)
  }
  END { printf "%d", kib }')
[ -z "$file" ] || line=$(grep 'Memory: ' "$file" | tail -n 1)
awk -v driver="$driver" -v line="${line:-}" '
  function row(kib, what) { printf "%8.1f  %s\n", kib * 1024 / 1e6, what }
  BEGIN {
    row(driver, "all the driver holds for it, by the kernel (0: it draws on the CPU, or the driver does not say)")
    if (!match(line, /[0-9]+ KiB asked/)) exit
    asked = substr(line, RSTART) + 0
    match(line, /[0-9]+ KiB held/)
    held = substr(line, RSTART) + 0
    row(held, "of that, what its allocator holds, " substr(line, RSTART + RLENGTH + 1))
    row(asked, "of that, what its pictures and buffers need")
    if (driver) row(driver - held, "not its allocator: the pictures of the window itself, and what the driver keeps")
  }'
