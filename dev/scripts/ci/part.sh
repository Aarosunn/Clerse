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
    *) echo "usage: part.sh lint|small|daemon|ui-1|ui-2|ui-3|gpui"; exit 2 ;;
  esac
}
(steps "$1") 2>&1 | tee "$log"
code=${PIPESTATUS[0]}
if [ "$code" -ne 0 ] && [ -n "${GITHUB_ACTIONS:-}" ]; then
  text=$(grep -vE '^\s+(Compiling|Downloaded|PASS|SKIP) ' "$log" | tail -200 | tail -c 50000)
  text=${text//'%'/%25} text=${text//$'\r'/} text=${text//$'\n'/%0A}
  echo "::error title=$1 failed::$text"
fi
exit "$code"
