use gloo_net::http::Request;
use nada_core::{
    AlbumDetail, AlbumSummary, ApiError, ArtistDetail, ArtistSummary, HomeSection,
    StreamsResponse, Track,
};

const AUTH_STORAGE_KEY: &str = "nada_auth_token";

pub fn load_auth_token() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(AUTH_STORAGE_KEY).ok().flatten())
        .unwrap_or_default()
}

pub fn save_auth_token(token: &str) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        if token.trim().is_empty() {
            let _ = storage.remove_item(AUTH_STORAGE_KEY);
        } else {
            let _ = storage.set_item(AUTH_STORAGE_KEY, token.trim());
        }
    }
}

pub fn cover_proxy_url(raw: Option<&str>) -> String {
    match raw {
        Some(url) if !url.is_empty() => {
            let encoded = js_sys::encode_uri_component(url)
                .as_string()
                .unwrap_or_default();
            format!("/api/cover?url={encoded}")
        }
        _ => String::new(),
    }
}

fn format_http_error(status: u16, body: &str) -> String {
    match status {
        401 => return "Akses ditolak (401), masukkan Bearer token di pengaturan".to_string(),
        404 => return "Data tidak ditemukan (404)".to_string(),
        429 => return "Terlalu banyak permintaan (429), coba lagi sebentar".to_string(),
        502 => return "Server tidak terjangkau (502), periksa koneksi atau coba lagi".to_string(),
        503 => return "Layanan sedang sibuk (503), coba lagi sebentar".to_string(),
        504 => return "Waktu tunggu server habis (504), coba lagi".to_string(),
        _ => {}
    }

    let trimmed = body.trim();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(msg) = val
            .get("error")
            .or_else(|| val.get("message"))
            .and_then(|v| v.as_str())
        {
            let clean = msg.trim();
            if !clean.is_empty() {
                let short: String = clean.chars().take(160).collect();
                return format!("{short} ({status})");
            }
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    let looks_like_html = lower.starts_with("<!doctype")
        || lower.starts_with("<html")
        || lower.contains("<head>")
        || lower.contains("<body>");

    if trimmed.is_empty() || looks_like_html || trimmed.len() > 160 {
        format!("Permintaan gagal (HTTP {status})")
    } else {
        format!("{trimmed} ({status})")
    }
}

async fn get_json<T: serde::de::DeserializeOwned>(url: &str, token: &str) -> Result<T, String> {
    let mut req = Request::get(url);
    if !token.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", token.trim()));
    }
    let resp = req
        .send()
        .await
        .map_err(|_| "Koneksi ke server terputus, periksa jaringan lalu coba lagi".to_string())?;
    if !resp.ok() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format_http_error(status, &text));
    }
    resp.json::<T>()
        .await
        .map_err(|_| "Respons server tidak valid, coba muat ulang".to_string())
}

pub async fn fetch_home_section(section: &str, token: &str) -> Result<HomeSection, String> {
    let url = format!("/api/home?section={section}");
    get_json(&url, token).await
}

pub async fn fetch_search(query: &str, kind: &str, token: &str) -> Result<Vec<Track>, String> {
    let q = js_sys::encode_uri_component(query)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/search?q={q}&kind={kind}");
    get_json(&url, token).await
}

pub async fn fetch_collection(id: &str, kind: &str, token: &str) -> Result<Vec<Track>, String> {
    let eid = js_sys::encode_uri_component(id)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/collection?id={eid}&kind={kind}");
    get_json(&url, token).await
}

pub async fn fetch_search_albums(query: &str, token: &str) -> Result<Vec<AlbumSummary>, String> {
    let q = js_sys::encode_uri_component(query)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/search/albums?q={q}");
    get_json(&url, token).await
}

pub async fn fetch_search_artists(query: &str, token: &str) -> Result<Vec<ArtistSummary>, String> {
    let q = js_sys::encode_uri_component(query)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/search/artists?q={q}");
    get_json(&url, token).await
}

pub async fn fetch_album(id: &str, token: &str) -> Result<AlbumDetail, String> {
    let eid = js_sys::encode_uri_component(id)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/album?id={eid}");
    get_json(&url, token).await
}

pub async fn fetch_artist(id: &str, token: &str) -> Result<ArtistDetail, String> {
    let eid = js_sys::encode_uri_component(id)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/artist?id={eid}");
    get_json(&url, token).await
}

pub async fn fetch_streams(video_id: &str, token: &str) -> Result<StreamsResponse, String> {
    let vid = js_sys::encode_uri_component(video_id)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/streams?video_id={vid}");
    get_json(&url, token).await
}

pub async fn fetch_radio(video_id: &str, token: &str) -> Result<Vec<Track>, String> {
    let vid = js_sys::encode_uri_component(video_id)
        .as_string()
        .unwrap_or_default();
    let url = format!("/api/radio?video_id={vid}");
    get_json(&url, token).await
}
