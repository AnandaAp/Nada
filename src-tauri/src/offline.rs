//! Pure-Rust offline audio manager (`%LOCALAPPDATA%\com.anand.nada\offline\`) for Nada 2.0.
//! Stores real `Opus` / `M4A` streams downloaded via `reqwest` — zero external binaries.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineEntry {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration: Option<u32>,
    pub file_name: String,
    pub size_bytes: u64,
    pub format: String,
    pub downloaded_at_unix: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OfflineIndex {
    pub entries: Vec<OfflineEntry>,
}

pub fn offline_dir() -> PathBuf {
    crate::resolve_storage_dir().join("offline")
}

pub fn offline_index_path(dir: &Path) -> PathBuf {
    dir.join("offline_index.json")
}

pub fn load_offline_index(dir: &Path) -> OfflineIndex {
    let Ok(raw) = std::fs::read_to_string(offline_index_path(dir)) else {
        return OfflineIndex::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_offline_index(dir: &Path, index: &OfflineIndex) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Gagal membuat folder unduhan: {e}"))?;
    let path = offline_index_path(dir);
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(index).map_err(|e| format!("Gagal serialisasi: {e}"))?;
    std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis indeks: {e}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("Gagal menyimpan indeks: {e}"))?;
    Ok(())
}

impl OfflineIndex {
    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.size_bytes).sum()
    }

    fn safe_entry_path(dir: &Path, file_name: &str) -> Option<PathBuf> {
        let mut comps = Path::new(file_name).components();
        match (comps.next(), comps.next()) {
            (Some(std::path::Component::Normal(seg)), None) => Some(dir.join(seg)),
            _ => None,
        }
    }

    pub fn entry_path(&self, dir: &Path, id: &str) -> Option<PathBuf> {
        let e = self.entries.iter().find(|x| x.id == id)?;
        Self::safe_entry_path(dir, &e.file_name)
    }

    /// Verifies each indexed file exists on disk and refreshes byte sizes.
    /// Returns `(ok_count, removed_count)`.
    pub fn sync_verify(&mut self, dir: &Path) -> (usize, usize) {
        let mut ok = 0usize;
        let mut removed = 0usize;
        self.entries.retain_mut(|e| {
            let Some(p) = Self::safe_entry_path(dir, &e.file_name) else {
                removed += 1;
                return false;
            };
            if let Ok(meta) = std::fs::metadata(&p) {
                if meta.is_file() && meta.len() > 0 {
                    e.size_bytes = meta.len();
                    ok += 1;
                    return true;
                }
            }
            removed += 1;
            false
        });
        (ok, removed)
    }

    /// Removes the entry from index and deletes its file from disk (best-effort).
    pub fn remove_entry(&mut self, dir: &Path, id: &str) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let entry = self.entries.remove(pos);
        if let Some(p) = Self::safe_entry_path(dir, &entry.file_name) {
            let _ = std::fs::remove_file(p);
        }
        true
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Sanitizes a track id into a safe local filename + display format label (`Opus` / `M4A`).
pub fn safe_offline_filename(id: &str, mime: &str) -> (String, String) {
    let clean: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let stem = if clean.is_empty() { "track" } else { &clean };
    let lower = mime.to_ascii_lowercase();
    if lower.contains("mp4") || lower.contains("m4a") || lower.contains("aac") {
        (format!("{stem}.m4a"), "M4A".to_string())
    } else {
        (format!("{stem}.opus"), "Opus".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_index_sync_verify_and_remove() {
        let dir = std::env::temp_dir().join(format!(
            "nada_offline_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file_ok = dir.join("song1.opus");
        std::fs::write(&file_ok, vec![0u8; 4096]).unwrap();

        let mut idx = OfflineIndex {
            entries: vec![
                OfflineEntry {
                    id: "song1".into(),
                    title: "Evaluasi".into(),
                    artist: "Hindia".into(),
                    duration: Some(198),
                    file_name: "song1.opus".into(),
                    size_bytes: 0,
                    format: "Opus".into(),
                    downloaded_at_unix: 100,
                },
                OfflineEntry {
                    id: "missing".into(),
                    title: "Hilang".into(),
                    artist: "Test".into(),
                    duration: Some(120),
                    file_name: "missing.m4a".into(),
                    size_bytes: 512,
                    format: "M4A".into(),
                    downloaded_at_unix: 101,
                },
            ],
        };
        let (ok, removed) = idx.sync_verify(&dir);
        assert_eq!((ok, removed), (1, 1));
        assert_eq!(idx.total_bytes(), 4096);
        save_offline_index(&dir, &idx).unwrap();
        let loaded = load_offline_index(&dir);
        assert_eq!(loaded.entries.len(), 1);
        assert!(idx.remove_entry(&dir, "song1"));
        assert!(!file_ok.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_bytes_scales_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn safe_offline_filename_sanitizes_and_picks_extension() {
        let (f1, l1) = safe_offline_filename("../bad/id:123", "audio/webm; codecs=opus");
        assert_eq!((f1.as_str(), l1.as_str()), ("badid123.opus", "Opus"));
        let (f2, l2) = safe_offline_filename("abc-99", "audio/mp4; codecs=mp4a.40.2");
        assert_eq!((f2.as_str(), l2.as_str()), ("abc-99.m4a", "M4A"));
    }
}
