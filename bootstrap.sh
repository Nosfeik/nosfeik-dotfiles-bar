#!/usr/bin/env bash
# One-line setup (Kali installed without a desktop, or Arch):
#
#   curl -fsSL https://raw.githubusercontent.com/Nosfeik/nosfeik-dotfiles-bar/main/bootstrap.sh | bash -s -- --vm
#
# Installs git if needed, clones (or updates) this repo in ~/nosfeik-dotfiles-bar and
# runs install.sh with the same options (--vm | --laptop, --kali | --arch,
# --no-ly, --no-packages, --dry-run). Without a profile flag install.sh asks.
#
# Run it as your normal user (the one created by the installer).

set -euo pipefail

REPO_URL="https://github.com/Nosfeik/nosfeik-dotfiles-bar"
DEST="${DOTFILES_DIR:-$HOME/nosfeik-dotfiles-bar}"

if [ "$(id -u)" -eq 0 ]; then
    echo "Run this as your normal user, not root (sudo is used when needed)." >&2
    exit 1
fi
if ! command -v sudo >/dev/null; then
    echo "sudo is required (add your user to the sudo/wheel group)." >&2
    exit 1
fi
if ! command -v git >/dev/null; then
    echo "==> Installing git"
    if command -v pacman >/dev/null; then
        sudo pacman -S --needed --noconfirm git
    else
        sudo apt-get update
        sudo DEBIAN_FRONTEND=noninteractive apt-get install -y git ca-certificates
    fi
fi
if [ -d "$DEST/.git" ]; then
    echo "==> Updating $DEST"
    git -C "$DEST" pull --ff-only
else
    echo "==> Cloning $REPO_URL into $DEST"
    git clone "$REPO_URL" "$DEST"
fi

# With `curl | bash` stdin is the script itself: give install.sh the terminal.
# `[ -r /dev/tty ]` is true even without a controlling terminal (nohup, cron,
# ssh without -t), so actually try to open it.
if { : </dev/tty; } 2>/dev/null; then
    exec "$DEST/install.sh" "$@" </dev/tty
else
    exec "$DEST/install.sh" "$@"
fi
