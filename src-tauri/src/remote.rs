use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nada_core::{
    AlbumDetail, AlbumSummary, ArtistDetail, ArtistSummary, HomeSection, StreamsResponse, Track,
};
use nada_server::Backend;

pub struct RemoteBackend {
    base_url: String,
    auth_token: Option<String>,
    client: reqwest::Client,
}

impl RemoteBackend {
    pub fn new(base_url: String, auth_token: Option<String>) -> Self {
        let base_url = base_url.trim().trim_end_matches('/').to_string();
        let auth_token = auth_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            base_url,
            auth_token,
            client,
        }
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, String> {
        let url = format!("{}{}", self.base_url, path);
        let mut req = self.client.get(&url).query(query);
        if let Some(ref tok) = self.auth_token {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Remote server error ({url}): {e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Remote HTTP {status}: {body}"));
        }
        resp.json::<T>()
            .await
            .map_err(|e| format!("Remote JSON decode error: {e}"))
    }

    fn resolve_stream_url(&self, raw: &str) -> String {
        resolve_remote_stream_url(&self.base_url, raw)
    }
}

pub fn resolve_remote_stream_url(base_url: &str, raw: &str) -> String {
    if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else if raw.starts_with('/') {
        format!("{}{}", base_url.trim_end_matches('/'), raw)
    } else {
        format!("{}/{}", base_url.trim_end_matches('/'), raw)
    }
}

pub enum DesktopBackend {
    Local(Arc<Backend>),
    Remote(RemoteBackend),
}

impl DesktopBackend {
    pub fn init_from_env_or_local(
        storage_dir: PathBuf,
        rt_handle: tokio::runtime::Handle,
    ) -> Result<Self, String> {
        if let Ok(url) = std::env::var("NADA_SERVER_URL") {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                let auth = std::env::var("NADA_AUTH_TOKEN").ok();
                return Ok(Self::Remote(RemoteBackend::new(trimmed.to_string(), auth)));
            }
        }
        let backend = Arc::new(Backend::init_with_runtime(storage_dir, rt_handle.clone())?);
        let bg_warm = backend.bg.clone();
        rt_handle.spawn(async move {
            let _ = bg_warm.ensure_initialized().await;
        });
        Ok(Self::Local(backend))
    }

    pub async fn home_section(&self, section: &str) -> Result<HomeSection, String> {
        match self {
            Self::Local(b) => b.home_section(section).await,
            Self::Remote(r) => r.get_json("/api/home", &[("section", section)]).await,
        }
    }

    pub async fn collection_tracks(&self, id: &str, kind: &str) -> Result<Vec<Track>, String> {
        match self {
            Self::Local(b) => b.collection_tracks(id, kind).await,
            Self::Remote(r) => {
                r.get_json("/api/collection", &[("id", id), ("kind", kind)])
                    .await
            }
        }
    }

    pub async fn search(&self, query: &str, kind: &str) -> Result<Vec<Track>, String> {
        match self {
            Self::Local(b) => b.search(query, kind).await,
            Self::Remote(r) => r.get_json("/api/search", &[("q", query), ("kind", kind)]).await,
        }
    }

    pub async fn search_albums(&self, query: &str) -> Result<Vec<AlbumSummary>, String> {
        match self {
            Self::Local(b) => b.search_albums(query).await,
            Self::Remote(r) => r.get_json("/api/search/albums", &[("q", query)]).await,
        }
    }

    pub async fn search_artists(&self, query: &str) -> Result<Vec<ArtistSummary>, String> {
        match self {
            Self::Local(b) => b.search_artists(query).await,
            Self::Remote(r) => r.get_json("/api/search/artists", &[("q", query)]).await,
        }
    }

    pub async fn album_detail(&self, id: &str) -> Result<AlbumDetail, String> {
        match self {
            Self::Local(b) => b.album_detail(id).await,
            Self::Remote(r) => r.get_json("/api/album", &[("id", id)]).await,
        }
    }

    pub async fn artist_detail(&self, id: &str) -> Result<ArtistDetail, String> {
        match self {
            Self::Local(b) => b.artist_detail(id).await,
            Self::Remote(r) => r.get_json("/api/artist", &[("id", id)]).await,
        }
    }

    pub async fn streams(&self, video_id: &str) -> Result<StreamsResponse, String> {
        match self {
            Self::Local(b) => b.streams(video_id).await,
            Self::Remote(r) => {
                let mut resp: StreamsResponse = r
                    .get_json("/api/streams", &[("video_id", video_id)])
                    .await?;
                for a in &mut resp.audio {
                    a.url = r.resolve_stream_url(&a.url);
                }
                for v in &mut resp.muxed {
                    v.url = r.resolve_stream_url(&v.url);
                }
                for v in &mut resp.video_only {
                    v.url = r.resolve_stream_url(&v.url);
                }
                Ok(resp)
            }
        }
    }

    pub async fn radio(&self, video_id: &str) -> Result<Vec<Track>, String> {
        match self {
            Self::Local(b) => b.radio(video_id).await,
            Self::Remote(r) => r.get_json("/api/radio", &[("video_id", video_id)]).await,
        }
    }

    pub fn estimated_bandwidth_bps(&self) -> u64 {
        match self {
            Self::Local(b) => b.proxy.estimated_bandwidth_bps(),
            Self::Remote(_) => 0,
        }
    }

    pub fn proxy_auth_token(&self) -> String {
        match self {
            Self::Local(b) => b.proxy.auth_token().to_string(),
            Self::Remote(r) => r.auth_token.clone().unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_and_absolute_stream_urls() {
        assert_eq!(
            resolve_remote_stream_url("https://nada.example.com/", "/s/abc123"),
            "https://nada.example.com/s/abc123"
        );
        assert_eq!(
            resolve_remote_stream_url("http://100.64.0.1:8787", "s/xyz"),
            "http://100.64.0.1:8787/s/xyz"
        );
        assert_eq!(
            resolve_remote_stream_url("https://nada.example.com", "https://cdn.test/a.mp4"),
            "https://cdn.test/a.mp4"
        );
    }
}
