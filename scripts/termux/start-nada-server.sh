#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

# Copy or symlink this script to ~/.termux/boot/start-nada.sh for Termux:Boot auto-start.
if command -v termux-wake-lock >/dev/null 2>&1; then
  termux-wake-lock || true
fi

export NADA_BIND="${NADA_BIND:-127.0.0.1:8787}"
export NADA_STORAGE_DIR="${NADA_STORAGE_DIR:-$HOME/.local/share/nada}"
export NADA_CACHE_DIR="${NADA_CACHE_DIR:-$HOME/.cache/nada/stream_cache}"
export NADA_WEB_DIR="${NADA_WEB_DIR:-$HOME/.local/share/nada/web}"
export NADA_WORKERS="${NADA_WORKERS:-2}"

# Optional: load NADA_AUTH_TOKEN / NADA_JNN_KEY from ~/.config/nada.env
if [ -f "$HOME/.config/nada.env" ]; then
  set -a
  # shellcheck disable=SC1091
  source "$HOME/.config/nada.env"
  set +a
fi

LOG_FILE="$HOME/.cache/nada/nada-server.log"
mkdir -p "$(dirname "$LOG_FILE")"

# Avoid duplicate instances on Termux:Boot or manual re-run
if pgrep -f "$HOME/.local/bin/nada-server" >/dev/null 2>&1; then
  exit 0
fi

nohup "$HOME/.local/bin/nada-server" >> "$LOG_FILE" 2>&1 &
