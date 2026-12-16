//! Network resilience & Cloudflare friction-reduction engine:
//! - Per-domain TCP-AIMD adaptive rate limiter (prevents 429/503/Cloudflare triggers)
//! - Conditional ETag / Last-Modified update planner (304 fast-path)
//! - Auto-Mirror fuzzy chapter resolver (seamless failover on dead chapters)

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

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

static DOMAIN_LIMITERS: OnceLock<Mutex<HashMap<String, DomainThrottle>>> = OnceLock::new();

fn limiter_map() -> &'static Mutex<HashMap<String, DomainThrottle>> {
    DOMAIN_LIMITERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_host(host: &str) -> String {
    host.trim().to_ascii_lowercase()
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
    let state = map.entry(key).or_default();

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
/// - `429`, `503`, or `is_cf_challenge == true`: multiplicative backoff (2.5x up to 15s).
/// - `2xx`/`304`: additive speedup after 3 clean hits (down to 40ms floor).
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
    let state = map.entry(key).or_default();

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
            // Additive decrease of interval (faster pacing)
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

fn normalize_label(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Selects the best matching chapter from a backup/mirror source for seamless failover.
/// Prioritizes exact `chapter_number` match, then scanlator & title token overlap.
pub fn select_best_mirror_chapter(
    target_number: f64,
    target_name: &str,
    target_scanlator: &str,
    candidates: &[MirrorChapterCandidate],
) -> Option<MirrorMatchResult> {
    if candidates.is_empty() {
        return None;
    }

    let norm_name = normalize_label(target_name);
    let norm_scan = normalize_label(target_scanlator);
    let name_tokens: Vec<&str> = norm_name.split_whitespace().collect();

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
                // Wrong chapter number: never pick as failover
                continue;
            }
        }

        let cand_name = normalize_label(&cand.name);
        if !norm_name.is_empty() && cand_name == norm_name {
            score += 25.0;
        } else if !name_tokens.is_empty() && !cand_name.is_empty() {
            let hits = name_tokens
                .iter()
                .filter(|t| cand_name.contains(*t))
                .count();
            score += 15.0 * (hits as f32 / name_tokens.len() as f32);
        }

        let cand_scan = normalize_label(&cand.scanlator);
        if !norm_scan.is_empty() && cand_scan == norm_scan {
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
        let matched = select_best_mirror_chapter(101.0, "Chapter 101: Eclipse", "AlphaScans", &cands)
            .expect("should match");
        assert_eq!(matched.chapter_id, 2);
    }
}
