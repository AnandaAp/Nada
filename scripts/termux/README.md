# Deploying Nada (`nada-server` + `nada-web`) on Termux Android

1. **Build `nada-server` on Termux**:
   ```bash
   bash scripts/termux/install-and-build.sh
   ```

2. **Place the Rust WASM Web-UI (`nada-web-dist`)**:
   Download the `nada-web-dist` artifact from GitHub Actions CI (`ci.yml`) and extract its contents (`index.html`, `*.wasm`, `*.js`, `*.css`) into:
   ```text
   ~/.local/share/nada/web/
   ```

3. **Optional Authentication (`~/.config/nada.env`)**:
   If exposing Nada to the public internet (Caddy / Cloudflare Tunnel), set a Bearer token:
   ```bash
   mkdir -p ~/.config
   cat << 'EOF' > ~/.config/nada.env
   NADA_AUTH_TOKEN=replace-with-a-strong-secret-token
   EOF
   chmod 600 ~/.config/nada.env
   ```

4. **Enable Termux:Boot Auto-Start**:
   ```bash
   mkdir -p ~/.termux/boot
   cp scripts/termux/start-nada-server.sh ~/.termux/boot/start-nada.sh
   chmod +x ~/.termux/boot/start-nada.sh
   ~/.termux/boot/start-nada.sh
   ```

5. **Verify Health**:
   ```bash
   curl -s http://127.0.0.1:8787/health
   ```

6. **Connect Windows Desktop (`nada.exe`) to Termux Server (Optional Thin-Client Mode)**:
   Set `NADA_SERVER_URL=https://your-nada-domain` (and `NADA_AUTH_TOKEN=...` if enabled) before launching `nada.exe`.
