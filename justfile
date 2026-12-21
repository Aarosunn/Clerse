# Short names for the commands in CLAUDE.md and README.md. `just` lists them; `just <name> [args]` runs one.
# Every recipe runs from the repo root. Extra arguments are passed through as typed ("$@").

set positional-arguments

fake_claude := justfile_directory() / ".target/debug/clerse-fake-claude"

# list the recipes
default:
    @just --list --unsorted

# ---- Checks ----

# the four checks: fmt, clippy (-D warnings, also with the replay feature), all tests, doc tests
check:
    cargo fmt --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p clerse-ui --all-targets --features replay -- -D warnings
    cargo nextest run --workspace
    cargo test --workspace --doc

# all tests, then doc tests (args go to nextest, e.g. `just test -p clerse-daemon`)
test *args:
    cargo nextest run --workspace "$@"
    cargo test --workspace --doc

# ---- Build and run ----

# debug build of every crate (args go to cargo build)
build *args:
    cargo build "$@"

# release build into .target/release (args go to cargo build)
release *args:
    cargo build --release "$@"

# build, then start the app (it starts the daemon beside it if none answers)
run *args:
    cargo build
    .target/debug/clerse "$@"

# play a recorded daemon session in the app: `just replay <tape> [--speed <f>]`
replay *args:
    cargo run -p clerse-ui --bin clerse --features replay -- --replay "$@"

# the daemon alone, driving the real `claude` on your own login
daemon *args:
    cargo run -p clerse-daemon --bin clerse-daemon -- "$@"

# the daemon alone, driving clerse-fake-claude (fixture replay, no quota)
fake *args:
    cargo build -p clerse-daemon
    CLERSE_CLAUDE_BIN='{{fake_claude}}' cargo run -p clerse-daemon --bin clerse-daemon -- "$@"

# ---- Free dev scripts (fake Claude, headless; each script's header has the details) ----

# end-to-end run of the app against fake Claude: `just e2e [out-dir]`
e2e *args:
    dev/scripts/test/e2e.sh "$@"

# headless screenshot: `just shot <fixture> <out.png>`
shot *args:
    dev/scripts/tools/shot.sh "$@"

# pixel checks on a screenshot: `just measure <png> px|regions|run ...`
measure *args:
    dev/scripts/tools/measure.sh "$@"

# performance numbers (builds .target/release): `just perf <out.json> [scenario...]`
perf *args:
    dev/scripts/tools/perf.sh "$@"

# record frame times and memory of a session on the real display: `just observe [out-dir]`
observe *args:
    dev/scripts/tools/observe.sh "$@"

# behaviour rows (dev/scripts/test/rows.d/rows.txt) through the real window, fake Claude only: `just rows <out-dir> [row-id ...]`
rows *args:
    @case " $* " in *" --real "*) echo "just rows: fake only; --real spends real Claude quota (run dev/scripts/test/rows.sh yourself)" >&2; exit 1 ;; esac
    dev/scripts/test/rows.sh "$@"

# ---- REAL CLAUDE QUOTA ----
# The recipes below run the real `claude` and spend real quota (ledger: docs/status/cost-ledger.csv,
# $50 cap, CLAUDE.md "Hard rules"). Never run them unattended or as part of `check`.

# REAL QUOTA: the e2e flow on the real CLI, needs CLERSE_REAL=1: `CLERSE_REAL=1 just e2e-real <out-dir>`
e2e-real *args:
    dev/scripts/real/e2e.sh "$@"

# Watch Claude draw its answers (dev/genui, recorded replies, free): just genui [sample.json...]
genui *samples:
    cargo run -p clerse-genui -- {{samples}}
