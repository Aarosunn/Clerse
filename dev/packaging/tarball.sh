#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 1 || $1 == -* ]]; then
  cat >&2 <<'USAGE'
usage: dev/packaging/tarball.sh <out-dir>
Packs the release build in .target/release as clerse-<version>-linux-x86_64.tar.gz, with the same files as the Arch package.
Build it first, on a system with an old glibc: GitHub's night run does both. Programs that need a glibc newer than 2.35,
or an unlisted library, are refused.
USAGE
  exit 2
fi
mkdir -p "$1"
out=$(cd "$1" && pwd)
source "$(dirname "${BASH_SOURCE[0]}")/PKGBUILD"
"$_root/dev/packaging/needs.sh" --at-most 2.35 "$_root"/.target/release/{clerse,clerse-daemon}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
name=clerse-$pkgver-linux-x86_64
pkgdir=$stage/root
package
mv "$pkgdir/usr" "$stage/$name"
(cd "$stage" && find "$name" -type f -print0 | sort -z) |
  tar -C "$stage" --null -T - --owner=0 --group=0 --numeric-owner -czf "$stage/$name.tar.gz"
mv "$stage/$name.tar.gz" "$out/"
(cd "$out" && sha256sum "$name.tar.gz")
