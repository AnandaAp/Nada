//! Zero-dependency bounded TTL cache with per-key singleflight coalescing and
//! a monotonic bot-check circuit breaker for `nada-server`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{watch, RwLock};

pub const MAX_CACHE_KEY_BYTES: usize = 256;

/// Normalizes a cache key (trimmed, ASCII-lowercased) and rejects keys longer than
/// `MAX_CACHE_KEY_BYTES` so arbitrary query strings cannot bloat memory.
pub fn normalize_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CACHE_KEY_BYTES {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

/// Joins two non-empty key components using `'\0'`, which cannot appear in valid IDs or queries.
pub fn composite_key(a: &str, b: &str) -> Option<String> {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let combined = format!("{}\0{}", a.to_ascii_lowercase(), b);
    if combined.len() > MAX_CACHE_KEY_BYTES {
        return None;
    }
    Some(combined)
}

/// Returns `true` when an upstream error string indicates YouTube IP-ban / bot-check
/// or HTTP 429 rate limiting. Avoids bare `"429"` matching to prevent false positives on IDs.
pub fn is_bot_or_rate_limit_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("ip-ban")
        || lower.contains("sign in to confirm")
        || lower.contains("not a bot")
        || lower.contains("too many requests")
        || lower.contains("http 429")
        || lower.contains("status 429")
}

/// Monotonic global cooldown triggered when YouTube returns bot-check / 429 errors.
#[derive(Clone)]
pub struct BotCooldown {
    duration: Duration,
    until: Arc<RwLock<Option<Instant>>>,
}

impl BotCooldown {
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            until: Arc::new(RwLock::new(None)),
        }
    }

    /// Returns remaining cooldown seconds (rounded up, minimum `1`) when active.
    pub async fn remaining_secs(&self) -> Option<u64> {
        let now = Instant::now();
        let guard = self.until.read().await;
        if let Some(deadline) = *guard {
            if deadline > now {
                let rem = deadline.duration_since(now);
                return Some((rem.as_secs() + u64::from(rem.subsec_nanos() > 0)).max(1));
            }
        }
        None
    }

    /// Trips (or extends, never shortens) the cooldown window.
    pub async fn trip(&self) {
        let target = Instant::now() + self.duration;
        let mut guard = self.until.write().await;
        if guard.is_none_or(|cur| target > cur) {
            *guard = Some(target);
        }
    }
}

type InflightSender<T> = watch::Sender<Option<Result<T, String>>>;

/// Bounded in-memory TTL cache with FIFO eviction (expired entries purged first,
/// then oldest insertion) and stateful per-key singleflight coalescing (`watch` channel).
///
/// Using `tokio::sync::watch` guarantees zero lost wakeups, zero `tokio::spawn` in `Drop`,
/// and shares both success and error results with all concurrent waiters (preventing
/// thundering herds on upstream failure or empty responses).
#[derive(Clone)]
pub struct TtlCache<T: Clone + Send + Sync + 'static> {
    ttl: Duration,
    max_entries: usize,
    entries: Arc<RwLock<HashMap<String, (Instant, T)>>>,
    inflight: Arc<Mutex<HashMap<String, InflightSender<T>>>>,
}

struct InflightGuard<T: Clone + Send + Sync + 'static> {
    key: String,
    tx: InflightSender<T>,
    inflight: Arc<Mutex<HashMap<String, InflightSender<T>>>>,
    finished: bool,
}

impl<T: Clone + Send + Sync + 'static> InflightGuard<T> {
    fn finish(mut self, result: Result<T, String>) {
        self.finished = true;
        {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&self.key);
        }
        let _ = self.tx.send(Some(result));
    }
}

impl<T: Clone + Send + Sync + 'static> Drop for InflightGuard<T> {
    fn drop(&mut self) {
        if !self.finished {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&self.key);
            let _ = self.tx.send(Some(Err("Permintaan dibatalkan.".to_string())));
        }
    }
}

impl<T: Clone + Send + Sync + 'static> TtlCache<T> {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            ttl,
            max_entries: max_entries.max(1),
            entries: Arc::new(RwLock::new(HashMap::new())),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Looks up a fresh (non-expired) cached entry.
    pub async fn get(&self, key: &str) -> Option<T> {
        let now = Instant::now();
        let guard = self.entries.read().await;
        let (inserted_at, val) = guard.get(key)?;
        if now.duration_since(*inserted_at) < self.ttl {
            Some(val.clone())
        } else {
            None
        }
    }

    /// Inserts an entry, purging expired entries first and evicting the oldest entry if full.
    pub async fn insert(&self, key: String, val: T) {
        if key.len() > MAX_CACHE_KEY_BYTES {
            return;
        }
        let now = Instant::now();
        let mut guard = self.entries.write().await;
        if guard.len() >= self.max_entries && !guard.contains_key(&key) {
            guard.retain(|_, (ts, _)| now.duration_since(*ts) < self.ttl);
            if guard.len() >= self.max_entries {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                }
            }
        }
        guard.insert(key, (now, val));
    }

    /// Runs `loader` with stateful per-key singleflight coalescing and only caches values
    /// for which `should_cache` returns `true`.
    pub async fn get_or_load<F, Fut, C>(
        &self,
        key: &str,
        should_cache: C,
        loader: F,
    ) -> Result<T, String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<T, String>>,
        C: FnOnce(&T) -> bool,
    {
        if let Some(hit) = self.get(key).await {
            return Ok(hit);
        }

        let (mut rx, guard) = {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing_tx) = map.get(key) {
                (existing_tx.subscribe(), None)
            } else {
                let (tx, rx) = watch::channel(None);
                map.insert(key.to_string(), tx.clone());
                let g = InflightGuard {
                    key: key.to_string(),
                    tx,
                    inflight: Arc::clone(&self.inflight),
                    finished: false,
                };
                (rx, Some(g))
            }
        };

        if let Some(leader_guard) = guard {
            // Double-check cache after claiming leadership.
            if let Some(hit) = self.get(key).await {
                leader_guard.finish(Ok(hit.clone()));
                return Ok(hit);
            }
            let res = loader().await;
            if let Ok(ref val) = res {
                if should_cache(val) {
                    self.insert(key.to_string(), val.clone()).await;
                }
            }
            leader_guard.finish(res.clone());
            return res;
        }

        // Waiter: wait until the leader publishes Some(result) or drops the channel.
        loop {
            if let Some(res) = rx.borrow().clone() {
                return res;
            }
            if rx.changed().await.is_err() {
                return Err("Permintaan dibatalkan.".to_string());
            }
        }
    }

    #[cfg(test)]
    pub async fn len(&self) -> usize {
        self.entries.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn bot_error_detector_avoids_false_positives() {
        assert!(is_bot_or_rate_limit_error(
            "extraction error: content unavailable (ip-ban). Reason (from YT): Sign in to confirm you're not a bot"
        ));
        assert!(is_bot_or_rate_limit_error("Too Many Requests"));
        assert!(is_bot_or_rate_limit_error("upstream returned HTTP 429"));
        assert!(!is_bot_or_rate_limit_error("video_id=abc429xyz not found"));
        assert!(!is_bot_or_rate_limit_error("connect 127.0.0.1:42901 failed"));
    }

    #[test]
    fn key_normalization_and_delimiter_safety() {
        assert_eq!(normalize_key("  Indonesia "), Some("indonesia".to_string()));
        assert!(normalize_key("   ").is_none());
        assert!(normalize_key(&"a".repeat(MAX_CACHE_KEY_BYTES + 1)).is_none());
        assert!(composite_key("tracks", "").is_none());
        assert!(composite_key("", "abc").is_none());
        assert!(composite_key("  ", "  ").is_none());
        let k1 = composite_key("album", "PL1:2").unwrap();
        let k2 = composite_key("album:PL1", "2").unwrap();
        assert_ne!(k1, k2);
    }

    #[tokio::test]
    async fn ttl_expiry_and_fifo_eviction() {
        let cache = TtlCache::new(Duration::from_millis(60), 2);
        cache.insert("k1".to_string(), 1u32).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
        cache.insert("k2".to_string(), 2u32).await;
        assert_eq!(cache.get("k1").await, Some(1));
        assert_eq!(cache.get("k2").await, Some(2));

        // Third insert evicts oldest (k1).
        cache.insert("k3".to_string(), 3u32).await;
        assert_eq!(cache.len().await, 2);
        assert_eq!(cache.get("k1").await, None);
        assert_eq!(cache.get("k3").await, Some(3));

        // After TTL expires, entries are no longer served.
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(cache.get("k3").await, None);
    }

    #[tokio::test]
    async fn singleflight_coalesces_concurrent_misses_errors_and_empty() {
        let cache: TtlCache<Vec<u32>> = TtlCache::new(Duration::from_secs(30), 8);
        let calls = Arc::new(AtomicUsize::new(0));

        let mut tasks = Vec::new();
        for _ in 0..8 {
            let c = cache.clone();
            let n = Arc::clone(&calls);
            tasks.push(tokio::spawn(async move {
                c.get_or_load(
                    "home\0indonesia",
                    |v| !v.is_empty(),
                    || async move {
                        n.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(40)).await;
                        Ok(vec![1, 2, 3])
                    },
                )
                .await
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap().unwrap(), vec![1, 2, 3]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Concurrent error must also invoke loader only once (no thundering herd).
        let err_calls = Arc::new(AtomicUsize::new(0));
        let mut err_tasks = Vec::new();
        for _ in 0..8 {
            let c = cache.clone();
            let n = Arc::clone(&err_calls);
            err_tasks.push(tokio::spawn(async move {
                c.get_or_load(
                    "home\0fail",
                    |v| !v.is_empty(),
                    || async move {
                        n.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(30)).await;
                        Err("HTTP 429 Too Many Requests".to_string())
                    },
                )
                .await
            }));
        }
        for t in err_tasks {
            assert!(t.await.unwrap().is_err());
        }
        assert_eq!(err_calls.load(Ordering::SeqCst), 1);

        // Empty results must not be cached.
        let empty = cache
            .get_or_load(
                "home\0community",
                |v| !v.is_empty(),
                || async { Ok(Vec::new()) },
            )
            .await
            .unwrap();
        assert!(empty.is_empty());
        assert_eq!(cache.get("home\0community").await, None);
    }

    #[tokio::test]
    async fn bot_cooldown_trips_rounds_up_and_expires() {
        let cd = BotCooldown::new(Duration::from_millis(1200));
        assert!(cd.remaining_secs().await.is_none());
        cd.trip().await;
        // 1200ms rounded up should be 2s.
        assert_eq!(cd.remaining_secs().await, Some(2));
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert!(cd.remaining_secs().await.is_none());
    }

    #[tokio::test]
    async fn cache_lookup_throughput_10k_ops() {
        let cache = TtlCache::new(Duration::from_secs(60), 64);
        for i in 0..32u32 {
            cache.insert(format!("key_{i}"), i).await;
        }
        let start = Instant::now();
        let mut hits = 0usize;
        for i in 0..10_000usize {
            let k = format!("key_{}", i % 32);
            if cache.get(&k).await.is_some() {
                hits += 1;
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(hits, 10_000);
        assert!(
            elapsed < Duration::from_secs(5),
            "10k cache lookups took too long: {elapsed:?}"
        );
    }
}
