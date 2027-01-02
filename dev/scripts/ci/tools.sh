#!/usr/bin/env bash
set -euo pipefail
end=${SETUP_SECONDS:-780} told=$(mktemp -d) part=main
run() {
  local tries=$1 limit=$2 as=() n left code why log=$told/$part
  shift 2
  if [ "$1" = sudo ]; then as=(sudo) && shift; fi
  : >"$log.tries"
  for ((n = 1; n <= tries; n++)); do
    left=$((end - SECONDS)) code=0 why="out of time"
    ((left > 0)) || break
    "${as[@]}" timeout -k 5 $((left < limit ? left : limit)) "$@" >"$log.out" 2>"$log.err" || code=$?
    cat "$log.out"
    cat "$log.err" >&2
    if [ "$code" = 0 ]; then return; fi
    cat "$log.out" "$log.err" >>"$log.tries"
    [[ $code = 124 || $code = 137 ]] || why="failed with code $code"
    echo "try $n $why: $*" >&2
  done
  { echo "$*: $why"; tail -c 3000 "$log.tries"; } >"$log.failed"
  return 1
}
tell() {
  local code=$? failed=$told/main.failed zig
  set +e
  if [ "$code" != 0 ]; then
    [ -e "$failed" ] || failed=$told/zig.failed
    [ -e "$failed" ] || echo "the setup ended with code $code" >"$failed"
    echo "::error title=setup failed::$(sed 's/%/%25/g; s/\r//g' "$failed" | awk '{ printf "%s%%0A", $0 }')"
  fi
  zig=$(jobs -pr)
  [ -z "$zig" ] || kill "$zig"
  rm -rf "$told"
}
trap tell EXIT
apt() { run 3 "$1" sudo apt-get -qq -o Acquire::Retries=3 -o Acquire::http::Timeout=20 -o Acquire::https::Timeout=20 -o DPkg::Lock::Timeout=60 "${@:2}" >/dev/null; }
fetch() {
  local what=$1 file=$2 sum=$3 url=$4
  run 3 125 curl -LsSf --max-time 120 -o "$file" "$url" || return
  if ! run 1 120 sha256sum -c <<<"$sum  $file"; then
    echo "the checksum of $what is wrong"
    return 1
  fi
}
zig_version=0.17.1
zig_sum=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
install_zig() {
  local name=zig-x86_64-linux-$zig_version
  fetch "Zig $zig_version" ~/"$name.tar.xz" "$zig_sum" "https://ziglang.org/download/$zig_version/$name.tar.xz" || return
  run 1 120 tar xJf ~/"$name.tar.xz" -C ~ && ln -sf ~/"$name/zig" ~/.cargo/bin/zig && run 1 120 ~/.cargo/bin/zig env
}
engine=b5ca2ad0f45c
engine_sum=be2526b1d6806fb5a897167c956cc6949686e1dd67b7b20f75dff0fc8e9fce3c
install_engine() {
  local library=~/libghostty-vt.a
  fetch "the terminal engine" "$library.zst" "$engine_sum" \
    "https://github.com/Aarosunn/Clerse/releases/download/terminal-engine-$engine/libghostty-vt-x86_64-linux-gnu-$engine.a.zst" || return
  run 1 120 zstd -dqf "$library.zst" -o "$library" && echo "CLERSE_VT_LIBRARY=$library" >>"$GITHUB_ENV"
}
deny_version=0.22.3
deny_sum=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
install_deny() {
  local name=cargo-deny-$deny_version-x86_64-unknown-linux-musl
  fetch "cargo-deny $deny_version" ~/"$name.tar.gz" "$deny_sum" \
    "https://github.com/EmbarkStudios/cargo-deny/releases/download/$deny_version/$name.tar.gz" || return
  run 1 120 tar xzf ~/"$name.tar.gz" -C ~/.cargo/bin --strip-components=1 "$name/cargo-deny"
}

if [ "${PART:-}" = packages ]; then
  run 3 180 rustup toolchain install "$RUST" --profile minimal --no-self-update
  run 1 120 rustup default "$RUST"
  install_deny
  exit
fi

part=zig install_zig & zig=$!
apt 90 update
apt 240 install -y --no-install-recommends clang mold pkg-config cmake jq socat sqlite3 rsync zstd \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
  fonts-dejavu-core fonts-noto-cjk fonts-noto-color-emoji fonts-noto-mono bubblewrap mesa-vulkan-drivers
run 1 120 sudo sysctl -q kernel.apparmor_restrict_unprivileged_userns=0
run 3 180 rustup toolchain install "$RUST" --profile minimal --component clippy,rustfmt --no-self-update
run 1 120 rustup default "$RUST"
run 3 250 bash -o pipefail -c 'curl -LsSf --retry 3 --max-time 60 https://get.nexte.st/0.9.154/linux | tar zxf - -C ~/.cargo/bin'
install_engine
wait "$zig"
