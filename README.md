# Nada

> **Pemutar musik & video YouTube desktop ultra-ringan untuk Windows**  
> Dibangun native dengan Rust, egui/eframe, dan mesin YouTube di belakang WebView2/QuickJS.

[English](#english) • [Bahasa Indonesia](#bahasa-indonesia)

<a name="english"></a>

## English

### Overview

Nada is an ad-free YouTube Music and video desktop player for Windows. The application now runs as a native Rust/egui interface rather than a Tauri/WebView frontend.

The codebase includes:

- A four-crate Cargo workspace: native desktop (`src-tauri`, crate `nada`), shared domain (`crates/nada-core`), backend/server (`crates/nada-server`), and a Rust WASM web UI (`crates/nada-web`)
- Zero-sidecar distribution: no Node.js, Deno, `yt-dlp`, or `ffmpeg` binaries are bundled; the native stack is `eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` with a Windows `wry` WebView2 host, and `rustypipe`
- Native egui interface with `eframe`
- Rust-based YouTube Music backend via `rustypipe`
- Local HTTP stream proxy with range support, temporary disk caching, and an LRU cap of 10 active downloads
- Search across **Tracks, Videos, Albums, and Artists** (`Lagu | Video | Album | Artis`), plus community playlists, new releases, Indonesian charts, and global charts
- Dedicated **Album** and **Artist** detail pages (clickable artist links, popular tracks, discography carousels, similar artists, and contextual navigation history)
- Infinite radio continuation (Autoplay queue that refetches radio when exhausted)
- Audio/video modes, quality selector (Auto, 1080p, 720p, 480p, 360p), shuffle, repeat, queue drawer, and volume controls
- Inline video stage, separate Picture-in-Picture viewport, and 2-row Liquid Glass fullscreen HUD with inline quality switching and diagonal skeleton/buffering shimmer
- Unified **iLaras v2.0 + Glisse Liquid Glass** design system ([`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md)) with the **Nada 2.0 pure-Rust vector icon pack** (`src-tauri/src/icons.rs`), expandable desktop layout (`430×640` mini-player ↔ `1160×740` desktop), and shared-component hero transitions
- **Nada 2.0 local-first suite (`v0.4.0-alpha04`)**: no-login Onboarding, dedicated Search with recent history and quick-action `+ Antrean` / `+ Playlist` buttons (Expanded & Compact), Local Profile & stats with atomic JSON export/import, synced Lyrics via LRCLIB (click-to-seek, auto-scroll, font sizing, copy), Local Library (`Lagu Disukai` & CRUD playlists with 2-column alignment), dedicated `Antrean` screen (`ActiveView::Queue`) with **animated drag-and-drop track reordering** (in both the dedicated view and queue drawer), Settings 2.0 (4 symmetrical full-width groups, `glisse_toggle_switch`, **live 5-band peaking biquad Equalizer DSP** `60 Hz – 14 kHz` with 7 presets wired directly into `rodio`, GitHub Releases updater), **real per-track Offline Downloads** (`.opus` / `.m4a` via `reqwest` with `local://` offline playback priority), maximized Expand mode with full-window ambient blurred video backdrop & pure rounded corners, fluid full-width search topbar with **WCAG AA active tab/pill contrast** (`#111110` on `#d97706`), **Stitch floating glass right-click context menus** (`36×36` cover header, `IconKind` rows, `Tambahkan ke playlist ›`, `Unduh luring`) across Beranda/Cari/Antrean/Queue drawer, and 5-button fullscreen video HUD (incl. Shuffle & Repeat)
- Native Windows system tray with close-to-tray behavior and a rememberable close prompt
- Run at startup toggle stored in `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run`
- Single-instance wake-up listener
- DPI-aware, fixed-width 430 px window
- Thin-client mode: connect the desktop UI to a standalone `nada-server` via `NADA_SERVER_URL`
- Signed NSIS installer, portable ZIP package, and WinGet manifests

### Current architecture

```text
+-----------------------------------+    +-----------------------------------+
| Windows Desktop UI (src-tauri)    |    | Rust WASM Web-UI (crates/nada-web)|
| Native egui/eframe + MediaEngine  |    | Leptos 0.7 CSR + HTML5 Video/Audio|
+-----------------+-----------------+    +-----------------+-----------------+
                  |                                        | HTTP/JSON + /s/{token}
                  v                                        v
+----------------------------------------------------------------------------+
| Nada Backend & Stream Proxy (crates/nada-server + crates/nada-core)        |
| Axum API (/api/*, /s/{token}, /api/cover) | StreamProxy | BgEngine         |
| RustyPipe (github.com/AnandaAp/rustypipe) | QuickJS / WebView2 / POT       |
+----------------------------------------------------------------------------+
```

`src-tauri/` keeps its historical directory name but contains no Tauri dependency; it is a plain `eframe`/`egui` crate. By default the desktop app runs `nada-server` in-process; setting `NADA_SERVER_URL` (with an optional `NADA_AUTH_TOKEN`) turns it into a thin HTTP client of a standalone server instead.

The proxy accepts standard HTTP range requests and serves cached media in chunks. It supports resumable downloads, reconnect recovery, temporary cache eviction, and media types for audio/video playback.

### Main features

- **4-tab unified search** (`Lagu | Video | Album | Artis`) with an animated sliding pill that morphs into a contextual **Back** button (`← Kembali ke Beranda / Pencarian / Album / Artis`) on detail screens, plus auto-collapsing floating top bar on scroll
- **Home sections**: Indonesian hits, global top content, new album/single releases, and community playlists
- **Rich Album & Artist views**:
  - **Album view**: cover artwork, clickable artist link, release type/year/track count, `Putar Semua` CTA, and full tracklist
  - **Artist view**: shared-component flying avatar hero transition (`340ms`), subscriber count, bio, `Putar Populer` CTA, Popular Tracks, Album & Single carousel, and Similar Artists carousel
- **Collection and playlist loading** with instant back-stack restoration (`nav_history`)
- **Continuous Autoplay radio queue** based on the current track, refetched when exhausted
- **Queue-preserving shuffle** and **Repeat modes** (off, all, one)
- **Video stage with adaptive quality selector**: Auto (bandwidth-based, up to 1080p), 1080p, 720p, 480p, 360p, ambient video blur backdrop (with background click lock), and diagonal **skeleton/buffering shimmer** that preserves the last frame during mid-playback buffering
- **Centered Picture-in-Picture (PiP) viewport**: floating obsidian pill (`[Fullscreen] · [Play/Pause] · [Close]`), single-click play/pause, double-click fullscreen
- **Fullscreen 2-row Liquid Glass HUD**: full-width scrubber, track title/artist, centered `Prev · Play/Pause · Next`, mute + volume slider, **inline video quality selector**, PiP, Exit Fullscreen (`Esc` / `F` / double-click, `M` to mute, `2.6s` idle auto-hide)
- **Sliding Queue drawer** with animated Autoplay toggle switch and suggestions (play now, play next, add to queue)
- Native Windows tray menu:
  - Open Nada
  - Play / Pause
  - Run at startup
  - Run in system tray (close-to-tray toggle)
  - Quit
- Keyboard controls in the main window:
  - `Space`: play/pause
  - `ArrowRight`: seek +5 seconds
  - `ArrowLeft`: seek -5 seconds
  - `R`: cycle repeat mode
  - `S`: toggle shuffle
- Close prompt offering minimize-to-tray, quit, or cancel, with an optional "don't ask again" preference
- Persistent background audio when minimizing to tray
- Single-instance window restoration
- Run-at-startup support through the Windows registry

### Media and proxy behavior

Nada resolves playable streams through a client ladder: on non-Windows hosts it tries the `VISIONOS` client first, then `WebRemix`, `Mweb`, and finally `Ios`; on Windows it starts at `WebRemix`. BotGuard/Proof-of-Origin tokens come from the in-process JS engine. Resolved media is registered with the local stream proxy, so the native media engine consumes stable, tokenized localhost URLs (`http://127.0.0.1:{port}/s/{token}`).

The proxy implementation includes:

- HTTP `Range` and `206 Partial Content` handling
- Temporary cache files in the Nada application data directory (`NADA_STORAGE_DIR` / `NADA_CACHE_DIR` can override the location)
- Reconnection and transient transport retry
- One retry without the `pot=` query parameter after an upstream `403`
- LRU cleanup for downloaded session metadata/files (at most 10 active downloads)
- Handling for premature EOF and upstream HTTP errors
- Content-Type validation
- ALR redirect handling and loop protection

### Prerequisites

- Windows 10 or Windows 11, 64-bit
- Microsoft Edge WebView2 Runtime (recommended; used as the primary BotGuard JS host on Windows, with a bundled QuickJS fallback)
- Rust stable toolchain
- Git

```powershell
rustup default stable
```

### Run from source

The desktop app has no Node.js/npm build step. Build and run it directly from the workspace root (the `src-tauri/Cargo.toml` manifest is a workspace member). These commands are for local development only; they are not the verification path (see [Tests and verification](#tests-and-verification)):

```powershell
git clone https://github.com/AnandaAp/Nada.git
cd Nada
cargo run --manifest-path src-tauri/Cargo.toml
```

For a release build:

```powershell
cargo build --release --manifest-path src-tauri/Cargo.toml
```

The native executable is emitted into the workspace `target` directory:

```text
target/release/nada.exe
```

### Tests and verification

CI runs the workspace test suite:

```powershell
cargo test -p nada-core -p nada-server -p nada
```

The test suite currently covers shared domain/queue logic, UI formatting, proxy range handling, HTTP mock behavior, cache lifecycle, callback transport, and RustyPipe security helpers.

**Verification policy:** code changes are accepted only when the GitHub Actions run for the exact commit is green. Local `cargo` output is not acceptance evidence. Markdown-only changes are exempt from CI verification.

- Do **not** run local `cargo build` / `test` / `check` / `run` on the development computer for verification.
- All three CI jobs must pass with `0 failed`: `Test & Verify (Windows Desktop + Server)`, `Test & Verify (Linux/Termux Server)`, and `Build & Verify (Rust WASM Web-UI)`.
- Inspect the run for a commit with `gh run list --commit <sha>` (or `gh run list --workflow=ci.yml`), then `gh run view <run-id>`.
- Markdown-only changes (e.g. `README.md`, `AGENT.md`, `docs/**`) do not need a GitHub Actions run. `.github/workflows/ci.yml` deliberately uses `paths-ignore` for `**.md` and `docs/**`, so CI is intentionally not triggered for them.
- Keep the working tree free of a local `target/` build cache.

### CI and releases

The repository uses GitHub Actions for continuous integration and Windows releases.

- `.github/workflows/ci.yml` runs 3 jobs:
  - `Test & Verify (Windows Desktop + Server)`: `cargo test -p nada-core -p nada-server -p nada` and `cargo check --release -p nada -p nada-server`
  - `Test & Verify (Linux/Termux Server)`: `cargo test -p nada-core -p nada-server` and `cargo check --release -p nada-server`
  - `Build & Verify (Rust WASM Web-UI)`: `cargo check` for `wasm32-unknown-unknown` and `trunk build --release`, uploading `nada-web-dist`
- `.github/workflows/release.yml` gates on `ci.yml`, then builds, signs, packages, checksums, and publishes assets
- Tagging `vX.Y.Z` or manually dispatching the release workflow publishes a GitHub Release

Release assets may include:

- Signed NSIS installer
- Signed standalone portable ZIP
- WinGet manifest ZIP
- WinGet package and locale manifests
- Public certificate
- `SHA256SUMS.txt`

If NSIS is unavailable, the release workflow attempts installation through WinGet and Chocolatey, then falls back to a portable NSIS package.

### Design System & Cross-Platform UI Parity

Nada follows the **iLaras v2.0 + Glisse Liquid Glass** design system, documented in full in [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md):

- **Three-layer token architecture**: exact mapping between Desktop Rust `egui` tokens (`src-tauri/src/ui.rs`) and Web CSS custom properties (`crates/nada-web/style.css`).
- **Component, iconography & motion specs**: 19 vector icons (`IconKind`, zero raw Unicode symbols in buttons), tactile Glisse button variants (`90ms` press scale), floating obsidian glass panels, diagonal video skeleton shimmer, and `180ms–340ms` cubic ease-out / shared-hero choreography.
- **Strict Cross-Platform Parity**: Desktop (`src-tauri`) is the canonical visual reference; `crates/nada-web` and all future platforms are aligned toward 1:1 visual and behavioral parity with zero UI divergence.

### Web-UI (Rust WASM) & Termux Server

Nada also includes a standalone Rust WASM Web-UI (`crates/nada-web`, Leptos CSR) backed by a shared HTTP/stream server (`crates/nada-server`) and shared business logic (`crates/nada-core`). Both the Web-UI and the Windows desktop app (via `NADA_SERVER_URL`) can connect to the same `nada-server` instance.

- Floating video stage stacked cleanly above the bottom player dock, ambient blur backdrop with background click lock, centered buffering spinner, DASH audio-video buffering sync, and browser-native Picture-in-Picture/fullscreen
- Sanitized error banner with retry/dismiss controls and Media Session / keyboard shortcuts (`Space`, `ArrowLeft`/`ArrowRight`, `M`, `F`, `R`, `S`)
- Step-by-step Termux Android deployment & Termux:Boot setup: [`scripts/termux/README.md`](scripts/termux/README.md)
- Quick install on Termux:
  ```bash
  bash <(curl -fsSL https://raw.githubusercontent.com/AnandaAp/Nada/main/scripts/termux/install-and-build.sh)
  ```
- Download the prebuilt `nada-web-dist` WASM bundle from GitHub Actions (`CI`) and extract it to `~/.local/share/nada/web/`

Build the web UI locally for development (requires the `wasm32-unknown-unknown` target and Trunk); this is not the verification path:

```bash
rustup target add wasm32-unknown-unknown
cargo check -p nada-core -p nada-web --target wasm32-unknown-unknown --release
cd crates/nada-web
trunk build --release
```

The bundle is emitted to `crates/nada-web/dist/`.

### Standalone server (`nada-server`)

`crates/nada-server` also runs on its own (Windows, Linux, or Termux):

```bash
cargo run -p nada-server
# or
cargo build --release -p nada-server
```

Configuration is environment-based:

- `NADA_BIND` — listen address (default `127.0.0.1:8787`)
- `NADA_AUTH_TOKEN` — optional Bearer token required for `/api/*`
- `NADA_WORKERS` — Tokio worker threads (default `2`, clamped to `1..=16`)
- `NADA_STORAGE_DIR` — persistent data directory
- `NADA_CACHE_DIR` — stream cache directory
- `NADA_WEB_DIR` — static web UI directory (served with an `index.html` fallback)
- `NADA_POT_PROVIDER_URL` — external POT provider; on non-Windows hosts it defaults to `http://127.0.0.1:4416`

HTTP surface: `GET /health`, `GET /api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, `/api/radio`, `/api/cover`, plus `GET /s/{token}` for the tokenized stream proxy.

### Version

The current Rust package version is `0.3.0`.

### License

MIT License.

---

<a name="bahasa-indonesia"></a>

## Bahasa Indonesia

### Ikhtisar

Nada adalah pemutar musik dan video YouTube yang ringan, bebas iklan, dan dirancang khusus untuk Windows. Versi implementasi saat ini sepenuhnya berbasis Rust dengan antarmuka native egui/eframe, bukan frontend Tauri/HTML.

### Implementasi terbaru

Implementasi codebase saat ini mencakup:

- Workspace Cargo dengan empat crate: desktop native (`src-tauri`, crate `nada`), domain bersama (`crates/nada-core`), backend/server (`crates/nada-server`), dan Web-UI Rust WASM (`crates/nada-web`)
- Distribusi tanpa sidecar: tidak ada biner Node.js, Deno, `yt-dlp`, maupun `ffmpeg`; stack native memakai `eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` dengan host WebView2 `wry` di Windows, dan `rustypipe`
- Antarmuka native egui/eframe
- Backend Rust dengan RustyPipe
- Pencarian **Lagu, Video, Album, dan Artis** (`Lagu | Video | Album | Artis`) dengan kapsul tab beranimasi yang berubah menjadi tombol **Kembali** kontekstual di layar detail, serta top bar mengambang yang otomatis *collapse/expand* saat scroll
- Halaman detail **Album** dan **Artis** lengkap (tautan nama artis interaktif, transisi *shared-component hero* `340ms` ke profil artis, lagu populer, diskografi album/single, artis serupa, dan riwayat navigasi)
- Beranda, rilis baru, chart Indonesia & global, komunitas, album, dan playlist
- Pemutaran radio lanjutan (antrean Autoplay yang mengambil radio baru saat habis)
- Queue drawer *slide-in*, shuffle, repeat, volume, dan seek
- Mode video, pemilih kualitas adaptif (Auto, 1080p, 720p, 480p, 360p), *skeleton & buffering shimmer* diagonal, video stage inline, jendela Picture-in-Picture dengan kontrol simetris, dan HUD fullscreen Liquid Glass 2-baris (dilengkapi pemilih kualitas video)
- Sistem desain lintas platform **iLaras v2.0 + Glisse Liquid Glass** ([`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md)) untuk keselarasan penuh antara Desktop dan Web-UI
- Tray Windows native, perilaku close-to-tray, dan dialog tutup yang bisa diingat
- Toggle jalankan saat startup di `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run`
- Single-instance dengan wake-up TCP lokal
- Proxy streaming HTTP localhost dengan cache, range request, dan batas LRU 10 unduhan aktif
- Mode thin client: sambungkan UI desktop ke `nada-server` standalone lewat `NADA_SERVER_URL`
- Installer NSIS, paket portabel ZIP, dan manifest WinGet

### Arsitektur

```text
+-----------------------------------+    +-----------------------------------+
| UI Desktop Windows (src-tauri)    |    | Web-UI Rust WASM (crates/nada-web)|
| egui/eframe + MediaEngine         |    | Leptos 0.7 CSR + HTML5 Video/Audio|
+-----------------+-----------------+    +-----------------+-----------------+
                  |                                        | HTTP/JSON + /s/{token}
                  v                                        v
+----------------------------------------------------------------------------+
| Backend & Proksi Stream (crates/nada-server + crates/nada-core)            |
| Axum API (/api/*, /s/{token}, /api/cover) | StreamProxy | BgEngine         |
| RustyPipe (github.com/AnandaAp/rustypipe) | QuickJS / WebView2 / POT       |
+----------------------------------------------------------------------------+
```

Direktori `src-tauri/` mempertahankan nama historisnya tetapi tidak lagi berisi dependensi Tauri; isinya crate `eframe`/`egui` biasa. Secara default aplikasi desktop menjalankan `nada-server` in-process; jika `NADA_SERVER_URL` diatur (dengan `NADA_AUTH_TOKEN` opsional), aplikasi berperan sebagai thin client HTTP ke server standalone.

Beranda memakai beberapa shelf: Lagu HITS Indonesia, chart internasional, rilisan baru, dan playlist komunitas. Hasil pencarian dapat dibuka sebagai track maupun koleksi playlist/album.

Stream diselesaikan lewat rangkaian klien: di host non-Windows dicoba `VISIONOS` lebih dulu, lalu `WebRemix`, `Mweb`, dan `Ios`; di Windows dimulai dari `WebRemix`. Token BotGuard/Proof-of-Origin berasal dari mesin JS in-process. Media yang sudah di-resolve didaftarkan ke proxy lokal bertoken (`http://127.0.0.1:{port}/s/{token}`), dan proxy menangani `Range`/`206`, retry transien, satu retry tanpa parameter `pot=` setelah `403`, cache disk sementara dengan LRU maksimal 10 unduhan aktif, serta validasi Content-Type.

### Fitur utama

- **Pencarian 4-tab** (`Lagu | Video | Album | Artis`) dengan *sliding pill* beranimasi yang otomatis berubah menjadi tombol **`← Kembali ke Beranda / Pencarian / Album / Artis`** pada halaman detail
- **Halaman detail Album & Artis**: cover/avatar, jumlah subscriber, bio singkat, tombol ikon vektor `Putar Semua` & `Putar Populer`, daftar Lagu Populer, carousel Album & Single, carousel Artis Serupa, serta animasi transisi *shared-component* saat membuka profil Artis
- **Antrean radio Autoplay berkelanjutan** yang mengambil radio baru saat antrean habis
- **Shuffle** yang menjaga lagu sedang diputar di posisi awal & **Repeat** Mati/Semua/Satu
- **Mode audio dan video** dengan pemilih kualitas: Auto (berbasis bandwidth, hingga 1080p), 1080p, 720p, 480p, 360p, serta efek **skeleton & buffering shimmer** diagonal tanpa kedipan hitam
- **PiP terpisah** dengan pill kontrol simetris (Play/Pause tepat di tengah, layar penuh, tutup)
- **Fullscreen HUD Liquid Glass 2-baris** (scrubber penuh, info lagu, transport tengah, volume/mute `M`, pemilih kualitas video, PiP, keluar dengan `Esc` / `F` / double-click, *auto-hide* `2.6s`)
- **Queue drawer** dengan animasi *slide-in*, switch Autoplay, dan saran lagu (putar sekarang, putar berikutnya, tambah ke antrean)
- Slider volume dan seek
- Shortcut keyboard di jendela utama:
  - `Spasi`, `Panah Kanan`, `Panah Kiri`
  - `R` untuk repeat
  - `S` untuk shuffle
- Dialog tutup dengan pilihan minimize ke tray, keluar, atau batal, plus preferensi "jangan tanya lagi"
- Tutup jendela ke tray tetap memutar audio di latar belakang
- Jalankan Nada saat Windows dimulai

### Kompilasi

Aplikasi desktop tidak memerlukan tahap build Node/npm. Jalankan langsung dari root workspace (`src-tauri/Cargo.toml` adalah anggota workspace). Perintah ini hanya untuk pengembangan lokal; bukan jalur verifikasi (lihat [Pengujian dan verifikasi](#pengujian-dan-verifikasi)):

```powershell
git clone https://github.com/AnandaAp/Nada.git
cd Nada
cargo run --manifest-path src-tauri/Cargo.toml
```

Build release:

```powershell
cargo build --release --manifest-path src-tauri/Cargo.toml
```

Eksekusi output berada di direktori `target` workspace:

```text
target/release/nada.exe
```

### Pengujian dan verifikasi

CI menjalankan seluruh test workspace:

```powershell
cargo test -p nada-core -p nada-server -p nada
```

Cakupan test mencakup logika domain/antrean bersama, format UI, penanganan range proksi, perilaku mock HTTP, siklus cache, transport callback, dan helper keamanan RustyPipe.

**Kebijakan verifikasi:** perubahan kode hanya diterima jika run GitHub Actions untuk commit yang tepat berstatus hijau. Output `cargo` lokal bukan bukti penerimaan. Perubahan khusus markdown dikecualikan dari verifikasi CI.

- **Jangan** menjalankan `cargo build` / `test` / `check` / `run` secara lokal di komputer pengembangan untuk verifikasi.
- Ketiga job CI wajib lulus dengan `0 failed`: `Test & Verify (Windows Desktop + Server)`, `Test & Verify (Linux/Termux Server)`, dan `Build & Verify (Rust WASM Web-UI)`.
- Periksa run untuk sebuah commit dengan `gh run list --commit <sha>` (atau `gh run list --workflow=ci.yml`), lalu `gh run view <run-id>`.
- Perubahan khusus markdown (mis. `README.md`, `AGENT.md`, `docs/**`) tidak memerlukan run GitHub Actions. `.github/workflows/ci.yml` sengaja memakai `paths-ignore` untuk `**.md` dan `docs/**`, sehingga CI memang tidak dipicu untuk perubahan tersebut.
- Jaga working tree bebas dari cache build `target/` lokal.

### Rilis

Workflow rilis menghasilkan:

- Installer NSIS `.exe`
- Paket portabel `.zip`
- Manifest WinGet `.zip`
- Sertifikat publik
- `SHA256SUMS.txt`

Release dapat dibuat lewat tag `vX.Y.Z` atau GitHub Actions workflow dispatch.

### Sistem Desain & Keselarasan Lintas Platform

Nada menggunakan sistem desain **iLaras v2.0 + Glisse Liquid Glass** yang didokumentasikan secara lengkap di [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md):

- **Arsitektur token 3-lapis**: pemetaan langsung antara konstanta Rust `egui` di Desktop (`src-tauri/src/ui.rs`) dan CSS Custom Properties di Web-UI (`crates/nada-web/style.css`).
- **Spesifikasi komponen, ikon vektor & koreografi gerak**: 19 ikon vektor (`IconKind`, tanpa karakter Unicode mentah di dalam tombol), varian tombol Glisse dengan efek tekan `90ms`, panel kaca mengambang, *skeleton shimmer* video, serta transisi *shared-component* Artis (`340ms`).
- **Mandat Paritas Lintas Platform**: UI Desktop (`src-tauri`) menjadi acuan visual tunggal sehingga `crates/nada-web` dan platform masa depan selaras penuh tanpa perbedaan UI.

### Web-UI (Rust WASM) & Server Termux

Nada juga menyediakan Web-UI Rust WASM standalone (`crates/nada-web`, Leptos CSR) yang dilayani oleh backend bersama (`crates/nada-server`) dengan business logic tunggal (`crates/nada-core`). Baik Web-UI maupun aplikasi desktop Windows (lewat `NADA_SERVER_URL`) bisa terhubung ke satu instance `nada-server` yang sama.

- Video stage mengambang sejajar di atas player dock, ambient blur backdrop yang mengunci klik item di belakangnya, spinner buffering di tengah video, sinkronisasi buffering audio-video DASH, serta Picture-in-Picture/fullscreen bawaan browser
- Banner error yang sudah disanitasi (tanpa HTML mentah) + kontrol Muat ulang, Media Session API, dan pintasan keyboard
- Panduan lengkap deploy di Termux Android & Termux:Boot: [`scripts/termux/README.md`](scripts/termux/README.md)
- Instalasi cepat di Termux:
  ```bash
  bash <(curl -fsSL https://raw.githubusercontent.com/AnandaAp/Nada/main/scripts/termux/install-and-build.sh)
  ```
- Unduh artifact `nada-web-dist` dari GitHub Actions (`CI`) lalu ekstrak ke `~/.local/share/nada/web/`

Build Web-UI secara lokal untuk pengembangan (memerlukan target `wasm32-unknown-unknown` dan Trunk); ini bukan jalur verifikasi:

```bash
rustup target add wasm32-unknown-unknown
cargo check -p nada-core -p nada-web --target wasm32-unknown-unknown --release
cd crates/nada-web
trunk build --release
```

Bundle dihasilkan di `crates/nada-web/dist/`.

### Server standalone (`nada-server`)

`crates/nada-server` juga dapat berjalan sendiri (Windows, Linux, atau Termux):

```bash
cargo run -p nada-server
# atau
cargo build --release -p nada-server
```

Konfigurasi melalui environment variable:

- `NADA_BIND` — alamat listen (default `127.0.0.1:8787`)
- `NADA_AUTH_TOKEN` — token Bearer opsional untuk `/api/*`
- `NADA_WORKERS` — jumlah worker thread Tokio (default `2`, dibatasi `1..=16`)
- `NADA_STORAGE_DIR` — direktori data persisten
- `NADA_CACHE_DIR` — direktori cache stream
- `NADA_WEB_DIR` — direktori Web-UI statis (disajikan dengan fallback `index.html`)
- `NADA_POT_PROVIDER_URL` — penyedia POT eksternal; di host non-Windows default-nya `http://127.0.0.1:4416`

Permukaan HTTP: `GET /health`, `GET /api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, `/api/radio`, `/api/cover`, serta `GET /s/{token}` untuk proxy stream bertoken.

### Lisensi

MIT License.