// KMK -->
//! Mass-download planning in one call: queue, priority, dedup, estimate.
//!
//! `Downloader.queueChapters` plans one manga at a time in Kotlin: probe the
//! disk, drop downloaded chapters, `sortedByDescending { sourceOrder }`, drop
//! chapters already queued (an O(candidates × queue) `none` scan), then count
//! the post-enqueue queue for the two warning thresholds. Queueing a whole
//! library ("download all unread") repeats that per manga and re-scans the
//! queue every time.
//!
//! [`plan_mass_download`] takes every candidate of every manga plus one queue
//! snapshot in a single bridge crossing and returns the global enqueue order
//! plus the aggregates the UI needs:
//!
//! * **queue** — eligible chapters only (not downloaded, not already queued),
//!   with the post-enqueue warning metrics of `queueChapters`;
//! * **priority** — higher `priority` first, then higher `source_order`
//!   (the Kotlin order), stable for ties so the caller's order survives;
//! * **dedup** — a chapter id is planned at most once across the whole batch,
//!   even when several manga/records name it (the Kotlin path enqueues a
//!   chapter passed twice twice; see `download_plan`);
//! * **estimate** — summed `est_bytes`/`est_pages` over the planned chapters,
//!   with `unknown_estimates` counting planned chapters whose size is unknown
//!   (`est_bytes <= 0`), so the caller can label the total a lower bound.
//!
//! With one manga and equal priorities the plan is exactly
//! [`crate::download_plan::plan_enqueue`]; the property tests pin that, plus
//! batch == per-manga plans (as a set) for the whole library.

use std::collections::{HashMap, HashSet};

/// One chapter considered for mass download. The caller probes the disk
/// (`downloaded`) and supplies estimates when it knows them (0 = unknown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MassCandidate {
    pub chapter_id: i64,
    pub manga_id: i64,
    pub source_id: i64,
    /// `Chapter.sourceOrder`; higher is enqueued earlier within a priority.
    pub source_order: i64,
    /// Caller priority (e.g. category or "download now"); higher first.
    pub priority: i64,
    pub downloaded: bool,
    /// `source is UnmeteredSource`.
    pub unmetered: bool,
    /// Estimated download size in bytes; <= 0 means unknown.
    pub est_bytes: i64,
    /// Estimated page count; <= 0 means unknown.
    pub est_pages: i64,
}

/// One entry already sitting in `Downloader.queueState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MassQueuedEntry {
    pub chapter_id: i64,
    pub source_id: i64,
    pub unmetered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MassDownloadInput {
    pub candidates: Vec<MassCandidate>,
    pub queued: Vec<MassQueuedEntry>,
    /// `DOWNLOADS_QUEUED_WARNING_THRESHOLD` (30 in Komikku).
    pub warn_queued_threshold: i64,
    /// `CHAPTERS_PER_SOURCE_QUEUE_WARNING_THRESHOLD` (15 in Komikku).
    pub warn_per_source_threshold: i64,
}

/// The global plan: what to enqueue, in order, and what it will cost.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MassDownloadPlan {
    /// Chapter ids in enqueue order (priority desc, source_order desc, stable).
    pub ids: Vec<i64>,
    /// Planned count per manga id, ascending manga id; only manga with > 0.
    pub per_manga: Vec<(i64, i64)>,
    /// Planned count per source id, ascending source id; only sources with > 0.
    pub per_source: Vec<(i64, i64)>,
    /// Sum of known `est_bytes` over planned chapters (lower bound).
    pub total_est_bytes: i64,
    /// Sum of known `est_pages` over planned chapters (lower bound).
    pub total_est_pages: i64,
    /// Planned chapters with unknown size (`est_bytes <= 0`).
    pub unknown_estimates: i64,
    /// Eligible records dropped because their chapter was already planned.
    pub dedup_dropped: i64,
    /// Records dropped because the chapter is already on disk.
    pub downloaded_dropped: i64,
    /// Records dropped because the chapter is already in the queue.
    pub queued_dropped: i64,
    /// Non-unmetered entries in the queue after this enqueue.
    pub queued_non_unmetered: i64,
    /// Largest non-unmetered per-source group after this enqueue (0 when empty).
    pub max_per_source: i64,
    pub warn_queued: bool,
    pub warn_per_source: bool,
}

/// Plan a whole-library (or single-manga) mass download in one call.
pub fn plan_mass_download(input: &MassDownloadInput) -> MassDownloadPlan {
    let already_queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();

    let mut downloaded_dropped = 0i64;
    let mut queued_dropped = 0i64;
    let mut eligible: Vec<&MassCandidate> = Vec::with_capacity(input.candidates.len());
    for candidate in &input.candidates {
        if candidate.downloaded {
            downloaded_dropped += 1;
        } else if already_queued.contains(&candidate.chapter_id) {
            queued_dropped += 1;
        } else {
            eligible.push(candidate);
        }
    }
    // Stable sort: priority desc, then source_order desc; ties keep input order,
    // which is what `sortedByDescending` gives the Kotlin side per manga.
    eligible.sort_by_key(|c| (std::cmp::Reverse(c.priority), std::cmp::Reverse(c.source_order)));

    let mut seen: HashSet<i64> = HashSet::with_capacity(eligible.len());
    let mut plan = MassDownloadPlan {
        downloaded_dropped,
        queued_dropped,
        ..MassDownloadPlan::default()
    };
    let mut per_manga: HashMap<i64, i64> = HashMap::new();
    let mut per_source: HashMap<i64, i64> = HashMap::new();
    // Post-enqueue warning metrics, exactly like `queueChapters`: measured on
    // the queue after adding, unmetered entries never count.
    let mut queue_per_source: HashMap<i64, i64> = HashMap::new();
    let mut queued_non_unmetered = 0i64;
    for entry in &input.queued {
        if entry.unmetered {
            continue;
        }
        queued_non_unmetered += 1;
        *queue_per_source.entry(entry.source_id).or_insert(0) += 1;
    }

    for candidate in eligible {
        if !seen.insert(candidate.chapter_id) {
            plan.dedup_dropped += 1;
            continue;
        }
        plan.ids.push(candidate.chapter_id);
        *per_manga.entry(candidate.manga_id).or_insert(0) += 1;
        *per_source.entry(candidate.source_id).or_insert(0) += 1;
        if candidate.est_bytes > 0 {
            plan.total_est_bytes += candidate.est_bytes;
        } else {
            plan.unknown_estimates += 1;
        }
        if candidate.est_pages > 0 {
            plan.total_est_pages += candidate.est_pages;
        }
        if !candidate.unmetered {
            queued_non_unmetered += 1;
            *queue_per_source.entry(candidate.source_id).or_insert(0) += 1;
        }
    }

    plan.per_manga = sorted_counts(per_manga);
    plan.per_source = sorted_counts(per_source);
    plan.queued_non_unmetered = queued_non_unmetered;
    plan.max_per_source = queue_per_source.values().copied().max().unwrap_or(0);
    plan.warn_queued = queued_non_unmetered > input.warn_queued_threshold;
    plan.warn_per_source = plan.max_per_source > input.warn_per_source_threshold;
    plan
}

fn sorted_counts(counts: HashMap<i64, i64>) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = counts.into_iter().collect();
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download_plan::{plan_enqueue, EnqueueInput, QueueCandidate, QueuedEntry};
    use crate::prop::{check, Rng};

    fn gen_candidate(rng: &mut Rng) -> MassCandidate {
        MassCandidate {
            chapter_id: rng.i64_in(0, 12),
            manga_id: rng.i64_in(0, 3),
            source_id: rng.i64_in(0, 2),
            source_order: rng.i64_in(-4, 16),
            priority: rng.i64_in(0, 2),
            downloaded: rng.bool(),
            unmetered: rng.bool(),
            est_bytes: rng.i64_in(-1, 5_000),
            est_pages: rng.i64_in(-1, 40),
        }
    }

    fn gen_input(rng: &mut Rng) -> MassDownloadInput {
        MassDownloadInput {
            candidates: (0..rng.below(28)).map(|_| gen_candidate(rng)).collect(),
            queued: (0..rng.below(10))
                .map(|_| MassQueuedEntry {
                    chapter_id: rng.i64_in(0, 12),
                    source_id: rng.i64_in(0, 2),
                    unmetered: rng.bool(),
                })
                .collect(),
            warn_queued_threshold: rng.i64_in(0, 30),
            warn_per_source_threshold: rng.i64_in(0, 15),
        }
    }

    /// Batch == per-item: planning the whole library at once selects exactly
    /// the chapters the per-manga `plan_enqueue` calls select (as a set; the
    /// global order additionally interleaves by priority).
    #[test]
    fn batch_selects_same_chapters_as_per_manga_plans() {
        check(
            "batch_selects_same_chapters_as_per_manga_plans",
            0xD0A1_1001,
            gen_input,
            |input| {
                let plan = plan_mass_download(input);
                let mut expected: HashSet<i64> = HashSet::new();
                let mut manga_ids: Vec<i64> =
                    input.candidates.iter().map(|c| c.manga_id).collect();
                manga_ids.sort_unstable();
                manga_ids.dedup();
                for manga_id in manga_ids {
                    let group: Vec<&MassCandidate> = input
                        .candidates
                        .iter()
                        .filter(|c| c.manga_id == manga_id)
                        .collect();
                    // Per-manga plan per (manga, source) like queueChapters,
                    // which is always called for one manga on one source.
                    let mut source_ids: Vec<i64> = group.iter().map(|c| c.source_id).collect();
                    source_ids.sort_unstable();
                    source_ids.dedup();
                    for source_id in source_ids {
                        let sub: Vec<&&MassCandidate> =
                            group.iter().filter(|c| c.source_id == source_id).collect();
                        let per_item = plan_enqueue(&EnqueueInput {
                            candidates: sub
                                .iter()
                                .map(|c| {
                                    QueueCandidate::new(
                                        c.chapter_id,
                                        c.source_order,
                                        c.downloaded,
                                    )
                                })
                                .collect(),
                            queued: input
                                .queued
                                .iter()
                                .map(|e| {
                                    QueuedEntry::new(e.chapter_id, e.source_id, e.unmetered)
                                })
                                .collect(),
                            new_source_id: source_id,
                            new_source_unmetered: sub.first().is_some_and(|c| c.unmetered),
                            warn_queued_threshold: input.warn_queued_threshold,
                            warn_per_source_threshold: input.warn_per_source_threshold,
                        });
                        expected.extend(per_item.ids);
                    }
                }
                let planned: HashSet<i64> = plan.ids.iter().copied().collect();
                if planned != expected {
                    return Err(format!("batch {planned:?} != per-manga {expected:?}"));
                }
                if planned.len() != plan.ids.len() {
                    return Err(format!("duplicate ids in plan: {:?}", plan.ids));
                }
                Ok(())
            },
        );
    }

    /// Single manga, equal priority: identical ids and warning metrics to the
    /// existing per-manga planner (the production wire relies on this).
    #[test]
    fn single_manga_equals_plan_enqueue() {
        check(
            "single_manga_equals_plan_enqueue",
            0xD0A1_1002,
            gen_input,
            |input| {
                let mut single = input.clone();
                for candidate in &mut single.candidates {
                    candidate.manga_id = 7;
                    candidate.source_id = 3;
                    candidate.priority = 0;
                    candidate.unmetered = false;
                }
                let plan = plan_mass_download(&single);
                let per_item = plan_enqueue(&EnqueueInput {
                    candidates: single
                        .candidates
                        .iter()
                        .map(|c| QueueCandidate::new(c.chapter_id, c.source_order, c.downloaded))
                        .collect(),
                    queued: single
                        .queued
                        .iter()
                        .map(|e| QueuedEntry::new(e.chapter_id, e.source_id, e.unmetered))
                        .collect(),
                    new_source_id: 3,
                    new_source_unmetered: false,
                    warn_queued_threshold: single.warn_queued_threshold,
                    warn_per_source_threshold: single.warn_per_source_threshold,
                });
                if plan.ids != per_item.ids
                    || plan.queued_non_unmetered != per_item.queued_non_unmetered
                    || plan.max_per_source != per_item.max_per_source
                    || plan.warn_queued != per_item.warn_queued
                    || plan.warn_per_source != per_item.warn_per_source
                {
                    return Err(format!("batch {plan:?} != per-item {per_item:?}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn order_is_priority_then_source_order_descending() {
        check(
            "order_is_priority_then_source_order_descending",
            0xD0A1_1003,
            gen_input,
            |input| {
                let plan = plan_mass_download(input);
                // Winner record per chapter: first eligible in sorted order.
                let queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();
                let mut winners: HashMap<i64, (i64, i64)> = HashMap::new();
                for candidate in &input.candidates {
                    if candidate.downloaded || queued.contains(&candidate.chapter_id) {
                        continue;
                    }
                    let key = (candidate.priority, candidate.source_order);
                    winners
                        .entry(candidate.chapter_id)
                        .and_modify(|best| {
                            if key > *best {
                                *best = key;
                            }
                        })
                        .or_insert(key);
                }
                for pair in plan.ids.windows(2) {
                    let (Some(left), Some(right)) = (winners.get(&pair[0]), winners.get(&pair[1]))
                    else {
                        return Err(format!("plan holds an id with no winner: {pair:?}"));
                    };
                    if left < right {
                        return Err(format!(
                            "plan not ordered: {} {left:?} before {} {right:?}",
                            pair[0], pair[1]
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn estimates_and_drop_counts_add_up() {
        check(
            "estimates_and_drop_counts_add_up",
            0xD0A1_1004,
            gen_input,
            |input| {
                let plan = plan_mass_download(input);
                let accounted = plan.ids.len() as i64
                    + plan.dedup_dropped
                    + plan.downloaded_dropped
                    + plan.queued_dropped;
                if accounted != input.candidates.len() as i64 {
                    return Err(format!(
                        "accounted {accounted} != {} candidates",
                        input.candidates.len()
                    ));
                }
                let per_manga_total: i64 = plan.per_manga.iter().map(|(_, n)| n).sum();
                let per_source_total: i64 = plan.per_source.iter().map(|(_, n)| n).sum();
                if per_manga_total != plan.ids.len() as i64
                    || per_source_total != plan.ids.len() as i64
                {
                    return Err("per-manga/per-source totals disagree with ids".to_owned());
                }
                if plan.total_est_bytes < 0
                    || plan.total_est_pages < 0
                    || plan.unknown_estimates > plan.ids.len() as i64
                {
                    return Err(format!("bad estimates in {plan:?}"));
                }
                // Replanning with the plan queued must select nothing new.
                let mut next = input.clone();
                for id in &plan.ids {
                    next.queued.push(MassQueuedEntry {
                        chapter_id: *id,
                        source_id: 0,
                        unmetered: false,
                    });
                }
                let again = plan_mass_download(&next);
                if !again.ids.is_empty() {
                    return Err(format!("re-plan selected {:?} again", again.ids));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn empty_input_is_empty_plan() {
        let plan = plan_mass_download(&MassDownloadInput {
            candidates: Vec::new(),
            queued: Vec::new(),
            warn_queued_threshold: 30,
            warn_per_source_threshold: 15,
        });
        assert_eq!(plan, MassDownloadPlan::default());
    }
}
// KMK <--
