#!/usr/bin/env bash
# The tests of our copies of gpui, of its Linux part and of its renderer (crates/vendor/gpui-0.3). They are not members of
# the workspace, so the tests of the workspace leave them out.
#
#   dev/scripts/test/gpui.sh [args for cargo test, e.g. a part of a test's name]
#
# They run in a copy inside the build folder, <CARGO_TARGET_DIR or .target>/gpui-tests, which stays: only what differs is
# written again. It has the app's Cargo.lock, so gpui is tested with the versions the app has; cargo adds what only the tests
# need, over the network. Exits with the tests' result. Needs rsync, Xvfb (else two X11 tests are skipped, never on GitHub),
# bwrap and lavapipe: the renderer's tests run where there is no chip, as with `--cpu` (lib/gpu-guard.sh).
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
. "$root/dev/scripts/lib/gpu-guard.sh"
target=$(realpath -m "${CARGO_TARGET_DIR:-$root/.target}")
copy=$target/gpui-tests/vendor/gpui-0.3
mkdir -p "$copy"
rsync -rlpc --delete "$root/crates/vendor/assets/" "$target/gpui-tests/vendor/assets/"
rsync -rlpc --delete --exclude=/Cargo.toml --exclude=/Cargo.lock --exclude=/Cargo.lock.app "$root/crates/vendor/gpui-0.3/" "$copy/"
manifest=$(echo '[workspace]' && echo 'resolver = "3"' && echo 'members = ["gpui", "gpui_platform_linux", "gpui_renderer_wgpu"]' &&
  echo 'exclude = ["wgpu-hal"]' && echo '[patch.crates-io]' &&
  for crate in gpui gpui_platform_linux gpui_renderer_wgpu wgpu-hal; do echo "$crate = { path = \"$crate\" }"; done)
[ "$manifest" = "$(cat "$copy/Cargo.toml" 2>/dev/null)" ] || printf '%s\n' "$manifest" >"$copy/Cargo.toml"
if ! cmp -s "$root/Cargo.lock" "$copy/Cargo.lock.app"; then
  cp "$root/Cargo.lock" "$copy/Cargo.lock"
  cp "$root/Cargo.lock" "$copy/Cargo.lock.app"
fi
cd "$copy"
export CARGO_TARGET_DIR=$target
gpu_guard none --cpu
tests=(cargo test --lib --workspace --features test-support)
"${tests[@]}" --no-run
if [ -z "${CI:-}" ] && ! command -v Xvfb >/dev/null; then
  echo "gpui.sh: SKIPPED, no Xvfb here: the two tests of files copied on X11. GitHub runs them." >&2
  [[ " $* " == *" -- "* ]] || set -- "$@" --
  for name in copied_files_are_read_as_files_with_their_text_after_them what_names_no_files_is_read_as_before; do
    set -- "$@" --skip "linux::x11::clipboard::tests::$name"
  done
fi
exec "${gpu_box[@]}" "${tests[@]}" --no-fail-fast "$@"
