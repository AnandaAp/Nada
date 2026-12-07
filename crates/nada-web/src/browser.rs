use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function is_typing_in_input() {
    const el = document.activeElement;
    if (!el) return false;
    const tag = el.tagName ? el.tagName.toLowerCase() : '';
    return tag === 'input' || tag === 'textarea' || tag === 'select' || el.isContentEditable;
}

export function request_video_pip(video) {
    try {
        if (document.pictureInPictureElement) {
            document.exitPictureInPicture().catch(() => {});
            return true;
        }
        if (video && typeof video.requestPictureInPicture === 'function') {
            video.requestPictureInPicture().catch(() => {});
            return true;
        }
    } catch (_) {}
    return false;
}

export function request_video_fullscreen(video) {
    try {
        if (document.fullscreenElement) {
            document.exitFullscreen().catch(() => {});
            return true;
        }
        if (video && typeof video.requestFullscreen === 'function') {
            video.requestFullscreen().catch(() => {});
            return true;
        }
    } catch (_) {}
    return false;
}

export function set_media_session_metadata(title, artist, artwork_url) {
    try {
        if (!('mediaSession' in navigator) || typeof MediaMetadata === 'undefined') return;
        const artwork = artwork_url ? [{ src: artwork_url, sizes: '512x512', type: 'image/jpeg' }] : [];
        navigator.mediaSession.metadata = new MediaMetadata({
            title: title || 'Nada',
            artist: artist || '',
            album: 'Nada Web Player',
            artwork,
        });
    } catch (_) {}
}

export function set_media_session_playback_state(playing) {
    try {
        if (!('mediaSession' in navigator)) return;
        navigator.mediaSession.playbackState = playing ? 'playing' : 'paused';
    } catch (_) {}
}

export function register_media_session_handlers(on_play, on_pause, on_prev, on_next) {
    try {
        if (!('mediaSession' in navigator)) return;
        navigator.mediaSession.setActionHandler('play', () => on_play());
        navigator.mediaSession.setActionHandler('pause', () => on_pause());
        navigator.mediaSession.setActionHandler('previoustrack', () => on_prev());
        navigator.mediaSession.setActionHandler('nexttrack', () => on_next());
    } catch (_) {}
}
"#)]
extern "C" {
    pub fn is_typing_in_input() -> bool;
    pub fn request_video_pip(video: &web_sys::HtmlVideoElement) -> bool;
    pub fn request_video_fullscreen(video: &web_sys::HtmlVideoElement) -> bool;
    pub fn set_media_session_metadata(title: &str, artist: &str, artwork_url: &str);
    pub fn set_media_session_playback_state(playing: bool);
    pub fn register_media_session_handlers(
        on_play: &js_sys::Function,
        on_pause: &js_sys::Function,
        on_prev: &js_sys::Function,
        on_next: &js_sys::Function,
    );
}
