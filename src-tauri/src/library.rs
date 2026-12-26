//! Local-first Library & Playlist persistence (`library.json`) for Nada 2.0.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Track;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub cover_path: Option<String>,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalLibrary {
    pub liked_tracks: Vec<Track>,
    pub playlists: Vec<LocalPlaylist>,
}

impl LocalLibrary {
    pub fn is_liked(&self, track_id: &str) -> bool {
        self.liked_tracks.iter().any(|t| t.id == track_id)
    }

    /// Toggles like status for `track`; returns `true` if now liked.
    pub fn toggle_like(&mut self, track: Track) -> bool {
        if let Some(pos) = self.liked_tracks.iter().position(|t| t.id == track.id) {
            self.liked_tracks.remove(pos);
            false
        } else {
            self.liked_tracks.insert(0, track);
            true
        }
    }

    /// Creates a new local playlist, validating non-empty unique name. Returns its id.
    pub fn create_playlist(&mut self, name: &str, description: &str) -> Result<String, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Nama playlist tidak boleh kosong.".to_string());
        }
        if trimmed.chars().count() > 60 {
            return Err("Nama playlist maksimal 60 karakter.".to_string());
        }
        if self
            .playlists
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(trimmed))
        {
            return Err("Playlist dengan nama tersebut sudah ada.".to_string());
        }
        let id = make_playlist_id(self.playlists.len());
        self.playlists.push(LocalPlaylist {
            id: id.clone(),
            name: trimmed.to_string(),
            description: description.trim().chars().take(160).collect(),
            cover_path: None,
            tracks: Vec::new(),
        });
        Ok(id)
    }

    /// Updates an existing playlist's name, description, and optional custom cover image path.
    pub fn update_playlist(
        &mut self,
        id: &str,
        name: &str,
        description: &str,
        cover_path: Option<String>,
    ) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Nama playlist tidak boleh kosong.".to_string());
        }
        if trimmed.chars().count() > 60 {
            return Err("Nama playlist maksimal 60 karakter.".to_string());
        }
        if self
            .playlists
            .iter()
            .any(|p| p.id != id && p.name.eq_ignore_ascii_case(trimmed))
        {
            return Err("Playlist dengan nama tersebut sudah ada.".to_string());
        }
        let pl = self
            .playlists
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| "Playlist tidak ditemukan.".to_string())?;
        pl.name = trimmed.to_string();
        pl.description = description.trim().chars().take(160).collect();
        if let Some(cp) = cover_path {
            pl.cover_path = Some(cp);
        }
        Ok(())
    }

    pub fn delete_playlist(&mut self, id: &str) -> bool {
        let before = self.playlists.len();
        self.playlists.retain(|p| p.id != id);
        self.playlists.len() != before
    }

    pub fn playlist(&self, id: &str) -> Option<&LocalPlaylist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// Adds `track` to playlist `pl_id`. Returns `Ok(true)` if added, `Ok(false)` if already present.
    pub fn add_track_to_playlist(&mut self, pl_id: &str, track: Track) -> Result<bool, String> {
        let pl = self
            .playlists
            .iter_mut()
            .find(|p| p.id == pl_id)
            .ok_or_else(|| "Playlist tidak ditemukan.".to_string())?;
        if pl.tracks.iter().any(|t| t.id == track.id) {
            return Ok(false);
        }
        pl.tracks.push(track);
        Ok(true)
    }

    pub fn remove_track_from_playlist(&mut self, pl_id: &str, idx: usize) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pl_id) else {
            return false;
        };
        if idx < pl.tracks.len() {
            pl.tracks.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn remove_track_by_id(&mut self, pl_id: &str, track_id: &str) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pl_id) else {
            return false;
        };
        let before = pl.tracks.len();
        pl.tracks.retain(|t| t.id != track_id);
        pl.tracks.len() < before
    }
}

fn make_playlist_id(seq: usize) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("pl_{nanos:x}_{seq}")
}

pub fn load_library(path: &Path) -> LocalLibrary {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return LocalLibrary::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_library(path: &Path, lib: &LocalLibrary) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Gagal membuat folder: {e}"))?;
        }
    }
    let bytes = serde_json::to_vec_pretty(lib).map_err(|e| format!("Gagal serialisasi: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis pustaka: {e}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("Gagal menyimpan pustaka: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str) -> Track {
        Track {
            id: id.to_string(),
            name: format!("Lagu {id}"),
            artist: "Hindia".to_string(),
            duration: Some(180),
            cover: None,
            video: false,
        }
    }

    #[test]
    fn playlist_crud_and_validation() {
        let mut lib = LocalLibrary::default();
        assert!(lib.create_playlist("   ", "").is_err());
        let id = lib.create_playlist("Senja di Jakarta", "Santai sore").unwrap();
        assert!(lib.create_playlist("senja di jakarta", "").is_err());

        assert_eq!(lib.add_track_to_playlist(&id, sample("1")).unwrap(), true);
        assert_eq!(lib.add_track_to_playlist(&id, sample("1")).unwrap(), false);
        assert_eq!(lib.playlist(&id).unwrap().tracks.len(), 1);
        assert!(lib.remove_track_from_playlist(&id, 0));
        assert!(lib.playlist(&id).unwrap().tracks.is_empty());
        assert!(lib.delete_playlist(&id));
        assert!(lib.playlists.is_empty());
    }

    #[test]
    fn playlist_update_and_cover_path() {
        let mut lib = LocalLibrary::default();
        let id = lib.create_playlist("Malam", "").unwrap();
        lib.update_playlist(&id, "Malam Tenang", "Santai", Some("/tmp/cover.png".into()))
            .unwrap();
        let pl = lib.playlist(&id).unwrap();
        assert_eq!(pl.name, "Malam Tenang");
        assert_eq!(pl.description, "Santai");
        assert_eq!(pl.cover_path.as_deref(), Some("/tmp/cover.png"));
    }

    #[test]
    fn like_toggle_and_persistence_roundtrip() {
        let mut lib = LocalLibrary::default();
        assert!(lib.toggle_like(sample("a")));
        assert!(lib.is_liked("a"));
        assert!(!lib.toggle_like(sample("a")));
        assert!(!lib.is_liked("a"));
        assert!(lib.toggle_like(sample("b")));

        let dir = std::env::temp_dir().join(format!(
            "nada_lib_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("library.json");
        save_library(&path, &lib).unwrap();
        let loaded = load_library(&path);
        assert_eq!(loaded.liked_tracks.len(), 1);
        assert_eq!(loaded.liked_tracks[0].id, "b");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
