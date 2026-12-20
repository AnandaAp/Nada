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

#### Invariant 1: Window Geometry & Desktop Presence (Nada 2.0 Expandable)
- **Compact Mini-Player + Expandable Desktop**: The main viewport launches in Nada's signature compact companion size (`430.0 × 640.0`, min `430.0 × 520.0`), and can be freely resized or maximized up to `3840.0 × 2160.0` (`.with_maximize_button(true)` in `src-tauri/src/lib.rs`).
- **One-Click Mode Switch**: Clicking **Expand** (`IconKind::Expand`) in Compact mode switches to Expanded Desktop (`1160 × 740`, sidebar + topbar + center stage + 3-zone Now Playing bar); clicking **Collapse** (`IconKind::Collapse`) in the sidebar returns to `430 × 640` Mini-Player. Double-clicking the titlebar toggles between both modes.
- **Responsive Breakpoint**: `screen.width() >= 760.0` renders the Expanded Desktop layout; narrower widths render the classic Compact floating layout.
- **Background Persistence via System Tray**: Closing the window intercepts `viewport().close_requested()` in `src-tauri/src/ui.rs` (`ViewportCommand::CancelClose` + `ViewportCommand::Visible(false)` when `has_tray` is true and `allow_quit` is false). Audio playback continues in the background until the user selects `"Keluar"` from the tray menu.
- **Single-Instance Wake**: `SingleInstance` and a local `wake.port` TCP listener in `src-tauri/src/lib.rs` restore and focus the existing window on relaunch.

#### Invariant 2: Zero External Binary Policy
- **NO Companion Sidecars**: Strictly prohibited from adding helper sidecar executables such as `rustypipe-botguard.exe`, `yt-dlp.exe`, or `ffmpeg.exe`.
- **NO Bundled Runtimes**: Neither Node.js, Deno, nor Python runtimes may be packaged into the release distribution.
- **Pure Native Stack**: UI, media decoding, scraping, stream caching, and BotGuard/cipher execution must run natively via Rust crates (`eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` plus the Windows `wry` WebView2 host as the preferred JS engine with a QuickJS fallback, `rustypipe`, `tokio`, `tiny_http`, `reqwest` with `rustls-tls`).

#### Invariant 3: Continuous Stream-Caching Proxy Protocols
- **Elimination of the 1:04 Cutoff**: Direct unsegmented YouTube CDN connections drop around 1:04 due to upstream throttling and missing Proof-of-Origin tokens.
- **Local Proxy Architecture**: `crates/nada-server/src/proxy.rs` (`StreamProxy`) runs an internal Tokio TCP HTTP server bound to `127.0.0.1:0` (4 Tokio worker threads, `MAX_CONCURRENT_CONNECTIONS = 128`).
- **Authenticated Stream Resolution & Range Buffering**: `crates/nada-server/src/streams.rs` resolves streams via `BgEngine` through the client ladder (`VISIONOS` first on non-Windows, then `WebRemix`, `Mweb`, `Ios`), with the `ClientType::Ios` fallback in `Backend::streams` (`crates/nada-server/src/lib.rs`). `download_worker` in `proxy.rs` streams ranges sequentially to an ephemeral disk cache (`%LOCALAPPDATA%/com.anand.nada/stream_cache/`, overridable via `NADA_STORAGE_DIR` / `NADA_CACHE_DIR`) and retries once without the `pot=` parameter after an upstream `403`.
- **Synchronized Range Serving**: `CacheRangeReader` serves `206 Partial Content` responses to `HttpRangeSource` (`src-tauri/src/media.rs`) using `Condvar` / `tokio::sync::watch` notifications when reads catch up to the active download.
- **Ephemerality**: Active cache files are bounded by LRU eviction (`MAX_DOWNLOADED_LRU = 10`), and `stream_cache` is wiped on application launch (`Backend::init`).

#### Invariant 4: Pure Native Rust UI & Playback Synchronization
- **Zero Web Frontend Rule**: The desktop UI is implemented purely in Rust using `eframe` / `egui` (`src-tauri/src/ui.rs`). Do not introduce HTML/CSS/JS bundles, Node frontend toolchains, or WebView UI frameworks.
- **Native Media Pipeline**: Audio and video decoding/playback run in `src-tauri/src/media.rs` via `rodio` + `symphonia` (`AAC`, `Opus`, `Vorbis`, `ISOMP4`, `MKV`, `OGG`, `WAV`, `PCM`) and `rust_h264`.
- **Audio-Master Synchronization**: `AudioClock` tracks hardware-consumed audio samples via `TrackedSamples`; video decoding holds audio start until the first frame is ready and stays synced to `AudioClock` across both the inline video stage and the PiP `ViewportBuilder`.
- **Concurrency Guards**: `NadaApp` increments and verifies monotonic `view_id` and `playback_id` (`session_id`) tokens to prevent stale background task results from corrupting UI or playback state.

#### Invariant 5: Design System & Cross-Platform UI Parity (iLaras v2.0 + Glisse Liquid Glass)
- Canonical specification: [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md). The Desktop UI (`src-tauri/src/ui.rs`) is the single visual source of truth; `crates/nada-web` (and any future platform surface) must maintain strict 1:1 visual, component, iconography, and motion parity with Desktop so there is no UI divergence across platforms.
- All visual modifications in `src-tauri/src/ui.rs` and `crates/nada-web/` must follow the **iLaras v2.0 + Glisse Liquid Glass** tokens & rules:
  - Canvas: `BG_STUDIO` (`#111110`, `--bg-studio`)
  - Surfaces: `SURFACE_PANEL` (`#181820`, `--surface-panel`), `SURFACE_CARD` (`#22222b`, `--surface-card`)
  - Gamelan brass & status accents: `ACCENT_BRASS` (`#d97706`), `ACCENT_GOLD` (`#f59e0b`), `GLASS_TERRACOTTA` (`#d65a38`), `STATUS_JADE` (`#10b981`)
  - Premultiplied liquid glass tokens (`GLASS_BASE`, `GLASS_HOVER`, `GLASS_EDGE`, `GLASS_RIM_LIGHT`) & 5-layer `paint_floating_glass` chrome
  - Pure vector iconography from the **Nada 2.0 icon pack** (`src-tauri/src/icons.rs` `PackIcon` + `IconKind::pack()`; web mirror `crates/nada-web/src/icons.rs`; source `docs/designs/stitch-v2/html/NadaIconPack.html`) — add new icons there, never hand-draw them in `ui.rs` (`IconKind`) — never place raw Unicode symbols (`▶`, `✕`) inside buttons; use measured vector icon + label centering (`glisse_icon_text_button`)
  - Fluid Apple-style motion: `90ms` tactile press shrink, `180ms–240ms` cubic ease-out panels/pills, `340ms` shared-component Artist hero transition (`SharedHero`), and `1.45s` diagonal video skeleton/buffering shimmer (`paint_video_skeleton`)
  - Typography: Native Windows `Segoe UI` (loaded via `configure_visuals`, with system CJK/Arabic & `egui` fallbacks) and matching system sans-serif + tabular monospace timestamps on Web.

---

### 3. File Layout & Module Responsibilities

| Path | Layer / Module | Primary Responsibility |
|---|---|---|
| `crates/nada-core/src/` | Shared Domain | Shared DTOs (`Track`, `HomeSection`, `HomeItem`, `ArtistSummary`, `AlbumSummary`, `ArtistDetail`, `AlbumDetail`, `StreamsResponse`, `HealthResponse`, `ApiError`), `QueueState`, `VideoQualityPref`, `RepeatMode`, `SearchTab` (`Tracks`/`Videos`/`Albums`/`Artists`), `format_subscriber_count`, stream URL relativization (`relativize_streams`), cover host allowlist. |
| `crates/nada-server/src/lib.rs` | Backend & Server Core | `Backend` (`RustyPipe`, `StreamProxy`, `BgEngine`), home/collection/track/video/album/artist search & detail resolvers, storage/cache directory resolution (`NADA_STORAGE_DIR`, `NADA_CACHE_DIR`), and the `ClientType::Ios` stream fallback. |
| `crates/nada-server/src/http.rs` | HTTP API | Axum router/handlers (`/health`, `/api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, `/api/radio`, `/api/cover`, `/s/{token}`), optional Bearer auth for `/api/*`, CORS, cover-host allowlist, and static SPA serving. |
| `crates/nada-server/src/main.rs` | Standalone Server Entry | Env-driven binary (`NADA_BIND`, `NADA_WORKERS`, `NADA_AUTH_TOKEN`, `NADA_WEB_DIR`) that serves the Axum app for Linux/Termux or remote use. |
| `crates/nada-server/src/proxy.rs` | Streaming Proxy | Local Tokio HTTP server (`127.0.0.1:0`), `download_worker`, `CacheRangeReader`, ephemeral `.tmp` LRU cache (`MAX_DOWNLOADED_LRU = 10`). |
| `crates/nada-server/src/streams.rs` | Stream Resolver | Candidate extraction, signature cipher parsing, `poToken` attachment, proxy registration. |
| `crates/nada-server/src/bg_engine.rs` | BotGuard & JS Engine | `BgEngine`, authenticated `CallbackBridge` (`tiny_http`), `QuickJsHost` (`rquickjs`), `WebView2JsHost` (`wry`), `base.js` deobfuscator patching. |
| `crates/nada-web/src/` | Rust WASM Web-UI | Leptos 0.7 CSR Web-UI (`main.rs`, `api.rs`, `browser.rs`, `storage.rs`, `icons.rs`) + `style.css` (iLaras v2.0 + Glisse Liquid Glass). `MediaSourcePlan` (audio-only / muxed / split DASH selection) is defined in `main.rs`. |
| `src-tauri/src/main.rs` | Binary Entry | Windows GUI subsystem attribute (`windows_subsystem = "windows"` in release) and call to `nada::run()`. |
| `src-tauri/src/lib.rs` | Desktop Host | `run()` entry, `eframe::run_native` viewport setup (fixed 430 px width, borderless, transparent), `tray-icon` menu, close-to-tray handling, run-at-startup, single-instance wake listener. |
| `src-tauri/src/remote.rs` | Desktop Backend Facade | `DesktopBackend` (in-process `nada-server` by default, or `NADA_SERVER_URL` thin client with optional `NADA_AUTH_TOKEN`), `RemoteBackend` calling `/api/*`, stream URL resolution. |
| `src-tauri/src/ui.rs` | Native Desktop UI | Canonical `NadaApp` (`eframe::App`), iLaras v2.0 + Glisse Liquid Glass rendering, 4-tab search (`Lagu\|Video\|Album\|Artis`) morphing into contextual Back button (`NavEntry` history), Album & Artist detail views with `SharedHero` transition, collapsible header, sliding queue drawer with Autoplay, adaptive quality selector, `paint_video_skeleton` shimmer, inline/PiP/2-row fullscreen video HUDs, keyboard shortcuts, close dialog. |
| `docs/DESIGN_SYSTEM.md` | Cross-Platform Design System | Authoritative 3-layer token table (Rust `egui` ↔ Web CSS `:root`), typography/radii scale, 19-icon vector spec, component state matrices, motion choreography, and Desktop-to-Web parity checklist. |
| `src-tauri/src/media.rs` | Media Playback Engine | `MediaEngine`, `HttpRangeSource`, `rodio` + `symphonia` audio playback, `rust_h264` video decoding, `AudioClock` sync. |
| `src-tauri/build.rs` | Build Script | Resolves `NADA_JNN_KEY` (env or `.env`) and embeds PE icons on Windows (`winres`). |
| `Cargo.toml` | Workspace Manifest | 4-member workspace (`nada-core`, `nada-server`, `nada-web`, `src-tauri`), workspace version `0.3.0`, `rustypipe` pinned to `github.com/AnandaAp/rustypipe` (`rev = 71712e4`), release profile (`opt-level = "s"`, `lto = true`, `strip = true`, `panic = "abort"`, `codegen-units = 1`). |
| `src-tauri/tests/` | Integration Tests | Proxy E2E (`e2e_proxy.rs`) and `rustypipe` transport tests (`rustypipe_visitor_data.rs`). |
| `.github/workflows/ci.yml` | GitHub Actions CI | Multi-target CI: Windows Desktop+Server tests/check, Linux/Termux Server tests/check, and WASM Web-UI `trunk build --release` (`CARGO_PROFILE_RELEASE_STRIP=none`). |
| `.github/workflows/release.yml` | GitHub Actions Release | Runs CI gate, builds & signs Windows binary & NSIS installer, portable zip, WinGet manifests, and `SHA256SUMS.txt`. |

---

### 4. Internal Backend Interface (`Backend` & `MediaEngine`)

`Backend` lives in `crates/nada-server/src/lib.rs` and is re-exported by the desktop crate. All UI-to-backend calls execute natively inside Rust (`NadaApp` spawns Tokio tasks via `rt.spawn(...)` and receives `AsyncEvent` messages over `mpsc`):
- `Backend::home_section(&self, section: &str) -> Result<HomeSection, String>` (`"community"`, `"releases"`, `"indonesia"`, `"international"`)
- `Backend::collection_tracks(&self, id: &str, kind: &str) -> Result<Vec<Track>, String>` (`"album"`, `"playlist"`)
- `Backend::album_detail(&self, id: &str) -> Result<AlbumDetail, String>`
- `Backend::artist_detail(&self, id: &str) -> Result<ArtistDetail, String>`
- `Backend::search(&self, query: &str, kind: &str) -> Result<Vec<Track>, String>` (`"tracks"`, `"videos"`)
- `Backend::search_albums(&self, query: &str) -> Result<Vec<AlbumSummary>, String>`
- `Backend::search_artists(&self, query: &str) -> Result<Vec<ArtistSummary>, String>`
- `Backend::streams(&self, video_id: &str) -> Result<StreamsResponse, String>` (returns tokenized local proxy URLs `http://127.0.0.1:{port}/s/{token}`)
- `Backend::radio(&self, video_id: &str) -> Result<Vec<Track>, String>`
- `MediaEngine::{play, set_paused, seek, set_volume, stop, snapshot}`: Asynchronous command channel + shared `MediaSnapshot` for UI rendering.

In thin-client mode, `DesktopBackend` (`src-tauri/src/remote.rs`) maps the same operations to `GET /api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, and `/api/radio` on the configured `NADA_SERVER_URL`, sending `Authorization: Bearer <NADA_AUTH_TOKEN>` when a token is set.

---

### 5. Verification & Testing Protocol

All code changes must be verified through GitHub Actions only. Markdown-only changes are exempt (see below). Do **not** run local `cargo build` / `test` / `check` / `run` on this development computer, and never treat local Rust output as acceptance evidence. Keep the repository free of a local `target/` build cache.

- **CI-only verification (code changes)**: [.github/workflows/ci.yml](.github/workflows/ci.yml) triggers on `workflow_call`, `workflow_dispatch`, `push` to `main`/`feat/**`, and `pull_request` to `main`. Push the change or open a PR to `main` so CI runs; `workflow_dispatch` remains available to manually verify code when needed.
- **Markdown-only changes are exempt**: `README.md`, `AGENT.md`, and `docs/**` changes do not require a GitHub Actions run. `paths-ignore` deliberately skips `**.md` and `docs/**`, so CI is intentionally not triggered for them.
- **Required jobs**: All three must pass for the exact commit:
  - `Test & Verify (Windows Desktop + Server)`: `cargo test -p nada-core -p nada-server -p nada` and `cargo check --release -p nada -p nada-server`
  - `Test & Verify (Linux/Termux Server)`: `cargo test -p nada-core -p nada-server` and `cargo check --release -p nada-server`
  - `Build & Verify (Rust WASM Web-UI)`: `cargo check` for `wasm32-unknown-unknown` and `trunk build --release`
- **Checking results**: `gh run list --commit <sha>` (or `gh run list --workflow=ci.yml`), then `gh run view <run-id>`.
- **Passing criteria**: The CI run for the commit reports `0 failed` across all three jobs.
- **Cleanliness check**: Verify `git status --porcelain` contains only intended edits, with no stray artifacts or local `target/` cache.
- **Version bump documentation sync**: Every time the version is bumped, review `README.md` and `AGENT.md` and update them accordingly if the latest changes introduce new features, UI flows, shortcuts, or architectural updates.

---

### 6. Release Notes Updates

When a GitHub release is already published and later commits land on `main`, update the release description by appending a short post-release section; never replace the existing body.

- **Trigger**: use this when asked to update a published release description (for example after commits landed post-tag), or when an existing release must reflect later work.
- **Preserve and append**: keep the existing release body, asset list, and notes intact. Append rather than replace, using a section titled `Post-release updates (after <tag>)`. Edit with `gh release edit <tag> --notes-file <file>` and verify with `gh release view <tag>`.
- **Determine the cutoff**: resolve the tag commit/date with `git rev-parse <tag>^{commit}` and the release `publishedAt`; summarize only commits after it (`git log <tag>..main`).
- **Include only meaningful `feat`/`fix` changes** that affect users or behavior.
- **Exclude** markdown/docs-only changes, CI, tests, chore/dependency plumbing, and style-only commits; add no comments or noise.
- **State the binary caveat**: post-tag changes are **not included in the released binaries** for that tag.
- Keep the section short and factual; no marketing filler.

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

#### Invarian 1: Geometri Jendela & Perilaku Desktop (Nada 2.0 Expandable)
- **Mini-Player Ringkas + Desktop Expandable**: Viewport utama dimulai pada ukuran pendamping `430.0 × 640.0` (minimum `430.0 × 520.0`) dan kini dapat diperluas atau dimaksimalkan hingga `3840.0 × 2160.0` (`.with_maximize_button(true)` di `src-tauri/src/lib.rs`).
- **Pindah Mode 1-Klik**: Tombol **Expand** (`IconKind::Expand`) di mode Compact beralih ke Mode Desktop (`1160 × 740`, sidebar kiri + topbar + area konten/video teater + bar Now Playing 3-zona); tombol **Collapse** (`IconKind::Collapse`) di sidebar mengembalikan ke `430 × 640`. Double-click titlebar juga menukar kedua mode.
- **Breakpoint Responsif**: `screen.width() >= 760.0` menampilkan layout Expanded Desktop; di bawah `760px` menampilkan layout Compact klasik.
- **Persistensi Latar Belakang via System Tray**: Penutupan jendela dicegat di `src-tauri/src/ui.rs` (`viewport().close_requested()` memicu `ViewportCommand::CancelClose` dan `ViewportCommand::Visible(false)`), menjaga pemutaran audio tetap berjalan hingga pengguna memilih `"Keluar"` dari menu tray.
- **Single-Instance Wake**: `SingleInstance` dan listener TCP `wake.port` di `src-tauri/src/lib.rs` memulihkan dan memfokuskan jendela yang sudah aktif saat aplikasi dijalankan ulang.

#### Invarian 2: Kebijakan Bebas Biner Eksternal (Zero External Binary Policy)
- **TANPA Sidecar Tambahan**: Dilarang menambahkan biner pendamping seperti `rustypipe-botguard.exe`, `yt-dlp.exe`, atau `ffmpeg.exe`.
- **TANPA Runtime Eksternal**: Tidak boleh membundel runtime Node.js, Deno, maupun Python ke dalam distribusi rilis.
- **Eksekusi Native Murni**: Seluruh UI, dekode media, scraping, proksi streaming, dan eksekusi BotGuard/cipher dijalankan murni oleh crate Rust (`eframe`/`egui`, `rodio`/`symphonia`/`rust_h264`, `rquickjs` serta host WebView2 Windows via `wry` sebagai mesin JS utama dengan fallback QuickJS, `rustypipe`, `tokio`, `tiny_http`, `reqwest` dengan `rustls-tls`).

#### Invarian 3: Protokol Proksi Caching Streaming Kontinu
- **Mengatasi Pemutusan 1:04**: Koneksi langsung tanpa segmentasi ke CDN YouTube terputus sekitar menit 1:04 akibat throttling upstream dan ketiadaan token Proof-of-Origin.
- **Arsitektur Proksi Lokal**: `crates/nada-server/src/proxy.rs` (`StreamProxy`) menjalankan server TCP HTTP internal berbasis Tokio pada `127.0.0.1:0` (4 worker thread Tokio, `MAX_CONCURRENT_CONNECTIONS = 128`).
- **Resolusi Stream & Buffering Disk Sementara**: `crates/nada-server/src/streams.rs` me-resolve stream via `BgEngine` melalui rangkaian klien (`VISIONOS` lebih dulu di non-Windows, lalu `WebRemix`, `Mweb`, `Ios`), dengan fallback `ClientType::Ios` di `Backend::streams` (`crates/nada-server/src/lib.rs`). `download_worker` di `proxy.rs` menulis potongan range berurutan ke cache disk sementara (`%LOCALAPPDATA%/com.anand.nada/stream_cache/`, dapat diganti lewat `NADA_STORAGE_DIR` / `NADA_CACHE_DIR`) dan melakukan satu retry tanpa parameter `pot=` setelah `403` upstream.
- **Sinkronisasi Range**: `CacheRangeReader` melayani permintaan `206 Partial Content` untuk `HttpRangeSource` (`src-tauri/src/media.rs`) menggunakan `Condvar` / `tokio::sync::watch` saat pembacaan menyusul proses unduhan.
- **Pembersihan Cache**: Berkas cache aktif dibatasi LRU (`MAX_DOWNLOADED_LRU = 10`), dan folder `stream_cache` dibersihkan otomatis saat aplikasi dimulai (`Backend::init`).

#### Invarian 4: UI Rust Native Murni & Sinkronisasi Pemutaran
- **Tanpa Frontend Web**: Antarmuka desktop dibangun 100% menggunakan Rust `eframe` / `egui` di `src-tauri/src/ui.rs`. Dilarang menambahkan bundle HTML/CSS/JS atau toolchain frontend.
- **Pipeline Media Native**: Dekode dan pemutaran audio/video berjalan di `src-tauri/src/media.rs` dengan `rodio` + `symphonia` (`AAC`, `Opus`, `Vorbis`, `ISOMP4`, `MKV`, `OGG`, `WAV`, `PCM`) dan `rust_h264`.
- **Sinkronisasi Jam Acuan Audio**: `AudioClock` menghitung sampel audio aktual yang dikonsumsi perangkat keras melalui `TrackedSamples`; dekoder video menahan start audio hingga frame pertama siap dan tetap tersinkron ke `AudioClock` pada video stage maupun viewport PiP.
- **Perlindungan Race Condition**: `NadaApp` memvalidasi ID transaksi monotonik `view_id` dan `playback_id` (`session_id`) agar hasil tugas asinkron yang usang tidak merusak state UI atau pemutaran.

#### Invarian 5: Sistem Desain & Keselarasan UI Lintas Platform (iLaras v2.0 + Glisse Liquid Glass)
- Spesifikasi kanonis: [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md). UI Desktop (`src-tauri/src/ui.rs`) adalah acuan visual tunggal; `crates/nada-web` (serta platform masa depan) wajib menjaga keselarasan visual, komponen, ikonografi, dan animasi 1:1 dengan Desktop tanpa perbedaan UI antar platform.
- Seluruh perubahan visual di `src-tauri/src/ui.rs` dan `crates/nada-web/` wajib mengikuti token & aturan **iLaras v2.0 + Glisse Liquid Glass**:
  - Kanvas: `BG_STUDIO` (`#111110`, `--bg-studio`)
  - Permukaan: `SURFACE_PANEL` (`#181820`, `--surface-panel`), `SURFACE_CARD` (`#22222b`, `--surface-card`)
  - Aksen kuningan gamelan & status: `ACCENT_BRASS` (`#d97706`), `ACCENT_GOLD` (`#f59e0b`), `GLASS_TERRACOTTA` (`#d65a38`), `STATUS_JADE` (`#10b981`)
  - Token liquid glass premultiplied (`GLASS_BASE`, `GLASS_HOVER`, `GLASS_EDGE`, `GLASS_RIM_LIGHT`) & resep 5-lapis `paint_floating_glass`
  - Ikonografi vektor murni dari **paket ikon Nada 2.0** (`src-tauri/src/icons.rs` `PackIcon` + `IconKind::pack()`; cermin web `crates/nada-web/src/icons.rs`; sumber `docs/designs/stitch-v2/html/NadaIconPack.html`) — ikon baru ditambahkan di sana, jangan digambar manual di `ui.rs` (`IconKind`) — dilarang memakai simbol Unicode mentah (`▶`, `✕`) di dalam tombol; gunakan ikon vektor terukur (`glisse_icon_text_button`)
  - Gerak halus bergaya Apple: tekan taktil `90ms`, panel/pill *cubic ease-out* `180ms–240ms`, transisi *shared-component* Artis `340ms` (`SharedHero`), serta *skeleton/buffering shimmer* diagonal `1.45s` (`paint_video_skeleton`)
  - Tipografi: Font sistem Windows `Segoe UI` (dengan fallback CJK/Arab & font bawaan `egui`) serta sans-serif sistem + timestamp monospace tabular yang selaras di Web.

---

### 3. Peta Tata Letak Berkas & Tanggung Jawab Modul

| Berkas | Lapisan / Modul | Tanggung Jawab Utama |
|---|---|---|
| `crates/nada-core/src/` | Domain Bersama | DTO bersama (`Track`, `HomeSection`, `HomeItem`, `ArtistSummary`, `AlbumSummary`, `ArtistDetail`, `AlbumDetail`, `StreamsResponse`, `HealthResponse`, `ApiError`), `QueueState`, `VideoQualityPref`, `RepeatMode`, `SearchTab` (`Tracks`/`Videos`/`Albums`/`Artists`), `format_subscriber_count`, relativisasi URL stream (`relativize_streams`), allowlist host cover. |
| `crates/nada-server/src/lib.rs` | Inti Backend & Server | `Backend` (`RustyPipe`, `StreamProxy`, `BgEngine`), resolver beranda/koleksi/pencarian & detail lagu/video/album/artis, resolusi direktori storage/cache (`NADA_STORAGE_DIR`, `NADA_CACHE_DIR`), dan fallback stream `ClientType::Ios`. |
| `crates/nada-server/src/http.rs` | HTTP API | Router/handler Axum (`/health`, `/api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, `/api/radio`, `/api/cover`, `/s/{token}`), auth Bearer opsional untuk `/api/*`, CORS, allowlist host cover, dan penyajian SPA statis. |
| `crates/nada-server/src/main.rs` | Entry Server Standalone | Biner berbasis env (`NADA_BIND`, `NADA_WORKERS`, `NADA_AUTH_TOKEN`, `NADA_WEB_DIR`) yang menyajikan aplikasi Axum untuk Linux/Termux atau penggunaan remote. |
| `crates/nada-server/src/proxy.rs` | Proksi Streaming | Server HTTP Tokio lokal (`127.0.0.1:0`), `download_worker`, `CacheRangeReader`, cache sementara LRU (`MAX_DOWNLOADED_LRU = 10`). |
| `crates/nada-server/src/streams.rs` | Resolver Stream | Ekstraksi kandidat stream, parsing cipher tanda tangan, penyematan `poToken`, registrasi URL proksi. |
| `crates/nada-server/src/bg_engine.rs` | Mesin BotGuard & JS | `BgEngine`, `CallbackBridge` terautentikasi (`tiny_http`), `QuickJsHost` (`rquickjs`), `WebView2JsHost` (`wry`), patching `base.js`. |
| `crates/nada-web/src/` | Web-UI Rust WASM | Web-UI Leptos 0.7 CSR (`main.rs`, `api.rs`, `browser.rs`, `storage.rs`, `icons.rs`) + `style.css` (iLaras v2.0 + Glisse Liquid Glass). `MediaSourcePlan` (pemilihan audio-only / muxed / DASH terpisah) didefinisikan di `main.rs`. |
| `src-tauri/src/main.rs` | Titik Masuk Biner | Atribut `windows_subsystem = "windows"` pada rilis dan pemanggilan `nada::run()`. |
| `src-tauri/src/lib.rs` | Host Desktop | Entry `run()`, konfigurasi viewport `eframe::run_native` (lebar tetap 430 px, borderless, transparan), menu `tray-icon`, perilaku close-to-tray, run-at-startup, listener `wake.port`. |
| `src-tauri/src/remote.rs` | Fasad Backend Desktop | `DesktopBackend` (`nada-server` in-process secara default, atau thin client `NADA_SERVER_URL` dengan `NADA_AUTH_TOKEN` opsional), `RemoteBackend` yang memanggil `/api/*`, resolusi URL stream. |
| `src-tauri/src/ui.rs` | Antarmuka Native | `NadaApp` kanonis (`eframe::App`), token iLaras v2.0 + Glisse, pencarian 4-tab (`Lagu\|Video\|Album\|Artis`) yang berubah menjadi tombol Kembali kontekstual (`NavEntry`), halaman detail Album & Artis dengan transisi `SharedHero`, header *auto-collapse*, queue drawer *slide-in* dengan Autoplay, pemilih kualitas adaptif, `paint_video_skeleton` shimmer, HUD video inline/PiP/fullscreen 2-baris, pintasan keyboard, dialog tutup. |
| `docs/DESIGN_SYSTEM.md` | Sistem Desain Lintas Platform | Spesifikasi kanonis token 3-lapis (Rust `egui` ↔ CSS `:root`), skala tipografi/radius, 19 ikon vektor, matriks state komponen, koreografi animasi, dan checklist paritas Desktop-ke-Web. |
| `src-tauri/src/media.rs` | Mesin Pemutaran Media | `MediaEngine`, `HttpRangeSource`, pemutar audio `rodio`/`symphonia`, dekoder video `rust_h264`, sinkronisasi `AudioClock`. |
| `src-tauri/build.rs` | Skrip Build | Resolusi `NADA_JNN_KEY` (env atau `.env`) serta penyematan ikon PE Windows (`winres`). |
| `Cargo.toml` | Manifes Workspace | Workspace 4 crate (`nada-core`, `nada-server`, `nada-web`, `src-tauri`), versi workspace `0.3.0`, `rustypipe` di-pin ke `github.com/AnandaAp/rustypipe` (`rev = 71712e4`), profil rilis (`opt-level = "s"`, `lto = true`, `strip = true`, `panic = "abort"`, `codegen-units = 1`). |
| `src-tauri/tests/` | Pengujian Integrasi | Pengujian E2E proksi (`e2e_proxy.rs`) dan transport `rustypipe` (`rustypipe_visitor_data.rs`). |
| `.github/workflows/ci.yml` | GitHub Actions CI | CI multi-target: tes & cek Windows Desktop+Server, Linux/Termux Server, serta WASM Web-UI `trunk build --release` (`CARGO_PROFILE_RELEASE_STRIP=none`). |
| `.github/workflows/release.yml` | GitHub Actions Release | Menjalankan gerbang CI, membangun & menandatangani biner Windows, installer NSIS, portable zip, manifes WinGet, dan `SHA256SUMS.txt`. |

---

### 4. Antarmuka Backend Internal (`Backend` & `MediaEngine`)

`Backend` berada di `crates/nada-server/src/lib.rs` dan di-re-export oleh crate desktop. Komunikasi antara UI dan backend berjalan langsung di Rust melalui `Tokio` (`rt.spawn(...)`) dan saluran `mpsc` (`AsyncEvent`):
- `Backend::home_section(&self, section: &str)` (`"community"`, `"releases"`, `"indonesia"`, `"international"`)
- `Backend::collection_tracks(&self, id: &str, kind: &str)` (`"album"`, `"playlist"`)
- `Backend::album_detail(&self, id: &str)`
- `Backend::artist_detail(&self, id: &str)`
- `Backend::search(&self, query: &str, kind: &str)` (`"tracks"`, `"videos"`)
- `Backend::search_albums(&self, query: &str)`
- `Backend::search_artists(&self, query: &str)`
- `Backend::streams(&self, video_id: &str)` (mengembalikan tautan proksi lokal `http://127.0.0.1:{port}/s/{token}`)
- `Backend::radio(&self, video_id: &str)`
- `MediaEngine::{play, set_paused, seek, set_volume, stop, snapshot}`: Saluran perintah pemutaran asinkron dan `MediaSnapshot` bersama untuk render UI.

Dalam mode thin client, `DesktopBackend` (`src-tauri/src/remote.rs`) memetakan operasi yang sama ke `GET /api/home`, `/api/collection`, `/api/album`, `/api/artist`, `/api/search`, `/api/search/albums`, `/api/search/artists`, `/api/streams`, dan `/api/radio` pada `NADA_SERVER_URL`, dengan header `Authorization: Bearer <NADA_AUTH_TOKEN>` bila token diatur.

---

### 5. Protokol Verifikasi & Pengujian

Semua perubahan kode wajib diverifikasi hanya melalui GitHub Actions. Perubahan khusus markdown dikecualikan (lihat di bawah). **Jangan** menjalankan `cargo build` / `test` / `check` / `run` secara lokal di komputer pengembangan ini, dan jangan pernah menganggap output Rust lokal sebagai bukti penerimaan. Jaga repositori bebas dari cache build `target/` lokal.

- **Verifikasi hanya lewat CI (perubahan kode)**: [.github/workflows/ci.yml](.github/workflows/ci.yml) dipicu oleh `workflow_call`, `workflow_dispatch`, `push` ke `main`/`feat/**`, dan `pull_request` ke `main`. Push perubahan atau buka PR ke `main` agar CI berjalan; `workflow_dispatch` tetap tersedia untuk memverifikasi kode secara manual bila diperlukan.
- **Perubahan khusus markdown dikecualikan**: perubahan pada `README.md`, `AGENT.md`, dan `docs/**` tidak memerlukan run GitHub Actions. `paths-ignore` sengaja mengabaikan `**.md` dan `docs/**`, sehingga CI memang tidak dipicu untuk perubahan tersebut.
- **Job wajib**: Ketiganya harus lulus untuk commit yang tepat:
  - `Test & Verify (Windows Desktop + Server)`: `cargo test -p nada-core -p nada-server -p nada` dan `cargo check --release -p nada -p nada-server`
  - `Test & Verify (Linux/Termux Server)`: `cargo test -p nada-core -p nada-server` dan `cargo check --release -p nada-server`
  - `Build & Verify (Rust WASM Web-UI)`: `cargo check` untuk `wasm32-unknown-unknown` dan `trunk build --release`
- **Memeriksa hasil**: `gh run list --commit <sha>` (atau `gh run list --workflow=ci.yml`), lalu `gh run view <run-id>`.
- **Kriteria lolos**: Run CI untuk commit tersebut melaporkan `0 failed` pada ketiga job.
- **Pemeriksaan kebersihan**: Pastikan `git status --porcelain` hanya memuat berkas yang memang dimaksudkan untuk diubah, tanpa artefak liar atau cache `target/` lokal.
- **Sinkronisasi dokumentasi saat bump version**: Setiap kali melakukan bump version, selalu review `README.md` dan `AGENT.md` lalu perbarui seperlunya jika ada perubahan baru pada rilis/perubahan terbaru.

---

### 6. Pembaruan Catatan Rilis

Saat sebuah rilis GitHub sudah dipublikasikan dan commit baru masuk ke `main`, perbarui deskripsi rilis dengan menambahkan bagian pasca-rilis yang singkat; jangan pernah mengganti isi yang sudah ada.

- **Pemicu**: gunakan aturan ini saat diminta memperbarui deskripsi rilis yang sudah dipublikasikan (misalnya setelah commit masuk pasca-tag), atau saat rilis yang ada perlu mencerminkan pekerjaan setelahnya.
- **Pertahankan dan tambahkan**: jaga isi rilis, daftar aset, dan catatan yang ada tetap utuh. Tambahkan, jangan ganti, dengan bagian berjudul `Pembaruan pasca-rilis (setelah <tag>)`. Edit dengan `gh release edit <tag> --notes-file <file>` dan verifikasi dengan `gh release view <tag>`.
- **Tentukan batas**: tentukan commit/tanggal tag dengan `git rev-parse <tag>^{commit}` dan `publishedAt` rilis; ringkas hanya commit setelahnya (`git log <tag>..main`).
- **Sertakan hanya perubahan `feat`/`fix` yang bermakna** dan memengaruhi pengguna atau perilaku.
- **Kecualikan** perubahan khusus markdown/dokumen, CI, test, chore/dependency, dan commit gaya saja; tanpa komentar atau noise.
- **Nyatakan catatan biner**: perubahan pasca-tag **tidak termasuk dalam biner rilis** untuk tag tersebut.
- Jaga bagian tetap singkat dan faktual; tanpa bahasa pemasaran.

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
