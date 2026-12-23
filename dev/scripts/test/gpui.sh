#!/usr/bin/env bash
# gpui's own tests (crates/vendor/gpui, which we patch). It is not a member of the workspace, so the tests of the
# workspace leave them out.
#
#   dev/scripts/test/gpui.sh [args for cargo test, e.g. a part of a test's name]
#
# They run in a copy inside the build folder, <CARGO_TARGET_DIR or .target>/gpui-tests; nothing in the tree changes.
# The copy stays, and only files that differ are written again, so the next run builds little or nothing. It has the
# app's Cargo.lock, so gpui is tested with the versions the app has; cargo adds what only the tests need, which takes
# the network the first time and after a change of the lock. Exits with the tests' result. Needs rsync.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
target=$(realpath -m "${CARGO_TARGET_DIR:-$root/.target}")
copy=$target/gpui-tests/crates/vendor/gpui
mkdir -p "$copy" "$target/gpui-tests/crates/vendor/taffy"
ln -sfn "$root/crates/clerse-ui" "$target/gpui-tests/crates/clerse-ui"
# By content, and with the time of the copy: with the file's own, cargo would miss a change older than its last build.
rsync -rlpc --delete --exclude=/Cargo.toml --exclude=/Cargo.lock --exclude=/Cargo.lock.app "$root/crates/vendor/gpui/" "$copy/"
rsync -rlpc --delete "$root/crates/vendor/taffy/" "$target/gpui-tests/crates/vendor/taffy/"
manifest=$(cat "$root/crates/vendor/gpui/Cargo.toml" && printf '\n[workspace]\n\n[patch.crates-io]\ntaffy = { path = "../taffy" }\n')
[ "$manifest" = "$(cat "$copy/Cargo.toml" 2>/dev/null)" ] || printf '%s\n' "$manifest" >"$copy/Cargo.toml"
if ! cmp -s "$root/Cargo.lock" "$copy/Cargo.lock.app"; then
  cp "$root/Cargo.lock" "$copy/Cargo.lock"
  cp "$root/Cargo.lock" "$copy/Cargo.lock.app"
fi
cd "$copy"
CARGO_TARGET_DIR=$target exec cargo test --lib "$@"
