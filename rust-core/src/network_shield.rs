//! Network resilience & Cloudflare friction-reduction engine:
//! - Per-domain TCP-AIMD adaptive rate limiter (FNV-1a HashMap + zero-alloc Cow lookup)
//! - Conditional ETag / Last-Modified update planner (304 fast-path)
//! - Zero-allocation Auto-Mirror fuzzy chapter resolver (seamless failover on dead chapters)

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct Fnv1aHasher(u64);

impl Hasher for Fnv1aHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325u64
        } else {
            self.0
        };
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<Fnv1aHasher>>;

#[derive(Debug, Clone)]
struct DomainThrottle {
    /// Current target interval between requests in milliseconds.
    interval_ms: u64,
    /// Next allowed timestamp (epoch ms).
    next_allowed_ms: u64,
    /// Consecutive clean HTTP 2xx responses.
    clean_streak: u32,
    /// Consecutive 429/503/challenge hits.
    strike_count: u32,
}

impl Default for DomainThrottle {
    fn default() -> Self {
        Self {
            interval_ms: 80,
            next_allowed_ms: 0,
            clean_streak: 0,
            strike_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitDecision {
    pub wait_ms: u64,
    pub recommended_concurrency: u32,
    pub current_interval_ms: u64,
}

static DOMAIN_LIMITERS: OnceLock<Mutex<FastMap<String, DomainThrottle>>> = OnceLock::new();

fn limiter_map() -> &'static Mutex<FastMap<String, DomainThrottle>> {
    DOMAIN_LIMITERS.get_or_init(|| Mutex::new(HashMap::default()))
}

#[inline(always)]
fn normalize_host(host: &str) -> Cow<'_, str> {
    let trimmed = host.trim();
    if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(trimmed.to_ascii_lowercase())
    } else {
        Cow::Borrowed(trimmed)
    }
}

/// Reserves the next slot for `host` at `now_ms` using TCP-style AIMD pacing.
pub fn domain_rate_limit_acquire(host: &str, now_ms: u64) -> RateLimitDecision {
    let key = normalize_host(host);
    if key.is_empty() {
        return RateLimitDecision {
            wait_ms: 0,
            recommended_concurrency: 4,
            current_interval_ms: 0,
        };
    }

    let mut map = limiter_map().lock().unwrap_or_else(|e| e.into_inner());
    let state = if let Some(existing) = map.get_mut(key.as_ref()) {
        existing
    } else {
        map.entry(key.into_owned()).or_default()
    };

    let wait_ms = state.next_allowed_ms.saturating_sub(now_ms);
    let slot_time = now_ms.max(state.next_allowed_ms);
    state.next_allowed_ms = slot_time.saturating_add(state.interval_ms);

    let concurrency = if state.strike_count >= 2 || state.interval_ms >= 1500 {
        1
    } else if state.interval_ms >= 500 {
        2
    } else {
        4
    };

    RateLimitDecision {
        wait_ms,
        recommended_concurrency: concurrency,
        current_interval_ms: state.interval_ms,
    }
}

/// Feeds an HTTP response back into the per-domain AIMD controller.
pub fn domain_rate_limit_report(
    host: &str,
    status_code: u16,
    is_cf_challenge: bool,
    retry_after_ms: Option<u64>,
    now_ms: u64,
) -> RateLimitDecision {
    let key = normalize_host(host);
    if key.is_empty() {
        return RateLimitDecision {
            wait_ms: 0,
            recommended_concurrency: 4,
            current_interval_ms: 0,
        };
    }

    let mut map = limiter_map().lock().unwrap_or_else(|e| e.into_inner());
    let state = if let Some(existing) = map.get_mut(key.as_ref()) {
        existing
    } else {
        map.entry(key.into_owned()).or_default()
    };

    let throttled = is_cf_challenge || status_code == 429 || status_code == 503;
    if throttled {
        state.clean_streak = 0;
        state.strike_count = state.strike_count.saturating_add(1);
        let backed_off = ((state.interval_ms.max(250) * 5) / 2).min(15_000);
        state.interval_ms = backed_off;
        let cooldown = retry_after_ms.unwrap_or(backed_off).min(30_000);
        state.next_allowed_ms = now_ms.saturating_add(cooldown);
    } else if (200..400).contains(&status_code) {
        state.strike_count = 0;
        state.clean_streak = state.clean_streak.saturating_add(1);
        if state.clean_streak >= 3 {
            state.interval_ms = state.interval_ms.saturating_sub(40).max(40);
            state.clean_streak = 0;
        }
    }

    let concurrency = if state.strike_count >= 2 || state.interval_ms >= 1500 {
        1
    } else if state.interval_ms >= 500 {
        2
    } else {
        4
    };

    RateLimitDecision {
        wait_ms: state.next_allowed_ms.saturating_sub(now_ms),
        recommended_concurrency: concurrency,
        current_interval_ms: state.interval_ms,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MirrorChapterCandidate {
    pub chapter_id: i64,
    pub chapter_number: f64,
    pub name: String,
    pub scanlator: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MirrorMatchResult {
    pub chapter_id: i64,
    pub score: f32,
}

/// Zero-allocation case-insensitive alphanumeric equality check for ASCII strings.
#[inline]
fn normalized_eq(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        let mut ia = a
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase());
        let mut ib = b
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase());
        loop {
            match (ia.next(), ib.next()) {
                (Some(ca), Some(cb)) if ca == cb => continue,
                (None, None) => return true,
                _ => return false,
            }
        }
    }
    normalize_label(a) == normalize_label(b)
}

fn normalize_label(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if c.is_whitespace() && !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Selects the best matching chapter from a backup/mirror source for seamless failover.
/// Zero heap allocations on the common ASCII exact-match path.
pub fn select_best_mirror_chapter(
    target_number: f64,
    target_name: &str,
    target_scanlator: &str,
    candidates: &[MirrorChapterCandidate],
) -> Option<MirrorMatchResult> {
    if candidates.is_empty() {
        return None;
    }

    let has_target_name = !target_name.is_empty();
    let has_target_scan = !target_scanlator.is_empty();
    let mut norm_target_name: Option<String> = None;
    let mut best: Option<MirrorMatchResult> = None;

    for cand in candidates {
        let mut score = 0.0f32;

        if target_number >= 0.0 && cand.chapter_number >= 0.0 {
            let diff = (target_number - cand.chapter_number).abs();
            if diff < 0.001 {
                score += 100.0;
            } else if diff < 0.15 {
                score += 45.0;
            } else {
                continue;
            }
        }

        if has_target_name {
            if normalized_eq(target_name, &cand.name) {
                score += 25.0;
            } else if !cand.name.is_empty() {
                let norm_name = norm_target_name.get_or_insert_with(|| normalize_label(target_name));
                let cand_name = normalize_label(&cand.name);
                if !norm_name.is_empty() && !cand_name.is_empty() {
                    let mut total = 0u32;
                    let mut hits = 0u32;
                    for tok in norm_name.split(' ') {
                        total += 1;
                        if cand_name.contains(tok) {
                            hits += 1;
                        }
                    }
                    if total > 0 {
                        score += 15.0 * (hits as f32 / total as f32);
                    }
                }
            }
        }

        if has_target_scan && normalized_eq(target_scanlator, &cand.scanlator) {
            score += 10.0;
        }

        if score > 0.0 && best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(MirrorMatchResult {
                chapter_id: cand.chapter_id,
                score,
            });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aimd_backs_off_on_cf_and_recovers_on_200() {
        let host = "test-cf-aimd.example";
        let d0 = domain_rate_limit_report(host, 503, true, None, 1_000);
        assert!(d0.current_interval_ms >= 625);
        assert!(d0.wait_ms >= 625);

        let d1 = domain_rate_limit_report(host, 429, false, Some(5_000), 2_000);
        assert_eq!(d1.recommended_concurrency, 1);
        assert_eq!(d1.wait_ms, 5_000);

        let mut last = d1;
        for step in 0..12u64 {
            last = domain_rate_limit_report(host, 200, false, None, 10_000 + step * 100);
        }
        assert!(last.current_interval_ms < d1.current_interval_ms);
    }

    #[test]
    fn mirror_resolver_picks_exact_chapter_and_scanlator() {
        let cands = vec![
            MirrorChapterCandidate {
                chapter_id: 1,
                chapter_number: 100.0,
                name: "Ch. 100: Dawn".to_string(),
                scanlator: "OtherGroup".to_string(),
            },
            MirrorChapterCandidate {
                chapter_id: 2,
                chapter_number: 101.0,
                name: "Chapter 101 - Eclipse".to_string(),
                scanlator: "AlphaScans".to_string(),
            },
            MirrorChapterCandidate {
                chapter_id: 3,
                chapter_number: 101.0,
                name: "Chapter 101 - Eclipse".to_string(),
                scanlator: "BetaScans".to_string(),
            },
        ];
        let matched =
            select_best_mirror_chapter(101.0, "Chapter 101: Eclipse", "AlphaScans", &cands)
                .expect("should match");
        assert_eq!(matched.chapter_id, 2);
    }
}
