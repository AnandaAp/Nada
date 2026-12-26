//! Pure-Rust GitHub Releases update checker for Nada (zero external binaries).

use serde::Deserialize;

const RELEASES_API_URL: &str = "https://api.github.com/repos/AnandaAp/Nada/releases?per_page=10";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_tag: String,
    pub release_url: String,
    pub is_newer: bool,
    pub is_prerelease: bool,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Parses `"v0.4.0-alpha02"` -> `((0, 4, 0), Some("alpha02"))`.
fn parse_tag(tag: &str) -> Option<((u64, u64, u64), Option<String>)> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p.to_ascii_lowercase())),
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some(((major, minor, patch), pre))
}

/// Parses a prerelease identifier like `"alpha10"` or `"rc05"` into `(rank, label, number)`
/// so numeric suffixes compare semantically (`alpha9` < `alpha10` < `beta1` < `rc1`).
fn parse_prerelease(pre: &str) -> (u8, &str, Option<u64>) {
    let split = pre
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(pre.len());
    let label = pre[..split].trim_end_matches(['.', '-', '_']);
    let num = pre[split..].parse::<u64>().ok();
    let rank = match label {
        "alpha" | "a" => 1,
        "beta" | "b" => 2,
        "rc" => 3,
        _ => 4,
    };
    (rank, label, num)
}

/// Compares a candidate release tag against the currently running version.
/// Stable `0.4.0` is newer than prerelease `0.4.0-alpha02`, and `0.4.0-alpha10` > `0.4.0-alpha9`.
pub fn is_newer_tag(current: &str, candidate: &str) -> bool {
    let (Some((cur_core, cur_pre)), Some((cand_core, cand_pre))) =
        (parse_tag(current), parse_tag(candidate))
    else {
        return false;
    };
    if cand_core != cur_core {
        return cand_core > cur_core;
    }
    match (cur_pre, cand_pre) {
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => false,
        (Some(a), Some(b)) => {
            let (ar, al, an) = parse_prerelease(&a);
            let (br, bl, bn) = parse_prerelease(&b);
            if ar != br {
                return br > ar;
            }
            if al != bl {
                return bl > al;
            }
            match (an, bn) {
                (Some(x), Some(y)) => y > x,
                _ => b > a,
            }
        }
    }
}

/// Checks GitHub Releases for a newer version (includes prereleases when running a prerelease).
pub async fn check_for_updates(client: &reqwest::Client) -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let include_pre = current.contains('-');
    let resp = client
        .get(RELEASES_API_URL)
        .header(
            reqwest::header::USER_AGENT,
            format!("Nada/{current} (https://github.com/AnandaAp/Nada)"),
        )
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "Tidak bisa menghubungi GitHub.".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("GitHub mengembalikan status {}.", resp.status()));
    }
    let releases: Vec<GhRelease> = resp
        .json()
        .await
        .map_err(|_| "Respon daftar rilis tidak valid.".to_string())?;

    let mut best: Option<GhRelease> = None;
    for rel in releases {
        if rel.draft {
            continue;
        }
        if rel.prerelease && !include_pre {
            continue;
        }
        if best.is_none()
            || best
                .as_ref()
                .is_some_and(|b| is_newer_tag(&b.tag_name, &rel.tag_name))
        {
            best = Some(rel);
        }
    }

    let Some(rel) = best else {
        return Err("Belum ada rilis ditemukan.".to_string());
    };
    let is_newer = is_newer_tag(&current, &rel.tag_name);
    let safe_url = if rel
        .html_url
        .starts_with("https://github.com/AnandaAp/Nada/")
    {
        rel.html_url
    } else {
        "https://github.com/AnandaAp/Nada/releases".to_string()
    };
    Ok(UpdateCheckResult {
        current_version: current,
        latest_tag: rel.tag_name,
        release_url: safe_url,
        is_newer,
        is_prerelease: rel.prerelease,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_prerelease_and_stable_tags_accurately() {
        assert!(is_newer_tag("0.4.0-alpha02", "v0.4.0-alpha03"));
        assert!(is_newer_tag("0.4.0-alpha9", "v0.4.0-alpha10"));
        assert!(is_newer_tag("0.4.0-alpha10", "v0.4.0-beta1"));
        assert!(is_newer_tag("0.4.0-beta19", "v0.4.0-rc01"));
        assert!(is_newer_tag("0.4.0-rc05", "v0.4.0"));
        assert!(is_newer_tag("0.4.0-alpha02", "v0.4.0"));
        assert!(is_newer_tag("0.4.0", "v0.4.1"));
        assert!(is_newer_tag("0.4.0", "v0.5.0-alpha01"));
        assert!(!is_newer_tag("0.4.0-alpha10", "v0.4.0-alpha9"));
        assert!(!is_newer_tag("0.4.0-alpha02", "v0.4.0-alpha02"));
        assert!(!is_newer_tag("0.4.0-alpha02", "v0.4.0-Alpha01"));
        assert!(!is_newer_tag("0.4.0", "v0.4.0-alpha02"));
        assert!(!is_newer_tag("0.4.0", "v0.3.0"));
    }
}
