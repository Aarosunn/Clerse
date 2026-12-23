#!/usr/bin/env bash
# Compares the messages of an installed Codex with the ones our driver was written for
# (dev/fixtures/codex/schema/). Run it after a Codex update. No login, no network, no quota.
#
#   dev/scripts/tools/codex-schema.sh <path of codex> [--update]
#
# Prints the files that differ and exits 1; 0: all the same. --update takes the new ones over: read
# their diff first, then widen TESTED in crates/clerse-daemon/src/drivers/codex/command.rs.
set -euo pipefail

codex=${1:?usage: codex-schema.sh <path of codex> [--update]}
update=${2:-}
pinned=$(cd "$(dirname "$0")/../../fixtures/codex/schema" && pwd)
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT

# An own, empty config folder: the export needs nothing of the user's.
mkdir "$tmp/home" "$tmp/out"
CODEX_HOME=$tmp/home "$codex" app-server generate-json-schema --out "$tmp/out" --experimental

differs=0
for file in "$pinned"/*.json; do
  name=$(basename "$file")
  new=$(find "$tmp/out" -name "$name" -print -quit)
  if [[ -z $new ]]; then
    echo "gone: $name"
    differs=1
  elif ! cmp -s "$file" "$new"; then
    echo "differs: $name"
    differs=1
    if [[ $update == --update ]]; then cp "$new" "$file"; fi
  fi
done
# What is pinned is a choice of the whole: the names of all the rest are in others.txt, so that a new message is named.
others() { find "$tmp/out" -name '*.json' -printf '%f\n' | sort -u | grep -vxFf <(cd "$pinned" && ls ./*.json | sed 's|^\./||'); }
if [[ $update == --update ]]; then
  others >"$pinned/others.txt"
elif [[ ! -f $pinned/others.txt ]]; then
  echo "no $pinned/others.txt: new messages cannot be told; --update writes it"
  differs=1
elif ! news=$(diff "$pinned/others.txt" <(others)); then
  sed -n 's/^> /new: /p; s/^< /gone: /p' <<<"$news"
  differs=1
fi
exit $differs
