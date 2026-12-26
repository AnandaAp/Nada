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

3. **Optional Authentication, TLS (`rustls`), CORS & HSTS (`~/.config/nada.env`)**:
   - **`NADA_AUTH_TOKEN`**: recommended whenever binding to a non-loopback address.
   - **`NADA_TLS_CERT` & `NADA_TLS_KEY`**: optional PEM pair to enable native inbound HTTPS (TLS 1.2/1.3 via `rustls` + `ring`, no OpenSSL). Works with any ACME certificate, `mkcert`, or VPN/overlay certificate. Both must be set together; leaving both empty runs plain HTTP (for local loopback or when TLS is terminated by a reverse proxy / encrypted tunnel).
   - **`NADA_HSTS`** *(default OFF)*: set `1` / `true` only when TLS is enabled and you want browsers to remember HTTPS (`max-age=31536000`).
   - **`NADA_CORS_ORIGIN`** *(default same-origin)*: optional comma-separated origins (or `*` for explicit opt-in).
   ```bash
   mkdir -p ~/.config
   cat << 'EOF' > ~/.config/nada.env
   NADA_AUTH_TOKEN=replace-with-a-strong-secret-token
   # Optional native inbound TLS (rustls):
   # NADA_TLS_CERT=/path/to/cert.pem
   # NADA_TLS_KEY=/path/to/key.pem
   # NADA_HSTS=0
   # Optional CORS (default is same-origin):
   # NADA_CORS_ORIGIN=https://your-client.example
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
   # Or when NADA_TLS_CERT / NADA_TLS_KEY are set:
   # curl -s https://your-host.example:8787/health
   ```

6. **Connect Windows Desktop (`nada.exe`) to Termux Server (Optional Thin-Client Mode)**:
   Set `NADA_SERVER_URL=https://your-host.example` (and `NADA_AUTH_TOKEN=...` if enabled) before launching `nada.exe`.
