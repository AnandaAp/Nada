use std::path::PathBuf;
use std::sync::Arc;

use rustypipe::client::{ClientType, RustyPipe};
use rustypipe::model::{AlbumItem, AlbumType, ArtistId, ArtistItem, TrackItem, TrackType};
use rustypipe::param::{Country, Language};
use serde_json::Value;

pub use nada_core::{
    AlbumDetail, AlbumSummary, ArtistDetail, ArtistSummary, AudioOption, HomeItem, HomeSection,
    StreamsResponse, Track, VideoOption,
};

pub mod bg_engine;
pub mod cache;
pub mod http;
pub mod proxy;
pub mod streams;

pub struct Backend {
    pub rp: RustyPipe,
    pub proxy: proxy::StreamProxy,
    pub bg: Arc<bg_engine::BgEngine>,
}

fn pick_cover(thumbs: &[rustypipe::model::Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .max_by_key(|t| t.width)
        .map(|t| t.url.clone())
}

fn map_track(t: &TrackItem, video: bool) -> Track {
    Track {
        id: t.id.clone(),
        name: t.name.clone(),
        artist: t
            .artists
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>()
            .join(", "),
        duration: t.duration,
        cover: pick_cover(&t.cover),
        video,
    }
}

fn format_album_type(t: AlbumType) -> String {
    match t {
        AlbumType::Album => "Album",
        AlbumType::Ep => "EP",
        AlbumType::Single => "Single",
        AlbumType::Audiobook => "Audiobook",
        _ => "Album",
    }
    .to_string()
}

fn join_artists(artists: &[ArtistId], fallback_id: Option<&str>, by_va: bool) -> (String, Option<String>) {
    let names: Vec<&str> = artists.iter().map(|a| a.name.as_str()).collect();
    let label = if !names.is_empty() {
        names.join(", ")
    } else if by_va {
        "Various Artists".to_string()
    } else {
        String::new()
    };
    let primary_id = fallback_id
        .map(str::to_string)
        .or_else(|| artists.iter().find_map(|a| a.id.clone()));
    (label, primary_id)
}

fn map_album_item(a: &AlbumItem) -> AlbumSummary {
    let (artist, artist_id) = join_artists(&a.artists, a.artist_id.as_deref(), a.by_va);
    AlbumSummary {
        id: a.id.clone(),
        name: a.name.clone(),
        artist,
        artist_id,
        cover: pick_cover(&a.cover),
        year: a.year,
        album_type: format_album_type(a.album_type),
    }
}

fn map_artist_item(a: &ArtistItem) -> ArtistSummary {
    ArtistSummary {
        id: a.id.clone(),
        name: a.name.clone(),
        avatar: pick_cover(&a.avatar),
        subscriber_count: a.subscriber_count,
    }
}

fn runs_text(value: Option<&Value>) -> String {
    value
        .and_then(|v| v.get("runs"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .collect()
}

fn community_shelf(value: &Value) -> Option<&Value> {
    if let Some(shelf) = value.get("musicCarouselShelfRenderer") {
        let title = runs_text(shelf.pointer(
            "/header/musicCarouselShelfBasicHeaderRenderer/title",
        ));
        if title == "Trending community playlists" {
            return Some(shelf);
        }
    }
    match value {
        Value::Object(object) => object.values().find_map(community_shelf),
        Value::Array(array) => array.iter().find_map(community_shelf),
        _ => None,
    }
}

pub fn parse_community_home(value: &Value) -> Result<Vec<HomeItem>, String> {
    let shelf = community_shelf(value)
        .ok_or_else(|| "Trending community playlists shelf not found".to_string())?;
    let cards = shelf
        .get("contents")
        .and_then(Value::as_array)
        .ok_or_else(|| "Trending community playlists shelf has no contents".to_string())?;
    Ok(cards
        .iter()
        .filter_map(|card| {
            let card = card.get("musicTwoRowItemRenderer")?;
            let id = card
                .pointer("/navigationEndpoint/browseEndpoint/browseId")?
                .as_str()?
                .strip_prefix("VL")?;
            let name = runs_text(card.get("title"));
            if id.is_empty() || name.trim().is_empty() {
                return None;
            }
            let cover = card
                .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|thumbnail| {
                    let url = thumbnail.get("url")?.as_str()?;
                    if url.is_empty() {
                        return None;
                    }
                    let width = thumbnail.get("width").and_then(Value::as_u64).unwrap_or(0);
                    Some((width, url))
                })
                .max_by_key(|(width, _)| *width)
                .map(|(_, url)| url.to_string());
            Some(HomeItem {
                id: id.to_string(),
                name,
                artist: runs_text(card.get("subtitle")),
                artist_id: None,
                cover,
                kind: "playlist".to_string(),
                duration: None,
                video: false,
            })
        })
        .take(8)
        .collect())
}

/// Resolve persistent storage directory with Termux/Linux env var override.
pub fn resolve_storage_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("NADA_STORAGE_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        return local.join("com.anand.nada");
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join(".local/share/nada");
        }
    }
    std::env::temp_dir().join("com.anand.nada")
}

/// Resolve stream cache directory with optional `NADA_CACHE_DIR` override.
pub fn resolve_cache_dir(storage_dir: &PathBuf) -> PathBuf {
    if let Ok(custom) = std::env::var("NADA_CACHE_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    storage_dir.join("stream_cache")
}

impl Backend {
    pub fn init(storage_dir: PathBuf) -> Result<Self, String> {
        Self::init_internal(storage_dir, None)
    }

    pub fn init_with_runtime(
        storage_dir: PathBuf,
        rt_handle: tokio::runtime::Handle,
    ) -> Result<Self, String> {
        Self::init_internal(storage_dir, Some(rt_handle))
    }

    fn init_internal(
        storage_dir: PathBuf,
        rt_handle: Option<tokio::runtime::Handle>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(&storage_dir).map_err(|e| e.to_string())?;
        let cache_dir = resolve_cache_dir(&storage_dir);
        let _ = std::fs::remove_dir_all(&cache_dir);
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let proxy_log = storage_dir.join("proxy.log");
        let proxy = proxy::StreamProxy::start_with_handle(proxy_log, cache_dir, rt_handle)?;
        let rp = RustyPipe::builder()
            .storage_dir(&storage_dir)
            .build()
            .map_err(|e| e.to_string())?;
        let host = bg_engine::start_default_js_host(Some(&storage_dir))?;
        let bg = Arc::new(bg_engine::BgEngine::with_storage_dir(
            host,
            Some(storage_dir),
        )?);

        Ok(Self { rp, proxy, bg })
    }

    pub async fn home_section(&self, section: &str) -> Result<HomeSection, String> {
        let q = self
            .rp
            .query()
            .unauthenticated()
            .lang(Language::En)
            .country(Country::Id);
        let items = match section {
            "community" => {
                let raw = q
                    .raw(
                        ClientType::DesktopMusic,
                        "browse",
                        &serde_json::json!({ "browseId": "FEmusic_home" }),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let value: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                parse_community_home(&value).unwrap_or_default()
            }
            "releases" => q
                .music_new_albums()
                .await
                .map_err(|e| e.to_string())?
                .iter()
                .take(8)
                .map(|album| HomeItem {
                    id: album.id.clone(),
                    name: album.name.clone(),
                    artist: album
                        .artists
                        .iter()
                        .map(|artist| artist.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    artist_id: album.artists.iter().find_map(|artist| artist.id.clone()),
                    cover: pick_cover(&album.cover),
                    kind: "album".to_string(),
                    duration: None,
                    video: false,
                })
                .collect(),
            "indonesia" | "international" => {
                let region = if section == "indonesia" {
                    Country::Id
                } else {
                    Country::Zz
                };
                let charts = q.music_charts(Some(region)).await.map_err(|e| e.to_string())?;
                let name = if region == Country::Id {
                    "Daily Top Music Videos - Indonesia"
                } else {
                    "Daily Top Music Videos - Global"
                };
                let playlist = charts
                    .playlists
                    .iter()
                    .find(|playlist| playlist.name == name)
                    .ok_or_else(|| format!("Daily chart playlist unavailable: {name}"))?;
                q.music_playlist(&playlist.id)
                    .await
                    .map_err(|e| e.to_string())?
                    .tracks
                    .items
                    .iter()
                    .filter(|track| track.track_type != TrackType::Episode)
                    .take(8)
                    .map(|track| {
                        let artist_id = track.artists.iter().find_map(|a| a.id.clone());
                        let track = map_track(track, false);
                        HomeItem {
                            id: track.id,
                            name: track.name,
                            artist: track.artist,
                            artist_id,
                            cover: track.cover,
                            kind: "track".to_string(),
                            duration: track.duration,
                            video: track.video,
                        }
                    })
                    .collect()
            }
            _ => return Err(format!("Unsupported home section: {section}")),
        };
        Ok(HomeSection { items })
    }

    pub async fn collection_tracks(&self, id: &str, kind: &str) -> Result<Vec<Track>, String> {
        let q = self
            .rp
            .query()
            .unauthenticated()
            .lang(Language::En)
            .country(Country::Id);
        let tracks = match kind {
            "album" => q.music_album(id).await.map_err(|e| e.to_string())?.tracks,
            "playlist" => q
                .music_playlist(id)
                .await
                .map_err(|e| e.to_string())?
                .tracks
                .items,
            _ => return Err(format!("Unsupported collection kind: {kind}")),
        };
        Ok(tracks
            .iter()
            .filter(|track| track.track_type != TrackType::Episode)
            .map(|track| map_track(track, track.track_type == TrackType::Video))
            .collect())
    }

    pub async fn search(&self, query: &str, kind: &str) -> Result<Vec<Track>, String> {
        let q = self.rp.query();
        let items = if kind == "videos" {
            q.music_search_videos(query)
                .await
                .map_err(|e| e.to_string())?
                .items
                .items
        } else {
            q.music_search_tracks(query)
                .await
                .map_err(|e| e.to_string())?
                .items
                .items
        };
        Ok(items
            .iter()
            .map(|t| map_track(t, kind == "videos"))
            .collect())
    }

    pub async fn search_albums(&self, query: &str) -> Result<Vec<AlbumSummary>, String> {
        let res = self
            .rp
            .query()
            .music_search_albums(query)
            .await
            .map_err(|e| e.to_string())?;
        Ok(res.items.items.iter().map(map_album_item).collect())
    }

    pub async fn search_artists(&self, query: &str) -> Result<Vec<ArtistSummary>, String> {
        let res = self
            .rp
            .query()
            .music_search_artists(query)
            .await
            .map_err(|e| e.to_string())?;
        Ok(res.items.items.iter().map(map_artist_item).collect())
    }

    pub async fn album_detail(&self, id: &str) -> Result<AlbumDetail, String> {
        let album = self
            .rp
            .query()
            .unauthenticated()
            .lang(Language::En)
            .country(Country::Id)
            .music_album(id)
            .await
            .map_err(|e| e.to_string())?;
        let (artist, artist_id) =
            join_artists(&album.artists, album.artist_id.as_deref(), album.by_va);
        let tracks = album
            .tracks
            .iter()
            .filter(|t| t.track_type != TrackType::Episode)
            .map(|t| map_track(t, t.track_type == TrackType::Video))
            .collect();
        Ok(AlbumDetail {
            id: album.id,
            name: album.name,
            artist,
            artist_id,
            cover: pick_cover(&album.cover),
            year: album.year,
            album_type: format_album_type(album.album_type),
            tracks,
        })
    }

    pub async fn artist_detail(&self, id: &str) -> Result<ArtistDetail, String> {
        let artist = self
            .rp
            .query()
            .unauthenticated()
            .lang(Language::En)
            .country(Country::Id)
            .music_artist(id, false)
            .await
            .map_err(|e| e.to_string())?;
        let tracks = artist
            .tracks
            .iter()
            .filter(|t| t.track_type != TrackType::Episode)
            .map(|t| map_track(t, t.track_type == TrackType::Video))
            .collect();
        let albums = artist.albums.iter().map(map_album_item).collect();
        let similar_artists = artist.similar_artists.iter().map(map_artist_item).collect();
        Ok(ArtistDetail {
            id: artist.id,
            name: artist.name,
            header_image: pick_cover(&artist.header_image),
            description: artist.description,
            subscriber_count: artist.subscriber_count,
            tracks,
            albums,
            similar_artists,
        })
    }

    pub async fn streams(&self, video_id: &str) -> Result<StreamsResponse, String> {
        let resolved = match streams::resolve_streams(&self.bg, &self.proxy, video_id).await {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("[nada-server] resolve_streams failed for {video_id}: {e}");
                None
            }
        };
        if let Some(resolved) = resolved {
            let audio: Vec<AudioOption> = resolved
                .audio
                .into_iter()
                .map(|s| AudioOption {
                    url: s.url,
                    mime: s.mime,
                    bitrate: s.bitrate,
                })
                .collect();

            let muxed: Vec<VideoOption> = resolved
                .muxed
                .into_iter()
                .map(|s| VideoOption {
                    url: s.url,
                    mime: s.mime,
                    quality: s.quality,
                    height: s.height,
                })
                .collect();

            let video_only: Vec<VideoOption> = resolved
                .video_only
                .into_iter()
                .map(|s| VideoOption {
                    url: s.url,
                    mime: s.mime,
                    quality: s.quality,
                    height: s.height,
                })
                .collect();

            return Ok(StreamsResponse {
                muxed,
                video_only,
                audio,
                expires_in_seconds: resolved.expires_in_seconds,
            });
        }

        let player = self
            .rp
            .query()
            .player_from_client(video_id, ClientType::Ios)
            .await
            .map_err(|e| e.to_string())?;

        let mut audio: Vec<AudioOption> = player
            .audio_streams
            .iter()
            .filter(|s| s.drm_track_type.is_none())
            .map(|s| AudioOption {
                url: self.proxy.register(&s.url, Some(s.size), Some(&s.mime)),
                mime: s.mime.clone(),
                bitrate: s.bitrate,
            })
            .collect();
        audio.sort_by(|a, b| b.bitrate.cmp(&a.bitrate));

        let mut muxed: Vec<VideoOption> = player
            .video_streams
            .iter()
            .filter(|s| s.drm_track_type.is_none())
            .map(|s| VideoOption {
                url: self.proxy.register(&s.url, s.size, Some(&s.mime)),
                mime: s.mime.clone(),
                quality: s.quality.clone(),
                height: s.height,
            })
            .collect();
        muxed.sort_by(|a, b| b.height.cmp(&a.height));

        let mut video_only: Vec<VideoOption> = player
            .video_only_streams
            .iter()
            .filter(|s| s.drm_track_type.is_none())
            .map(|s| VideoOption {
                url: self.proxy.register(&s.url, s.size, Some(&s.mime)),
                mime: s.mime.clone(),
                quality: s.quality.clone(),
                height: s.height,
            })
            .collect();
        video_only.sort_by(|a, b| b.height.cmp(&a.height));

        Ok(StreamsResponse {
            muxed,
            video_only,
            audio,
            expires_in_seconds: player.expires_in_seconds,
        })
    }

    pub async fn radio(&self, video_id: &str) -> Result<Vec<Track>, String> {
        let p = self
            .rp
            .query()
            .music_radio_track(video_id)
            .await
            .map_err(|e| e.to_string())?;
        Ok(p.items.iter().map(|t| map_track(t, false)).collect())
    }
}
