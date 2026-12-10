use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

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
    in_flight: HashSet<String>,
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

    pub fn enqueue_chapter(&self, chapter_id: i64, jobs: Vec<TranslationJob>) -> usize {
        let mut guard = self.state.lock().expect("queue lock poisoned");
        let mut added = 0usize;
        for job in jobs {
            let dedup = format!("{}:{}:{}", chapter_id, job.page_index, job.cache_key);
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
        let mut guard = self.state.lock().expect("queue lock poisoned");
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
        let mut guard = self.state.lock().expect("queue lock poisoned");
        if guard.pending.is_empty() {
            return None;
        }
        let job = guard.pending.remove(0);
        guard.in_flight.insert(job.job_id.clone());
        Some(job)
    }

    pub fn mark_done(&self, chapter_id: i64, job_id: &str, success: bool) {
        let mut guard = self.state.lock().expect("queue lock poisoned");
        guard.in_flight.remove(job_id);
        if success {
            *guard.chapter_completed.entry(chapter_id).or_insert(0) += 1;
        } else {
            *guard.chapter_failed.entry(chapter_id).or_insert(0) += 1;
        }
    }

    pub fn cancel_chapter(&self, chapter_id: i64) {
        let mut guard = self.state.lock().expect("queue lock poisoned");
        guard.pending.retain(|j| j.chapter_id != chapter_id);
        guard
            .seen_keys
            .retain(|k| !k.starts_with(&format!("{chapter_id}:")));
        guard.chapter_totals.remove(&chapter_id);
        guard.chapter_completed.remove(&chapter_id);
        guard.chapter_failed.remove(&chapter_id);
    }

    pub fn progress(&self, chapter_id: i64) -> ChapterProgress {
        let guard = self.state.lock().expect("queue lock poisoned");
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

    #[test]
    fn queue_deduplicates_reprioritizes_and_tracks_progress() {
        let q = TranslationQueue::new();
        let jobs = vec![
            TranslationJob {
                job_id: "c1-p0".into(),
                chapter_id: 1,
                page_index: 0,
                cache_key: "k0".into(),
                priority: 100,
            },
            TranslationJob {
                job_id: "c1-p1".into(),
                chapter_id: 1,
                page_index: 1,
                cache_key: "k1".into(),
                priority: 100,
            },
            TranslationJob {
                job_id: "c1-p2".into(),
                chapter_id: 1,
                page_index: 2,
                cache_key: "k2".into(),
                priority: 100,
            },
            // duplicate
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
}
