//! Pure planning core for the download queue.
//!
//! `Downloader.queueChapters` interleaves three very different things: a filesystem
//! probe (`provider.findChapterDir`), a pure sort/filter/metric step, and a coroutine
//! launch. Only the middle one is pure, so it is the only part that moves here: the
//! caller probes the disk, hands over `QueueCandidate`s, and gets back the exact list
//! of chapter ids to enqueue plus the two warning flags.
//!
//! Semantics copied verbatim from `Downloader.queueChapters` (Komikku 616163ae):
//!
//! * drop chapters that are already on disk;
//! * `sortedByDescending { it.sourceOrder }`, stable, so equal `sourceOrder` keeps the
//!   caller's order;
//! * drop chapters that are already in the queue;
//! * metrics are computed on the queue *after* enqueueing, not before;
//! * the warning thresholds use a strict `>` comparison.
//!
//! One deliberate difference, documented in `RUST50-REPORT-sync.md`: the Kotlin path
//! compares each chapter against the queue snapshot only, so the same chapter passed
//! twice in one batch is enqueued twice. [`plan_enqueue`] de-duplicates within the
//! batch as well, which the "no duplicate enqueue" property pins down.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A chapter the caller has already checked against the filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueCandidate {
    pub chapter_id: i64,
    /// `Chapter.sourceOrder`; higher is enqueued first.
    #[serde(default)]
    pub source_order: i64,
    /// True when the chapter directory already exists, i.e. `findChapterDir != null`.
    #[serde(default)]
    pub downloaded: bool,
}

impl QueueCandidate {
    pub fn new(chapter_id: i64, source_order: i64, downloaded: bool) -> Self {
        Self {
            chapter_id,
            source_order,
            downloaded,
        }
    }
}

/// One entry already sitting in `Downloader.queueState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedEntry {
    pub chapter_id: i64,
    pub source_id: i64,
    /// `source is UnmeteredSource`.
    #[serde(default)]
    pub unmetered: bool,
}

impl QueuedEntry {
    pub fn new(chapter_id: i64, source_id: i64, unmetered: bool) -> Self {
        Self {
            chapter_id,
            source_id,
            unmetered,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnqueueInput {
    pub candidates: Vec<QueueCandidate>,
    pub queued: Vec<QueuedEntry>,
    /// Source of the chapters being enqueued.
    #[serde(default)]
    pub new_source_id: i64,
    #[serde(default)]
    pub new_source_unmetered: bool,
    /// `DOWNLOADS_QUEUED_WARNING_THRESHOLD` (30 in Komikku).
    #[serde(default)]
    pub warn_queued_threshold: i64,
    /// `CHAPTERS_PER_SOURCE_QUEUE_WARNING_THRESHOLD` (15 in Komikku).
    #[serde(default)]
    pub warn_per_source_threshold: i64,
}

/// What the caller should enqueue and show.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnqueuePlan {
    /// Chapter ids in enqueue order (highest `source_order` first).
    pub ids: Vec<i64>,
    /// Non-unmetered entries in the queue after this enqueue.
    pub queued_non_unmetered: i64,
    /// Largest non-unmetered per-source group after this enqueue (0 when empty).
    pub max_per_source: i64,
    pub warn_queued: bool,
    pub warn_per_source: bool,
}

impl EnqueuePlan {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// Plan a `queueChapters` call.
pub fn plan_enqueue(input: &EnqueueInput) -> EnqueuePlan {
    let already_queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();

    let mut eligible: Vec<&QueueCandidate> = input
        .candidates
        .iter()
        .filter(|c| !c.downloaded && !already_queued.contains(&c.chapter_id))
        .collect();
    // `sort_by_key` is stable, which is what `sortedByDescending` gives the Kotlin side.
    eligible.sort_by_key(|c| std::cmp::Reverse(c.source_order));

    let mut seen: HashSet<i64> = HashSet::with_capacity(eligible.len());
    let ids: Vec<i64> = eligible
        .into_iter()
        .filter(|c| seen.insert(c.chapter_id))
        .map(|c| c.chapter_id)
        .collect();

    // Metrics are measured on the post-enqueue queue, exactly like the Kotlin code.
    let mut per_source: HashMap<i64, i64> = HashMap::new();
    let mut queued_non_unmetered = 0i64;
    for entry in &input.queued {
        if entry.unmetered {
            continue;
        }
        queued_non_unmetered += 1;
        *per_source.entry(entry.source_id).or_insert(0) += 1;
    }
    if !input.new_source_unmetered && !ids.is_empty() {
        queued_non_unmetered += ids.len() as i64;
        *per_source.entry(input.new_source_id).or_insert(0) += ids.len() as i64;
    }
    let max_per_source = per_source.values().copied().max().unwrap_or(0);

    EnqueuePlan {
        warn_queued: queued_non_unmetered > input.warn_queued_threshold,
        warn_per_source: max_per_source > input.warn_per_source_threshold,
        ids,
        queued_non_unmetered,
        max_per_source,
    }
}

/// Move one chapter to the front of the queue.
///
/// Same result as `queueState.value.toMutableList().apply { remove(existing); add(0, …) }`
/// in `DownloadManager.startDownloadNow`: the *first* occurrence of `chapter_id` is
/// dropped and one copy is put at the head, so the queue length only grows when the
/// chapter was not queued at all. A naive `filter(|id| *id != chapter_id)` would drop
/// every duplicate and silently shorten the queue.
pub fn move_to_front(queue: &[i64], chapter_id: i64) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::with_capacity(queue.len() + 1);
    out.push(chapter_id);
    let mut dropped = false;
    for id in queue {
        if !dropped && *id == chapter_id {
            dropped = true;
            continue;
        }
        out.push(*id);
    }
    out
}

// ------------------------------------------------------------------ JSON boundary

pub fn plan_enqueue_json(input_json: &str) -> Result<String, String> {
    let input: EnqueueInput =
        serde_json::from_str(input_json).map_err(|e| format!("bad enqueue input json: {e}"))?;
    serde_json::to_string(&plan_enqueue(&input)).map_err(|e| format!("plan encode failed: {e}"))
}

pub fn move_to_front_json(queue_json: &str, chapter_id: i64) -> Result<String, String> {
    let queue: Vec<i64> =
        serde_json::from_str(queue_json).map_err(|e| format!("bad queue json: {e}"))?;
    serde_json::to_string(&move_to_front(&queue, chapter_id))
        .map_err(|e| format!("queue encode failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::{check, Rng};

    fn gen_candidates(rng: &mut Rng, max_len: usize) -> Vec<QueueCandidate> {
        let len = rng.below(max_len + 1);
        (0..len)
            .map(|_| QueueCandidate::new(rng.i64_in(0, 8), rng.i64_in(-4, 12), rng.bool()))
            .collect()
    }

    fn gen_queued(rng: &mut Rng, max_len: usize) -> Vec<QueuedEntry> {
        let len = rng.below(max_len + 1);
        (0..len)
            .map(|_| QueuedEntry::new(rng.i64_in(0, 8), rng.i64_in(0, 3), rng.bool()))
            .collect()
    }

    fn gen_input(rng: &mut Rng) -> EnqueueInput {
        EnqueueInput {
            candidates: gen_candidates(rng, 10),
            queued: gen_queued(rng, 8),
            new_source_id: rng.i64_in(0, 3),
            new_source_unmetered: rng.bool(),
            warn_queued_threshold: rng.i64_in(0, 6),
            warn_per_source_threshold: rng.i64_in(0, 4),
        }
    }

    #[test]
    fn plan_never_returns_a_duplicate_id() {
        check(
            "plan_never_returns_a_duplicate_id",
            0xD0A1_0001,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let unique: HashSet<i64> = plan.ids.iter().copied().collect();
                if unique.len() != plan.ids.len() {
                    return Err(format!("duplicate ids in plan: {:?}", plan.ids));
                }
                Ok(())
            },
        );
    }

    /// A chapter is only allowed into the plan when at least one of its records is
    /// eligible. Records for the same `chapter_id` may disagree (one stale row still
    /// says `downloaded`), so the check is per chapter, not per first-matching record.
    #[test]
    fn plan_never_enqueues_a_downloaded_or_already_queued_chapter() {
        check(
            "plan_never_enqueues_a_downloaded_or_already_queued_chapter",
            0xD0A1_0002,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();
                for id in &plan.ids {
                    let eligible = input
                        .candidates
                        .iter()
                        .filter(|c| c.chapter_id == *id)
                        .filter(|c| !c.downloaded && !queued.contains(&c.chapter_id))
                        .count();
                    if eligible == 0 {
                        return Err(format!(
                            "planned chapter {id} whose every record is downloaded or queued"
                        ));
                    }
                    if queued.contains(id) {
                        return Err(format!("planned already-queued chapter {id}"));
                    }
                }
                Ok(())
            },
        );
    }

    /// No starvation: every chapter that is eligible and not already queued must end up
    /// in the plan. This is the property the old sequence could only be trusted to hold
    /// by reading it.
    #[test]
    fn plan_keeps_every_eligible_chapter() {
        check(
            "plan_keeps_every_eligible_chapter",
            0xD0A1_0003,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();
                let planned: HashSet<i64> = plan.ids.iter().copied().collect();
                for candidate in &input.candidates {
                    if candidate.downloaded || queued.contains(&candidate.chapter_id) {
                        continue;
                    }
                    if !planned.contains(&candidate.chapter_id) {
                        return Err(format!("starved chapter {}", candidate.chapter_id));
                    }
                }
                Ok(())
            },
        );
    }

    /// Fairness: higher `sourceOrder` is always enqueued earlier, and equal
    /// `sourceOrder` keeps the caller's order (stable sort, no reordering surprises).
    ///
    /// The expected order is derived from an explicit `(source_order desc, input index asc)`
    /// key over the eligible records — the same ranking the stable descending sort
    /// produces, but written independently of the implementation.
    #[test]
    fn plan_is_sorted_descending_and_stable() {
        check(
            "plan_is_sorted_descending_and_stable",
            0xD0A1_0004,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let queued: HashSet<i64> = input.queued.iter().map(|e| e.chapter_id).collect();
                let mut winners: HashMap<i64, (i64, usize)> = HashMap::new();
                for (index, candidate) in input.candidates.iter().enumerate() {
                    if candidate.downloaded || queued.contains(&candidate.chapter_id) {
                        continue;
                    }
                    winners
                        .entry(candidate.chapter_id)
                        .and_modify(|best| {
                            if candidate.source_order > best.0 {
                                *best = (candidate.source_order, index);
                            }
                        })
                        .or_insert((candidate.source_order, index));
                }
                for pair in plan.ids.windows(2) {
                    let (Some(left), Some(right)) =
                        (winners.get(&pair[0]), winners.get(&pair[1]))
                    else {
                        return Err(format!("plan holds an id with no winner: {pair:?}"));
                    };
                    if left.0 < right.0 {
                        return Err(format!(
                            "plan not descending: {} ({}) before {} ({})",
                            pair[0], left.0, pair[1], right.0
                        ));
                    }
                    if left.0 == right.0 && left.1 > right.1 {
                        return Err(format!(
                            "plan not stable: {} (index {}) before {} (index {}) at order {}",
                            pair[0], left.1, pair[1], right.1, left.0
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn replanning_an_applied_plan_is_empty() {
        check(
            "replanning_an_applied_plan_is_empty",
            0xD0A1_0005,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let mut next = input.clone();
                for id in &plan.ids {
                    next.queued.push(QueuedEntry::new(
                        *id,
                        input.new_source_id,
                        input.new_source_unmetered,
                    ));
                }
                let again = plan_enqueue(&next);
                if !again.ids.is_empty() {
                    return Err(format!(
                        "re-plan wanted to enqueue {:?} a second time",
                        again.ids
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn metrics_match_the_post_enqueue_queue() {
        check(
            "metrics_match_the_post_enqueue_queue",
            0xD0A1_0006,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let mut queue: Vec<(i64, bool)> = input
                    .queued
                    .iter()
                    .map(|e| (e.source_id, e.unmetered))
                    .collect();
                for _ in &plan.ids {
                    queue.push((input.new_source_id, input.new_source_unmetered));
                }
                let expected_count =
                    queue.iter().filter(|(_, unmetered)| !unmetered).count() as i64;
                let mut groups: HashMap<i64, i64> = HashMap::new();
                for (source, unmetered) in &queue {
                    if !unmetered {
                        *groups.entry(*source).or_insert(0) += 1;
                    }
                }
                let expected_max = groups.values().copied().max().unwrap_or(0);

                if plan.queued_non_unmetered != expected_count {
                    return Err(format!(
                        "queued_non_unmetered {} != {expected_count}",
                        plan.queued_non_unmetered
                    ));
                }
                if plan.max_per_source != expected_max {
                    return Err(format!(
                        "max_per_source {} != {expected_max}",
                        plan.max_per_source
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn warnings_use_a_strict_threshold() {
        check(
            "warnings_use_a_strict_threshold",
            0xD0A1_0007,
            gen_input,
            |input| {
                let plan = plan_enqueue(input);
                let expect_queued = plan.queued_non_unmetered > input.warn_queued_threshold;
                let expect_source = plan.max_per_source > input.warn_per_source_threshold;
                if plan.warn_queued != expect_queued || plan.warn_per_source != expect_source {
                    return Err(format!(
                        "warnings {:?}/{:?} disagree with {}/{} (count {}, max {})",
                        plan.warn_queued,
                        plan.warn_per_source,
                        expect_queued,
                        expect_source,
                        plan.queued_non_unmetered,
                        plan.max_per_source
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn unmetered_sources_never_count_towards_warnings() {
        check(
            "unmetered_sources_never_count_towards_warnings",
            0xD0A1_0008,
            |r| (gen_input(r), r.below(32)),
            |(input, extra)| {
                let mut big = input.clone();
                for i in 0..*extra {
                    big.queued
                        .push(QueuedEntry::new(1_000 + i as i64, 99, true));
                }
                let before = plan_enqueue(input);
                let after = plan_enqueue(&big);
                if after.queued_non_unmetered != before.queued_non_unmetered
                    || after.max_per_source != before.max_per_source
                {
                    return Err(format!(
                        "unmetered entries changed the metrics: {} / {} -> {} / {}",
                        before.queued_non_unmetered,
                        before.max_per_source,
                        after.queued_non_unmetered,
                        after.max_per_source
                    ));
                }
                Ok(())
            },
        );
    }

    /// Kotlin does `remove(existing)` + `add(0, …)`: exactly one queued entry for the
    /// chapter is consumed, so an id that appears twice keeps its second copy. The
    /// invariant is therefore "contents plus at most one copy", never "contents minus
    /// every duplicate".
    #[test]
    fn move_to_front_consumes_at_most_one_queued_entry() {
        const ALPHABET: i64 = 7;
        check(
            "move_to_front_consumes_at_most_one_queued_entry",
            0xD0A1_0009,
            |r| {
                let len = r.below(12);
                let queue: Vec<i64> = (0..len).map(|_| r.i64_in(0, 6)).collect();
                (queue, r.i64_in(0, 6))
            },
            |(queue, id)| {
                let moved = move_to_front(queue, *id);
                if moved.first() != Some(id) {
                    return Err(format!("{id} is not first in {moved:?}"));
                }
                let count = |ids: &[i64], needle: i64| ids.iter().filter(|v| **v == needle).count();
                let present = queue.contains(id);
                let expected_len = if present {
                    queue.len()
                } else {
                    queue.len() + 1
                };
                if moved.len() != expected_len {
                    return Err(format!(
                        "length {} != {expected_len} for {queue:?} + {id}",
                        moved.len()
                    ));
                }
                for value in 0..ALPHABET {
                    let want = if value == *id {
                        count(queue, value).max(1)
                    } else {
                        count(queue, value)
                    };
                    if count(&moved, value) != want {
                        return Err(format!(
                            "{value} appears {} times in {moved:?}, expected {want} (from {queue:?} + {id})",
                            count(&moved, value)
                        ));
                    }
                }
                let others = |ids: &[i64]| -> Vec<i64> {
                    ids.iter().copied().filter(|v| v != id).collect()
                };
                if others(&moved) != others(queue) {
                    return Err(format!(
                        "the other queued chapters were reordered: {queue:?} -> {moved:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn move_to_front_is_idempotent() {
        check(
            "move_to_front_is_idempotent",
            0xD0A1_000A,
            |r| {
                let len = r.below(12);
                let queue: Vec<i64> = (0..len).map(|_| r.i64_in(0, 6)).collect();
                (queue, r.i64_in(0, 6))
            },
            |(queue, id)| {
                let once = move_to_front(queue, *id);
                let twice = move_to_front(&once, *id);
                if once != twice {
                    return Err(format!("not idempotent: {once:?} -> {twice:?}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn json_boundary_rejects_garbage() {
        assert!(plan_enqueue_json("nope").is_err());
        assert!(move_to_front_json("{}", 1).is_err());
    }
}
