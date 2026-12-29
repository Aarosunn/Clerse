#!/usr/bin/env bash
set -uo pipefail
read -r verb rest < <(git log -1 --format=%s)
read -ra words <<<"$rest"
[[ $verb = prove && ${#words[@]} -ge 2 && $((${#words[@]} % 2)) = 0 && ! $rest =~ [^A-Za-z0-9_\ -] ]] || { echo "::error title=proof::this commit names no tests"; exit 2; }
old=$(git rev-parse HEAD^1) new=$(git rev-parse HEAD^2) results="" log=$(mktemp) failed=$(mktemp) token=$(head -c 24 /dev/urandom | base64 | tr -dc A-Za-z0-9)
side() {
  git checkout -q -f --detach "$2" || exit 1
  local n crate name code
  for ((n = 0; n < ${#words[@]}; n += 2)); do
    crate=${words[n]} name=${words[n + 1]}
    timeout 15m cargo nextest run -p "$crate" --no-fail-fast -E "test(/(^|::)$name\$/)" >"$log" 2>&1
    code=$?
    echo "::stop-commands::$token"
    grep -vE '^\s+(Compiling|Downloaded|PASS|SKIP) ' "$log" | tail -40 | tee -a "$failed"
    echo "::$token::"
    echo "$1 $crate $name $code"
    results+="$1 $crate $name $code%0A"
  done
}
side OLD "$old"
side NEW "$new"
echo "::notice title=proof::$results"
echo "::notice title=log::$(tail -c 3000 "$failed" | sed 's/%/%25/g; s/\r//g' | awk '{ printf "%s%%0A", $0 }')"
