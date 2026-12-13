# Nada Design System — iLaras v2.0 + Glisse Liquid Glass

> **Canonical Cross-Platform UI/UX Specification (Desktop Native `egui` & Rust WASM `Leptos` Web-UI)**  
> Reference Implementation: [`src-tauri/src/ui.rs`](../src-tauri/src/ui.rs) • Web Target: [`crates/nada-web/`](../crates/nada-web/)

[English](#english) • [Bahasa Indonesia](#bahasa-indonesia)

---

<a name="english"></a>

## English

### 1. Design Philosophy & Cross-Platform Parity Mandate

Nada's interface combines two complementary design languages:

1. **iLaras v2.0 (Warm Indonesian Studio Palette)**: Deep obsidian studio surfaces (`#111110`, `#181820`, `#22222b`) paired with warm Gamelan brass (`#d97706`), gold (`#f59e0b`), terracotta (`#d65a38`), and jade (`#10b981`) status accents.
2. **Glisse Liquid Glass (Tactile Translucent Chrome & Fluid Motion)**: Apple-inspired floating glass layers with dual drop shadows, outer specular rims, inner catchlights, instant pointer-down feedback, interruptible cubic ease-out / spring motion, and shared-element hero transitions.

#### Cross-Platform Parity Mandate
- **Single Source of Visual Truth**: The Windows Native Desktop UI (`src-tauri/src/ui.rs`) is the canonical reference.
- **Zero Drift Across Platforms**: `crates/nada-web` (and any future client surface) **must** match the Desktop UI in color tokens, typography hierarchy, iconography, component anatomy, navigation flows, motion curves, loading skeletons, and keyboard shortcuts. Never invent divergent layouts, raw browser controls, or unstyled Unicode symbols on Web.

---

### 2. Three-Layer Token Architecture

#### 2.1 Layer 1 & 2 — Primitive & Semantic Color Tokens

| Semantic Token | Desktop Rust (`src-tauri/src/ui.rs`) | Hex / RGBA Value | Web CSS Custom Property (`:root`) | Primary Usage |
|---|---|---|---|---|
| **Canvas Studio** | `BG_STUDIO` | `#111110` (`rgb(17, 17, 16)`, window alpha `195/255`) | `--bg-studio: #111110;` | Root app background & translucent central canvas |
| **Surface Panel** | `SURFACE_PANEL` | `#181820` (`rgb(24, 24, 32)`) | `--surface-panel: #181820;` | Search input well, segmented tab track, skeleton base |
| **Surface Card** | `SURFACE_CARD` | `#22222b` (`rgb(34, 34, 43)`) | `--surface-card: #22222b;` | Cards, cover placeholders, inactive switch track |
| **Card Idle / Hover** | `rgb(24,25,33)` → `rgb(38,39,50)` | `#181921` → `#262732` | `--card-bg: #181921; --card-bg-hover: #262732;` | Home shelf cards, Artist album & similar-artist cards |
| **Text Primary** | `TEXT_MAIN` | `#f5f5f7` (`rgb(245, 245, 247)`) | `--text-main: #f5f5f7;` | Titles, active labels, primary icons, slider knob |
| **Text Muted** | `TEXT_MUTED` | `#acacb6` (`rgb(172, 172, 182)`) | `--text-muted: #acacb6;` | Artist subtitles, inactive ghost icons, secondary metadata |
| **Text Dimmed** | `TEXT_DIMMED` | `#94949e` (`rgb(148, 148, 158)`) | `--text-dimmed: #94949e;` | Timestamps, empty states, descriptions, year/type captions |
| **Accent Brass** | `ACCENT_BRASS` | `#d97706` (`rgb(217, 119, 6)`) | `--accent-brass: #d97706;` | Primary Play/Pause FAB, CTAs (`Putar Semua`/`Putar Populer`), slider fill |
| **Accent Gold** | `ACCENT_GOLD` | `#f59e0b` (`rgb(245, 158, 11)`) | `--accent-gold: #f59e0b;` | Brand period (`nada.`), clickable artist links, active playing title, buffering pulse |
| **Glass Terracotta** | `GLASS_TERRACOTTA` | `#d65a38` (`rgb(214, 90, 56)`) | `--glass-terracotta: #d65a38;` | Sliding active pill inside the 4-tab search segmented control |
| **Status Jade** | `STATUS_JADE` | `#10b981` (`rgb(16, 185, 129)`) | `--status-jade: #10b981;` | Active Video toggle tint, active Autoplay switch |

#### 2.2 Layer 2 — Glisse Liquid Glass Material Tokens

> **Note on Alpha Encoding**: Desktop `egui` uses **premultiplied RGBA** (`Color32::from_rgba_premultiplied(r, g, b, a)` where `r,g,b <= a`) to prevent additive white bloom. Web CSS uses standard **straight (unmultiplied) `rgba()`** paired with `backdrop-filter: blur(22px) saturate(150%)`.

| Material Token | Desktop `egui` Definition | Straight CSS Equivalent (`crates/nada-web/style.css`) | Role |
|---|---|---|---|
| `GLASS_BASE` | `from_rgba_premultiplied(28, 28, 34, 195)` | `--glass-base: rgba(37, 37, 45, 0.76);` | Resting glass button & pill fill |
| `GLASS_HOVER` | `from_rgba_premultiplied(48, 48, 58, 225)` | `--glass-hover: rgba(54, 54, 66, 0.88);` | Hovered/pressed glass button fill |
| `GLASS_EDGE` | `from_rgba_premultiplied(22, 22, 22, 22)` | `--glass-edge: rgba(255, 255, 255, 0.09);` | `1px` outer border on glass controls |
| `GLASS_RIM_LIGHT` | `from_rgba_premultiplied(34, 33, 32, 34)` | `--glass-rim-light: rgba(255, 248, 240, 0.14);` | `1px` inset top/inner specular catchlight |
| **Floating Glass Panel** (`paint_floating_glass`) | Fill `rgba_unmultiplied(20, 21, 30, 238)` + outer stroke `rgba(255,255,255,38)` + inner `1px` inset stroke `rgba(255,255,255,14)` + dual drop shadows (`y+2 a=96`, `y+4 a=64`) | `--floating-glass-bg: rgba(20, 21, 30, 0.93);`<br>`--floating-glass-border: rgba(255, 255, 255, 0.15);`<br>`--floating-glass-shadow: inset 0 0 0 1px rgba(255,255,255,0.055), 0 2px 4px rgba(0,0,0,0.38), 0 6px 16px rgba(0,0,0,0.25);` | Floating Top Header (`r=18`), Floating Player Dock (`r=18`), Dialogs |
| **Fullscreen / PiP Obsidian HUD** | Fill `rgba_unmultiplied(18, 18, 23, 206..214)` + stroke `rgba(255,255,255,38..40)` + top specular line `rgba(255,255,255,36)` | `--hud-glass-bg: rgba(18, 18, 23, 0.84);`<br>`--hud-glass-border: rgba(255, 255, 255, 0.16);` | Fullscreen 2-row HUD (`r=22`) & PiP control pill (`r=24`) |

#### 2.3 Layer 3 — Component CSS Variable Starter (`crates/nada-web/style.css`)

```css
:root {
  /* Layer 1 & 2: Semantic Palette */
  --bg-studio: #111110;
  --surface-panel: #181820;
  --surface-card: #22222b;
  --card-bg: #181921;
  --card-bg-hover: #262732;
  --card-border: rgba(255, 255, 255, 0.055);
  --card-border-hover: rgba(245, 158, 11, 0.37);

  --text-main: #f5f5f7;
  --text-muted: #acacb6;
  --text-dimmed: #94949e;

  --accent-brass: #d97706;
  --accent-gold: #f59e0b;
  --glass-terracotta: #d65a38;
  --status-jade: #10b981;

  /* Layer 2: Glisse Liquid Glass */
  --glass-base: rgba(37, 37, 45, 0.76);
  --glass-hover: rgba(54, 54, 66, 0.88);
  --glass-edge: rgba(255, 255, 255, 0.09);
  --glass-rim-light: rgba(255, 248, 240, 0.14);
  --floating-glass-bg: rgba(20, 21, 30, 0.93);
  --floating-glass-border: rgba(255, 255, 255, 0.15);
  --hud-glass-bg: rgba(18, 18, 23, 0.84);

  /* Layer 3: Radii, Spacing & Motion */
  --radius-thumb: 8px;
  --radius-row: 10px;
  --radius-card: 12px;
  --radius-stage: 12px;
  --radius-capsule: 16px;
  --radius-panel: 18px;
  --radius-hud: 22px;
  --radius-pill: 9999px;

  --ease-out-cubic: cubic-bezier(0.22, 1, 0.36, 1);
  --dur-press: 90ms;
  --dur-hover: 120ms;
  --dur-tab: 180ms;
  --dur-header: 220ms;
  --dur-drawer: 220ms;
  --dur-stage: 240ms;
  --dur-hero: 340ms;
}
```

---

### 3. Viewport Geometry, Typography & Spacing Scale

#### 3.1 Viewport & Layout Geometry
- **Desktop Reference Viewport**: Fixed width `430px`, minimum height `520px`, default height `640px`, borderless translucent outer frame (`CornerRadius = 12px`), `30px` custom draggable titlebar at top, `5px` resize grip at bottom.
- **Web Layout Alignment**:
  - Content column & floating chrome must preserve Desktop's compact proportions and visual rhythm:
    - Floating Top Header inset: `10px` horizontal margin (`width = viewport - 20px` on mobile/compact; centered max-width container on wide desktop browsers), `14px × 10px` inner padding, `CornerRadius = 18px`.
    - Main Scroll Body: `14px` horizontal padding, top clearance dynamically matching `header_height`, bottom scroll clearance `146px` so the last row scrolls completely clear of the floating player dock.
    - Floating Bottom Dock: anchored `10px` above bottom edge, `width = viewport - 20px` (matching header width), `CornerRadius = 18px`, with the 16:9 Inline Video Stage stacked `10px` directly above the dock inside the same floating column.

#### 3.2 Typography Scale
- **Font Stack**:
  - Desktop: `Segoe UI` (`segoeui.ttf`) with `Tahoma`/`Arial` (Arabic), `Yu Gothic` (Japanese), and `Microsoft YaHei` (Chinese) fallbacks.
  - Web: `-apple-system, BlinkMacSystemFont, "Segoe UI", Inter, Roboto, system-ui, sans-serif`; timestamps use `ui-monospace, SFMono-Regular, Consolas, monospace` with `font-variant-numeric: tabular-nums`.

| Role | Size | Weight | Color | Tracking / Notes |
|---|---|---|---|---|
| **Brand Wordmark (`nada.`)** | `19px` | Bold (`700`) | `TEXT_MAIN` + `ACCENT_GOLD` dot | Tight, single-line |
| **Page / Hero Title** (Discover, Artist Name, Collection) | `18px` | Bold (`700`) | `TEXT_MAIN` | Wraps up to 2 lines on detail hero |
| **Album Hero Title** | `16.5px` | Bold (`700`) | `TEXT_MAIN` | Wraps cleanly |
| **Section Header** (`Lagu Populer`, `Album & Single`, Shelf Title) | `14.5px–15px` | Bold (`700`) | `TEXT_MAIN` | Paired with `11.5px` `TEXT_DIMMED` subtitle |
| **Track / Row Title & Dock Title** | `13px` | Semibold/Bold (`600–700`) | `TEXT_MAIN` (`ACCENT_GOLD` when playing) | Single-line truncated (`text-overflow: ellipsis`) |
| **Button / CTA Label** | `12px` | Semibold (`600`) | Variant `fg` | Centered, `white-space: nowrap` |
| **Card Title** | `11.5px–12px` | Bold (`700`) | `TEXT_MAIN` | Single-line truncated |
| **Row Subtitle / Artist Name** | `11.5px` | Regular (`400`, `600` if link) | `TEXT_MUTED` (`ACCENT_GOLD` on Album Hero) | Underline on hover when clickable artist |
| **Monospace Timestamps & Quality Badge** | `11px` | Regular/Medium | `TEXT_MAIN` / `TEXT_DIMMED` | Tabular numerals (`0:00`) |
| **Eyebrow (`DISCOVER`) & Micro Metadata** | `10px–10.5px` | Bold (`700`) / Regular | `ACCENT_GOLD` / `TEXT_DIMMED` | Uppercase `+0.08em` tracking for eyebrow |

---

### 4. Vector Iconography (`IconKind`)

All icons are crisp geometric vector strokes (`stroke-width: clamp(1.4px, size * 0.115, 2.2px)`, rounded caps and joins). **Never** use raw Unicode glyphs (`▶`, `⏸`, `✕`, `🔍`) inside buttons — font metrics shift baseline alignment across OSes (causing off-center triangles).

| `IconKind` | Visual Geometry | Used In |
|---|---|---|
| `Search` | Magnifying glass circle + angled handle | Search input submit button |
| `Clear` | Symmetric `×` cross | Clear search input, Close PiP, Close Queue drawer, Remove queue item |
| `Minimize` | Horizontal dash `—` | Custom window titlebar |
| `Home` | Pitched roof + house body | Top-right of floating header |
| `Refresh` | `270°` circular arc + arrowhead (spins `360°` once on click, tilts on hover) | Right side of header tab row; on detail screens it reloads the open Album/Artist/Collection in place |
| `Back` | Left arrow (shaft + chevron head) | Header Back button (icon + label) |
| `Prev` / `Next` | Vertical bar + solid skip triangle | Player dock & Fullscreen HUD |
| `Play` | Optically centered right-pointing filled triangle (`x + 0.08r` optical offset) | Dock `40×40` FAB, PiP `36×36`, Fullscreen `36×36`, `Putar Semua` / `Putar Populer` CTAs |
| `Pause` | Twin rounded vertical bars | Dock, PiP, Fullscreen HUD |
| `Loading` | Rotating `250°` arc spinner (`t * 6.0 rad/s`) | Play FAB while `loading == true` |
| `Repeat` / `RepeatOne` | Dual horizontal loop arrows (+ `1` badge for `RepeatOne`) | Player dock bottom row |
| `Shuffle` | Crossing diagonal arrows | Player dock bottom row |
| `Queue` | Three stacked horizontal lines | Player dock bottom-right |
| `Pip` | Outer 16:9 frame + solid bottom-right inset rectangle | Inline video stage & Fullscreen HUD |
| `Fullscreen` / `ExitFullscreen` | Four outward corner brackets / four inward corner brackets | Inline video stage, PiP pill, Fullscreen HUD |
| `Volume` / `VolumeMuted` | Speaker cone + acoustic wave arcs (or `×` mute cross) | Player dock & Fullscreen HUD |

---

### 5. Component Specifications & Interactive States

#### 5.1 Glisse Buttons (`GlisseVariant`)
- **Shape**: Pill (`border-radius: 9999px`, i.e., `height / 2`).
- **Tactile Press Physics**: Pointer-down immediately shrinks the painted bounds by `1.4px` (`transform: scale(0.96)`) over `90ms`; hover transitions over `130ms`.
- **4 Variants**:
  1. `Ghost`: Transparent resting → `rgba(255,255,255,0.09..0.15)` hover/press, `TEXT_MUTED` → `TEXT_MAIN`.
  2. `Glass`: `GLASS_BASE` → `GLASS_HOVER`, `1px` `GLASS_EDGE` border + `0.6px` `GLASS_RIM_LIGHT` inner bezel, soft drop shadow (`y+2, rgba(0,0,0,0.22)`).
  3. `Filled(tint)`: Solid `ACCENT_BRASS` (darkens `18%` on press, brightens `10%` on hover), dark ink foreground `rgb(17,14,10)` for high contrast, inner top catchlight + drop shadow.
  4. `ActiveTint(tint)`: Translucent tinted fill (`tint @ 18%..26%` alpha) + `1px` `tint @ 55%` border + `tint` foreground (used for active Repeat, Shuffle, Queue, PiP, and `STATUS_JADE` Video toggle).
- **Icon + Text CTA (`glisse_icon_text_button`)**: Measures `[11px vector icon + 6px gap + 12px label]` as a single combined block and centers it horizontally & vertically inside the pill (`Putar Semua` = `124×30`, `Putar Populer` = `134×30`).

#### 5.2 Floating Top Header (`render_header`)
1. **Row 1 — Brand & Home**: `"nada"` (`TEXT_MAIN`) + `"."` (`ACCENT_GOLD`) on left; `28×28` `Ghost` Home icon button on right.
2. **Row 2 — Search Bar**: `SURFACE_PANEL` pill (`height: 36px`, `r=18`, `1px` `rgba(255,255,255,0.08)` stroke), placeholder `"Cari lagu atau video…"` (`TEXT_DIMMED`), inline `Clear` (`26×26`) when non-empty, `Search` (`26×26`) on right.
3. **Row 3 — Contextual Navigation Bar + Refresh**:
   - **Browse/Search Mode**: 4-tab segmented capsule (`SURFACE_PANEL`, `r=16`, `3px` inner padding) containing **`Lagu` (`54×24`) | `Video` (`56×24`) | `Album` (`58×24`) | `Artis` (`54×24`)** with a continuous sliding `GLASS_TERRACOTTA` pill (`r=12`, `180ms`).
   - **Detail Mode (`Album`, `Artist`, `Collection`)**: Smoothly morphs (`200ms` cross-fade + `8px` horizontal settle) into a content-sized `Glass` icon + text Back button (`30px` tall, width ≈ `6.4px × chars + 48px`, vector `Back` arrow — never a Unicode `←`) labeled contextually from `nav_history`; tapping it also flies the detail hero image back to its origin (`340ms`):
     - `Kembali ke Beranda`
     - `Kembali ke Pencarian`
     - `Kembali ke Album`
     - `Kembali ke Artis`
     - `Kembali ke Koleksi`
   - **Refresh semantics**: on Album/Artist/Collection screens the Refresh button re-fetches the open screen in place (`reload_detail`); it must never navigate back.
   - **Hover/press micro-interactions**: `Home` lifts and pops (`+14%` scale, `-0.9px` lift) on hover and settles on press; `Refresh` tilts on hover and spins `360°` (`600ms` cubic ease-out) on click.
   - **Right Slot**: `28×28` `Ghost` `Refresh` button.
4. **Scroll Auto-Collapse**: Scrolling down (`delta > 6px && scroll_y > 48px`) slides the floating header upward out of view (`220ms` cubic ease-out) unless inline video is open or search input is focused; scrolling up (`delta < -6px` or `scroll_y <= 12px`) expands it immediately.

#### 5.3 Studio Slider (`studio_slider`)
- Hit box: `height: 18px`, `cursor: pointer`, direct 1:1 pointer tracking on click and drag.
- Track: centered `3.0px` height resting → expands to `4.5px` on hover/drag (`120ms`), background `rgba(255,255,255,0.095)`, active fill `ACCENT_BRASS`.
- Thumb: `TEXT_MAIN` circle with `1.2px` `ACCENT_BRASS` stroke (`radius: 3.6px` resting → `5.6px` active) + `3px` outer `ACCENT_BRASS` halo (`alpha: 0.19`) when hovered/dragged.

#### 5.4 Content Cards, List Rows & Detail Views
- **Home Shelf Card**: `122×162px` (`r=12`), `8px` padding, `106×106px` cover (`r=8`), title (`12px` bold) + clickable artist (`10.5px` `TEXT_MUTED`, underline on hover). Hover smoothly interpolates background `#181921 → #262732` and border `rgba(255,255,255,0.055) → rgba(245,158,11,0.37)` (`120ms`). Loading state shows 3 pulsing bone skeleton cards (`sin(t * 3.2 - i * 0.65)`).
- **Track / Album / Artist List Rows**: Full width, `56px–60px` height (`r=10`), hover fill `rgba(40,42,54,0.82)` (`120ms`), `44px–48px` thumbnail (`r=8` for tracks/albums, **`r=50%` circle** for artists), middle title + subtitle stack, right duration (`11px` dimmed) on tracks. Active playing track row gets subtle warm highlight and `ACCENT_GOLD` title. Right-click (or `⋯` menu on touch/web) offers `Putar Sekarang`, `Putar Selanjutnya`, `Tambah ke Antrean`.
- **Album Detail View**: `88×88px` cover (`r=12`), `16.5px` title, clickable `ACCENT_GOLD` artist name (navigates to Artist View with shared hero transition), `"{Type} • {Year} • {N} lagu"` caption, `Putar Semua` (`124×30` `Filled(ACCENT_BRASS)`), followed by tracklist.
- **Artist Detail View**: `76×76px` circular avatar (`r=38`), `18px` artist name, `ACCENT_GOLD` subscriber count (`format_subscriber_count`), `Putar Populer` (`134×30` `Filled(ACCENT_BRASS)`), optional 180-char bio, **Lagu Populer** tracklist, **Album & Single** horizontal carousel (`118×156` cards), and **Artis Serupa** horizontal carousel (`100×128` cards with `76×76` circular avatars).

#### 5.5 Video Surfaces, Skeleton Shimmer & Floating Player Dock
- **Ambient Video Blur Scrim**: When inline video is active, a downsampled 20×12 box-blurred cover/video texture + dark veil (`rgba(10,11,16,0.54)`) fills the viewport behind the dock and **intercepts all background pointer clicks** so tracks underneath cannot be accidentally clicked.
- **Video Skeleton & Buffering Shimmer (`paint_video_skeleton`)**:
  - Triggered whenever `loading == true` or no decoded video frame has arrived yet (`160ms` fade-in, `220ms` fade-out).
  - **Initial Load (no frame yet)**: `#14151d` base (`alpha 0.89`) + sweeping diagonal highlight band (`width: 42%`, `skew: 28%`, `period: 1.45s`, peak `rgba(255,255,255,0.125)`) + centered `144×32` dark glass pill (`"Memuat video…"` with pulsing `ACCENT_GOLD` dot).
  - **Mid-Playback Buffering / Quality Switch (frame exists)**: Keeps the last video frame visible underneath (never flashes black!), overlays a translucent veil (`rgba(10,10,15,0.50)`) + diagonal shimmer + `"Buffering…"` glass pill.
- **Inline Video Stage**: 16:9 rounded frame (`r=12`, max height `242px` on 430px column), `240ms` expand/collapse. Overlays top-left Quality Menu Pill (`Auto · 720p`, `1080p`, `720p`, `480p`, `360p`) and top-right `32×32` `Glass` PiP & Fullscreen buttons.
- **Picture-in-Picture (PiP) HUD**: Centered floating obsidian pill (`132×48`, `r=24`) at bottom (`32px` from bottom), symmetrically ordered **`[Fullscreen 32×32 Glass]` · `[Play/Pause 36×36 Filled(ACCENT_BRASS)]` · `[Close 32×32 Glass]`**, `160ms/240ms` fade + `8px` slide on hover or pause.
- **Fullscreen Video HUD**:
  - Bottom `150px` vertical gradient vignette (`transparent → rgba(0,0,0,0.53)`) for text vibrancy over bright scenes.
  - 2-row floating obsidian glass capsule (`width: clamp(420px, vw - 64px, 740px)`, `height: 84px`, `r=22`, soft drop shadow + top specular highlight line), `180ms` enter / `280ms` exit + `14px` vertical slide, **auto-hiding after `2.6s` of idle pointer** during playback.
  - **Row 1**: `[cur time 40px]` + `[full-width studio_slider]` + `[dur time 40px]`.
  - **Row 2 (3-zone symmetric)**: Left = Track Title & Artist (truncated); Center = **`[Prev 30] · [Play/Pause 36 ACCENT_BRASS] · [Next 30]`** (mathematically centered); Right = `[Mute 28 + Volume slider 56px]` (when `bar_w >= 540px`) + `[Quality Menu Pill]` + `[PiP 30]` + `[Exit Fullscreen 30]`.
  - Canvas gestures: single-click toggles Play/Pause; double-click exits Fullscreen; right-click opens context menu (PiP, Exit Fullscreen, Video Quality).
- **Floating Player Dock (`render_player_dock`)**:
  - Row 1: `[cur time]` + `[seekbar studio_slider]` + `[dur time]`.
  - Row 2: `44×44` album art (`r=8` + subtle catchlight border) + Title (`13px` bold) & Artist (`11.5px` muted) on left; `[Prev 34] · [Play/Pause/Loading 40 Filled(ACCENT_BRASS)] · [Next 34]` on right.
  - Row 3: `[Repeat 30×28]` + `[Shuffle 30×28]` on left; `[Video pill (STATUS_JADE when active)]` in center; `[Mute + 72px Volume slider]` + `[Queue 30×28]` on right.

#### 5.6 Overlays (Queue Drawer, Dialogs, Toast)
- **Queue Drawer**: Dimming backdrop scrim (`rgba(0,0,0,0.55)`) + right-anchored sliding glass sheet (`width: min(332px, vw - 36px)`, `220ms` cubic ease-out slide from right), header (`Antrean` + track count + `×` close), scrollable active queue + `"Diputar Berikutnya (Autoplay)"` list, and sticky bottom **Autoplay Toggle Switch** (`40×22` pill track interpolating `SURFACE_CARD → STATUS_JADE` over `160ms` with sliding white thumb).
- **Toast Notification**: Floating capsule above dock (`180ms` fade + upward slide), auto-dismissing cleanly without layout shift.

---

### 6. Motion Choreography & Web Parity Roadmap

#### 6.1 Canonical Motion Table

| Transition | Duration | Curve | Properties Animated |
|---|---|---|---|
| Button Press (`press_t`) | `90ms` | Linear / Ease-out | Scale `1.0 → 0.96` (`1.4px` inset), fill brightness |
| Hover Highlight (`hover_t`) | `120ms–130ms` | Ease-out | Background color, border tint, slider track/knob radius |
| Autoplay Switch (`sw_t`) | `160ms` | Cubic ease-out | Track color (`SURFACE_CARD ↔ STATUS_JADE`), thumb X |
| Search Segmented Pill (`tab_pos`) | `180ms` | Cubic ease-out | Sliding `GLASS_TERRACOTTA` pill `left` & `right` across 4 tabs |
| View Content Settle (`view_anim_at`) | `180ms` | Cubic ease-out | `+10px → 0px` vertical settle |
| Dialog & Toast (`close_dialog`, `toast`) | `180ms` | Cubic ease-out | Opacity + `14px` vertical slide + scrim alpha |
| Header Tab ↔ Back Button Morph | `200ms` | Cubic ease-out | Opacity cross-fade + `8px` horizontal slide |
| Header Scroll Collapse & Queue Drawer | `220ms` | Cubic ease-out | Header Y translation; Drawer X translation + scrim alpha |
| Inline Video Stage (`video_stage_anim`) | `240ms` | Cubic ease-out | Clip height `0 ↔ 16:9` (keeping inner video un-squished) + blur scrim alpha |
| **Shared Hero (`SharedHero`) — Artist & Album, forward** | **`340ms`** | **Cubic ease-out** | **Flying cover/avatar `Rect` (`source_rect → 76×76 artist / 88×88 album hero`) + corner radius (`8/12/24/38px → 38px artist, 12px album`) on foreground layer + title/profile fade/slide** (use CSS View Transitions API / FLIP on Web) |
| **Shared Hero reverse (`BackHero`) on Kembali** | **`340ms`** | **Cubic ease-out** | **Detail hero image flies back to the exact origin rect/radius it came from (origin stored per `NavEntry`)** |
| Image fade-in (`image_fade_alpha`) | `280ms` | Cubic ease-out | Any cover/avatar/thumbnail fades from transparent on first paint so changed art never pops in; revisits stay opaque |
| Refresh spin / Home pop | `600ms` / `120ms` | Cubic ease-out | Refresh glyph rotation `0 → 360°` on click; Home icon scale/lift on hover & press |

#### 6.2 Web-UI Alignment Checklist (`crates/nada-web`)
When updating `crates/nada-web` toward 100% parity with Desktop, verify each item below:
- [ ] **Header Structure**: Move the 4-tab segmented control (`Lagu | Video | Album | Artis` with sliding `GLASS_TERRACOTTA` pill) into the floating top header, morphing into the contextual `← Kembali ke …` button with `nav_history` stack on `Album`, `Artist`, and `Collection` screens, plus scroll auto-collapse.
- [ ] **Shared Artist Hero Transition**: Animate the clicked artist avatar/cover smoothly into the `76×76` circular Artist Hero avatar using the browser View Transitions API (`document.startViewTransition`) or FLIP bounding-rect interpolation (`340ms` `--ease-out-cubic`).
- [ ] **Custom Fullscreen & PiP HUD**: Replace raw browser `<video controls>` in fullscreen with Nada's 2-row floating obsidian Liquid Glass HUD (including inline quality selector pill and `2.6s` idle auto-hide).
- [ ] **Diagonal Video Skeleton Shimmer**: Match `paint_video_skeleton` (`1.45s` skewed shimmer sweep + `"Memuat video…"` / `"Buffering…"` pulsing gold-dot pill while preserving the last video frame during buffering).
- [ ] **Track Context Actions**: Provide `Putar Sekarang`, `Putar Selanjutnya`, and `Tambah ke Antrean` on track rows and queue Autoplay items.
- [ ] **Token & Button Parity**: Sync `:root` CSS variables in `crates/nada-web/style.css` to Section 2.3 and ensure all CTA buttons (`Putar Semua`, `Putar Populer`) use inline SVG vector `Play` icons with centered optical alignment.

---

<a name="bahasa-indonesia"></a>

## Bahasa Indonesia

### 1. Filosofi Desain & Mandat Keselarasan Lintas Platform

Sistem desain Nada memadukan dua bahasa visual utama:

1. **iLaras v2.0 (Palet Studio Gelap Hangat)**: Kanvas obsidian pekat (`#111110`, `#181820`, `#22222b`) dengan aksen kuningan gamelan (`#d97706`), emas (`#f59e0b`), terakota (`#d65a38`), dan giok status (`#10b981`).
2. **Glisse Liquid Glass (Material Kaca Mengambang & Gerak Fisik Halus)**: Panel kaca translusen berlapis bayangan ganda dan garis pantul cahaya (*specular rim*), respons sentuh/klik seketika (`90ms`), kurva gerak *cubic ease-out* yang dapat diinterupsi kapan saja, serta transisi *shared-element hero*.

#### Mandat Keselarasan Platform (Desktop = Web-UI)
- **Satu Acuan Visual Utama**: Aplikasi Desktop Native (`src-tauri/src/ui.rs`) adalah referensi kanonis.
- **Tanpa Perbedaan UI Antar Platform**: `crates/nada-web` (maupun platform masa depan) **wajib** selaras 1:1 dengan versi Desktop — mulai dari token warna, tipografi, ikon vektor, susunan header & player dock mengambang, navigasi riwayat tombol Kembali, transisi shared-component ke halaman Artis, skeleton shimmer video, hingga HUD fullscreen.

### 2. Ringkasan Arsitektur Token & Komponen Inti

- **Token 3-Lapis**: Seluruh konstanta Rust di `src-tauri/src/ui.rs` (`BG_STUDIO`, `SURFACE_PANEL`, `SURFACE_CARD`, `TEXT_MAIN`, `TEXT_MUTED`, `TEXT_DIMMED`, `ACCENT_BRASS`, `ACCENT_GOLD`, `GLASS_TERRACOTTA`, `STATUS_JADE`, serta `GLASS_BASE`/`HOVER`/`EDGE`/`RIM_LIGHT` dan `paint_floating_glass`) dipetakan langsung ke CSS Custom Properties `:root` pada Tabel 2.1–2.3 di atas.
- **Ikonografi Vektor Murni (`IconKind`)**: 19 ikon digambar secara vektor tanpa karakter Unicode/emoji mentah di dalam tombol agar posisi ikon dan teks selalu presisi di semua sistem operasi (contoh: `glisse_icon_text_button` pada `Putar Semua` `124×30` dan `Putar Populer` `134×30`).
- **Navigasi Kontekstual & Transisi Shared Hero**:
  - Kapsul 4-tab `Lagu | Video | Album | Artis` (dengan pill aktif `GLASS_TERRACOTTA` yang bergeser mulus `180ms`) otomatis berubah menjadi tombol **`← Kembali ke Beranda / Pencarian / Album / Artis`** (`200ms`) saat memasuki layar detail, didukung stack `nav_history` agar state pencarian/koleksi sebelumnya pulih instan tanpa fetch ulang.
  - Saat berpindah ke layar **Artis**, avatar/cover sumber terbang dan bertransformasi (`340ms` cubic ease-out) menuju avatar bulat `76×76` di header profil Artis (*Shared Component Transition*).
- **Pengalaman Video Terpadu**:
  - *Ambient video blur scrim* di belakang video stage yang mengunci klik pada daftar lagu di bawahnya.
  - *Skeleton & buffering shimmer* (`paint_video_skeleton`, sapuan cahaya diagonal `1.45s` + pill `"Memuat video…"` / `"Buffering…"` dengan titik emas berdenyut tanpa kedipan hitam saat ganti kualitas).
  - Pill kontrol **PiP** simetris dengan tombol Play/Pause tepat di tengah (`[Fullscreen] · [Play/Pause] · [Tutup]`), serta **Fullscreen HUD** kaca obsidian 2-baris dengan pemilih kualitas video dan *auto-hide* `2.6s`.
- **Checklist Paritas Web-UI**: Lihat Bagian 6.2 di atas sebagai peta jalan implementasi agar `crates/nada-web` mencapai keselarasan visual dan interaksi 100% dengan Desktop.
