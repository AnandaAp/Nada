---
name: "Nada 2.0 — iLaras v2.0"
description: "Warm obsidian studio music & video streaming design system with Glisse Liquid Glass surfaces, brass/gold accents, and crisp vector iconography."
---

# Nada Design System — iLaras v2.0 + Glisse Liquid Glass

> **Canonical Cross-Platform UI/UX Specification**
> Expanding Nada from a compact 430px desktop companion into a full, resizable, mainstream music & video streaming app (inspired by Spotify, Apple Music, and YouTube Music) while preserving 100% of Nada's visual identity.

## 1. Visual Identity & Color Tokens
- **Canvas Studio (`--bg-studio`)**: `#111110`
- **Surface Panel (`--surface-panel`)**: `#181820`
- **Surface Card (`--surface-card`)**: `#22222b`
- **Card Idle / Hover**: `#181921` → `#262732` (hover border `rgba(245, 158, 11, 0.37)`)
- **Text Primary (`--text-main`)**: `#f5f5f7`
- **Text Muted (`--text-muted`)**: `#acacb6`
- **Text Dimmed (`--text-dimmed`)**: `#94949e`
- **Accent Brass (`--accent-brass`)**: `#d97706` (Primary Play/Pause FAB, CTAs `Putar Semua`/`Putar Populer`, slider fill)
- **Accent Gold (`--accent-gold`)**: `#f59e0b` (Brand dot `nada.`, clickable artist links, active playing title, buffering pulse)
- **Glass Terracotta (`--glass-terracotta`)**: `#d65a38` (Active segmented pill inside `Lagu | Video | Album | Artis`)
- **Status Jade (`--status-jade`)**: `#10b981` (Active Video toggle, active Autoplay switch)
- **Glisse Liquid Glass**: Floating translucent obsidian surfaces (`rgba(20, 21, 30, 0.93)` with `backdrop-filter: blur(22px) saturate(150%)`, outer border `rgba(255,255,255,0.15)`, inner top specular catchlight, dual drop shadow).

```yaml
colors:
  bg-studio: "#111110"
  on-bg-studio: "#f5f5f7"
  surface-panel: "#181820"
  on-surface-panel: "#f5f5f7"
  surface-card: "#22222b"
  on-surface-card: "#f5f5f7"
  card-idle: "#181921"
  card-hover: "#262732"
  text-main: "#f5f5f7"
  text-muted: "#acacb6"
  text-dimmed: "#94949e"
  accent-brass: "#d97706"
  on-accent-brass: "#111110"
  accent-gold: "#f59e0b"
  on-accent-gold: "#111110"
  glass-terracotta: "#d65a38"
  on-glass-terracotta: "#111110"
  status-jade: "#10b981"
  on-status-jade: "#111110"
  glass-surface: "#14151e"
  border-subtle: "#2e2f3b"
  border-glass: "#3a3b47"
```

## 2. Typography & Iconography
- Font stack: `"Segoe UI", -apple-system, BlinkMacSystemFont, Inter, system-ui, sans-serif`; tabular monospace for timestamps (`0:00`).
- Wordmark: `nada.` (`nada` in `#f5f5f7`, `.` in `#f59e0b`).
- Vector icons only (never raw Unicode symbols inside buttons).

```yaml
typography:
  display-lg:
    fontFamily: "Inter"
    fontSize: 36px
    fontWeight: 700
    lineHeight: 42px
    letterSpacing: -0.75px
  display-lg-mobile:
    fontFamily: "Inter"
    fontSize: 28px
    fontWeight: 700
    lineHeight: 34px
    letterSpacing: -0.5px
  headline-lg:
    fontFamily: "Inter"
    fontSize: 24px
    fontWeight: 700
    lineHeight: 30px
    letterSpacing: -0.4px
  headline-md:
    fontFamily: "Inter"
    fontSize: 20px
    fontWeight: 600
    lineHeight: 26px
    letterSpacing: -0.25px
  title-md:
    fontFamily: "Inter"
    fontSize: 16px
    fontWeight: 600
    lineHeight: 22px
    letterSpacing: -0.1px
  body-md:
    fontFamily: "Inter"
    fontSize: 14px
    fontWeight: 400
    lineHeight: 20px
    letterSpacing: 0px
  body-sm:
    fontFamily: "Inter"
    fontSize: 13px
    fontWeight: 400
    lineHeight: 18px
    letterSpacing: 0px
  label-lg:
    fontFamily: "Inter"
    fontSize: 14px
    fontWeight: 600
    lineHeight: 18px
    letterSpacing: 0px
  label-md:
    fontFamily: "Inter"
    fontSize: 12px
    fontWeight: 600
    lineHeight: 16px
    letterSpacing: 0.2px
  label-sm:
    fontFamily: "Inter"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 14px
    letterSpacing: 0.4px
  mono-sm:
    fontFamily: "JetBrains Mono"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 16px
    letterSpacing: 0px
```

## 3. Existing Core Features & Indonesian Copy
- Navigation & Tabs: `Beranda`, `Cari`, `Lagu`, `Video`, `Album`, `Artis`, `Antrean`, `Autoplay`, `Kembali ke Beranda`, `Kembali ke Pencarian`.
- Home Shelves: `Lagu HITS Indonesia`, `Chart Internasional`, `Rilis Baru`, `Playlist Komunitas`.
- Actions: `Putar Semua`, `Putar Populer`, `Putar Sekarang`, `Putar Selanjutnya`, `Tambah ke Antrean`, `Video`, `Auto · 720p`, `Buffering…`.
- Compact Companion Mode: `430×640` borderless translucent floating glass window.
- Expanded Desktop Mode (Nada 2.0): Resizable `1280×800` mainstream streaming layout with collapsible left sidebar, rich multi-column content area, optional right-side Antrean/Autoplay panel, and persistent bottom Now Playing bar.

## 4. Layout, Shapes & Motion Tokens

```yaml
spacing:
  gutter-xs: 4px
  gutter-sm: 8px
  gutter-md: 12px
  gutter-lg: 16px
  gutter-xl: 24px
  section: 32px
  page-margin: 24px
```

```yaml
rounded:
  sm: 6px
  DEFAULT: 10px
  md: 12px
  lg: 16px
  xl: 20px
  full: 9999px
```

```yaml
motion:
  state-change:
    duration: 120ms
    delay: 0ms
    timingFunction: ease-out
  surface-enter:
    duration: 240ms
    delay: 0ms
    timingFunction: cubic-bezier(0.2, 0, 0, 1)
  surface-exit:
    duration: 160ms
    delay: 0ms
    timingFunction: cubic-bezier(0.3, 0, 1, 1)
```

## Components

Component implementations live as individual HTML sticker sheet files in
`components/`. Each file contains the canonical, styled HTML components with
`<!-- COMPONENT: name -->` comment markers. Read each file before use.

- **Button** → `@components/button.html` — `button-primary`, `button-icon`, `button-with-icon`
- **Card** → `@components/card.html` — `card-elevated`, `card-action`, `card-interactive`, `card-interactive-2`
- **Input Field** → `@components/input-field.html` — `input-field-text`, `input-field-icon`
- **Tabs** → `@components/tabs.html` — `tabs-horizontal`, `tabs-with-icon`
- **Toggle** → `@components/toggle.html` — `toggle-standard`, `toggle-label`, `toggle-description`
