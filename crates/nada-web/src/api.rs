use gloo_net::http::Request;
use nada_core::{
    AlbumDetail, AlbumSummary, ArtistDetail, ArtistSummary, HomeSection,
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

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub time_secs: Option<f64>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct LyricsData {
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    pub plain: String,
    pub source: &'static str,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (m_str, s_str) = tag.split_once(':')?;
    let mins: f64 = m_str.trim().parse().ok()?;
    let secs: f64 = s_str.trim().parse().ok()?;
    if !mins.is_finite() || !secs.is_finite() || mins < 0.0 || secs < 0.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

const MAX_LYRICS_BYTES: usize = 256 * 1024;
const MAX_LRC_TIMESTAMPS_PER_LINE: usize = 16;
const MAX_LRC_LINES: usize = 2000;

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    if raw.len() > MAX_LYRICS_BYTES {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in raw.lines() {
        if out.len() >= MAX_LRC_LINES {
            break;
        }
        let mut rest = line.trim();
        let mut timestamps = Vec::new();
        while rest.starts_with('[') && timestamps.len() < MAX_LRC_TIMESTAMPS_PER_LINE {
            let Some(close) = rest.find(']') else {
                break;
            };
            let inside = &rest[1..close];
            if let Some(ts) = parse_lrc_timestamp(inside) {
                timestamps.push(ts);
            }
            rest = &rest[close + 1..];
        }
        let text = rest.trim().to_string();
        for ts in timestamps {
            if out.len() >= MAX_LRC_LINES {
                break;
            }
            out.push(LyricLine {
                time_secs: Some(ts),
                text: text.clone(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.time_secs
            .unwrap_or(0.0)
            .partial_cmp(&b.time_secs.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

pub fn active_lyric_index(lines: &[LyricLine], pos_secs: f64) -> Option<usize> {
    let mut active = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some(ts) = line.time_secs {
            if ts <= pos_secs + 0.15 {
                active = Some(idx);
            } else {
                break;
            }
        }
    }
    active
}

fn from_lrclib(entry: LrcLibResponse) -> Option<LyricsData> {
    if entry.instrumental {
        return Some(LyricsData {
            synced: false,
            lines: vec![LyricLine {
                time_secs: None,
                text: "Lagu instrumental.".to_string(),
            }],
            plain: "Lagu instrumental.".to_string(),
            source: "LRCLIB",
        });
    }
    if let Some(synced) = entry.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(&synced);
        if !lines.is_empty() {
            let plain = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(LyricsData {
                synced: true,
                lines,
                plain,
                source: "LRCLIB Tersinkron",
            });
        }
    }
    if let Some(plain) = entry
        .plain_lyrics
        .filter(|s| !s.trim().is_empty() && s.len() <= MAX_LYRICS_BYTES)
    {
        let lines = plain
            .lines()
            .take(MAX_LRC_LINES)
            .map(|t| LyricLine {
                time_secs: None,
                text: t.trim().to_string(),
            })
            .collect();
        return Some(LyricsData {
            synced: false,
            lines,
            plain,
            source: "LRCLIB",
        });
    }
    None
}

pub async fn fetch_lyrics(title: &str, artist: &str) -> Result<Option<LyricsData>, String> {
    let t = js_sys::encode_uri_component(title.trim())
        .as_string()
        .unwrap_or_default();
    let a = js_sys::encode_uri_component(artist.trim())
        .as_string()
        .unwrap_or_default();
    let url = format!("https://lrclib.net/api/get?track_name={t}&artist_name={a}");
    if let Ok(resp) = Request::get(&url).send().await {
        if resp.ok() {
            if let Ok(raw) = resp.text().await {
                if raw.len() <= MAX_LYRICS_BYTES * 2 {
                    if let Ok(entry) = serde_json::from_str::<LrcLibResponse>(&raw) {
                        if let Some(data) = from_lrclib(entry) {
                            return Ok(Some(data));
                        }
                    }
                }
            }
        }
    }
    let search_url = format!("https://lrclib.net/api/search?track_name={t}&artist_name={a}");
    let resp = Request::get(&search_url)
        .send()
        .await
        .map_err(|_| "Gagal menghubungi LRCLIB".to_string())?;
    if !resp.ok() {
        return Ok(None);
    }
    let raw = resp
        .text()
        .await
        .map_err(|_| "Gagal membaca respons LRCLIB".to_string())?;
    if raw.len() > MAX_LYRICS_BYTES * 2 {
        return Ok(None);
    }
    let list: Vec<LrcLibResponse> = serde_json::from_str(&raw).unwrap_or_default();
    for entry in list {
        if let Some(data) = from_lrclib(entry) {
            return Ok(Some(data));
        }
    }
    Ok(None)
}
