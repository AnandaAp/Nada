# AGENT.md — Autonomous AI Agent Guidelines & Architecture Manual

> **Authoritative Operational Manual for AI Agents, Coding Assistants, and Automated Tooling**  
> Target Repository: `Nada` (Pure-Rust Ultra-Lightweight Desktop Music & Video Player for Windows)

---

### Language / Bahasa
[English](#english) • [Bahasa Indonesia](#bahasa-indonesia)

---

<a name="english"></a>
## English

### 1. Mission & Operational Boundaries

This document serves as the primary system specification and operational contract for any AI agent, coding assistant, or autonomous tool operating on the Nada codebase.

#### Operational Persona
When modifying or extending this codebase, the agent acts as a **systems-level Rust desktop & media engineer**:
- Prioritize minimal, surgical, and idiomatic changes over broad rewrites.
- Preserve zero-external-binary purity and lightweight runtime performance.
- Never introduce speculative abstractions or unnecessary dependencies.
- Every architectural decision must respect the five invariants below without compromise.

---

### 2. Inviolable Architectural Constraints (The 5 Invariants)

Autonomous agents must **NEVER** violate the following five core invariants under any circumstance:

#### Invariant 1: Window Geometry & Desktop Presence
- **Fixed Width of 430px**: The main viewport width is locked to `430.0` logical pixels (`with_inner_size([430.0, 640.0])`, `with_min_inner_size([430.0, 520.0])`, `with_max_inner_size([430.0, 4096.0])` in `src-tauri/src/lib.rs`).
- **Flexible Height**: Resizable vertically from `520.0` minimum (initial `640.0`), expanding up to the usable display height.
- **Maximization Disabled**: Maximization is disabled on the main viewport (`.with_maximize_button(false)` in `src-tauri/src/lib.rs`).
- **Background Persistence via System Tray**: Closing the window intercepts `viewport().close_requested()` in `src-tauri/src/ui.rs` (`ViewportCommand::CancelClose` + `ViewportCommand::Visible(false)` when `has_tray` is true and `allow_quit` is false). Audio playback continues in the background until the user selects `"Keluar"` from the tray menu.
- **Single-Instance Wake**: `SingleInstance` and a local `wake.port` TCP listener in `src-tauri/src/lib.rs` restore and focus the existing window on relaunch.

#### Invariant 2: Zero External Binary Policy
- **NO Companion Sidecars**: Strictly prohibited from adding helper sidecar executables such as `rustypipe-botguard.exe`, `yt-dlp.exe`, or `ffmpeg.exe`.
- **NO Bundled Runtimes**: Neither Node.js, Deno, nor Python runtimes may be packaged into the release distribution.
- **Pure Native Stack**: UI, media decoding, scraping, stream caching, and BotGuard/cipher execution must run natively via Rust crates (`eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` and Windows `wry` WebView2 host, `rustypipe`, `tokio`, `tiny_http`, `reqwest` with `rustls-tls`).

#### Invariant 3: Continuous Stream-Caching Proxy Protocols
- **Elimination of the 1:04 Cutoff**: Direct unsegmented YouTube CDN connections drop around 1:04 due to upstream throttling and missing Proof-of-Origin tokens.
- **Local Proxy Architecture**: `src-tauri/src/proxy.rs` (`StreamProxy`) runs an internal Tokio TCP HTTP server bound to `127.0.0.1:0` (4 Tokio worker threads, `MAX_CONCURRENT_CONNECTIONS = 128`).
- **Authenticated Stream Resolution & Range Buffering**: `src-tauri/src/streams.rs` resolves streams via `BgEngine` (or `ClientType::Ios` fallback in `src-tauri/src/lib.rs`), and `download_worker` in `proxy.rs` streams ranges sequentially to an ephemeral disk cache (`%LOCALAPPDATA%/com.anand.nada/stream_cache/`).
- **Synchronized Range Serving**: `CacheRangeReader` serves `206 Partial Content` responses to `HttpRangeSource` (`src-tauri/src/media.rs`) using `Condvar` / `tokio::sync::watch` notifications when reads catch up to the active download.
- **Ephemerality**: Active cache files are bounded by LRU eviction (`MAX_DOWNLOADED_LRU = 10`), and `stream_cache` is wiped on application launch (`Backend::init`).

#### Invariant 4: Pure Native Rust UI & Playback Synchronization
- **Zero Web Frontend Rule**: The desktop UI is implemented purely in Rust using `eframe` / `egui` (`src-tauri/src/ui.rs`). Do not introduce HTML/CSS/JS bundles, Node frontend toolchains, or WebView UI frameworks.
- **Native Media Pipeline**: Audio and video decoding/playback run in `src-tauri/src/media.rs` via `rodio` + `symphonia` (`AAC`, `Opus`, `Vorbis`, `ISOMP4`, `MKV`, `OGG`, `WAV`, `PCM`) and `rust_h264`.
- **Audio-Master Synchronization**: `AudioClock` tracks hardware-consumed audio samples via `TrackedSamples`; video decoding holds audio start until the first frame is ready and stays synced to `AudioClock` across both the inline video stage and the PiP `ViewportBuilder`.
- **Concurrency Guards**: `NadaApp` increments and verifies monotonic `view_id` and `playback_id` (`session_id`) tokens to prevent stale background task results from corrupting UI or playback state.

#### Invariant 5: Design Token Adherence (iLaras v2.0 + Glisse Liquid Glass)
- All visual modifications in `src-tauri/src/ui.rs` must follow the **iLaras v2.0 + Glisse Liquid Glass** tokens:
  - Canvas: `BG_STUDIO` (`#111110`)
  - Surfaces: `SURFACE_PANEL` (`#181820`), `SURFACE_CARD` (`#22222b`)
  - Gamelan brass & status accents: `ACCENT_BRASS` (`#d97706`), `ACCENT_GOLD` (`#f59e0b`), `GLASS_TERRACOTTA` (`#d65a38`), `STATUS_JADE` (`#10b981`)
  - Premultiplied liquid glass tokens: `GLASS_BASE`, `GLASS_HOVER`, `GLASS_EDGE`, `GLASS_RIM_LIGHT`
  - Typography: Native Windows `Segoe UI` (loaded via `configure_visuals`, falling back to `egui` default fonts).

---

### 3. File Layout & Module Responsibilities

| Path | Layer / Module | Primary Responsibility |
|---|---|---|
| `crates/nada-core/src/` | Shared Domain | Shared DTOs (`Track`, `HomeSection`, `StreamsResponse`), `QueueState`, `MediaSourcePlan`, `VideoQualityPref`, cover host allowlist. |
| `crates/nada-server/src/lib.rs` | Backend & Axum Server | `Backend` (`RustyPipe`, `StreamProxy`, `BgEngine`), Axum HTTP routes (`/health`, `/api/*`, `/s/{token}`, `/api/cover`), static SPA serving. |
| `crates/nada-server/src/proxy.rs` | Streaming Proxy | Local Tokio HTTP server (`127.0.0.1:0`), `download_worker`, `CacheRangeReader`, ephemeral `.tmp` LRU cache (`MAX_DOWNLOADED_LRU = 10`). |
| `crates/nada-server/src/streams.rs` | Stream Resolver | Candidate extraction, signature cipher parsing, `poToken` attachment, proxy registration. |
| `crates/nada-server/src/bg_engine.rs` | BotGuard & JS Engine | `BgEngine`, authenticated `CallbackBridge` (`tiny_http`), `QuickJsHost` (`rquickjs`), `WebView2JsHost` (`wry`), `base.js` deobfuscator patching. |
| `crates/nada-web/src/` | Rust WASM Web-UI | Leptos 0.7 CSR Web-UI (`main.rs`, `api.rs`, `browser.rs`, `storage.rs`, `icons.rs`) + `style.css` (iLaras v2.0 + Glisse Liquid Glass). |
| `src-tauri/src/main.rs` | Binary Entry | Windows GUI subsystem attribute (`windows_subsystem = "windows"` in release) and call to `nada::run()`. |
| `src-tauri/src/lib.rs` | Desktop Host | `DesktopBackend` (in-process `nada-server` or `NADA_SERVER_URL` thin client), `eframe::run_native` viewport setup, `tray-icon`, single-instance wake listener. |
| `src-tauri/src/ui.rs` | Native Desktop UI | `NadaApp` (`eframe::App`), iLaras v2.0 + Glisse Liquid Glass rendering, search/home/queue, inline video stage, PiP viewport, shortcuts. |
| `src-tauri/src/media.rs` | Media Playback Engine | `MediaEngine`, `HttpRangeSource`, `rodio` + `symphonia` audio playback, `rust_h264` video decoding, `AudioClock` sync. |
| `src-tauri/build.rs` | Build Script | Resolves `NADA_JNN_KEY` (env or `.env`) and embeds PE icons on Windows (`winres`). |
| `Cargo.toml` | Workspace Manifest | 4-member workspace (`nada-core`, `nada-server`, `nada-web`, `src-tauri`), `rustypipe` pinned to `github.com/AnandaAp/rustypipe` (`rev = 71712e4`), release profile (`opt-level = "s"`, `lto = true`, `strip = true`). |
| `src-tauri/tests/` | Integration Tests | Proxy E2E (`e2e_proxy.rs`) and `rustypipe` transport tests (`rustypipe_visitor_data.rs`). |
| `.github/workflows/ci.yml` | GitHub Actions CI | Multi-target CI: Windows Desktop+Server tests/check, Linux/Termux Server tests/check, and WASM Web-UI `trunk build --release` (`CARGO_PROFILE_RELEASE_STRIP=none`). |
| `.github/workflows/release.yml` | GitHub Actions Release | Runs CI gate, builds & signs Windows binary & NSIS installer, portable zip, WinGet manifests, and `SHA256SUMS.txt`. |

---

### 4. Internal Backend Interface (`Backend` & `MediaEngine`)

All UI-to-backend calls execute natively inside Rust (`NadaApp` spawns Tokio tasks via `rt.spawn(...)` and receives `AsyncEvent` messages over `mpsc`):
- `Backend::home_section(&self, section: &str) -> Result<HomeSection, String>` (`"community"`, `"releases"`, `"indonesia"`, `"international"`)
- `Backend::collection_tracks(&self, id: &str, kind: &str) -> Result<Vec<Track>, String>` (`"album"`, `"playlist"`)
- `Backend::search(&self, query: &str, kind: &str) -> Result<Vec<Track>, String>` (`"tracks"`, `"videos"`)
- `Backend::streams(&self, video_id: &str) -> Result<StreamsResponse, String>` (returns tokenized local proxy URLs `http://127.0.0.1:{port}/s/{token}`)
- `Backend::radio(&self, video_id: &str) -> Result<Vec<Track>, String>`
- `MediaEngine::{play, set_paused, seek, set_volume, stop, snapshot}`: Asynchronous command channel + shared `MediaSnapshot` for UI rendering.

---

### 5. Verification & Testing Protocol

Before committing or proposing any change, an AI agent must run and pass:

```powershell
cargo test -p nada-core -p nada-server -p nada
```
- **Passing Criteria**: All unit and integration tests pass with `0 failed`.
- **GitHub Actions CI Testing (Recommended for Remote / Cross-Platform Verification)**: To test `cargo` (`cargo test` and `cargo check --release` on `windows-latest`), you can trigger [.github/workflows/ci.yml](.github/workflows/ci.yml) directly by pushing a branch / opening a Pull Request targeting `main` (note: `paths-ignore` skips `**.md` and `docs/**`), then observe the final result via `gh run list --workflow=ci.yml` / `gh run watch` / `gh run view`.
- **Cleanliness Check**: Verify `git status --porcelain` contains only intended edits and no stray artifacts.
- **Version Bump Documentation Sync**: Every time the version is bumped, review `README.md` and `AGENT.md` and update them accordingly if the latest changes introduce new features, UI flows, shortcuts, or architectural updates.

---

<a name="bahasa-indonesia"></a>
## Bahasa Indonesia

### 1. Misi & Batasan Operasional

Dokumen ini merupakan spesifikasi sistem dan kontrak operasional utama bagi seluruh AI agent, asisten coding, maupun perkakas otomatisasi pada basis kode Nada.

#### Peran Operasional
Saat memodifikasi basis kode ini, agen bertindak sebagai **Insinyur Sistem Rust Desktop & Media**:
- Prioritaskan perubahan minimal, tepat sasaran (*surgical*), dan idiomatik daripada perombakan besar.
- Pertahankan kemurnian tanpa biner eksternal serta performa runtime yang ringan.
- Jangan menambahkan abstraksi spekulatif atau dependensi baru yang tidak diperlukan.
- Setiap keputusan teknis wajib mematuhi kelima invarian utama di bawah ini tanpa kompromi.

---

### 2. Batasan Arsitektur yang Tidak Boleh Dilanggar (5 Invarian Utama)

AI Agent **DILARANG KERAS** melanggar kelima invarian inti berikut dalam situasi apa pun:

#### Invarian 1: Geometri Jendela & Perilaku Desktop
- **Lebar Tetap 430px**: Lebar viewport utama dikunci pada `430.0` piksel logis (`with_inner_size([430.0, 640.0])`, `with_min_inner_size([430.0, 520.0])`, `with_max_inner_size([430.0, 4096.0])` di `src-tauri/src/lib.rs`).
- **Tinggi Fleksibel**: Tinggi jendela dapat diubah mulai dari minimum `520.0` (awal `640.0`) hingga batas area kerja layar.
- **Tombol Maksimalkan Dinonaktifkan**: Fitur maksimalkan dinonaktifkan pada viewport utama (`.with_maximize_button(false)` di `src-tauri/src/lib.rs`).
- **Persistensi Latar Belakang via System Tray**: Penutupan jendela dicegat di `src-tauri/src/ui.rs` (`viewport().close_requested()` memicu `ViewportCommand::CancelClose` dan `ViewportCommand::Visible(false)`), menjaga pemutaran audio tetap berjalan hingga pengguna memilih `"Keluar"` dari menu tray.
- **Single-Instance Wake**: `SingleInstance` dan listener TCP `wake.port` di `src-tauri/src/lib.rs` memulihkan dan memfokuskan jendela yang sudah aktif saat aplikasi dijalankan ulang.

#### Invarian 2: Kebijakan Bebas Biner Eksternal (Zero External Binary Policy)
- **TANPA Sidecar Tambahan**: Dilarang menambahkan biner pendamping seperti `rustypipe-botguard.exe`, `yt-dlp.exe`, atau `ffmpeg.exe`.
- **TANPA Runtime Eksternal**: Tidak boleh membundel runtime Node.js, Deno, maupun Python ke dalam distribusi rilis.
- **Eksekusi Native Murni**: Seluruh UI, dekode media, scraping, proksi streaming, dan eksekusi BotGuard/cipher dijalankan murni oleh crate Rust (`eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` serta host WebView2 Windows via `wry`, `rustypipe`, `tokio`, `tiny_http`, `reqwest` dengan `rustls-tls`).

#### Invarian 3: Protokol Proksi Caching Streaming Kontinu
- **Mengatasi Pemutusan 1:04**: Koneksi langsung tanpa segmentasi ke CDN YouTube terputus sekitar menit 1:04 akibat throttling upstream dan ketiadaan token Proof-of-Origin.
- **Arsitektur Proksi Lokal**: `src-tauri/src/proxy.rs` (`StreamProxy`) menjalankan server TCP HTTP internal berbasis Tokio pada `127.0.0.1:0` (4 worker thread Tokio, `MAX_CONCURRENT_CONNECTIONS = 128`).
- **Resolusi Stream & Buffering Disk Sementara**: `src-tauri/src/streams.rs` me-resolve stream via `BgEngine` (atau fallback `ClientType::Ios` di `src-tauri/src/lib.rs`), lalu `download_worker` menulis potongan range berurutan ke `%LOCALAPPDATA%/com.anand.nada/stream_cache/`.
- **Sinkronisasi Range**: `CacheRangeReader` melayani permintaan `206 Partial Content` untuk `HttpRangeSource` (`src-tauri/src/media.rs`) menggunakan `Condvar` / `tokio::sync::watch` saat pembacaan menyusul proses unduhan.
- **Pembersihan Cache**: Berkas cache aktif dibatasi LRU (`MAX_DOWNLOADED_LRU = 10`), dan folder `stream_cache` dibersihkan otomatis saat aplikasi dimulai (`Backend::init`).

#### Invarian 4: UI Rust Native Murni & Sinkronisasi Pemutaran
- **Tanpa Frontend Web**: Antarmuka desktop dibangun 100% menggunakan Rust `eframe` / `egui` di `src-tauri/src/ui.rs`. Dilarang menambahkan bundle HTML/CSS/JS atau toolchain frontend.
- **Pipeline Media Native**: Dekode dan pemutaran audio/video berjalan di `src-tauri/src/media.rs` dengan `rodio` + `symphonia` (`AAC`, `Opus`, `Vorbis`, `ISOMP4`, `MKV`, `OGG`, `WAV`, `PCM`) dan `rust_h264`.
- **Sinkronisasi Jam Acuan Audio**: `AudioClock` menghitung sampel audio aktual yang dikonsumsi perangkat keras melalui `TrackedSamples`; dekoder video menahan start audio hingga frame pertama siap dan tetap tersinkron ke `AudioClock` pada video stage maupun viewport PiP.
- **Perlindungan Race Condition**: `NadaApp` memvalidasi ID transaksi monotonik `view_id` dan `playback_id` (`session_id`) agar hasil tugas asinkron yang usang tidak merusak state UI atau pemutaran.

#### Invarian 5: Kepatuhan Sistem Desain iLaras v2.0 + Glisse Liquid Glass
- Seluruh perubahan visual di `src-tauri/src/ui.rs` wajib mengikuti token desain **iLaras v2.0 + Glisse Liquid Glass**:
  - Kanvas: `BG_STUDIO` (`#111110`)
  - Permukaan: `SURFACE_PANEL` (`#181820`), `SURFACE_CARD` (`#22222b`)
  - Aksen kuningan gamelan & status: `ACCENT_BRASS` (`#d97706`), `ACCENT_GOLD` (`#f59e0b`), `GLASS_TERRACOTTA` (`#d65a38`), `STATUS_JADE` (`#10b981`)
  - Token liquid glass premultiplied: `GLASS_BASE`, `GLASS_HOVER`, `GLASS_EDGE`, `GLASS_RIM_LIGHT`
  - Tipografi: Font sistem Windows `Segoe UI` (dengan fallback font bawaan `egui`).

---

### 3. Peta Tata Letak Berkas & Tanggung Jawab Modul

| Berkas | Lapisan / Modul | Tanggung Jawab Utama |
|---|---|---|
| `crates/nada-core/src/` | Domain Bersama | DTO bersama (`Track`, `HomeSection`, `StreamsResponse`), `QueueState`, `MediaSourcePlan`, `VideoQualityPref`, allowlist host cover. |
| `crates/nada-server/src/lib.rs` | Backend & Server Axum | `Backend` (`RustyPipe`, `StreamProxy`, `BgEngine`), endpoint HTTP Axum (`/health`, `/api/*`, `/s/{token}`, `/api/cover`), penyajian SPA statis. |
| `crates/nada-server/src/proxy.rs` | Proksi Streaming | Server HTTP Tokio lokal (`127.0.0.1:0`), `download_worker`, `CacheRangeReader`, cache sementara LRU (`MAX_DOWNLOADED_LRU = 10`). |
| `crates/nada-server/src/streams.rs` | Resolver Stream | Ekstraksi kandidat stream, parsing cipher tanda tangan, penyematan `poToken`, registrasi URL proksi. |
| `crates/nada-server/src/bg_engine.rs` | Mesin BotGuard & JS | `BgEngine`, `CallbackBridge` terautentikasi (`tiny_http`), `QuickJsHost` (`rquickjs`), `WebView2JsHost` (`wry`), patching `base.js`. |
| `crates/nada-web/src/` | Web-UI Rust WASM | Web-UI Leptos 0.7 CSR (`main.rs`, `api.rs`, `browser.rs`, `storage.rs`, `icons.rs`) + `style.css` (iLaras v2.0 + Glisse Liquid Glass). |
| `src-tauri/src/main.rs` | Titik Masuk Biner | Atribut `windows_subsystem = "windows"` pada rilis dan pemanggilan `nada::run()`. |
| `src-tauri/src/lib.rs` | Host Desktop | `DesktopBackend` (`nada-server` in-process atau thin client via `NADA_SERVER_URL`), konfigurasi viewport `eframe::run_native`, `tray-icon`, listener `wake.port`. |
| `src-tauri/src/ui.rs` | Antarmuka Native | `NadaApp` (`eframe::App`), token iLaras v2.0 + Glisse, pencarian/beranda/antrean, video stage, PiP viewport, pintasan keyboard. |
| `src-tauri/src/media.rs` | Mesin Pemutaran Media | `MediaEngine`, `HttpRangeSource`, pemutar audio `rodio`/`symphonia`, dekoder video `rust_h264`, sinkronisasi `AudioClock`. |
| `src-tauri/build.rs` | Skrip Build | Resolusi `NADA_JNN_KEY` (env atau `.env`) serta penyematan ikon PE Windows (`winres`). |
| `Cargo.toml` | Manifes Workspace | Workspace 4 crate (`nada-core`, `nada-server`, `nada-web`, `src-tauri`), `rustypipe` di-pin ke `github.com/AnandaAp/rustypipe` (`rev = 71712e4`), profil rilis (`opt-level = "s"`, `lto = true`, `strip = true`). |
| `src-tauri/tests/` | Pengujian Integrasi | Pengujian E2E proksi (`e2e_proxy.rs`) dan transport `rustypipe` (`rustypipe_visitor_data.rs`). |
| `.github/workflows/ci.yml` | GitHub Actions CI | CI multi-target: tes & cek Windows Desktop+Server, Linux/Termux Server, serta WASM Web-UI `trunk build --release` (`CARGO_PROFILE_RELEASE_STRIP=none`). |
| `.github/workflows/release.yml` | GitHub Actions Release | Menjalankan gerbang CI, membangun & menandatangani biner Windows, installer NSIS, portable zip, manifes WinGet, dan `SHA256SUMS.txt`. |

---

### 4. Antarmuka Backend Internal (`Backend` & `MediaEngine`)

Komunikasi antara UI dan backend berjalan langsung di Rust melalui `Tokio` (`rt.spawn(...)`) dan saluran `mpsc` (`AsyncEvent`):
- `Backend::home_section(&self, section: &str)` (`"community"`, `"releases"`, `"indonesia"`, `"international"`)
- `Backend::collection_tracks(&self, id: &str, kind: &str)` (`"album"`, `"playlist"`)
- `Backend::search(&self, query: &str, kind: &str)` (`"tracks"`, `"videos"`)
- `Backend::streams(&self, video_id: &str)` (mengembalikan tautan proksi lokal `http://127.0.0.1:{port}/s/{token}`)
- `Backend::radio(&self, video_id: &str)`
- `MediaEngine::{play, set_paused, seek, set_volume, stop, snapshot}`: Saluran perintah pemutaran asinkron dan `MediaSnapshot` bersama untuk render UI.

---

### 5. Protokol Verifikasi & Pengujian

Sebelum mengajukan perubahan apa pun, AI agent wajib menjalankan dan meloloskan:

```powershell
cargo test -p nada-core -p nada-server -p nada
```
- **Kriteria Lolos**: Seluruh unit test dan integration test lulus (`0 failed`).
- **Pengujian via GitHub Actions CI**: Jika ingin mengetes `cargo` (`cargo test` dan `cargo check --release` di `windows-latest`), bisa langsung gunakan [.github/workflows/ci.yml](.github/workflows/ci.yml) dengan cara push branch / buka Pull Request ke `main` (catatan: `paths-ignore` mengabaikan `**.md` dan `docs/**`), lalu tinggal observe hasil akhirnya lewat `gh run list --workflow=ci.yml` / `gh run watch` / `gh run view`.
- **Pemeriksaan Kebersihan**: Pastikan `git status --porcelain` hanya memuat berkas yang memang dimaksudkan untuk diubah.
- **Sinkronisasi Dokumentasi saat Bump Version**: Setiap kali melakukan bump version, selalu review `README.md` dan `AGENT.md` lalu perbarui seperlunya jika ada perubahan baru pada rilis/changes terbaru.

---

## Multi-Target Cargo Workspace Architecture (Desktop + Rust WASM Web-UI + Termux Server)

Nada now operates as a 4-crate Cargo Workspace sharing a single source of truth for domain models, playback state logic, and the YouTube/BotGuard/Proxy engine:

| Crate / Path | Target | Responsibility |
|---|---|---|
| `crates/nada-core` | Native + `wasm32-unknown-unknown` | Shared DTOs (`Track`, `HomeSection`, `StreamsResponse`, etc.), `QueueState` (queue/shuffle/repeat), video quality selection, and cover host allowlist. |
| `crates/nada-server` | Native (Windows / Linux / Termux Android) | Shared `Backend` (`rustypipe`, `bg_engine`, `streams`, `proxy`) + Axum HTTP server (`/health`, `/api/*`, `/s/{token}`, `/api/cover`, static SPA serving) configurable via `NADA_BIND`, `NADA_STORAGE_DIR`, `NADA_CACHE_DIR`, `NADA_WEB_DIR`, `NADA_AUTH_TOKEN`, `NADA_WORKERS`. |
| `crates/nada-web` | Rust WASM (`wasm32-unknown-unknown`) | Leptos 0.7 CSR Web-UI with iLaras v2.0 + Glisse Liquid Glass CSS, `localStorage` persistence, Media Session API, keyboard shortcuts, DASH split-stream sync, quality selector, PiP, and Fullscreen. Built via `trunk build --release`. |
| `src-tauri` (`nada`) | Native Desktop (Windows) | Pure Rust `eframe`/`egui` desktop player with `DesktopBackend` (runs `nada-server` in-process locally by default, or connects as a thin client when `NADA_SERVER_URL` is set). |
| `scripts/termux/` | Termux Android | Build (`install-and-build.sh`), Termux:Boot (`start-nada-server.sh`), and Caddy reverse proxy (`Caddyfile.example`) scripts. |

### Multi-Target Verification (GitHub Actions `.github/workflows/ci.yml`)
- **Windows Desktop + Server**: `cargo test -p nada-core -p nada-server -p nada` + `cargo check --release -p nada -p nada-server`
- **Linux / Termux Server**: `cargo test -p nada-core -p nada-server` + `cargo check --release -p nada-server`
- **Rust WASM Web-UI**: `cargo check -p nada-core -p nada-web --target wasm32-unknown-unknown --release` + `trunk build --release` (uploads `nada-web-dist` artifact)
