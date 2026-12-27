#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?where the script goes, such as docs/artifact/versions/v3/genui-engine.js}
sysroot=${WASM_SYSROOT:-$(rustc --print sysroot)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
engine=$(cd "$here/../../../crates/clerse-genui" && pwd)
grep -E '^pub const [A-Z0-9_]+: u32 = [^;]+;$' "$here/../../../crates/clerse-ui/theme/src/tokens.rs" >"$work/tokens.rs"
GENUI_TOKENS=$work/tokens.rs rustc --edition 2024 --crate-type cdylib --crate-name genui --target wasm32-unknown-unknown \
  --sysroot "$sysroot" -C linker=wasm-ld -C opt-level=s -C lto=fat -C codegen-units=1 \
  --remap-path-prefix "$engine=genui" --remap-path-prefix "$(cd "$here/.." && pwd)=genui" --remap-path-prefix "$work=tokens" \
  -C panic=abort -C strip=symbols -A dead_code "$here/lib.rs" -o "$work/genui.wasm"
{
  printf '/* Built by dev/genui/web/build.sh from crates/clerse-genui: never edit by hand. */\n'
  printf 'window.GENUI_WASM = "%s";\n' "$(base64 -w0 "$work/genui.wasm")"
} >"$out"
ls -l "$work/genui.wasm" "$out" | awk '{ print $5, $9 }'
