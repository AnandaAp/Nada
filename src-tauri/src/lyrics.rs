//! Synced lyrics client & LRC parser powered by LRCLIB (https://lrclib.net, free & no login).

use serde::Deserialize;

const LRCLIB_BASE: &str = "https://lrclib.net";

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub time_secs: Option<f64>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct LyricsData {
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    pub plain: String,
    pub source: &'static str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

/// Parses an LRC timestamp like `"01:42.50"` or `"03:18"` into seconds.
fn parse_timestamp(tag: &str) -> Option<f64> {
    let (m_str, s_str) = tag.split_once(':')?;
    let mins: f64 = m_str.trim().parse().ok()?;
    let secs: f64 = s_str.trim().parse().ok()?;
    if !mins.is_finite() || !secs.is_finite() || mins < 0.0 || secs < 0.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

/// Parses synced LRC text into chronologically sorted [`LyricLine`] entries.
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut rest = line.trim();
        let mut timestamps = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let inside = &rest[1..close];
            if let Some(ts) = parse_timestamp(inside) {
                timestamps.push(ts);
                rest = &rest[close + 1..];
            } else {
                // Metadata tag such as [ar:...] or [ti:...]
                rest = &rest[close + 1..];
            }
        }
        let text = rest.trim().to_string();
        for ts in timestamps {
            out.push(LyricLine {
                time_secs: Some(ts),
                text: text.clone(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.time_secs
            .unwrap_or(0.0)
            .partial_cmp(&b.time_secs.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Returns the index of the currently active synced lyric line for `pos_secs`.
pub fn active_lyric_index(lines: &[LyricLine], pos_secs: f64) -> Option<usize> {
    let mut active = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some(ts) = line.time_secs {
            if ts <= pos_secs + 0.15 {
                active = Some(idx);
            } else {
                break;
            }
        }
    }
    active
}

fn from_lrclib_entry(entry: LrcLibResponse) -> Option<LyricsData> {
    if entry.instrumental {
        return Some(LyricsData {
            synced: false,
            lines: vec![LyricLine {
                time_secs: None,
                text: "Lagu instrumental.".to_string(),
            }],
            plain: "Lagu instrumental.".to_string(),
            source: "LRCLIB",
        });
    }
    if let Some(synced_raw) = entry.synced_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(synced_raw);
        if !lines.is_empty() {
            let plain = lines
                .iter()
                .map(|l| l.text.as_str())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(LyricsData {
                synced: true,
                lines,
                plain,
                source: "LRCLIB",
            });
        }
    }
    if let Some(plain_raw) = entry.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let lines = plain_raw
            .lines()
            .map(|l| LyricLine {
                time_secs: None,
                text: l.trim().to_string(),
            })
            .collect();
        return Some(LyricsData {
            synced: false,
            lines,
            plain: plain_raw.trim().to_string(),
            source: "LRCLIB",
        });
    }
    None
}

/// Cleans common YouTube Music suffixes so LRCLIB matches accurately.
fn clean_query_title(title: &str) -> String {
    let mut s = title.trim().to_string();
    for suffix in [
        "(Official Video)",
        "(Official Music Video)",
        "(Official Lyric Video)",
        "(Official Audio)",
        "[Official Video]",
        "[Official Music Video]",
        "(Lyrics)",
        "(Lyric Video)",
    ] {
        if let Some(pos) = s.to_lowercase().find(&suffix.to_lowercase()) {
            s.truncate(pos);
            s = s.trim().to_string();
        }
    }
    s
}

/// Fetches synced/plain lyrics from LRCLIB (`https://lrclib.net`).
pub async fn fetch_lyrics(
    client: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_secs: Option<u32>,
) -> Result<LyricsData, String> {
    let clean_title = clean_query_title(title);
    let clean_artist = artist.trim();
    if clean_title.is_empty() {
        return Err("Judul lagu kosong.".to_string());
    }

    let mut req = client
        .get(format!("{LRCLIB_BASE}/api/get"))
        .query(&[("track_name", clean_title.as_str()), ("artist_name", clean_artist)])
        .header(reqwest::header::USER_AGENT, "Nada/0.3.0 (https://github.com/AnandaAp/Nada)")
        .timeout(std::time::Duration::from_secs(8));
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        req = req.query(&[("duration", dur.to_string())]);
    }
    if let Ok(resp) = req.send().await {
        if resp.status().is_success() {
            if let Ok(entry) = resp.json::<LrcLibResponse>().await {
                if let Some(data) = from_lrclib_entry(entry) {
                    return Ok(data);
                }
            }
        }
    }

    // Fallback: search endpoint by track + artist
    let q = if clean_artist.is_empty() {
        clean_title.clone()
    } else {
        format!("{clean_title} {clean_artist}")
    };
    let resp = client
        .get(format!("{LRCLIB_BASE}/api/search"))
        .query(&[("q", q.as_str())])
        .header(reqwest::header::USER_AGENT, "Nada/0.3.0 (https://github.com/AnandaAp/Nada)")
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|_| "Tidak bisa menghubungi LRCLIB.".to_string())?;
    if !resp.status().is_success() {
        return Err("Lirik belum tersedia di LRCLIB.".to_string());
    }
    let items: Vec<LrcLibResponse> = resp
        .json()
        .await
        .map_err(|_| "Respon LRCLIB tidak valid.".to_string())?;
    // Prefer synced lyrics when available
    let mut best_plain = None;
    for entry in items {
        if let Some(data) = from_lrclib_entry(entry) {
            if data.synced {
                return Ok(data);
            }
            if best_plain.is_none() {
                best_plain = Some(data);
            }
        }
    }
    best_plain.ok_or_else(|| "Lirik tidak ditemukan untuk lagu ini.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_handles_timestamps_multi_tags_and_metadata() {
        let raw = "\
[ar:Hindia]
[ti:Evaluasi]
[00:12.50]Yang lalu biarlah berlalu
[00:18.00][01:40.25]Tarik napas perlahan
[00:05.00]Intro";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].text, "Intro");
        assert!((lines[0].time_secs.unwrap() - 5.0).abs() < 1e-4);
        assert_eq!(lines[1].text, "Yang lalu biarlah berlalu");
        assert_eq!(lines[2].text, "Tarik napas perlahan");
        assert_eq!(lines[3].text, "Tarik napas perlahan");
        assert!((lines[3].time_secs.unwrap() - 100.25).abs() < 1e-4);
    }

    #[test]
    fn active_lyric_index_tracks_playback_position() {
        let lines = parse_lrc("[00:10.00]A\n[00:20.00]B\n[00:30.00]C");
        assert_eq!(active_lyric_index(&lines, 2.0), None);
        assert_eq!(active_lyric_index(&lines, 10.0), Some(0));
        assert_eq!(active_lyric_index(&lines, 19.9), Some(1));
        assert_eq!(active_lyric_index(&lines, 25.0), Some(1));
        assert_eq!(active_lyric_index(&lines, 99.0), Some(2));
    }

    #[test]
    fn clean_query_title_strips_official_tags() {
        assert_eq!(
            clean_query_title("Evaluasi (Official Music Video)"),
            "Evaluasi"
        );
        assert_eq!(clean_query_title("Bertaut [Official Video]"), "Bertaut");
    }
}
