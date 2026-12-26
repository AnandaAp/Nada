//! Local profile, listening statistics, audio quality preference, and portable JSON backup
//! for Nada 2.0 (100% local-first, no login required).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Track;

/// Real rustypipe audio quality tiers (Opus / AAC).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum AudioQualityPref {
    #[default]
    High,
    Normal,
    DataSaver,
}

impl AudioQualityPref {
    pub const ALL: [Self; 3] = [Self::High, Self::Normal, Self::DataSaver];

    pub fn label(self) -> &'static str {
        match self {
            Self::High => "Tinggi",
            Self::Normal => "Normal",
            Self::DataSaver => "Hemat Data",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::High => "Opus 160 kbps",
            Self::Normal => "128 kbps",
            Self::DataSaver => "64 kbps",
        }
    }

    pub fn max_kbps(self) -> u32 {
        match self {
            Self::High => 160,
            Self::Normal => 128,
            Self::DataSaver => 64,
        }
    }
}

pub const ONBOARDING_TASTES: [&str; 5] = [
    "Indie Nusantara",
    "Akustik & Folk",
    "Pop Indonesia",
    "Lo-Fi & Fokus",
    "Elektronik Malam",
];

/// Portable local backup payload (`nada-backup-lokal.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalBackup {
    pub version: u32,
    #[serde(default)]
    pub profile_name: String,
    #[serde(default)]
    pub taste_genres: Vec<String>,
    #[serde(default)]
    pub audio_quality: Option<AudioQualityPref>,
    #[serde(default)]
    pub total_listen_secs: Option<u64>,
    #[serde(default)]
    pub total_plays: Option<u64>,
    #[serde(default)]
    pub artist_plays: Option<HashMap<String, u32>>,
    #[serde(default)]
    pub recent_searches: Option<Vec<String>>,
    #[serde(default)]
    pub queue: Option<Vec<Track>>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub autoplay: Option<bool>,
}

/// Extracts up to 2 uppercase initials from a display name.
pub fn profile_initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.is_empty()).collect();
    match words.as_slice() {
        [] => "ND".to_string(),
        [only] => only
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase(),
        [first, second, ..] => {
            let mut out = String::new();
            if let Some(c) = first.chars().next() {
                out.extend(c.to_uppercase());
            }
            if let Some(c) = second.chars().next() {
                out.extend(c.to_uppercase());
            }
            if out.is_empty() {
                "ND".to_string()
            } else {
                out
            }
        }
    }
}

/// Formats accumulated listening seconds as `"X jam Y mnt"` or `"Y mnt"`.
pub fn format_listen_duration(secs: u64) -> String {
    let total_mins = secs / 60;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if hours > 0 {
        format!("{hours} jam {mins} mnt")
    } else {
        format!("{mins} mnt")
    }
}

pub fn default_backup_path() -> PathBuf {
    dirs::download_dir()
        .unwrap_or_else(crate::resolve_storage_dir)
        .join("nada-backup-lokal.json")
}

const MAX_BACKUP_BYTES: u64 = 2 * 1024 * 1024;

/// Atomically writes `LocalBackup` JSON to `path` and returns the written byte size.
pub fn write_backup(path: &Path, backup: &LocalBackup) -> Result<u64, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Gagal membuat folder tujuan: {e}"))?;
        }
    }
    let bytes = serde_json::to_vec_pretty(backup)
        .map_err(|e| format!("Gagal menyusun data JSON: {e}"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("json.{nonce:x}.tmp"));
    std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis file cadangan: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        if let Err(e2) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Gagal menyimpan file cadangan: {e2} ({e})"));
        }
    }
    Ok(bytes.len() as u64)
}

/// Reads and validates a `LocalBackup` JSON file (enforcing a strict 2 MB limit).
pub fn read_backup(path: &Path) -> Result<LocalBackup, String> {
    use std::io::Read as _;
    let meta = std::fs::metadata(path)
        .map_err(|_| "File tidak ditemukan atau tidak bisa dibaca.".to_string())?;
    if meta.len() > MAX_BACKUP_BYTES {
        return Err("Ukuran file cadangan melebihi batas 2 MB.".to_string());
    }
    let file = std::fs::File::open(path)
        .map_err(|_| "File tidak ditemukan atau tidak bisa dibaca.".to_string())?;
    let mut raw_bytes = Vec::new();
    file.take(MAX_BACKUP_BYTES + 1)
        .read_to_end(&mut raw_bytes)
        .map_err(|_| "File tidak ditemukan atau tidak bisa dibaca.".to_string())?;
    if (raw_bytes.len() as u64) > MAX_BACKUP_BYTES {
        return Err("Ukuran file cadangan melebihi batas 2 MB.".to_string());
    }
    let raw = String::from_utf8(raw_bytes)
        .map_err(|_| "Format file tidak cocok".to_string())?;
    let mut parsed: LocalBackup = serde_json::from_str(&raw)
        .map_err(|_| "Format file tidak cocok".to_string())?;
    if parsed.version == 0 || parsed.version > 2 {
        return Err("Format file tidak cocok".to_string());
    }
    if let Some(ref mut v) = parsed.volume {
        if !v.is_finite() {
            *v = 0.85;
        } else {
            *v = v.clamp(0.0, 1.0);
        }
    }
    Ok(parsed)
}

/// Returns a `file://` URL for the parent directory of `path` so the UI can open it via `egui`.
pub fn containing_folder_url(path: &Path) -> Option<String> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty())?;
    let s = dir.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        Some(format!("file://{s}"))
    } else {
        Some(format!("file:///{s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_initials_handles_multiword_single_and_empty() {
        assert_eq!(profile_initials("Raka Kusuma"), "RK");
        assert_eq!(profile_initials("  nadin   amizah  "), "NA");
        assert_eq!(profile_initials("Hindia"), "HI");
        assert_eq!(profile_initials("A"), "A");
        assert_eq!(profile_initials("   "), "ND");
    }

    #[test]
    fn format_listen_duration_formats_hours_and_minutes() {
        assert_eq!(format_listen_duration(0), "0 mnt");
        assert_eq!(format_listen_duration(59), "0 mnt");
        assert_eq!(format_listen_duration(18 * 60), "18 mnt");
        assert_eq!(format_listen_duration(42 * 3600 + 18 * 60), "42 jam 18 mnt");
    }

    #[test]
    fn backup_roundtrip_and_invalid_json_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "nada_backup_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("backup.json");

        let mut artists = HashMap::new();
        artists.insert("Hindia".to_string(), 48);
        let payload = LocalBackup {
            version: 2,
            profile_name: "Raka Kusuma".to_string(),
            taste_genres: vec!["Indie Nusantara".to_string()],
            audio_quality: Some(AudioQualityPref::High),
            total_listen_secs: Some(3660),
            total_plays: Some(12),
            artist_plays: Some(artists),
            recent_searches: Some(vec!["Hindia".to_string()]),
            queue: Some(vec![]),
            volume: Some(0.75),
            autoplay: Some(true),
        };
        let sz = write_backup(&path, &payload).unwrap();
        assert!(sz > 20);
        let loaded = read_backup(&path).unwrap();
        assert_eq!(loaded.profile_name, "Raka Kusuma");
        assert_eq!(loaded.audio_quality, Some(AudioQualityPref::High));
        assert_eq!(loaded.total_plays, Some(12));

        let bad_path = dir.join("bad.json");
        std::fs::write(&bad_path, "{not valid json").unwrap();
        assert!(read_backup(&bad_path).is_err());

        let big_path = dir.join("big.json");
        std::fs::write(&big_path, vec![b' '; (MAX_BACKUP_BYTES as usize) + 1]).unwrap();
        assert!(read_backup(&big_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
