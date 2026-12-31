#!/usr/bin/env bash
set -euo pipefail
again() {
  local n
  for n in 1 2 3; do
    "$@" && return
    echo "try $n failed: $*"
  done
  return 1
}
apt() { sudo timeout "$1" apt-get -qq -o Acquire::Retries=3 -o Acquire::http::Timeout=20 -o Acquire::https::Timeout=20 -o DPkg::Lock::Timeout=60 "${@:2}" >/dev/null; }
nextest() { curl -LsSf --retry 3 --max-time 60 https://get.nexte.st/0.9.154/linux | tar zxf - -C ~/.cargo/bin; }
fetch() {
  local what=$1 file=$2 sum=$3 url=$4
  again curl -LsSf --max-time 120 -o "$file" "$url" || return
  if ! sha256sum -c <<<"$sum  $file"; then
    echo "the checksum of $what is wrong"
    return 1
  fi
}
zig_version=0.17.1
zig_sum=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
install_zig() {
  local name=zig-x86_64-linux-$zig_version
  fetch "Zig $zig_version" ~/"$name.tar.xz" "$zig_sum" "https://ziglang.org/download/$zig_version/$name.tar.xz" || return
  tar xJf ~/"$name.tar.xz" -C ~ && ln -sf ~/"$name/zig" ~/.cargo/bin/zig && ~/.cargo/bin/zig env
}
engine=b5ca2ad0f45c
engine_sum=be2526b1d6806fb5a897167c956cc6949686e1dd67b7b20f75dff0fc8e9fce3c
install_engine() {
  local library=~/libghostty-vt.a
  fetch "the terminal engine" "$library.zst" "$engine_sum" \
    "https://github.com/Aarosunn/Clerse/releases/download/terminal-engine-$engine/libghostty-vt-x86_64-linux-gnu-$engine.a.zst" || return
  zstd -dqf "$library.zst" -o "$library" && echo "CLERSE_VT_LIBRARY=$library" >>"$GITHUB_ENV"
}

install_zig & zig=$!
again apt 90 update
again apt 240 install -y --no-install-recommends clang mold pkg-config cmake jq socat sqlite3 rsync zstd \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
  fonts-dejavu-core fonts-noto-cjk fonts-noto-color-emoji fonts-noto-mono bubblewrap mesa-vulkan-drivers
sudo sysctl -q kernel.apparmor_restrict_unprivileged_userns=0
again timeout 180 rustup toolchain install "$RUST" --profile minimal --component clippy,rustfmt --no-self-update
rustup default "$RUST"
again nextest
install_engine
wait "$zig"
