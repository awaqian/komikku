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
    pub pending: usize,
}

#[derive(Default)]
struct QueueState {
    pending: Vec<TranslationJob>,
    in_flight: HashMap<String, i64>,
    seen_keys: HashSet<String>,
    chapter_totals: HashMap<i64, usize>,
    chapter_completed: HashMap<i64, usize>,
    chapter_failed: HashMap<i64, usize>,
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

    pub fn enqueue_chapter(&self, chapter_id: i64, jobs: Vec<TranslationJob>) -> usize {
        let mut guard = self.lock_state();
        let mut added = 0usize;
        for job in jobs {
            let dedup = format!("{chapter_id}:{}:{}", job.page_index, job.cache_key);
            if guard.seen_keys.insert(dedup) {
                guard.pending.push(job);
                added += 1;
            }
        }
        let total = guard.chapter_totals.entry(chapter_id).or_insert(0);
        *total += added;
        Self::sort_pending(&mut guard.pending);
        added
    }

    /// Re-scores pending jobs for `chapter_id` so the current page and immediate next pages run first.
    pub fn reprioritize(&self, chapter_id: i64, current_page: usize) {
        let mut guard = self.lock_state();
        for job in &mut guard.pending {
            if job.chapter_id == chapter_id {
                if job.page_index == current_page {
                    job.priority = 10_000;
                } else if job.page_index > current_page {
                    let dist = (job.page_index - current_page) as i32;
                    job.priority = (5_000 - dist * 10).max(100);
                } else {
                    let dist = (current_page - job.page_index) as i32;
                    job.priority = (2_000 - dist * 10).max(10);
                }
            }
        }
        Self::sort_pending(&mut guard.pending);
    }

    pub fn next_job(&self) -> Option<TranslationJob> {
        let mut guard = self.lock_state();
        if guard.pending.is_empty() {
            return None;
        }
        let job = guard.pending.remove(0);
        guard.in_flight.insert(job.job_id.clone(), job.chapter_id);
        Some(job)
    }

    pub fn mark_done(&self, chapter_id: i64, job_id: &str, success: bool) {
        let mut guard = self.lock_state();
        let tracked_chapter = guard.in_flight.remove(job_id);
        // Ignore stale completions for jobs that were cancelled or belonged to another chapter.
        if tracked_chapter != Some(chapter_id) || !guard.chapter_totals.contains_key(&chapter_id) {
            return;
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
        guard.in_flight.retain(|_, cid| *cid != chapter_id);
        let prefix = format!("{chapter_id}:");
        guard.seen_keys.retain(|k| !k.starts_with(&prefix));
        guard.chapter_totals.remove(&chapter_id);
        guard.chapter_completed.remove(&chapter_id);
        guard.chapter_failed.remove(&chapter_id);
    }

    pub fn clear_all(&self) {
        let mut guard = self.lock_state();
        guard.pending.clear();
        guard.in_flight.clear();
        guard.seen_keys.clear();
        guard.chapter_totals.clear();
        guard.chapter_completed.clear();
        guard.chapter_failed.clear();
    }

    pub fn pending_count(&self) -> usize {
        self.lock_state().pending.len()
    }

    pub fn progress(&self, chapter_id: i64) -> ChapterProgress {
        let guard = self.lock_state();
        let total = *guard.chapter_totals.get(&chapter_id).unwrap_or(&0);
        let completed = *guard.chapter_completed.get(&chapter_id).unwrap_or(&0);
        let failed = *guard.chapter_failed.get(&chapter_id).unwrap_or(&0);
        let pending = guard
            .pending
            .iter()
            .filter(|j| j.chapter_id == chapter_id)
            .count();
        ChapterProgress {
            chapter_id,
            total,
            completed,
            failed,
            pending,
        }
    }

    fn sort_pending(pending: &mut [TranslationJob]) {
        pending.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.page_index.cmp(&b.page_index))
        });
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
