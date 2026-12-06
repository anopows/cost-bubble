#!/usr/bin/env bash
# Run as root on a fresh, disposable Ubuntu 24.04 VM.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
TEST_USER="${TEST_USER:-tester}"

apt-get update
apt-get install -y --no-install-recommends \
  build-essential ca-certificates curl git pkg-config libssl-dev libdbus-1-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev \
  patchelf libxdo-dev xvfb xauth xdotool x11-utils wmctrl openbox xcompmgr python3-pil dbus-x11 \
  at-spi2-core python3-dbus python3-pyatspi gir1.2-gtk-3.0 weston xdg-utils desktop-file-utils

if ! id "$TEST_USER" >/dev/null 2>&1; then
  useradd -m -s /bin/bash "$TEST_USER"
fi

if ! command -v node >/dev/null || (( $(node -p 'process.versions.node.split(".")[0]') < 22 )); then
  curl -fsSL https://deb.nodesource.com/setup_22.x | bash -
  apt-get install -y nodejs
fi
runuser -l "$TEST_USER" -c 'if ! test -x "$HOME/.cargo/bin/cargo"; then curl --proto "=https" --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal; fi'

# Install a remote desktop only when requested. Bind it to loopback for SSH forwarding.
if [[ "${WITH_RDP:-0}" == 1 ]]; then
  apt-get install -y xfce4 xrdp xorgxrdp
  sed -i '/^\[Globals\]/,/^\[/{s/^port=3389$/port=tcp:\/\/127.0.0.1:3389/;}' /etc/xrdp/xrdp.ini
  runuser -l "$TEST_USER" -c 'printf "%s\n" "export GNOME_ACCESSIBILITY=1" "exec startxfce4" > ~/.xsession'
  adduser xrdp ssl-cert
  systemctl enable xrdp
  systemctl restart xrdp
fi

# Optional official client for live desktop checks.
if [[ "${WITH_CLAUDE:-0}" == 1 ]]; then
  curl -fsSLo /usr/share/keyrings/claude-desktop-archive-keyring.asc https://downloads.claude.ai/claude-desktop/key.asc
  echo "deb [signed-by=/usr/share/keyrings/claude-desktop-archive-keyring.asc] https://downloads.claude.ai/claude-desktop/apt/stable stable main" > /etc/apt/sources.list.d/claude-desktop.list
  apt-get update
  apt-get install -y claude-desktop
fi
