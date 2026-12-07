#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

REPO_DIR="${NADA_REPO_DIR:-$HOME/Nada}"
BRANCH="${NADA_BRANCH:-feat/web-ui-wasm-workspace}"
INSTALL_BIN="$HOME/.local/bin/nada-server"
WEB_DIR="$HOME/.local/share/nada/web"

echo "[nada-termux] Installing build dependencies..."
pkg update -y
pkg install -y rust clang make git

if [ ! -d "$REPO_DIR/.git" ]; then
  echo "[nada-termux] Cloning Nada repository..."
  git clone --branch "$BRANCH" https://github.com/AnandaAp/Nada.git "$REPO_DIR"
else
  echo "[nada-termux] Updating Nada repository ($BRANCH)..."
  git -C "$REPO_DIR" fetch origin "$BRANCH"
  git -C "$REPO_DIR" checkout "$BRANCH"
  git -C "$REPO_DIR" pull --ff-only origin "$BRANCH"
fi

echo "[nada-termux] Building nada-server (release)..."
cd "$REPO_DIR"
cargo build --release -p nada-server

mkdir -p "$HOME/.local/bin" "$WEB_DIR" "$HOME/.cache/nada"
cp -f "$REPO_DIR/target/release/nada-server" "$INSTALL_BIN"
chmod +x "$INSTALL_BIN"

echo "[nada-termux] Installed binary -> $INSTALL_BIN"
echo "[nada-termux] Next step: extract GitHub Actions artifact 'nada-web-dist' into $WEB_DIR"
echo "[nada-termux] Then copy scripts/termux/start-nada-server.sh to ~/.termux/boot/start-nada.sh"
