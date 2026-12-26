use serde::{Deserialize, Serialize};

pub mod i18n;
pub use i18n::{Language, Strings};

// ============================================================================
// Shared Domain Models (Desktop Native & Web WASM)
// ============================================================================

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub duration: Option<u32>,
    pub cover: Option<String>,
    pub video: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HomeSection {
    pub items: Vec<HomeItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HomeItem {
    pub id: String,
    pub name: String,
    pub artist: String,
    #[serde(default)]
    pub artist_id: Option<String>,
    pub cover: Option<String>,
    pub kind: String,
    pub duration: Option<u32>,
    pub video: bool,
}

impl HomeItem {
    pub fn into_track(self) -> Track {
        Track {
            id: self.id,
            name: self.name,
            artist: self.artist,
            duration: self.duration,
            cover: self.cover,
            video: self.video,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AudioOption {
    pub url: String,
    pub mime: String,
    pub bitrate: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VideoOption {
    pub url: String,
    pub mime: String,
    pub quality: String,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StreamsResponse {
    pub muxed: Vec<VideoOption>,
    pub video_only: Vec<VideoOption>,
    pub audio: Vec<AudioOption>,
    pub expires_in_seconds: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub error: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub subscriber_count: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AlbumSummary {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub cover: Option<String>,
    pub year: Option<u16>,
    pub album_type: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ArtistDetail {
    pub id: String,
    pub name: String,
    pub header_image: Option<String>,
    pub description: Option<String>,
    pub subscriber_count: Option<u64>,
    pub tracks: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub similar_artists: Vec<ArtistSummary>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AlbumDetail {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub cover: Option<String>,
    pub year: Option<u16>,
    pub album_type: String,
    pub tracks: Vec<Track>,
}

pub fn format_subscriber_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1} jt subscriber", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1} rb subscriber", count as f64 / 1_000.0)
    } else {
        format!("{count} subscriber")
    }
}

// ============================================================================
// Playback Preferences & Modes
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CloseAction {
    MinimizeToTray,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum VideoQualityPref {
    #[default]
    Auto,
    P1080,
    P720,
    P480,
    P360,
}

impl VideoQualityPref {
    pub const ALL: [Self; 5] = [Self::Auto, Self::P1080, Self::P720, Self::P480, Self::P360];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum SearchTab {
    #[default]
    Tracks,
    Videos,
    Albums,
    Artists,
}

// ============================================================================
// Shared Business Logic Helpers
// ============================================================================

pub fn target_video_height(pref: VideoQualityPref, bandwidth_bps: u64) -> u32 {
    match pref {
        VideoQualityPref::P1080 => 1080,
        VideoQualityPref::P720 => 720,
        VideoQualityPref::P480 => 480,
        VideoQualityPref::P360 => 360,
        VideoQualityPref::Auto => {
            if bandwidth_bps == 0 || bandwidth_bps >= 5_000_000 {
                1080
            } else if bandwidth_bps >= 2_000_000 {
                720
            } else if bandwidth_bps >= 800_000 {
                480
            } else {
                360
            }
        }
    }
}

/// Convert a local proxy URL like `http://127.0.0.1:54321/s/<token>` into `/s/<token>`
/// so web clients and remote desktop clients resolve it against `nada-server`.
pub fn rewrite_proxy_url_to_relative(url: &str) -> String {
    if let Some(idx) = url.find("/s/") {
        url[idx..].to_string()
    } else {
        url.to_string()
    }
}

/// Rewrite all stream URLs inside a `StreamsResponse` to relative `/s/<token>` paths.
pub fn relativize_streams(mut resp: StreamsResponse) -> StreamsResponse {
    for s in &mut resp.audio {
        s.url = rewrite_proxy_url_to_relative(&s.url);
    }
    for s in &mut resp.muxed {
        s.url = rewrite_proxy_url_to_relative(&s.url);
    }
    for s in &mut resp.video_only {
        s.url = rewrite_proxy_url_to_relative(&s.url);
    }
    resp
}

/// SSRF allowlist for YouTube / Google album artwork domains.
pub fn is_allowed_cover_host(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty()
        || h.contains('@')
        || h.contains(':')
        || h.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    matches!(
        h.as_str(),
        "lh3.googleusercontent.com"
            | "i.ytimg.com"
            | "i9.ytimg.com"
            | "yt3.ggpht.com"
            | "yt3.googleusercontent.com"
            | "music.youtube.com"
    ) || h.ends_with(".googleusercontent.com")
        || h.ends_with(".ytimg.com")
        || h.ends_with(".ggpht.com")
}

/// Format seconds as `M:SS` or `H:MM:SS`.
pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// ============================================================================
// Shared Queue & Playback State Machine
// ============================================================================

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueState {
    pub queue: Vec<Track>,
    pub original_queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub autoplay: bool,
}

impl QueueState {
    pub fn current_track(&self) -> Option<&Track> {
        self.queue_index.and_then(|i| self.queue.get(i))
    }

    pub fn set_queue(&mut self, tracks: Vec<Track>, start_index: usize) {
        self.original_queue = tracks.clone();
        self.queue = tracks;
        self.shuffle = false;
        self.queue_index = if self.queue.is_empty() {
            None
        } else {
            Some(start_index.min(self.queue.len() - 1))
        };
    }

    pub fn next_index(&self, manual: bool) -> Option<usize> {
        if self.queue.is_empty() {
            return None;
        }
        let cur = self.queue_index.unwrap_or(0);
        if !manual && self.repeat == RepeatMode::One {
            return Some(cur);
        }
        if cur + 1 < self.queue.len() {
            Some(cur + 1)
        } else if self.repeat == RepeatMode::All {
            Some(0)
        } else {
            None
        }
    }

    pub fn prev_index(&self) -> Option<usize> {
        if self.queue.is_empty() {
            return None;
        }
        let cur = self.queue_index.unwrap_or(0);
        if cur > 0 {
            Some(cur - 1)
        } else if self.repeat == RepeatMode::All {
            Some(self.queue.len() - 1)
        } else {
            Some(0)
        }
    }

    /// Toggle queue-preserving shuffle: keeps the currently playing track at index 0.
    pub fn toggle_shuffle(&mut self, seed: u64) {
        if self.queue.len() <= 1 {
            self.shuffle = !self.shuffle;
            return;
        }
        let current_id = self.current_track().map(|t| t.id.clone());
        if !self.shuffle {
            self.original_queue = self.queue.clone();
            let mut rest: Vec<Track> = Vec::with_capacity(self.queue.len());
            let mut current_track = None;
            for (idx, t) in self.queue.drain(..).enumerate() {
                if Some(idx) == self.queue_index {
                    current_track = Some(t);
                } else {
                    rest.push(t);
                }
            }
            // Deterministic Fisher-Yates using xorshift64 so it works identically on Native & WASM
            let mut state = if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed };
            for i in (1..rest.len()).rev() {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let j = (state as usize) % (i + 1);
                rest.swap(i, j);
            }
            if let Some(cur) = current_track {
                self.queue.push(cur);
                self.queue_index = Some(0);
            }
            self.queue.extend(rest);
            self.shuffle = true;
        } else {
            self.queue = self.original_queue.clone();
            self.queue_index = current_id
                .and_then(|id| self.queue.iter().position(|t| t.id == id))
                .or_else(|| (!self.queue.is_empty()).then_some(0));
            self.shuffle = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(id: &str) -> Track {
        Track {
            id: id.to_string(),
            name: format!("Song {id}"),
            artist: "Artist".to_string(),
            duration: Some(180),
            cover: None,
            video: false,
        }
    }

    #[test]
    fn rewrite_proxy_url_extracts_relative_path() {
        assert_eq!(
            rewrite_proxy_url_to_relative("http://127.0.0.1:51234/s/deadbeef"),
            "/s/deadbeef"
        );
        assert_eq!(rewrite_proxy_url_to_relative("/s/abc123"), "/s/abc123");
    }

    #[test]
    fn cover_host_allowlist_blocks_ssrf() {
        assert!(is_allowed_cover_host("lh3.googleusercontent.com"));
        assert!(is_allowed_cover_host("i.ytimg.com"));
        assert!(!is_allowed_cover_host("127.0.0.1"));
        assert!(!is_allowed_cover_host("evil.example.com"));
    }

    #[test]
    fn shuffle_preserves_current_track_and_restores_original_order() {
        let mut qs = QueueState::default();
        qs.set_queue(
            vec![
                sample_track("a"),
                sample_track("b"),
                sample_track("c"),
                sample_track("d"),
            ],
            2,
        );
        assert_eq!(qs.current_track().unwrap().id, "c");

        qs.toggle_shuffle(42);
        assert!(qs.shuffle);
        assert_eq!(qs.queue_index, Some(0));
        assert_eq!(qs.current_track().unwrap().id, "c");
        assert_eq!(qs.queue.len(), 4);

        qs.toggle_shuffle(42);
        assert!(!qs.shuffle);
        assert_eq!(qs.current_track().unwrap().id, "c");
        assert_eq!(qs.queue_index, Some(2));
    }

    #[test]
    fn format_duration_handles_minutes_and_hours() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(65.0), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
    }
}
