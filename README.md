# Nada

> **Pemutar musik & video YouTube desktop ultra-ringan untuk Windows**  
> Dibangun native dengan Rust, egui/eframe, dan mesin YouTube di belakang WebView2/QuickJS.

[English](#english) • [Bahasa Indonesia](#bahasa-indonesia)

<a name="english"></a>

## English

### Overview

Nada is an ad-free YouTube Music and video desktop player for Windows. The application now runs as a native Rust/egui interface rather than a Tauri/WebView frontend.

The codebase includes:

- Native egui interface with `eframe`
- Rust-based YouTube Music backend via `rustypipe`
- Local HTTP stream proxy with range support and temporary disk caching
- Search for tracks and videos, plus community playlists, albums, releases, Indonesian charts, and global charts
- Infinite radio continuation
- Audio/video modes, shuffle, repeat, queue drawer, and volume controls
- Floating Picture-in-Picture window
- Native Windows system tray
- Run at startup toggle stored in `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run`
- Single-instance wake-up listener
- DPI-aware, fixed-width 430 px window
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

The proxy accepts standard HTTP range requests and serves cached media in chunks. It supports resumable downloads, reconnect recovery, temporary cache eviction, and media types for audio/video playback.

### Main features

- Track and video search
- Home sections: Indonesian hits, global top content, releases, and community playlists
- Collection and playlist loading
- Continuous radio queue based on the current track
- Queue-preserving shuffle
- Repeat modes: off, all, and one
- Video stage with 360p–480p preference and 720p cap
- Floating PiP window with play/pause and close controls
- Native Windows tray menu:
  - Open Nada
  - Play / Pause
  - Run at startup
  - Quit
- Keyboard controls:
  - `Space`: play/pause
  - `ArrowRight`: seek +5 seconds
  - `ArrowLeft`: seek -5 seconds
  - `R`: cycle repeat mode
  - `S`: toggle shuffle
- Persistent background audio after closing the window
- Single-instance window restoration
- Run-at-startup support through the Windows registry

### Media and proxy behavior

Nada uses RustyPipe with its iOS client context to resolve playable audio and video streams. Resolved media is registered with the local stream proxy, allowing the native media engine to consume stable localhost URLs.

The proxy implementation includes:

- HTTP `Range` and `206 Partial Content` handling
- Temporary cache files in the Nada application data directory
- Reconnection and transient transport retry
- LRU cleanup for downloaded session metadata/files
- Handling for premature EOF and upstream HTTP errors
- Content-Type validation
- ALR redirect handling and loop protection

### Prerequisites

- Windows 10 or Windows 11, 64-bit
- Microsoft Edge WebView2 Runtime (used for selected JavaScript compatibility/YouTube playback internals)
- Rust stable toolchain
- Git

```powershell
rustup default stable
```

### Run from source

There is currently no Node.js/npm frontend build step in the repository. Build and run the Rust application directly:

```powershell
git clone https://github.com/AnandaAp/Nada.git
cd Nada
cargo run --manifest-path src-tauri/Cargo.toml
```

For a release build:

```powershell
cargo build --release --manifest-path src-tauri/Cargo.toml
```

The native executable is emitted under:

```text
src-tauri/target/release/nada.exe
```

### Tests

Run all workspace tests:

```powershell
cargo test -p nada-core -p nada-server -p nada
```

The test suite currently covers shared domain/queue logic, UI formatting, proxy range handling, HTTP mock behavior, cache lifecycle, callback transport, and RustyPipe security helpers.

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

### Web-UI (Rust WASM) & Termux Server

Nada also includes a standalone Rust WASM Web-UI (`crates/nada-web`, Leptos CSR) backed by a shared HTTP/stream server (`crates/nada-server`) and shared business logic (`crates/nada-core`). Both the Web-UI and the Windows desktop app (via `NADA_SERVER_URL`) can connect to the same `nada-server` instance.

- Floating video stage stacked cleanly above the bottom player dock, ambient blur backdrop with background click lock, centered buffering spinner, and DASH audio-video buffering sync
- Sanitized error banner with retry/dismiss controls and Media Session / keyboard shortcuts (`Space`, `ArrowLeft`/`ArrowRight`, `M`, `F`, `R`, `S`)
- Step-by-step Termux Android deployment & Termux:Boot setup: [`scripts/termux/README.md`](scripts/termux/README.md)
- Quick install on Termux:
  ```bash
  bash <(curl -fsSL https://raw.githubusercontent.com/AnandaAp/Nada/main/scripts/termux/install-and-build.sh)
  ```
- Download the prebuilt `nada-web-dist` WASM bundle from GitHub Actions (`CI`) and extract it to `~/.local/share/nada/web/`.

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

- Antarmuka native egui/eframe
- Backend Rust dengan RustyPipe
- Pencarian lagu dan video
- Beranda, rilis baru, chart, komunitas, album, dan playlist
- Pemutaran radio lanjutan
- Queue, shuffle, repeat, volume, dan seek
- Mode video serta jendela Picture-in-Picture
- Tray Windows native dan toggle jalankan saat startup
- Single-instance dengan wake-up TCP lokal
- Proxy streaming HTTP localhost dengan cache dan range request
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

Beranda memakai beberapa shelf: Lagu HITS Indonesia, chart internasional, rilisan baru, dan playlist komunitas. Hasil pencarian dapat dibuka sebagai track maupun koleksi playlist/album.

### Fitur utama

- Pencarian track dan video
- Playlist radio otomatis
- Shuffle yang menjaga lagu sedang diputar di posisi awal
- Repeat Mati/Semua/Satu
- Mode audio dan video
- PiP terpisah dengan kontrol play/pause
- Queue drawer
- Slider volume dan seek
- Shortcut keyboard:
  - `Spasi`, `Panah Kanan`, `Panah Kiri`
  - `R` untuk repeat
  - `S` untuk shuffle
- Tutup jendela hanya menyembunyikan ke tray
- Jalankan Nada saat Windows dimulai

### Kompilasi

Tidak ada tahap build frontend Node/npm. Jalankan langsung dari Cargo:

```powershell
git clone https://github.com/AnandaAp/Nada.git
cd Nada
cargo run --manifest-path src-tauri/Cargo.toml
```

Build release:

```powershell
cargo build --release --manifest-path src-tauri/Cargo.toml
```

Eksekusi output berada di:

```text
src-tauri/target/release/nada.exe
```

### Pengujian

```powershell
cargo test -p nada-core -p nada-server -p nada
```

### Rilis

Workflow rilis menghasilkan:

- Installer NSIS `.exe`
- Paket portabel `.zip`
- Manifest WinGet `.zip`
- Sertifikat publik
- `SHA256SUMS.txt`

Release dapat dibuat lewat tag `vX.Y.Z` atau GitHub Actions workflow dispatch.

### Web-UI (Rust WASM) & Server Termux

Nada juga menyediakan Web-UI Rust WASM standalone (`crates/nada-web`, Leptos CSR) yang dilayani oleh backend bersama (`crates/nada-server`) dengan business logic tunggal (`crates/nada-core`). Baik Web-UI maupun aplikasi desktop Windows (lewat `NADA_SERVER_URL`) bisa terhubung ke satu instance `nada-server` yang sama.

- Video stage mengambang sejajar di atas player dock, ambient blur backdrop yang mengunci klik item di belakangnya, spinner buffering di tengah video, dan sinkronisasi buffering audio-video DASH
- Banner error yang sudah disanitasi (tanpa HTML mentah) + kontrol Muat ulang, Media Session API, dan pintasan keyboard
- Panduan lengkap deploy di Termux Android & Termux:Boot: [`scripts/termux/README.md`](scripts/termux/README.md)
- Instalasi cepat di Termux:
  ```bash
  bash <(curl -fsSL https://raw.githubusercontent.com/AnandaAp/Nada/main/scripts/termux/install-and-build.sh)
  ```
- Unduh artifact `nada-web-dist` dari GitHub Actions (`CI`) lalu ekstrak ke `~/.local/share/nada/web/`.

### Lisensi

MIT License.