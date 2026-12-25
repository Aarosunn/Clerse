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

again apt 90 update
again apt 240 install -y --no-install-recommends clang mold pkg-config cmake jq socat sqlite3 rsync \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
  fonts-dejavu-core fonts-noto-cjk fonts-noto-color-emoji fonts-noto-mono
if [ "${1:-}" = gpui ]; then
  again apt 240 install -y --no-install-recommends bubblewrap mesa-vulkan-drivers
  sudo sysctl -q kernel.apparmor_restrict_unprivileged_userns=0
fi
again timeout 180 rustup toolchain install "$RUST" --profile minimal --component clippy,rustfmt --no-self-update
rustup default "$RUST"
again nextest
