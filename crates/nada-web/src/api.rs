use gloo_net::http::Request;
use nada_core::{HomeSection, StreamsResponse, Track};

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

async fn get_json<T: serde::de::DeserializeOwned>(url: &str, token: &str) -> Result<T, String> {
    let mut req = Request::get(url);
    if !token.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", token.trim()));
    }
    let resp = req.send().await.map_err(|e| format!("Network error: {e}"))?;
    if resp.status() == 401 {
        return Err("Unauthorized (401): masukkan Bearer token di pengaturan.".to_string());
    }
    if !resp.ok() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {text}", resp.status()));
    }
    resp.json::<T>()
        .await
        .map_err(|e| format!("JSON decode error: {e}"))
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
