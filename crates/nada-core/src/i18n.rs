use serde::{Deserialize, Serialize};

/// Supported UI languages for Nada (Desktop Native & Web WASM).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Id,
    En,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::Id, Language::En];

    pub const fn code(self) -> &'static str {
        match self {
            Language::Id => "id",
            Language::En => "en",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Language::Id => "Indonesia",
            Language::En => "English",
        }
    }

    pub const fn full_label(self) -> &'static str {
        match self {
            Language::Id => "Bahasa Indonesia",
            Language::En => "English",
        }
    }

    /// Returns a zero-allocation static lookup table for the active language.
    pub const fn strings(self) -> &'static Strings {
        match self {
            Language::Id => &STRINGS_ID,
            Language::En => &STRINGS_EN,
        }
    }
}

/// Zero-allocation compile-time checked UI copy table shared across Desktop and Web-UI.
#[derive(Clone, Copy, Debug)]
pub struct Strings {
    // Navigation
    pub nav_home: &'static str,
    pub nav_search: &'static str,
    pub nav_library: &'static str,
    pub nav_queue: &'static str,
    pub nav_profile: &'static str,
    pub nav_settings: &'static str,
    pub nav_playlists_header: &'static str,
    pub nav_mini_player: &'static str,

    // Search tabs
    pub tab_songs: &'static str,
    pub tab_videos: &'static str,
    pub tab_albums: &'static str,
    pub tab_artists: &'static str,
    pub search_placeholder: &'static str,

    // Queue
    pub queue_title: &'static str,
    pub queue_eyebrow: &'static str,
    pub queue_now_playing: &'static str,
    pub queue_up_next: &'static str,
    pub queue_shuffle: &'static str,
    pub queue_clear: &'static str,
    pub queue_empty: &'static str,
    pub queue_more: &'static str,
    pub queue_delete: &'static str,
    pub queue_pin: &'static str,
    pub queue_unpin: &'static str,

    // Context menu & Playlist modals
    pub ctx_play_now: &'static str,
    pub ctx_play_next: &'static str,
    pub ctx_add_queue: &'static str,
    pub ctx_like: &'static str,
    pub ctx_liked_remove: &'static str,
    pub ctx_add_playlist: &'static str,
    pub ctx_remove_queue: &'static str,
    pub modal_add_pl_title: &'static str,
    pub modal_create_pl_title: &'static str,
    pub modal_edit_pl_title: &'static str,
    pub modal_new_pl_cta: &'static str,
    pub modal_create_pl_cta: &'static str,
    pub modal_save_changes: &'static str,
    pub modal_local_playlists: &'static str,
    pub modal_search_pl_hint: &'static str,
    pub modal_no_pl_match: &'static str,
    pub modal_empty_pl_msg: &'static str,
    pub modal_pl_name_label: &'static str,
    pub modal_pl_desc_label: &'static str,

    // Settings
    pub settings_eyebrow: &'static str,
    pub settings_title: &'static str,
    pub settings_subtitle: &'static str,
    pub settings_group_audio: &'static str,
    pub settings_group_storage: &'static str,
    pub settings_group_system: &'static str,
    pub settings_group_updates: &'static str,
    pub settings_language_title: &'static str,
    pub settings_language_sub: &'static str,
    pub settings_startup_title: &'static str,
    pub settings_startup_sub: &'static str,
    pub settings_tray_title: &'static str,
    pub settings_tray_sub: &'static str,
    pub settings_autoplay_title: &'static str,
    pub settings_autoplay_sub: &'static str,
    pub settings_audio_quality_title: &'static str,
    pub settings_audio_quality_sub: &'static str,
    pub settings_quality_high: &'static str,
    pub settings_quality_normal: &'static str,
    pub settings_quality_saver: &'static str,
    pub settings_eq_title: &'static str,
    pub settings_eq_active_prefix: &'static str,
    pub settings_eq_inactive: &'static str,
    pub settings_offline_title: &'static str,
    pub settings_offline_manage: &'static str,
    pub settings_offline_used: &'static str,
    pub settings_check_update: &'static str,
    pub settings_checking_update: &'static str,
    pub settings_update_latest: &'static str,
    pub settings_update_available: &'static str,
    pub settings_close: &'static str,
    pub settings_on: &'static str,
    pub settings_off: &'static str,
}

pub const STRINGS_ID: Strings = Strings {
    nav_home: "Beranda",
    nav_search: "Cari",
    nav_library: "Pustaka",
    nav_queue: "Antrean",
    nav_profile: "Profil",
    nav_settings: "Pengaturan",
    nav_playlists_header: "PLAYLIST",
    nav_mini_player: "Mini-Player",

    tab_songs: "Lagu",
    tab_videos: "Video",
    tab_albums: "Album",
    tab_artists: "Artis",
    search_placeholder: "Cari lagu, artis, album, atau video...",

    queue_title: "Antrean",
    queue_eyebrow: "PEMUTARAN AKTIF",
    queue_now_playing: "Sedang Diputar",
    queue_up_next: "Daftar Antrean",
    queue_shuffle: "Acak Antrean",
    queue_clear: "Bersihkan",
    queue_empty: "Antrean masih kosong.",
    queue_more: "Lainnya",
    queue_delete: "Hapus",
    queue_pin: "Sematkan",
    queue_unpin: "Lepas sematan",

    ctx_play_now: "Putar sekarang",
    ctx_play_next: "Putar selanjutnya",
    ctx_add_queue: "Tambahkan ke antrean",
    ctx_like: "Suka lagu",
    ctx_liked_remove: "Disukai (Hapus)",
    ctx_add_playlist: "Tambahkan ke playlist",
    ctx_remove_queue: "Hapus dari antrean",
    modal_add_pl_title: "Tambahkan ke Playlist",
    modal_create_pl_title: "Buat Playlist Baru",
    modal_edit_pl_title: "Edit Playlist",
    modal_new_pl_cta: "Playlist Baru",
    modal_create_pl_cta: "Buat Playlist",
    modal_save_changes: "Simpan Perubahan",
    modal_local_playlists: "PLAYLIST LOKAL",
    modal_search_pl_hint: "Cari playlist...",
    modal_no_pl_match: "Tidak ada playlist yang cocok",
    modal_empty_pl_msg: "Belum ada playlist lokal. Buat playlist baru untuk menyimpan lagu ini.",
    modal_pl_name_label: "Nama Playlist",
    modal_pl_desc_label: "Deskripsi (opsional)",

    settings_eyebrow: "PREFERENSI",
    settings_title: "Pengaturan",
    settings_subtitle: "Atur audio, penyimpanan lokal, dan perilaku aplikasi.",
    settings_group_audio: "AUDIO & PEMUTARAN",
    settings_group_storage: "PENYIMPANAN LOKAL",
    settings_group_system: "SISTEM & APLIKASI",
    settings_group_updates: "PEMBARUAN",
    settings_language_title: "Bahasa",
    settings_language_sub: "Pilih bahasa tampilan antarmuka Nada.",
    settings_startup_title: "Jalankan saat startup",
    settings_startup_sub: "Buka otomatis saat komputer menyala",
    settings_tray_title: "Jalankan di system tray",
    settings_tray_sub: "Tetap berjalan saat jendela ditutup",
    settings_autoplay_title: "Putar otomatis",
    settings_autoplay_sub: "Lanjutkan lagu serupa saat antrean selesai",
    settings_audio_quality_title: "Kualitas Audio",
    settings_audio_quality_sub: "Pilih kualitas streaming dan unduhan (Opus / M4A).",
    settings_quality_high: "Tinggi",
    settings_quality_normal: "Normal",
    settings_quality_saver: "Hemat Data",
    settings_eq_title: "Equalizer 5-Band",
    settings_eq_active_prefix: "Preset aktif",
    settings_eq_inactive: "Nonaktif · aktifkan untuk atur frekuensi",
    settings_offline_title: "Unduhan Luring",
    settings_offline_manage: "Kelola",
    settings_offline_used: "terpakai",
    settings_check_update: "Cek Pembaruan",
    settings_checking_update: "Memeriksa pembaruan…",
    settings_update_latest: "Sudah versi terbaru",
    settings_update_available: "Tersedia",
    settings_close: "Tutup",
    settings_on: "Aktif",
    settings_off: "Mati",
};

pub const STRINGS_EN: Strings = Strings {
    nav_home: "Home",
    nav_search: "Search",
    nav_library: "Library",
    nav_queue: "Queue",
    nav_profile: "Profile",
    nav_settings: "Settings",
    nav_playlists_header: "PLAYLISTS",
    nav_mini_player: "Mini-Player",

    tab_songs: "Songs",
    tab_videos: "Videos",
    tab_albums: "Albums",
    tab_artists: "Artists",
    search_placeholder: "Search songs, artists, albums, or videos...",

    queue_title: "Queue",
    queue_eyebrow: "NOW PLAYING",
    queue_now_playing: "Now Playing",
    queue_up_next: "Up Next",
    queue_shuffle: "Shuffle Queue",
    queue_clear: "Clear",
    queue_empty: "Queue is empty.",
    queue_more: "More",
    queue_delete: "Delete",
    queue_pin: "Pin",
    queue_unpin: "Unpin",

    ctx_play_now: "Play now",
    ctx_play_next: "Play next",
    ctx_add_queue: "Add to queue",
    ctx_like: "Like song",
    ctx_liked_remove: "Liked (Remove)",
    ctx_add_playlist: "Add to playlist",
    ctx_remove_queue: "Remove from queue",
    modal_add_pl_title: "Add to Playlist",
    modal_create_pl_title: "Create New Playlist",
    modal_edit_pl_title: "Edit Playlist",
    modal_new_pl_cta: "New Playlist",
    modal_create_pl_cta: "Create Playlist",
    modal_save_changes: "Save Changes",
    modal_local_playlists: "LOCAL PLAYLISTS",
    modal_search_pl_hint: "Search playlists...",
    modal_no_pl_match: "No matching playlists",
    modal_empty_pl_msg: "No local playlists yet. Create one to save this song.",
    modal_pl_name_label: "Playlist Name",
    modal_pl_desc_label: "Description (optional)",

    settings_eyebrow: "PREFERENCES",
    settings_title: "Settings",
    settings_subtitle: "Manage audio, local storage, and app behavior.",
    settings_group_audio: "AUDIO & PLAYBACK",
    settings_group_storage: "LOCAL STORAGE",
    settings_group_system: "SYSTEM & APP",
    settings_group_updates: "UPDATES",
    settings_language_title: "Language",
    settings_language_sub: "Choose Nada's interface language.",
    settings_startup_title: "Launch at startup",
    settings_startup_sub: "Open automatically when your computer starts",
    settings_tray_title: "Run in system tray",
    settings_tray_sub: "Keep playing when the window is closed",
    settings_autoplay_title: "Autoplay",
    settings_autoplay_sub: "Continue with similar tracks when the queue ends",
    settings_audio_quality_title: "Audio Quality",
    settings_audio_quality_sub: "Choose streaming and download quality (Opus / M4A).",
    settings_quality_high: "High",
    settings_quality_normal: "Normal",
    settings_quality_saver: "Data Saver",
    settings_eq_title: "5-Band Equalizer",
    settings_eq_active_prefix: "Active preset",
    settings_eq_inactive: "Disabled · enable to adjust frequencies",
    settings_offline_title: "Offline Downloads",
    settings_offline_manage: "Manage",
    settings_offline_used: "used",
    settings_check_update: "Check for Updates",
    settings_checking_update: "Checking for updates…",
    settings_update_latest: "Up to date",
    settings_update_available: "Available",
    settings_close: "Close",
    settings_on: "On",
    settings_off: "Off",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_defaults_and_codes() {
        assert_eq!(Language::default(), Language::Id);
        assert_eq!(Language::Id.code(), "id");
        assert_eq!(Language::En.code(), "en");
        assert_eq!(Language::ALL.len(), 2);
    }

    #[test]
    fn strings_are_distinct_and_non_empty() {
        assert_ne!(Language::Id.strings().nav_home, Language::En.strings().nav_home);
        assert_eq!(Language::Id.strings().queue_more, "Lainnya");
        assert_eq!(Language::En.strings().queue_more, "More");
    }
}
