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
zig_version=0.17.1
zig_sum=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
install_zig() {
  local name=zig-x86_64-linux-$zig_version
  again curl -LsSf --max-time 120 -o ~/"$name.tar.xz" "https://ziglang.org/download/$zig_version/$name.tar.xz" || return
  if ! sha256sum -c <<<"$zig_sum  $HOME/$name.tar.xz"; then
    echo "the checksum of Zig $zig_version is wrong"
    return 1
  fi
  tar xJf ~/"$name.tar.xz" -C ~ && ln -sf ~/"$name/zig" ~/.cargo/bin/zig && ~/.cargo/bin/zig env
}

install_zig & zig=$!
again apt 90 update
again apt 240 install -y --no-install-recommends clang mold pkg-config cmake jq socat sqlite3 rsync \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
  fonts-dejavu-core fonts-noto-cjk fonts-noto-color-emoji fonts-noto-mono bubblewrap mesa-vulkan-drivers
sudo sysctl -q kernel.apparmor_restrict_unprivileged_userns=0
again timeout 180 rustup toolchain install "$RUST" --profile minimal --component clippy,rustfmt --no-self-update
rustup default "$RUST"
again nextest
wait "$zig"
