use nada_core::{Language, QueueState, RepeatMode, Track, VideoQualityPref};
use serde::{Deserialize, Serialize};

const PREFS_KEY: &str = "nada_web_prefs_v1";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WebPlaylist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WebPrefs {
    pub volume: f64,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub autoplay: bool,
    pub want_video: bool,
    pub video_quality: VideoQualityPref,
    pub language: Language,
    pub queue: Vec<Track>,
    pub original_queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub liked_tracks: Vec<Track>,
    pub playlists: Vec<WebPlaylist>,
    pub recent_searches: Vec<String>,
}

impl Default for WebPrefs {
    fn default() -> Self {
        Self {
            volume: 0.85,
            repeat: RepeatMode::Off,
            shuffle: false,
            autoplay: true,
            want_video: false,
            video_quality: VideoQualityPref::Auto,
            language: Language::default(),
            queue: Vec::new(),
            original_queue: Vec::new(),
            queue_index: None,
            liked_tracks: Vec::new(),
            playlists: Vec::new(),
            recent_searches: Vec::new(),
        }
    }
}

impl WebPrefs {
    pub fn into_queue_state(&self) -> QueueState {
        let mut qs = QueueState {
            queue: self.queue.clone(),
            original_queue: self.original_queue.clone(),
            queue_index: self.queue_index,
            repeat: self.repeat,
            shuffle: self.shuffle,
            autoplay: self.autoplay,
        };
        if let Some(idx) = qs.queue_index {
            if idx >= qs.queue.len() {
                qs.queue_index = (!qs.queue.is_empty()).then_some(0);
            }
        }
        qs
    }
}

pub fn load_prefs() -> WebPrefs {
    let raw = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(PREFS_KEY).ok().flatten());

    let mut prefs: WebPrefs = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    if !prefs.volume.is_finite() {
        prefs.volume = 0.85;
    } else {
        prefs.volume = prefs.volume.clamp(0.0, 1.0);
    }
    prefs
}

pub fn save_prefs(prefs: &WebPrefs) {
    let Ok(json) = serde_json::to_string(prefs) else {
        return;
    };
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(PREFS_KEY, &json);
    }
}
