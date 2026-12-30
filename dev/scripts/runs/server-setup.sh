#!/bin/bash
if [ "$(id -u)" != 0 ] || ! grep -q '^ID=ubuntu' /etc/os-release; then
  echo "Sets up a fresh Ubuntu server for Clerse agents; safe to run again. As root, on the server:" >&2
  echo "  scp dev/scripts/runs/server-setup.sh root@<server>: && ssh root@<server> bash server-setup.sh" >&2
  exit 2
fi
export HOME=/root DEBIAN_FRONTEND=noninteractive
cd /root || exit 1
FAILED=()
step() { echo "== $1"; if "$2"; then echo "OK      $1"; else echo "FAILED  $1"; FAILED+=("$1"); fi; }

swap() {
  [ -n "$(swapon --show --noheadings)" ] && return 0
  fallocate -l 8G /swapfile && chmod 600 /swapfile && mkswap /swapfile && swapon /swapfile &&
    echo '/swapfile none swap sw 0 0' >> /etc/fstab
}
packages() {
  apt-get update -q && apt-get upgrade -y -q && apt-get install -y -q \
    build-essential clang mold cmake pkg-config git curl rsync jq socat sqlite3 python3 nodejs npm just tmux htop ufw \
    libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
    libfontconfig-dev libfreetype-dev libssl-dev \
    mesa-vulkan-drivers sway grim wtype wl-clipboard wf-recorder imagemagick tesseract-ocr
}
codex_cli() { npm install -g @openai/codex; }
agent_user() {
  id agent >/dev/null 2>&1 || adduser --disabled-password --gecos "" agent || return 1
  [ -s /root/.ssh/authorized_keys ] || { echo "no SSH key in /root/.ssh/authorized_keys"; return 1; }
  install -d -m 700 -o agent -g agent /home/agent/.ssh &&
    install -m 600 -o agent -g agent /root/.ssh/authorized_keys /home/agent/.ssh/authorized_keys &&
    loginctl enable-linger agent
}
firewall() { ufw allow OpenSSH && ufw --force enable; }
keys_only() {
  [ -s /root/.ssh/authorized_keys ] || { echo "no SSH key yet: password login stays on"; return 1; }
  printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\n' > /etc/ssh/sshd_config.d/00-keys-only.conf
  if sshd -t; then systemctl reload ssh || systemctl restart ssh
  else rm /etc/ssh/sshd_config.d/00-keys-only.conf; return 1; fi
}
as_agent() { su - agent -c 'bash -s'; }
rust() { as_agent <<'E'
set -e -o pipefail
[ -x ~/.cargo/bin/cargo ] || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
curl -LsSf https://get.nexte.st/latest/linux | tar zxf - -C ~/.cargo/bin
cat > ~/.cargo/config.toml <<'C'
[build]
jobs = 8

[target.x86_64-unknown-linux-gnu]
linker = "clang"
rustflags = ["-C", "link-arg=-fuse-ld=mold"]
C
E
}
claude_cli() { as_agent <<< 'set -o pipefail; curl -fsSL https://claude.ai/install.sh | bash'; }
agy_cli()    { as_agent <<< 'set -o pipefail; curl -fsSL https://antigravity.google/cli/install.sh | bash'; }
herdr_cli()  { as_agent <<< 'set -o pipefail; curl -fsSL https://herdr.dev/install.sh | sh'; }
references() { as_agent <<'E'
set -e
mkdir -p ~/ref; cd ~/ref
for r in pingdotgg/t3code stablyai/orca; do
  d=${r#*/}; [ -d "$d" ] && continue
  rm -rf "$d.part"; git clone -q --depth 1 "https://github.com/$r.git" "$d.part"
  mv "$d.part" "$d"; chmod -R a-w "$d"
done
du -sh t3code orca
E
}
browser() {
  npm install -g playwright-core && playwright-core install-deps chromium &&
    as_agent <<< 'playwright-core install chromium
      grep -q PLAYWRIGHT_CORE ~/.profile || echo "export PLAYWRIGHT_CORE=$(npm root -g)/playwright-core" >> ~/.profile'
}
github_key() { as_agent <<'E'
set -e
[ -f ~/.ssh/clerse_deploy ] || ssh-keygen -q -t ed25519 -N "" -C "contabo-clerse deploy key" -f ~/.ssh/clerse_deploy
[ -f ~/.ssh/config ] || printf 'Host github.com\n  IdentityFile ~/.ssh/clerse_deploy\n  IdentitiesOnly yes\n  StrictHostKeyChecking accept-new\n' > ~/.ssh/config
chmod 600 ~/.ssh/config
E
}

step "swap" swap
step "packages" packages
step "codex" codex_cli
step "agent user" agent_user
step "firewall" firewall
step "SSH keys only" keys_only
step "rust" rust
step "claude" claude_cli
step "agy" agy_cli
step "herdr" herdr_cli
step "t3code and orca" references
step "browser for page tests" browser
step "GitHub key" github_key

echo; echo "== Versions"
as_agent <<'E'
. ~/.profile; export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
for c in cargo claude codex agy herdr node just mold; do printf '%-7s ' "$c"; "$c" --version 2>&1 | head -1; done
printf 'nextest '; cargo nextest --version 2>&1 | head -1
E
echo; echo "== Deploy key for GitHub"; cat /home/agent/.ssh/clerse_deploy.pub
echo; if [ ${#FAILED[@]} -eq 0 ]; then echo "ALL DONE"; else echo "FAILED STEPS: ${FAILED[*]}"; fi
