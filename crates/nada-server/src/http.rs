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
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::cache::{composite_key, is_bot_or_rate_limit_error, normalize_key, BotCooldown, TtlCache};
use crate::Backend;

const MAX_COVER_BYTES: usize = 5 * 1024 * 1024;
const MAX_CONCURRENT_COVERS: usize = 12;
const HOME_CACHE_TTL: Duration = Duration::from_secs(20 * 60);
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const DETAIL_CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const BOT_COOLDOWN_DURATION: Duration = Duration::from_secs(120);

fn cooldown_response(secs: u64) -> Response {
    let body = Json(ApiError {
        error: format!(
            "YouTube meminta verifikasi anti-bot; coba lagi dalam {secs} detik atau ganti jaringan/IP."
        ),
    });
    let mut resp = (StatusCode::SERVICE_UNAVAILABLE, body).into_response();
    if let Ok(val) = HeaderValue::from_str(&secs.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

fn bad_gateway_response(err: String) -> Response {
    (StatusCode::BAD_GATEWAY, Json(ApiError { error: err })).into_response()
}

fn is_allowed_home_section(s: &str) -> bool {
    matches!(
        s,
        "indonesia" | "international" | "releases" | "community"
    )
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone)]
pub struct AppState {
    pub backend: Arc<Backend>,
    pub http_client: reqwest::Client,
    pub cover_client: reqwest::Client,
    pub auth_token: Option<String>,
    pub home_cache: TtlCache<HomeSection>,
    pub search_tracks_cache: TtlCache<Vec<Track>>,
    pub search_albums_cache: TtlCache<Vec<AlbumSummary>>,
    pub search_artists_cache: TtlCache<Vec<ArtistSummary>>,
    pub album_cache: TtlCache<AlbumDetail>,
    pub artist_cache: TtlCache<ArtistDetail>,
    pub collection_cache: TtlCache<Vec<Track>>,
    pub bot_cooldown: BotCooldown,
    pub cover_sem: Arc<tokio::sync::Semaphore>,
}

impl AppState {
    pub fn new(backend: Arc<Backend>, auth_token: Option<String>) -> Self {
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let cover_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.stop();
            }
            let url = attempt.url();
            if url.scheme() == "https" && is_allowed_cover_host(url.host_str().unwrap_or("")) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let cover_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(12))
            .redirect(cover_policy)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            backend,
            http_client,
            cover_client,
            auth_token: auth_token.filter(|t| !t.trim().is_empty()),
            home_cache: TtlCache::new(HOME_CACHE_TTL, 16),
            search_tracks_cache: TtlCache::new(SEARCH_CACHE_TTL, 64),
            search_albums_cache: TtlCache::new(SEARCH_CACHE_TTL, 64),
            search_artists_cache: TtlCache::new(SEARCH_CACHE_TTL, 64),
            album_cache: TtlCache::new(DETAIL_CACHE_TTL, 64),
            artist_cache: TtlCache::new(DETAIL_CACHE_TTL, 64),
            collection_cache: TtlCache::new(DETAIL_CACHE_TTL, 64),
            bot_cooldown: BotCooldown::new(BOT_COOLDOWN_DURATION),
            cover_sem: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_COVERS)),
        }
    }

    async fn check_bot_cooldown(&self) -> Result<(), Response> {
        if let Some(secs) = self.bot_cooldown.remaining_secs().await {
            return Err(cooldown_response(secs));
        }
        Ok(())
    }

    async fn map_upstream_err(&self, err: String) -> Response {
        if is_bot_or_rate_limit_error(&err) {
            self.bot_cooldown.trip().await;
            let secs = self
                .bot_cooldown
                .remaining_secs()
                .await
                .unwrap_or(BOT_COOLDOWN_DURATION.as_secs());
            return cooldown_response(secs);
        }
        bad_gateway_response(err)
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
        if provided.is_some_and(|p| constant_time_eq(p.as_bytes(), expected.as_bytes())) {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CorsMode {
    /// Default: omit `Access-Control-Allow-Origin` (same-origin only).
    SameOrigin,
    /// Explicit opt-in wildcard (`NADA_CORS_ORIGIN=*`).
    Any,
    /// Explicit allowlist of exact origin header values.
    AllowList(Vec<HeaderValue>),
}

#[derive(Clone, Debug)]
pub struct RouterOptions {
    pub cors: CorsMode,
    /// Emit `Strict-Transport-Security: max-age=31536000` (should only be set when TLS is active).
    pub hsts_enabled: bool,
}

impl Default for RouterOptions {
    fn default() -> Self {
        Self {
            cors: CorsMode::SameOrigin,
            hsts_enabled: false,
        }
    }
}

/// Parses `NADA_CORS_ORIGIN` (comma-separated origins or `*`; empty -> same-origin).
pub fn parse_cors_origins(raw: Option<&str>) -> Result<CorsMode, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(CorsMode::SameOrigin);
    };
    if s == "*" {
        return Ok(CorsMode::Any);
    }
    let mut origins = Vec::new();
    for part in s.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let parsed = reqwest::Url::parse(p)
            .map_err(|_| format!("Invalid NADA_CORS_ORIGIN URL: {p}"))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !matches!(parsed.path(), "" | "/")
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || p.ends_with('/')
        {
            return Err(format!(
                "Invalid NADA_CORS_ORIGIN origin (use scheme://host[:port] with no path/trailing slash): {p}"
            ));
        }
        let hv = HeaderValue::from_str(p)
            .map_err(|_| format!("Invalid NADA_CORS_ORIGIN header value: {p}"))?;
        origins.push(hv);
    }
    if origins.is_empty() {
        Ok(CorsMode::SameOrigin)
    } else {
        Ok(CorsMode::AllowList(origins))
    }
}

/// Parses opt-in `NADA_HSTS` flag (`1`/`true`/`yes` -> true; unset/empty/`0`/`false`/`no` -> false).
pub fn parse_hsts_flag(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
    })
}

pub fn build_router(state: AppState, web_dir: Option<PathBuf>) -> Router {
    build_router_with_options(state, web_dir, RouterOptions::default())
}

pub fn build_router_with_options(
    state: AppState,
    web_dir: Option<PathBuf>,
    opts: RouterOptions,
) -> Router {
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
        .with_state(state);

    match opts.cors {
        CorsMode::SameOrigin => {}
        CorsMode::Any => {
            let cors = CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::RANGE])
                .expose_headers([
                    header::CONTENT_LENGTH,
                    header::CONTENT_RANGE,
                    header::ACCEPT_RANGES,
                    header::CONTENT_TYPE,
                    header::RETRY_AFTER,
                ]);
            router = router.layer(cors);
        }
        CorsMode::AllowList(list) => {
            let cors = CorsLayer::new()
                .allow_origin(AllowOrigin::list(list))
                .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::RANGE])
                .expose_headers([
                    header::CONTENT_LENGTH,
                    header::CONTENT_RANGE,
                    header::ACCEPT_RANGES,
                    header::CONTENT_TYPE,
                    header::RETRY_AFTER,
                ]);
            router = router.layer(cors);
        }
    }

    if let Some(dir) = web_dir {
        if dir.is_dir() {
            let index = dir.join("index.html");
            let service = ServeDir::new(dir).fallback(ServeFile::new(index));
            router = router.fallback_service(service);
        }
    }

    // Apply HSTS AFTER fallback_service so index.html and static assets receive the header too.
    if opts.hsts_enabled {
        router = router.layer(SetResponseHeaderLayer::overriding(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        ));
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
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let section = q.section.trim().to_ascii_lowercase();
    if !is_allowed_home_section(&section) {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid home section".to_string(),
            }),
        )
            .into_response();
    }
    if let Some(hit) = state.home_cache.get(&section).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let sec_key = section.clone();
    match state
        .home_cache
        .get_or_load(&sec_key, |s| !s.items.is_empty(), || async move {
            backend.home_section(&section).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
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
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = composite_key(&q.kind, &q.id) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid collection parameters".to_string(),
            }),
        )
            .into_response();
    };
    if let Some(hit) = state.collection_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let id = q.id;
    let kind = q.kind;
    match state
        .collection_cache
        .get_or_load(&key, |v| !v.is_empty(), || async move {
            backend.collection_tracks(&id, &kind).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

#[derive(Deserialize)]
struct IdQuery {
    id: String,
}

async fn api_album(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IdQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = normalize_key(&q.id) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid album id".to_string(),
            }),
        )
            .into_response();
    };
    if let Some(hit) = state.album_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let id = q.id;
    match state
        .album_cache
        .get_or_load(&key, |a| !a.tracks.is_empty(), || async move {
            backend.album_detail(&id).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

async fn api_artist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IdQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = normalize_key(&q.id) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "Invalid artist id".to_string(),
            }),
        )
            .into_response();
    };
    if let Some(hit) = state.artist_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let id = q.id;
    match state
        .artist_cache
        .get_or_load(&key, |a| !a.name.trim().is_empty(), || async move {
            backend.artist_detail(&id).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

#[derive(Deserialize)]
struct TextSearchQuery {
    q: String,
}

async fn api_search_albums(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TextSearchQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = normalize_key(&q.q) else {
        return Json(Vec::<AlbumSummary>::new()).into_response();
    };
    if let Some(hit) = state.search_albums_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let raw_q = q.q;
    match state
        .search_albums_cache
        .get_or_load(&key, |v| !v.is_empty(), || async move {
            backend.search_albums(&raw_q).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

async fn api_search_artists(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TextSearchQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = normalize_key(&q.q) else {
        return Json(Vec::<ArtistSummary>::new()).into_response();
    };
    if let Some(hit) = state.search_artists_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let raw_q = q.q;
    match state
        .search_artists_cache
        .get_or_load(&key, |v| !v.is_empty(), || async move {
            backend.search_artists(&raw_q).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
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
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    let Some(key) = composite_key(&q.kind, &q.q) else {
        return Json(Vec::<Track>::new()).into_response();
    };
    if let Some(hit) = state.search_tracks_cache.get(&key).await {
        return Json(hit).into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    let backend = Arc::clone(&state.backend);
    let raw_q = q.q;
    let kind = q.kind;
    match state
        .search_tracks_cache
        .get_or_load(&key, |v| !v.is_empty(), || async move {
            backend.search(&raw_q, &kind).await
        })
        .await
    {
        Ok(val) => Json(val).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

#[derive(Deserialize)]
struct VideoIdQuery {
    video_id: String,
}

async fn api_streams(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VideoIdQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    match state.backend.streams(&q.video_id).await {
        Ok(s) => Json(relativize_streams(s)).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
}

async fn api_radio(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VideoIdQuery>,
) -> Response {
    if let Err(err) = state.check_auth(&headers) {
        return err.into_response();
    }
    if let Err(resp) = state.check_bot_cooldown().await {
        return resp;
    }
    match state.backend.radio(&q.video_id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => state.map_upstream_err(e).await,
    }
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

    let _permit = tokio::time::timeout(
        Duration::from_secs(2),
        Arc::clone(&state.cover_sem).acquire_owned(),
    )
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "Cover proxy busy".to_string(),
            }),
        )
    })?
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "Cover proxy unavailable".to_string(),
            }),
        )
    })?;

    let mut resp = state
        .cover_client
        .get(parsed)
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                Json(ApiError {
                    error: e.without_url().to_string(),
                }),
            )
        })?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let raw_ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let content_type = match raw_ct.as_str() {
        "image/jpeg" | "image/jpg" => HeaderValue::from_static("image/jpeg"),
        "image/png" => HeaderValue::from_static("image/png"),
        "image/webp" => HeaderValue::from_static("image/webp"),
        "image/gif" => HeaderValue::from_static("image/gif"),
        _ => {
            return Err((
                StatusCode::BAD_GATEWAY,
                Json(ApiError {
                    error: "Upstream returned unsupported media type".to_string(),
                }),
            ));
        }
    };
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_COVER_BYTES {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(ApiError {
                    error: "Cover image exceeds maximum allowed size".to_string(),
                }),
            ));
        }
    }
    let mut buf = Vec::with_capacity(64 * 1024);
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: e.without_url().to_string(),
            }),
        )
    })? {
        if buf.len().saturating_add(chunk.len()) > MAX_COVER_BYTES {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(ApiError {
                    error: "Cover image exceeds maximum allowed size".to_string(),
                }),
            ));
        }
        buf.extend_from_slice(&chunk);
    }

    Ok((
        status,
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        buf,
    )
        .into_response())
}

/// Zero-copy streaming forwarder to internal `StreamProxy` (`127.0.0.1:<port>/s/<token>`).
/// Preserves HTTP 206 Range support, 1:04 cutoff protection, and disables reverse-proxy buffering.
async fn stream_proxy_forward(
    State(state): State<AppState>,
    method: Method,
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
    let mut req = if method == Method::HEAD {
        state.http_client.head(&upstream_url)
    } else {
        state.http_client.get(&upstream_url)
    }
    .header("X-Nada-Proxy-Token", state.backend.proxy.auth_token());
    if let Some(range) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, range);
    }

    let resp = req.send().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                error: format!("Stream proxy error: {}", e.without_url()),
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
            version: env!("CARGO_PKG_VERSION").to_string(),
        };
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains("\"status\":\"ok\""));
    }

    #[test]
    fn cooldown_response_sets_503_and_retry_after() {
        let resp = cooldown_response(45);
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            resp.headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
            Some("45")
        );
    }

    #[test]
    fn home_section_allowlist_works() {
        assert!(is_allowed_home_section("indonesia"));
        assert!(is_allowed_home_section("international"));
        assert!(is_allowed_home_section("releases"));
        assert!(is_allowed_home_section("community"));
        assert!(!is_allowed_home_section("../etc/passwd"));
        assert!(!is_allowed_home_section("unknown"));
    }

    #[test]
    fn parse_cors_and_hsts_options() {
        assert_eq!(parse_cors_origins(None).unwrap(), CorsMode::SameOrigin);
        assert_eq!(parse_cors_origins(Some("  ")).unwrap(), CorsMode::SameOrigin);
        assert_eq!(parse_cors_origins(Some("*")).unwrap(), CorsMode::Any);
        match parse_cors_origins(Some("https://a.example, http://localhost:8080")).unwrap() {
            CorsMode::AllowList(v) => assert_eq!(v.len(), 2),
            other => panic!("unexpected cors mode: {other:?}"),
        }
        assert!(parse_cors_origins(Some("not-a-url")).is_err());

        assert!(!parse_hsts_flag(None));
        assert!(!parse_hsts_flag(Some("")));
        assert!(!parse_hsts_flag(Some("0")));
        assert!(!parse_hsts_flag(Some("false")));
        assert!(parse_hsts_flag(Some("1")));
        assert!(parse_hsts_flag(Some("true")));
        assert!(parse_hsts_flag(Some("YES")));
    }
}
