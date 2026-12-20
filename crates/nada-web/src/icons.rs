//! Nada 2.0 icon pack (MIT) as Leptos SVG views. Geometry mirrors `src-tauri/src/icons.rs`
//! and `docs/designs/stitch-v2/html/NadaIconPack.html` so desktop and web stay identical.

use leptos::prelude::*;

pub fn icon_play() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
            <path d="M7.5 4.86a1.25 1.25 0 0 1 1.9-.1l10.2 7.14a1.25 1.25 0 0 1 0 2.04L9.4 21.08a1.25 1.25 0 0 1-1.9-1.02V4.86Z"/>
        </svg>
    }
}

pub fn icon_pause() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
            <rect x="6" y="4" width="4.5" height="16" rx="1.5"/>
            <rect x="13.5" y="4" width="4.5" height="16" rx="1.5"/>
        </svg>
    }
}

pub fn icon_prev() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <line x1="5" y1="5" x2="5" y2="19"/>
            <polygon points="19 5 9 12 19 19 19 5" fill="currentColor"/>
        </svg>
    }
}

pub fn icon_next() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polygon points="5 5 15 12 5 19 5 5" fill="currentColor"/>
            <line x1="19" y1="5" x2="19" y2="19"/>
        </svg>
    }
}

pub fn icon_shuffle() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="16 3 21 3 21 8"/>
            <line x1="4" y1="20" x2="21" y2="3"/>
            <polyline points="21 16 21 21 16 21"/>
            <line x1="15" y1="15" x2="21" y2="21"/>
            <line x1="4" y1="4" x2="9" y2="9"/>
        </svg>
    }
}

pub fn icon_repeat() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="17 2 21 6 17 10"/>
            <path d="M3 11V9a4 4 0 0 1 4-4h14"/>
            <polyline points="7 22 3 18 7 14"/>
            <path d="M21 13v2a4 4 0 0 1-4 4H3"/>
        </svg>
    }
}

pub fn icon_queue() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <line x1="9" y1="6" x2="20" y2="6"/>
            <line x1="9" y1="12" x2="20" y2="12"/>
            <line x1="9" y1="18" x2="20" y2="18"/>
            <circle cx="4.5" cy="6" r="1.2" fill="currentColor" stroke="none"/>
            <circle cx="4.5" cy="12" r="1.2" fill="currentColor" stroke="none"/>
            <circle cx="4.5" cy="18" r="1.2" fill="currentColor" stroke="none"/>
        </svg>
    }
}

pub fn icon_video() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="5" width="20" height="14" rx="3"/>
            <polygon points="10 9 16 12 10 15 10 9" fill="currentColor" stroke="none"/>
        </svg>
    }
}

pub fn icon_pip() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="4" width="20" height="16" rx="2.5"/>
            <rect x="12" y="11" width="7" height="6" rx="1.2" fill="currentColor" stroke="none"/>
        </svg>
    }
}

pub fn icon_fullscreen() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M8 3H5a2 2 0 0 0-2 2v3"/>
            <path d="M21 8V5a2 2 0 0 0-2-2h-3"/>
            <path d="M3 16v3a2 2 0 0 0 2 2h3"/>
            <path d="M16 21h3a2 2 0 0 0 2-2v-3"/>
        </svg>
    }
}

pub fn icon_volume(muted: bool) -> impl IntoView {
    if muted {
        view! {
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/>
                <line x1="22" y1="9" x2="16" y2="15"/>
                <line x1="16" y1="9" x2="22" y2="15"/>
            </svg>
        }
        .into_any()
    } else {
        view! {
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/>
                <path d="M15.54 8.46a5 5 0 0 1 0 7.07"/>
                <path d="M19.07 4.93a10 10 0 0 1 0 14.14"/>
            </svg>
        }
        .into_any()
    }
}

pub fn icon_search() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="11" cy="11" r="7"/>
            <line x1="20" y1="20" x2="16.2" y2="16.2"/>
        </svg>
    }
}

/// App-specific glyph (not part of the Nada 2.0 pack): API-key entry.
pub fn icon_key() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="7.5" cy="15.5" r="4.5"/>
            <path d="m21 2-9.6 9.6"/>
            <path d="m15.5 7.5 3 3L22 7l-3-3"/>
        </svg>
    }
}
