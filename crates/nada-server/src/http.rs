use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use nada_core::{
    is_allowed_cover_host, relativize_streams, AlbumDetail, AlbumSummary, ApiError, ArtistDetail,
    ArtistSummary, HealthResponse, HomeSection, StreamsResponse, Track,
};
use serde::Deserialize;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};

use crate::Backend;

#[derive(Clone)]
pub struct AppState {
    pub backend: Arc<Backend>,
    pub http_client: reqwest::Client,
    pub auth_token: Option<String>,
}

impl AppState {
    pub fn new(backend: Arc<Backend>, auth_token: Option<String>) -> Self {
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            backend,
            http_client,
            auth_token: auth_token.filter(|t| !t.trim().is_empty()),
        }
    }

    fn check_auth(&self, headers: &HeaderMap) -> Result<(), (StatusCode, Json<ApiError>)> {
        let Some(expected) = &self.auth_token else {
            return Ok(());
        };
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        if provided == Some(expected.as_str()) {
            Ok(())
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                Json(ApiError {
                    error: "Unauthorized: missing or invalid Bearer token".to_string(),
                }),
            ))
        }
    }
}

pub fn build_router(state: AppState, web_dir: Option<PathBuf>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::RANGE])
        .expose_headers([
            header::CONTENT_LENGTH,
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
            header::CONTENT_TYPE,
        ]);

    let mut router = Router::new()
        .route("/health", get(health))
        .route("/api/home", get(api_home))
        .route("/api/collection", get(api_collection))
        .route("/api/album", get(api_album))
        .route("/api/artist", get(api_artist))
        .route("/api/search", get(api_search))
        .route("/api/search/albums", get(api_search_albums))
        .route("/api/search/artists", get(api_search_artists))
        .route("/api/streams", get(api_streams))
        .route("/api/radio", get(api_radio))
        .route("/api/cover", get(api_cover))
        .route("/s/{token}", get(stream_proxy_forward))
        .with_state(state)
        .layer(cors);

    if let Some(dir) = web_dir {
        if dir.is_dir() {
            let index = dir.join("index.html");
            let service = ServeDir::new(dir).fallback(ServeFile::new(index));
            router = router.fallback_service(service);
        }
    }

    router
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[derive(Deserialize)]
struct HomeQuery {
    section: String,
}

async fn api_home(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HomeQuery>,
) -> Result<Json<HomeSection>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .home_section(&q.section)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct CollectionQuery {
    id: String,
    kind: String,
}

async fn api_collection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CollectionQuery>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .collection_tracks(&q.id, &q.kind)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct IdQuery {
    id: String,
}

async fn api_album(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IdQuery>,
) -> Result<Json<AlbumDetail>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .album_detail(&q.id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

async fn api_artist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IdQuery>,
) -> Result<Json<ArtistDetail>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .artist_detail(&q.id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct TextSearchQuery {
    q: String,
}

async fn api_search_albums(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TextSearchQuery>,
) -> Result<Json<Vec<AlbumSummary>>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .search_albums(&q.q)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

async fn api_search_artists(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TextSearchQuery>,
) -> Result<Json<Vec<ArtistSummary>>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .search_artists(&q.q)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default = "default_search_kind")]
    kind: String,
}

fn default_search_kind() -> String {
    "tracks".to_string()
}

async fn api_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .search(&q.q, &q.kind)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct VideoIdQuery {
    video_id: String,
}

async fn api_streams(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VideoIdQuery>,
) -> Result<Json<StreamsResponse>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .streams(&q.video_id)
        .await
        .map(relativize_streams)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

async fn api_radio(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VideoIdQuery>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    state.check_auth(&headers)?;
    state
        .backend
        .radio(&q.video_id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(ApiError { error: e })))
}

#[derive(Deserialize)]
struct CoverQuery {
    url: String,
}

async fn api_cover(
    State(state): State<AppState>,
    Query(q): Query<CoverQuery>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    let parsed = reqwest::Url::parse(&q.url).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid cover URL".to_string(),
            }),
        )
    })?;
    if parsed.scheme() != "https" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Cover URL must use https".to_string(),
            }),
        ));
    }
    let host = parsed.host_str().unwrap_or("");
    if !is_allowed_cover_host(host) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ApiError {
                error: "Cover host not allowed".to_string(),
            }),
        ));
    }

    let resp = state
        .http_client
        .get(parsed)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("image/jpeg"));
    let bytes = resp.bytes().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })?;

    Ok((
        status,
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Zero-copy streaming forwarder to internal `StreamProxy` (`127.0.0.1:<port>/s/<token>`).
/// Preserves HTTP 206 Range support, 1:04 cutoff protection, and disables reverse-proxy buffering.
async fn stream_proxy_forward(
    State(state): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid stream token".to_string(),
            }),
        ));
    }

    let upstream_url = format!("http://127.0.0.1:{}/s/{token}", state.backend.proxy.port());
    let mut req = state
        .http_client
        .get(&upstream_url)
        .header("X-Nada-Proxy-Token", state.backend.proxy.auth_token());
    if let Some(range) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, range);
    }

    let resp = req.send().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: format!("Stream proxy error: {e}"),
            }),
        )
    })?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut out_headers = HeaderMap::new();
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(val) = resp.headers().get(&name) {
            out_headers.insert(name, val.clone());
        }
    }
    out_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    out_headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );

    let body = Body::from_stream(resp.bytes_stream());
    Ok((status, out_headers, body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_response_serializes() {
        let h = HealthResponse {
            status: "ok".to_string(),
            version: "0.2.7".to_string(),
        };
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains("\"status\":\"ok\""));
    }
}
