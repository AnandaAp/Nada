use leptos::prelude::*;

pub fn icon_play() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
            <path d="M8 5.14v13.72a1 1 0 0 0 1.52.85l11.02-6.86a1 1 0 0 0 0-1.7L9.52 4.29A1 1 0 0 0 8 5.14Z"/>
        </svg>
    }
}

pub fn icon_pause() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true">
            <rect x="6" y="4" width="4.5" height="16" rx="1.2"/>
            <rect x="13.5" y="4" width="4.5" height="16" rx="1.2"/>
        </svg>
    }
}

pub fn icon_prev() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor" aria-hidden="true">
            <rect x="5" y="5" width="2.5" height="14" rx="1"/>
            <path d="M18.5 5.6v12.8a.9.9 0 0 1-1.38.76L8.7 12.76a.9.9 0 0 1 0-1.52l8.42-6.4a.9.9 0 0 1 1.38.76Z"/>
        </svg>
    }
}

pub fn icon_next() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor" aria-hidden="true">
            <rect x="16.5" y="5" width="2.5" height="14" rx="1"/>
            <path d="M5.5 5.6v12.8a.9.9 0 0 0 1.38.76l8.42-6.4a.9.9 0 0 0 0-1.52L6.88 4.84a.9.9 0 0 0-1.38.76Z"/>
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
            <polyline points="17 1 21 5 17 9"/>
            <path d="M3 11V9a4 4 0 0 1 4-4h14"/>
            <polyline points="7 23 3 19 7 15"/>
            <path d="M21 13v2a4 4 0 0 1-4 4H3"/>
        </svg>
    }
}

pub fn icon_queue() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
            <line x1="4" y1="6" x2="20" y2="6"/>
            <line x1="4" y1="12" x2="20" y2="12"/>
            <line x1="4" y1="18" x2="14" y2="18"/>
        </svg>
    }
}

pub fn icon_video() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="6" width="14" height="12" rx="2"/>
            <polygon points="22 8 16 12 22 16 22 8"/>
        </svg>
    }
}

pub fn icon_pip() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="4" width="20" height="16" rx="2"/>
            <rect x="12" y="11" width="7" height="6" rx="1" fill="currentColor"/>
        </svg>
    }
}

pub fn icon_fullscreen() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="15 3 21 3 21 9"/>
            <polyline points="9 21 3 21 3 15"/>
            <line x1="21" y1="3" x2="14" y2="10"/>
            <line x1="3" y1="21" x2="10" y2="14"/>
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
            <line x1="21" y1="21" x2="16.65" y2="16.65"/>
        </svg>
    }
}

pub fn icon_key() -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="7.5" cy="15.5" r="4.5"/>
            <path d="m21 2-9.6 9.6"/>
            <path d="m15.5 7.5 3 3L22 7l-3-3"/>
        </svg>
    }
}
