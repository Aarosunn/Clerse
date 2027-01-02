#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/../../.."
log=$(mktemp)
steps() {
  set -e
  case "$1" in
    lint)
      cargo fmt --check
      cargo clippy --workspace --all-targets -- -D warnings
      cargo clippy -p clerse-ui --all-targets --features replay -- -D warnings ;;
    small)
      cargo nextest run --workspace --exclude clerse-ui --exclude clerse-daemon --no-fail-fast
      cargo test --workspace --doc ;;
    daemon) cargo nextest run -p clerse-daemon --no-fail-fast ;;
    ui-?) cargo nextest run -p clerse-ui --no-fail-fast --partition "hash:${1#ui-}/3" ;;
    gpui) dev/scripts/test/gpui.sh ;;
    packages) dev/scripts/ci/new-packages.py ;;
    *) echo "usage: part.sh lint|small|daemon|ui-1|ui-2|ui-3|gpui|packages"; exit 2 ;;
  esac
}
(steps "$1") 2>&1 | tee "$log"
code=${PIPESTATUS[0]}
if [ "$code" -ne 0 ] && [ -n "${GITHUB_ACTIONS:-}" ]; then
  python3 - "$1" "$log" <<'PY'
import re, sys

part, log = sys.argv[1:]
quiet = re.compile(r"^\s*(Compiling|Downloaded|Downloading|PASS|SKIP|Adding|Locking) |^test .* \.\.\. ok$")
lines = [line for line in open(log, errors="replace").read().splitlines() if not quiet.match(line)]
text = "\n".join(lines).encode()[-31500:].decode(errors="ignore")
pieces = [text[n : n + 3500] for n in range(0, len(text), 3500)]
for n, piece in enumerate(pieces, 1):
    print(f"::error title={part} failed {n}/{len(pieces)}::" + piece.replace("%", "%25").replace("\r", "").replace("\n", "%0A"))
PY
fi
exit "$code"
