# Short names for the commands in CLAUDE.md and README.md. `just` lists them; `just <name> [args]` runs one.
# Every recipe runs from the repo root. Extra arguments are passed through as typed ("$@").

set positional-arguments

fake_claude := justfile_directory() / ".target/debug/clerse-fake-claude"

# list the recipes
default:
    @just --list --unsorted

# the five checks: fmt, clippy (-D warnings, also with the replay feature), all tests, doc tests, gpui's own tests
check:
    cargo fmt --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p clerse-ui --all-targets --features replay -- -D warnings
    cargo nextest run --workspace
    cargo test --workspace --doc
    dev/scripts/test/gpui.sh

# packages from outside, as GitHub checks them (needs cargo-deny and the network; not in `check`): docs/DEVELOPING.md
packages:
    dev/scripts/ci/new-packages.py

# all tests, then doc tests (args go to nextest, e.g. `just test -p clerse-daemon`)
test *args:
    cargo nextest run --workspace "$@"
    cargo test --workspace --doc

# fails when drawing costs more work than the baseline (counts, not times): `just gate [--update]`
gate *args:
    dev/scripts/tools/perf-gate.sh "$@"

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
    cargo build -p clerse-shells
    cargo run -p clerse-daemon --bin clerse-daemon -- "$@"

# the daemon alone, driving clerse-fake-claude (fixture replay, no quota)
fake *args:
    cargo build -p clerse-daemon
    cargo build -p clerse-shells
    env -u CLERSE_HOME CLERSE_DATA_DIR="${CLERSE_DATA_DIR:-{{justfile_directory()}}/.runs/fake}" CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none CLERSE_CLAUDE_BIN='{{fake_claude}}' cargo run -p clerse-daemon --bin clerse-daemon -- "$@"

# end-to-end run of the app against fake Claude: `just e2e [out-dir] [part...]`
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

# the longer runs of the real window, fake Claude only: `just long break|crowd|cut|full|soak|two|update <out-dir> [...]`
long name *args:
    @case " $* " in *" --real "*) echo "just long: fake only; --real spends real Claude quota (run dev/scripts/test/$1.sh yourself)" >&2; exit 1 ;; esac
    @case "$1" in break|crowd|cut|full|soak|two|update) ;; *) echo "just long: break, crowd, cut, full, soak, two or update, not $1" >&2; exit 1 ;; esac
    name=$1; shift; dev/scripts/test/"$name".sh "$@"

# The recipes below spend real Claude quota (CLAUDE.md, Hard rules). Never run them unattended or as part of `check`.

# REAL QUOTA: the e2e flow on the real CLI, needs CLERSE_REAL=1: `CLERSE_REAL=1 just e2e-real <out-dir>`
e2e-real *args:
    dev/scripts/real/e2e.sh "$@"

# Watch Claude draw its answers (dev/genui, recorded replies, free): just genui [sample.json...]
genui *samples:
    cargo run -p genui -- {{samples}}
