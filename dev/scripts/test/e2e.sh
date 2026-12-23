#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota), in independent parts.
#
#   dev/scripts/test/e2e.sh [out-dir (.target/e2e)] [part...]
#
# Runs `cargo build` first (8 GB cap), then the parts, default all, E2E_PARALLEL at a time: attempts, chat, folder, plan, push,
# shells, start, tiles, views, window; the head of e2e.d/<part>.sh says what each does. A part is a session of its own
# (lib/live.sh) and writes <out>/<part>/: NN-<name>.png, logs/, run.log; its first failed check ends it. Things are clicked
# by name (lib/names.sh). A chat's x and the btw's "Turn into branch" go over the socket: their clicks are in the gpui tests
# (crates/clerse-ui/src/app/workbench/tests/windows.rs, crates/clerse-ui/src/popups/radial.rs).
# Exits 1 if any part failed, 2 for a part there is not.
# Env: E2E_PARALLEL (3), E2E_JOBS (8, cargo's -j), E2E_NO_BUILD=1 (the binaries are current), FAKE_CLAUDE_DELAY_MS (40).
# E2E_REAL=1 (set by dev/scripts/real/e2e.sh; run directly it refuses): the parts one after the other with the real claude;
# what rests on the fake's fixed replies is adapted, or skipped and named in <out>/skipped.txt.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
all=(tiles window push chat shells plan attempts views start folder)

out=$(realpath -m "${1:-$root/.target/e2e}")
[ $# = 0 ] || shift
parts=("$@")
[ $# != 0 ] || parts=("${all[@]}")
for p in "${parts[@]}"; do
  [ -r "$here/e2e.d/$p.sh" ] && [ "$p" != common ] || { echo "e2e.sh: no part \"$p\"; there are: ${all[*]}" >&2; exit 2; }
done
parallel=${E2E_PARALLEL:-3}
if [ -n "${E2E_REAL:-}" ]; then
  [ -n "${CLERSE_REAL_CLAUDE_BIN:-}" ] || { echo "e2e.sh: E2E_REAL=1 spends quota; run dev/scripts/real/e2e.sh (it holds the ledger and the cap)" >&2; exit 1; }
  parallel=1
fi
mkdir -p "$out"

# The compile cap of docs/plans/autonomous-runs.md, outside any cap this script runs under.
[ -n "${E2E_NO_BUILD:-}" ] || systemd-run --user --scope -q -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo build --manifest-path "$root/Cargo.toml" -q -j "${E2E_JOBS:-8}" -p clerse-ui -p clerse-daemon

[ -z "${E2E_REAL:-}" ] || : >"$out/skipped.txt"

declare -A part_of=()
failed=()
reap() {
  local pid rc=0
  wait -n -p pid "${!part_of[@]}" || rc=$?
  local p=${part_of[$pid]}
  unset "part_of[$pid]"
  if [ "$rc" = 0 ]; then
    echo "e2e.sh: $p passed ($(grep -oE '[0-9]+ s$' "$out/$p/run.log" | tail -1))" >&2
  else
    failed+=("$p")
    echo "e2e.sh: $p FAILED; the end of $out/$p/run.log:" >&2
    tail -n 15 "$out/$p/run.log" | sed 's/^/  /' >&2
  fi
}
for p in "${parts[@]}"; do
  [ ${#part_of[@]} -lt "$parallel" ] || reap
  mkdir -p "$out/$p"
  bash "$here/e2e.d/common.sh" "$p" "$out/$p" >"$out/$p/run.log" 2>&1 &
  part_of[$!]=$p
done
while [ ${#part_of[@]} -gt 0 ]; do reap; done
[ ${#failed[@]} = 0 ] || { echo "e2e.sh: failed: ${failed[*]}" >&2; exit 1; }
echo "e2e.sh: all checks passed (${parts[*]}); shots in $out/<part>/" >&2
