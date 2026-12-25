#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update -qq
sudo apt-get install -y -qq --no-install-recommends clang mold pkg-config cmake jq socat sqlite3 rsync \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev \
  fonts-dejavu-core fonts-noto-cjk fonts-noto-color-emoji fonts-noto-mono >/dev/null
rustup toolchain install "$RUST" --profile minimal --component clippy,rustfmt --no-self-update
rustup default "$RUST"
curl -LsSf --retry 3 https://get.nexte.st/0.9.154/linux | tar zxf - -C ~/.cargo/bin
