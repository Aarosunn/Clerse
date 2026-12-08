# Memory baseline

Measured 2026-12-08 at commit 0be42ae (port run batch B5). Machine MemTotal: 32471100 kB (about 31 GiB).
Each row ran alone in its own transient systemd service (`target-port-run/bin/cap-run`: `systemd-run --user --wait
--collect --pipe --unit=port-<name>`, MemoryMax=4G, MemorySwapMax=0). "Memory peak" is that service's cgroup peak:
every process in the unit plus its page cache, not one process's RSS.

| Binary | Tests (passed / ignored) | Wall | Memory peak |
|---|---|---|---|
| clerse-daemon lib unit tests | 37 / 0 | 0.12 s | 10.8M |
| clerse-daemon `tests/daemon.rs` | 118 / 1 | 12.8 s | 125.4M |
| clerse-daemon `tests/real` (no `CLERSE_REAL`) | 36 / 1 | 0.33 s | 9.5M |
| clerse-protocol lib | 23 / 0 | 0.03 s | 3.8M |
| clerse-tape lib | 6 / 0 | 0.41 s | 3.6M |
| clerse-tape `tests/play_tape` | 1 / 0 | 0.07 s | 2.4M |
| clerse-tape `tests/synth` | 5 / 0 | 0.05 s | 4.5M |
| clerse-theme lib | 30 / 0 | 0.03 s | 3.3M |
| clerse-ui lib unit tests, run 1 (includes `crates/clerse-ui/tests/*.rs`: `autotests = false`, they compile into the lib test binary) | 458 / 0 | 44.2 s | 222.3M |
| clerse-ui lib unit tests, run 2 | 458 / 0 | 43.9 s | 210.0M |
| Four bin targets with no tests (daemon `main.rs`, `clerse-fake-claude`, tape `main.rs`, ui `main.rs`) | 0 | under 0.03 s | 2.2M to 2.5M |
| App: `cap-run mem-app 120 scripts/shot.sh canvas-2 …` (unit also holds sway and grim) | n/a | 8.4 s | 166.9M |
| e2e: `env TMPDIR=$PWD/target-port-run/tmp cap-run mem-e2e 900 scripts/e2e-fake.sh …` (unit also holds sway, grim, the daemon and fake-claude; all checks passed) | n/a | 56.3 s | 187.3M |
| Whole gate in one unit: `cap-run test 1800 cargo test --workspace -j 8`, measured at f85243e (run start, 673 passed) | 673 / 2 | 57.1 s | 306.2M |

Test total across the per-binary rows: 714 passed, 2 ignored (`tests/daemon.rs` `measure_turn_overhead` and the
`tests/real` example). The whole-gate row's 2 ignored are `measure_turn_overhead` and a clerse-theme doctest; doctests
are not in the per-binary rows. Run-to-run spread observed: about 6% (the two clerse-ui runs). Evidence: the e2e unit
output is in `target-port-run/logs/B5-e2e.log`, the whole-gate run in `target-port-run/logs/base-test.log`; the other
per-binary unit outputs were not saved (re-measure with the commands below).

How to re-measure one binary (executable paths are hashed and change per build), from the repo root:
1. `target-port-run/bin/cap-build cargo test --workspace --no-run -j 8` prints each test executable's path.
2. `target-port-run/bin/cap-run mem-<short> 900 <path>` runs it alone and prints its Memory peak.

How to use it (`docs/plans/port-run.md` Watchdog 2):
- A cap hit (4G) is a suspect, not a verdict: rerun that one binary or process alone as above. Repeats alone → a real
  bug: root-cause it, fix it, add a regression test. Never raise the cap.
- A cap hit in the whole gate while the binary alone sits at baseline → false positive for that binary: look at what
  else was in the unit (cargo compiling under the run cap, parallel test binaries, a leftover sway or daemon).
- No cap hit, but a peak above 1.5x its row on repeated reruns → early warning: investigate before it grows.
- Re-measure a row when its test count changes materially (rows go stale as batches add tests).

## Build speed (2026-12-08, port-run checkpoint after H2b, commit f8b6c44 + this change)

Owner installed mold 3.0.0 and cargo-nextest 0.9.151. Changes: dependencies built without debug info
(`[profile.dev.package."*"] debug = false` in `Cargo.toml`; Clerse's own crates keep full debug info); mold as the
linker via the owner's machine-local `~/.cargo/config.toml` (`linker = "clang"`, `-fuse-ld=mold`; the repo does not
require mold); the gate runs tests with nextest plus `cargo test --doc`. Same machine, same tree, under the run's caps.

| Step | Before | After |
|---|---|---|
| Touch `clerse-ui/src/hub/live/mod.rs`, `cap-build cargo test --workspace --no-run -j 8` (rebuild + link) | 9.3 s | 6.2 s, 5.8 s |
| Tests: `cargo test --workspace -j 8` (777 passed, 14 ignored) | 62.1 s, peak 350.3M | 58.3 s, peak 274.7M |
| Tests: `cargo nextest run --workspace` (777 passed, 13 skipped) + `cargo test --doc` (1 ignored) | n/a | 43.3 s + 2.5 s, peak 213.1M |
| Cold rebuild of every test target after the change (cache invalidated once) | n/a | 245 s |

Linker check: the clerse-ui test binary's `.comment` section names `mold 3.0.0` (before: `Linker: LLD`). `target/` is
24G after the change because the old artifacts are still there; `cargo clean` once reclaims them (costs one cold build).
Rows above this section were measured with `cargo test`; nextest's per-test processes changed the whole-gate peak
(306M → 213M), so re-measure rows against nextest when they go stale.

