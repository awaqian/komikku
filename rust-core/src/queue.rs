use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationJob {
    pub job_id: String,
    pub chapter_id: i64,
    pub page_index: usize,
    pub cache_key: String,
    pub priority: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChapterProgress {
    pub chapter_id: i64,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    /// Jobs still waiting in the queue.
    pub pending: usize,
    /// Jobs already handed out by [`TranslationQueue::next_job`] and not yet
    /// finished. Additive JSON field: old Kotlin readers ignore it, new ones can
    /// use `pending + in_flight == 0` as the real "chapter is done" test.
    #[serde(default)]
    pub in_flight: usize,
}

#[derive(Default)]
struct QueueState {
    /// Sorted lazily into *reverse* handout order; `next_job` pops the back, which is
    /// the exact order the old descending sort + `remove(0)` produced, without the
    /// O(n) memmove per job.
    pending: Vec<TranslationJob>,
    /// Sorted lazily: enqueue/reprioritize only mark the vec dirty.
    dirty: bool,
    /// job_id -> chapters of the outstanding handouts. A `Vec` because the same
    /// job_id can legitimately be handed out twice (same page enqueued under two
    /// cache keys), and both handouts must stay accountable.
    in_flight: HashMap<String, Vec<i64>>,
    in_flight_by_chapter: HashMap<i64, usize>,
    seen_keys: HashSet<(i64, usize, String)>,
    chapter_totals: HashMap<i64, usize>,
    chapter_completed: HashMap<i64, usize>,
    chapter_failed: HashMap<i64, usize>,
    waiting_by_chapter: HashMap<i64, usize>,
}

pub struct TranslationQueue {
    state: Mutex<QueueState>,
}

impl TranslationQueue {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(QueueState::default()),
        }
    }

    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<TranslationQueue> = OnceLock::new();
        INSTANCE.get_or_init(TranslationQueue::new)
    }

    fn lock_state(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues `jobs` for `chapter_id`, skipping pages already queued under the same
    /// cache key. The job's own `chapter_id` is normalised to the argument so that
    /// `total` can always be resolved later by `mark_done` — a job that disagreed
    /// with its argument used to leave the chapter's total permanently unreachable.
    pub fn enqueue_chapter(&self, chapter_id: i64, jobs: Vec<TranslationJob>) -> usize {
        let mut guard = self.lock_state();
        let mut added = 0usize;
        for mut job in jobs {
            job.chapter_id = chapter_id;
            if guard
                .seen_keys
                .insert((chapter_id, job.page_index, job.cache_key.clone()))
            {
                guard.pending.push(job);
                added += 1;
            }
        }
        if added > 0 {
            *guard.waiting_by_chapter.entry(chapter_id).or_insert(0) += added;
            *guard.chapter_totals.entry(chapter_id).or_insert(0) += added;
            guard.dirty = true;
        }
        added
    }

    /// Re-scores pending jobs for `chapter_id` so the current page and immediate next pages run first.
    pub fn reprioritize(&self, chapter_id: i64, current_page: usize) {
        let mut guard = self.lock_state();
        let mut changed = false;
        for job in &mut guard.pending {
            if job.chapter_id == chapter_id {
                let next = if job.page_index == current_page {
                    10_000
                } else if job.page_index > current_page {
                    let dist = (job.page_index - current_page) as i32;
                    (5_000 - dist * 10).max(100)
                } else {
                    let dist = (current_page - job.page_index) as i32;
                    (2_000 - dist * 10).max(10)
                };
                if job.priority != next {
                    job.priority = next;
                    changed = true;
                }
            }
        }
        if changed {
            guard.dirty = true;
        }
    }

    pub fn next_job(&self) -> Option<TranslationJob> {
        let mut guard = self.lock_state();
        if guard.pending.is_empty() {
            return None;
        }
        if guard.dirty {
            Self::sort_pending(&mut guard.pending);
            guard.dirty = false;
        }
        let job = guard.pending.pop()?;
        *guard
            .in_flight_by_chapter
            .entry(job.chapter_id)
            .or_insert(0) += 1;
        guard
            .in_flight
            .entry(job.job_id.clone())
            .or_default()
            .push(job.chapter_id);
        if let Some(waiting) = guard.waiting_by_chapter.get_mut(&job.chapter_id) {
            *waiting -= 1;
        }
        Some(job)
    }

    pub fn mark_done(&self, chapter_id: i64, job_id: &str, success: bool) {
        let mut guard = self.lock_state();
        let mut emptied = false;
        let tracked = match guard.in_flight.get_mut(job_id) {
            Some(chapters) => match chapters.iter().position(|&c| c == chapter_id) {
                Some(pos) => {
                    chapters.remove(pos);
                    emptied = chapters.is_empty();
                    true
                }
                None => false,
            },
            None => false,
        };
        if emptied {
            guard.in_flight.remove(job_id);
        }
        // Ignore stale completions for jobs that were cancelled or belonged to another chapter.
        if !tracked || !guard.chapter_totals.contains_key(&chapter_id) {
            return;
        }
        if let Some(n) = guard.in_flight_by_chapter.get_mut(&chapter_id) {
            *n = n.saturating_sub(1);
        }
        if success {
            *guard.chapter_completed.entry(chapter_id).or_insert(0) += 1;
        } else {
            *guard.chapter_failed.entry(chapter_id).or_insert(0) += 1;
        }
    }

    pub fn cancel_chapter(&self, chapter_id: i64) {
        let mut guard = self.lock_state();
        guard.pending.retain(|j| j.chapter_id != chapter_id);
        guard.in_flight.retain(|_, chapters| {
            chapters.retain(|&c| c != chapter_id);
            !chapters.is_empty()
        });
        guard.seen_keys.retain(|(c, _, _)| *c != chapter_id);
        guard.waiting_by_chapter.remove(&chapter_id);
        guard.in_flight_by_chapter.remove(&chapter_id);
        guard.chapter_totals.remove(&chapter_id);
        guard.chapter_completed.remove(&chapter_id);
        guard.chapter_failed.remove(&chapter_id);
    }

    pub fn clear_all(&self) {
        let mut guard = self.lock_state();
        guard.pending.clear();
        guard.dirty = false;
        guard.in_flight.clear();
        guard.in_flight_by_chapter.clear();
        guard.seen_keys.clear();
        guard.waiting_by_chapter.clear();
        guard.chapter_totals.clear();
        guard.chapter_completed.clear();
        guard.chapter_failed.clear();
    }

    pub fn pending_count(&self) -> usize {
        self.lock_state().pending.len()
    }

    /// O(1): every counter is maintained incrementally, so the per-page refresh the
    /// Kotlin worker does after each finished job no longer scans the whole queue.
    pub fn progress(&self, chapter_id: i64) -> ChapterProgress {
        let guard = self.lock_state();
        ChapterProgress {
            chapter_id,
            total: *guard.chapter_totals.get(&chapter_id).unwrap_or(&0),
            completed: *guard.chapter_completed.get(&chapter_id).unwrap_or(&0),
            failed: *guard.chapter_failed.get(&chapter_id).unwrap_or(&0),
            pending: *guard.waiting_by_chapter.get(&chapter_id).unwrap_or(&0),
            in_flight: *guard.in_flight_by_chapter.get(&chapter_id).unwrap_or(&0),
        }
    }

    /// Sorts by the handout order `(priority desc, page_index asc)` and then reverses
    /// the vec, so `next_job` can `pop()` from the back instead of `remove(0)` from the
    /// front. Reversing (rather than inverting the comparator) keeps the stable-sort
    /// tie order intact: equal `(priority, page_index)` jobs stay in enqueue order,
    /// exactly as the old `remove(0)` loop produced.
    fn sort_pending(pending: &mut [TranslationJob]) {
        pending.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.page_index.cmp(&b.page_index))
        });
        pending.reverse();
    }
}

impl Default for TranslationQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_job(chapter_id: i64, page_index: usize, suffix: &str) -> TranslationJob {
        TranslationJob {
            job_id: format!("c{chapter_id}-p{page_index}-{suffix}"),
            chapter_id,
            page_index,
            cache_key: format!("k{page_index}"),
            priority: 100,
        }
    }

    #[test]
    fn queue_deduplicates_reprioritizes_and_tracks_progress() {
        let q = TranslationQueue::new();
        let jobs = vec![
            mk_job(1, 0, "a"),
            mk_job(1, 1, "a"),
            mk_job(1, 2, "a"),
            TranslationJob {
                job_id: "c1-p1-dup".into(),
                chapter_id: 1,
                page_index: 1,
                cache_key: "k1".into(),
                priority: 999,
            },
        ];

        assert_eq!(q.enqueue_chapter(1, jobs), 3);
        q.reprioritize(1, 2);

        let first = q.next_job().unwrap();
        assert_eq!(first.page_index, 2);
        q.mark_done(1, &first.job_id, true);

        let prog = q.progress(1);
        assert_eq!(prog.total, 3);
        assert_eq!(prog.completed, 1);
        assert_eq!(prog.pending, 2);

        q.cancel_chapter(1);
        assert!(q.next_job().is_none());
    }

    #[test]
    fn reprioritize_orders_current_then_forward_then_backward_pages() {
        let q = TranslationQueue::new();
        let jobs = (0..6).map(|p| mk_job(10, p, "ord")).collect();
        assert_eq!(q.enqueue_chapter(10, jobs), 6);

        q.reprioritize(10, 3);
        let mut order = Vec::new();
        while let Some(job) = q.next_job() {
            order.push(job.page_index);
            q.mark_done(10, &job.job_id, true);
        }
        assert_eq!(order, vec![3, 4, 5, 2, 1, 0]);
    }

    /// Pinned: jobs that tie on `(priority, page_index)` must come out in enqueue
    /// order. Sorting ascending with an inverted page tie-break silently reversed
    /// them, which reordered cross-chapter handouts.
    #[test]
    fn equal_priorities_keep_enqueue_order() {
        let q = TranslationQueue::new();
        q.enqueue_chapter(1, vec![mk_job(1, 0, "t")]);
        q.enqueue_chapter(2, vec![mk_job(2, 0, "t")]);
        q.enqueue_chapter(3, vec![mk_job(3, 0, "t")]);
        let mut order = Vec::new();
        while let Some(job) = q.next_job() {
            order.push(job.chapter_id);
            q.mark_done(job.chapter_id, &job.job_id, true);
        }
        assert_eq!(order, vec![1, 2, 3]);
    }

    #[test]
    fn cancel_chapter_ignores_stale_mark_done_and_isolates_other_chapters() {
        let q = TranslationQueue::new();
        q.enqueue_chapter(1, vec![mk_job(1, 0, "x"), mk_job(1, 1, "x")]);
        q.enqueue_chapter(2, vec![mk_job(2, 0, "y")]);

        let in_flight = q.next_job().unwrap();
        assert_eq!(in_flight.chapter_id, 1);

        // User switches chapter before in_flight finishes: cancel chapter 1.
        q.cancel_chapter(1);
        q.mark_done(1, &in_flight.job_id, true);

        let p1 = q.progress(1);
        assert_eq!(p1.total, 0);
        assert_eq!(p1.completed, 0);
        assert_eq!(p1.failed, 0);

        // Chapter 2 must remain intact.
        let j2 = q.next_job().unwrap();
        assert_eq!(j2.chapter_id, 2);
        q.mark_done(2, &j2.job_id, false);
        let p2 = q.progress(2);
        assert_eq!(p2.total, 1);
        assert_eq!(p2.failed, 1);
        assert_eq!(p2.completed, 0);
    }

    #[test]
    fn cancel_allows_re_enqueue_and_recovers_from_poisoned_mutex() {
        let q = TranslationQueue::new();
        assert_eq!(q.enqueue_chapter(7, vec![mk_job(7, 0, "r")]), 1);
        q.cancel_chapter(7);
        assert_eq!(q.enqueue_chapter(7, vec![mk_job(7, 0, "r")]), 1);
        assert_eq!(q.pending_count(), 1);

        // Simulate a panic while holding the lock to poison the Mutex, then ensure no panic on recovery.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = q.state.lock().unwrap();
            panic!("simulated worker panic");
        }));
        q.clear_all();
        assert_eq!(q.pending_count(), 0);
    }
}

/// Property tests over randomised operation sequences.
///
/// The queue keeps ten pieces of state that must agree with each other at all
/// times (`pending`, the in-flight bookkeeping, `seen_keys`, and the per-chapter
/// counters). Unit tests cover the paths someone thought of; these cover the
/// orderings nobody wrote down. Each property runs a random op sequence against a
/// model that recomputes the expected accounting from the enqueued jobs alone.
///
/// Two real bugs were found this way and are pinned by
/// `progress_accounts_for_dispatched_jobs` below:
/// 1. `progress()` used to count only waiting jobs, so a dispatched-but-unfinished
///    job vanished from `total == completed + failed + pending`.
/// 2. a job whose own `chapter_id` disagreed with the `enqueue_chapter` argument
///    left its chapter's total permanently unreachable (`mark_done` was dropped).
#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::prop::{check, Rng};
    use std::collections::{HashMap, HashSet};

    /// Job identity is `(chapter, page)`; the dedup key additionally includes the
    /// cache key, so re-enqueueing a page under a different cache key produces a
    /// *second* job with the *same* `job_id`.
    fn job(chapter_id: i64, page_index: usize, cache_key: usize) -> TranslationJob {
        TranslationJob {
            job_id: format!("c{chapter_id}-p{page_index}"),
            chapter_id,
            page_index,
            cache_key: format!("k{cache_key}"),
            priority: 100,
        }
    }

    #[derive(Debug, Clone)]
    enum Op {
        Enqueue {
            arg_chapter: i64,
            chapter: i64,
            page: usize,
            cache: usize,
        },
        Next,
        Finish {
            success: bool,
        },
        Reprioritize {
            chapter: i64,
            page: usize,
        },
        Cancel {
            chapter: i64,
        },
        Clear,
    }

    fn gen_ops(rng: &mut Rng) -> Vec<Op> {
        let chapters = 3i64;
        let pages = 4usize;
        let caches = 3usize;
        let n = rng.range(1, 40);
        (0..n)
            .map(|_| match rng.below(10) {
                0..=3 => {
                    let chapter = rng.i64_in(0, chapters);
                    // Occasionally pass a chapter id that disagrees with the jobs',
                    // which is what a stale JSON payload from Kotlin looks like.
                    let arg_chapter = if rng.below(8) == 0 {
                        rng.i64_in(0, chapters)
                    } else {
                        chapter
                    };
                    Op::Enqueue {
                        arg_chapter,
                        chapter,
                        page: rng.below(pages),
                        cache: rng.below(caches),
                    }
                }
                4..=6 => Op::Next,
                7 => Op::Finish {
                    success: rng.bool(),
                },
                8 => Op::Reprioritize {
                    chapter: rng.i64_in(0, chapters),
                    page: rng.below(pages),
                },
                _ => {
                    if rng.below(4) == 0 {
                        Op::Clear
                    } else {
                        Op::Cancel {
                            chapter: rng.i64_in(0, chapters),
                        }
                    }
                }
            })
            .collect()
    }

    /// Replays `ops` against a real queue while tracking, independently, how many
    /// jobs each chapter should account for and how many have been finished.
    fn replay(ops: &[Op]) -> Result<(), String> {
        let q = TranslationQueue::new();
        let mut total: HashMap<i64, usize> = HashMap::new();
        let mut finished: HashMap<i64, usize> = HashMap::new();
        let mut seen: HashSet<(i64, usize, usize)> = HashSet::new();
        let mut handed: HashSet<(i64, usize, String)> = HashSet::new();
        let mut handed_out: Vec<TranslationJob> = Vec::new();
        let mut outstanding: HashMap<i64, usize> = HashMap::new();

        for (step, op) in ops.iter().enumerate() {
            match op {
                Op::Enqueue {
                    arg_chapter,
                    chapter,
                    page,
                    cache,
                } => {
                    let added = q.enqueue_chapter(*arg_chapter, vec![job(*chapter, *page, *cache)]);
                    // The argument is authoritative: dedup and ownership follow it,
                    // whatever the job's own `chapter_id` claims.
                    let expected = usize::from(seen.insert((*arg_chapter, *page, *cache)));
                    if added != expected {
                        return Err(format!(
                            "step {step}: enqueue returned {added}, expected {expected} for \
                             chapter {chapter} page {page} cache {cache} (arg {arg_chapter})"
                        ));
                    }
                    if expected > 0 {
                        *total.entry(*arg_chapter).or_insert(0) += 1;
                    }
                }
                Op::Next => {
                    if let Some(j) = q.next_job() {
                        if !total.contains_key(&j.chapter_id) {
                            return Err(format!(
                                "step {step}: handed out job {} of untracked chapter {}",
                                j.job_id, j.chapter_id
                            ));
                        }
                        let identity = (j.chapter_id, j.page_index, j.cache_key.clone());
                        if !handed.insert(identity) {
                            return Err(format!(
                                "step {step}: page {} of chapter {} was handed out twice \
                                 under cache key {}",
                                j.page_index, j.chapter_id, j.cache_key
                            ));
                        }
                        *outstanding.entry(j.chapter_id).or_insert(0) += 1;
                        handed_out.push(j);
                    }
                }
                Op::Finish { success } => {
                    if let Some(j) = handed_out.pop() {
                        let before = *finished.get(&j.chapter_id).unwrap_or(&0);
                        q.mark_done(j.chapter_id, &j.job_id, *success);
                        let p = q.progress(j.chapter_id);
                        if p.completed + p.failed != before + 1 {
                            return Err(format!(
                                "step {step}: finishing job {} of chapter {} moved the \
                                 completed+failed counter from {before} to {}",
                                j.job_id,
                                j.chapter_id,
                                p.completed + p.failed
                            ));
                        }
                        *finished.entry(j.chapter_id).or_insert(0) += 1;
                        let o = outstanding.get_mut(&j.chapter_id).expect("tracked chapter");
                        *o -= 1;
                    }
                }
                Op::Reprioritize { chapter, page } => q.reprioritize(*chapter, *page),
                Op::Cancel { chapter } => {
                    q.cancel_chapter(*chapter);
                    total.remove(chapter);
                    finished.remove(chapter);
                    outstanding.remove(chapter);
                    seen.retain(|(c, _, _)| c != chapter);
                    handed.retain(|(c, _, _)| c != chapter);
                    handed_out.retain(|j| j.chapter_id != *chapter);
                }
                Op::Clear => {
                    q.clear_all();
                    total.clear();
                    finished.clear();
                    outstanding.clear();
                    seen.clear();
                    handed.clear();
                    handed_out.clear();
                }
            }

            // The invariants that must hold after *every* operation: a chapter's
            // total is exactly the jobs it finished, the jobs still waiting, and the
            // jobs already handed out but not yet finished.
            let mut model_waiting = 0usize;
            for (&chapter, &t) in &total {
                let p = q.progress(chapter);
                let f = *finished.get(&chapter).unwrap_or(&0);
                let o = *outstanding.get(&chapter).unwrap_or(&0);
                model_waiting += t - f - o;
                if p.total != t {
                    return Err(format!(
                        "step {step}: chapter {chapter} total {} != enqueued {t}",
                        p.total
                    ));
                }
                if p.completed + p.failed != f {
                    return Err(format!(
                        "step {step}: chapter {chapter} completed+failed {} != finished {f}",
                        p.completed + p.failed
                    ));
                }
                if p.in_flight != o {
                    return Err(format!(
                        "step {step}: chapter {chapter} in_flight {} != handed out {o}",
                        p.in_flight
                    ));
                }
                if p.total != p.completed + p.failed + p.pending + p.in_flight {
                    return Err(format!(
                        "step {step}: chapter {chapter} does not add up: total {} != \
                         completed {} + failed {} + pending {} + in_flight {}",
                        p.total, p.completed, p.failed, p.pending, p.in_flight
                    ));
                }
            }
            if q.pending_count() != model_waiting {
                return Err(format!(
                    "step {step}: pending_count {} != model waiting {model_waiting}",
                    q.pending_count()
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn accounting_adds_up_under_any_operation_order() {
        check(
            "accounting_adds_up_under_any_operation_order",
            0xA11CE,
            gen_ops,
            |ops| replay(ops),
        );
    }

    /// Pinned regression: this exact sequence used to report
    /// `chapter 0 total 1 != completed 0 + failed 0 + pending 0` because the only
    /// job of the chapter had been dispatched and `progress()` did not count it.
    #[test]
    fn progress_accounts_for_dispatched_jobs() {
        let q = TranslationQueue::new();
        assert_eq!(q.enqueue_chapter(0, vec![job(0, 2, 1)]), 1);
        let j = q.next_job().expect("one job");
        let p = q.progress(0);
        assert_eq!(
            (p.total, p.completed, p.failed, p.pending, p.in_flight),
            (1, 0, 0, 0, 1)
        );
        assert_eq!(p.total, p.completed + p.failed + p.pending + p.in_flight);
        q.mark_done(j.chapter_id, &j.job_id, false);
        let p = q.progress(0);
        assert_eq!(
            (p.total, p.completed, p.failed, p.pending, p.in_flight),
            (1, 0, 1, 0, 0)
        );
    }

    /// Pinned regression: the chapter id passed to `enqueue_chapter` is authoritative,
    /// so a job that disagrees with it can still be finished. Before the fix the job
    /// kept its own id, `mark_done` was dropped, and the chapter never resolved.
    #[test]
    fn enqueue_normalises_job_chapter_to_the_argument() {
        let q = TranslationQueue::new();
        assert_eq!(q.enqueue_chapter(2, vec![job(99, 3, 1)]), 1);
        let j = q.next_job().expect("one job");
        assert_eq!(j.chapter_id, 2);
        q.mark_done(j.chapter_id, &j.job_id, true);
        let p = q.progress(2);
        assert_eq!((p.total, p.completed, p.pending, p.in_flight), (1, 1, 0, 0));
        assert_eq!(q.progress(99).total, 0);
    }

    /// Pinned regression: the same `job_id` can be handed out twice (same page under
    /// two cache keys). Keying the in-flight map by `job_id` alone dropped the first
    /// handout, so its completion was silently ignored.
    #[test]
    fn duplicate_job_ids_stay_accountable() {
        let q = TranslationQueue::new();
        let mut a = job(1, 0, 1);
        a.job_id = "same".into();
        let mut b = job(1, 0, 2);
        b.job_id = "same".into();
        assert_eq!(q.enqueue_chapter(1, vec![a, b]), 2);
        let first = q.next_job().expect("first");
        let second = q.next_job().expect("second");
        assert_eq!(first.job_id, second.job_id);
        assert_eq!(q.progress(1).in_flight, 2);
        q.mark_done(1, &first.job_id, true);
        assert_eq!(q.progress(1).in_flight, 1);
        assert_eq!(q.progress(1).completed, 1);
        q.mark_done(1, &second.job_id, true);
        let p = q.progress(1);
        assert_eq!((p.completed, p.pending, p.in_flight), (2, 0, 0));
        assert_eq!(p.total, p.completed + p.failed + p.pending + p.in_flight);
    }

    #[test]
    fn draining_the_queue_finishes_every_chapter() {
        check(
            "draining_the_queue_finishes_every_chapter",
            0xD4A1_5EED,
            |r| {
                let chapters = r.range(1, 4) as i64;
                let pages = r.range(1, 6);
                (chapters, pages)
            },
            |&(chapters, pages)| {
                let q = TranslationQueue::new();
                for c in 0..chapters {
                    q.enqueue_chapter(c, (0..pages).map(|p| job(c, p, 0)).collect());
                }
                while let Some(j) = q.next_job() {
                    q.mark_done(j.chapter_id, &j.job_id, true);
                }
                for c in 0..chapters {
                    let p = q.progress(c);
                    if p.completed != pages || p.failed != 0 || p.pending != 0 || p.in_flight != 0 {
                        return Err(format!(
                            "chapter {c} ended as completed {} failed {} pending {} in_flight {} \
                             of {pages}",
                            p.completed, p.failed, p.pending, p.in_flight
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn next_job_never_repeats_an_id_and_never_loses_one() {
        check(
            "next_job_never_repeats_an_id_and_never_loses_one",
            0x1057_5EED,
            |r| {
                let n = r.range(1, 20);
                (0..n).map(|i| (i as i64, r.below(4))).collect::<Vec<_>>()
            },
            |jobs| {
                let q = TranslationQueue::new();
                let mut enqueued = 0usize;
                for (c, p) in jobs {
                    enqueued += q.enqueue_chapter(*c, vec![job(*c, *p, 0)]);
                }
                if q.pending_count() != enqueued {
                    return Err(format!(
                        "pending_count {} != enqueued {enqueued}",
                        q.pending_count()
                    ));
                }
                let mut ids = HashSet::new();
                let mut drained = 0usize;
                while let Some(j) = q.next_job() {
                    if !ids.insert(j.job_id.clone()) {
                        return Err(format!("job {} handed out twice", j.job_id));
                    }
                    drained += 1;
                }
                if drained != enqueued {
                    return Err(format!("drained {drained} != enqueued {enqueued}"));
                }
                Ok(())
            },
        );
    }

    /// Pinned regression: every queue method used to be `lock().expect("queue lock
    /// poisoned")`. A single panic anywhere while the lock was held turned every
    /// later call into a panic too, so one bad page killed the whole chapter.
    #[test]
    fn poisoned_lock_does_not_take_the_queue_down() {
        let q = TranslationQueue::new();
        assert_eq!(q.enqueue_chapter(1, vec![job(1, 0, 0)]), 1);

        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = q.state.lock().unwrap();
            panic!("worker died while holding the queue lock");
        }));
        assert!(poisoned.is_err());
        assert!(q.state.is_poisoned(), "the lock really is poisoned");

        // The queue keeps serving: the pre-panic job is still handed out and counted.
        assert_eq!(q.pending_count(), 1);
        let j = q.next_job().expect("job survives the poison");
        q.mark_done(j.chapter_id, &j.job_id, true);
        let p = q.progress(1);
        assert_eq!((p.total, p.completed, p.pending, p.in_flight), (1, 1, 0, 0));
        q.clear_all();
        assert_eq!(q.pending_count(), 0);
    }
}
