#!/usr/bin/env bash
# End-to-end run of the UI against the real daemon driving clerse-fake-claude (no quota), in independent parts.
# Usage: dev/scripts/test/e2e.sh [out-dir] [part...]   (runs `cargo build` first, under an 8 GB compile cap)
#   out-dir   default .target/e2e; each part writes <out-dir>/<part>/: NN-<name>.png, logs/, and its output, run.log
#   part...   default all of them, at most E2E_PARALLEL (3) at a time:
#   chat      add project -> prompt, permission card, y -> mode pill -> `/` list, /model -> left fan -> branch draft and
#             a branch of a Bypass chat that keeps its mode -> gutter drag -> the daemon is killed and started again
#   views     o opens a View in the section's Views window -> its tab is dropped on a branch's edge -> u
#   plan      a turn that makes its plan from the task tools -> a btw -> btw -> branch -> the rail's Add drawer
#   tiles     chat close / reopen -> of four tiles: a gutter, a tile's head and the section's title are dragged, a branch
#             is docked, each saved and undone
#   push      a second chat dropped onto the first pushes it, u -> full screen and back
#   window    in full screen: /clear starts a fresh session -> `@` completes a file -> `+` makes a note -> the description
#             row, written by the owner and by Claude
#   attempts  a chat's agents: chip, list, window -> retry replaces the turn, turn.restore brings it back -> a reply is hidden, u
#   shells    commands in the background: the fan's count, list, a window that follows, Stop, "Tell Claude" -> a branch
#             with a running one is deleted by u: the question, "leave", and Stop in Settings, Daemon
#   folder    a repo's own Claude settings: the message waits for the card, Not now, Yes, no card after a restart
#   start     the folder the app is started in is on the canvas without a click: new, known, named; --home; --help and
#             mistakes open no window; without a daemon the canvas says why
# Every part (e2e.d/<part>.sh, what they share: e2e.d/common.sh) is a session of its own (lib/live.sh): private sway,
# daemon, socket and data folder, the user's daemon is never touched. It finds what it clicks by name in the map the app
# writes (lib/names.sh), never by pixel. Each step is checked against the daemon (over the socket), the fake
# claude's log and what the app draws; the first failed check ends its part. Exits 1 if any part failed.
# Two mouse-only actions (a chat's x, the btw's "Turn into branch") make their daemon calls over the socket and
# the parts check that the UI follows; those clicks are covered by the gpui tests in
# crates/clerse-ui/src/app/workbench/tests/windows.rs (the x) and crates/clerse-ui/src/popups/radial.rs (Turn into branch).
# Env: E2E_PARALLEL (3), E2E_JOBS (8, cargo's -j), E2E_NO_BUILD=1 (the binaries are current), FAKE_CLAUDE_DELAY_MS (40).
# E2E_REAL=1 (set by dev/scripts/real/e2e.sh, which runs this under dev/scripts/lib/realrun.py: CLERSE_REAL=1, ledger
# lock and $50 check, capped claude; run directly it refuses): the same parts one after the other with the real claude
# (haiku). The prompts then say which tools to use, each real turn is waited out, and what rests on the fake's fixed
# replies is adapted or skipped and named in <out-dir>/skipped.txt.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
all=(tiles window push chat shells plan attempts views start folder) # the longest first, so no part is left running alone at the end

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

# The binaries under test are always the current code (`cargo test` does not build the app). Compiling is not
# running: it gets its own scope (outside any run cap the caller put this script under) with the compile cap of
# docs/plans/autonomous-runs.md (8 GB, -j 8).
[ -n "${E2E_NO_BUILD:-}" ] || systemd-run --user --scope -q -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo build --manifest-path "$root/Cargo.toml" -q -j "${E2E_JOBS:-8}" -p clerse-ui -p clerse-daemon

[ -z "${E2E_REAL:-}" ] || : >"$out/skipped.txt"

declare -A part_of=()
failed=()
# reap: wait for one running part and report it.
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
