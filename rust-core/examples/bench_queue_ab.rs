//! Before/after A/B for the translation queue hot paths.
//!
//! `OldQueue` is a faithful reimplementation of `queue.rs` as it stood before
//! `f5aca03d`: sort the whole pending vector on every `enqueue_chapter`, pop with
//! `Vec::remove(0)`, and count `pending` by scanning every queued job on each
//! `progress` call. Both sides run the same workload on the same data in the same
//! process, so the ratio is the algorithm change and not machine noise.

use komikku_rust_core::{TranslationJob, TranslationQueue};
use std::collections::{HashMap, HashSet};
use std::hint::black_box;
use std::time::Instant;

const CHAPTERS: i64 = 200;
const PAGES: usize = 200;

fn job(chapter: i64, page: usize) -> TranslationJob {
    TranslationJob {
        job_id: format!("c{chapter}-p{page}"),
        chapter_id: chapter,
        page_index: page,
        cache_key: format!("hash{page}"),
        priority: 100,
    }
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The pre-`f5aca03d` queue, verbatim in the paths that were slow.
struct OldQueue {
    pending: Vec<TranslationJob>,
    in_flight: HashMap<String, i64>,
    seen_keys: HashSet<String>,
    completed: HashMap<i64, usize>,
}

impl OldQueue {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
            in_flight: HashMap::new(),
            seen_keys: HashSet::new(),
            completed: HashMap::new(),
        }
    }

    fn enqueue_chapter(&mut self, chapter_id: i64, jobs: Vec<TranslationJob>) {
        for job in jobs {
            let dedup = format!("{chapter_id}:{}:{}", job.page_index, job.cache_key);
            if self.seen_keys.insert(dedup) {
                self.pending.push(job);
            }
        }
        self.sort_pending();
    }

    fn sort_pending(&mut self) {
        self.pending.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.page_index.cmp(&b.page_index))
        });
    }

    fn next_job(&mut self) -> Option<TranslationJob> {
        if self.pending.is_empty() {
            return None;
        }
        let job = self.pending.remove(0);
        self.in_flight.insert(job.job_id.clone(), job.chapter_id);
        Some(job)
    }

    fn mark_done(&mut self, chapter_id: i64, job_id: &str, success: bool) {
        let tracked = self.in_flight.remove(job_id);
        if tracked != Some(chapter_id) {
            return;
        }
        if success {
            *self.completed.entry(chapter_id).or_insert(0) += 1;
        }
    }

    fn progress(&self, chapter_id: i64) -> (usize, usize) {
        let pending = self
            .pending
            .iter()
            .filter(|j| j.chapter_id == chapter_id)
            .count();
        let completed = *self.completed.get(&chapter_id).unwrap_or(&0);
        (pending, completed)
    }
}

fn main() {
    let label = format!(
        "{CHAPTERS} chapters x {PAGES} pages = {} jobs",
        CHAPTERS as usize * PAGES
    );
    println!("workload: {label}\n");

    // Build the chapters once so the timed enqueue measures queue work, not job
    // construction; both sides pay the same `clone`.
    let workload: Vec<Vec<TranslationJob>> = (0..CHAPTERS)
        .map(|c| (0..PAGES).map(|p| job(c, p)).collect())
        .collect();

    // ---- enqueue (input moved in, so the timer sees only queue work) ----
    let mut for_old = workload.clone();
    let mut old = OldQueue::new();
    let t = Instant::now();
    for (c, jobs) in for_old.iter_mut().enumerate() {
        old.enqueue_chapter(c as i64, std::mem::take(jobs));
    }
    let old_enqueue = t.elapsed();

    let mut for_new = workload.clone();
    let new = TranslationQueue::new();
    let t = Instant::now();
    for (c, jobs) in for_new.iter_mut().enumerate() {
        new.enqueue_chapter(c as i64, std::mem::take(jobs));
    }
    let new_enqueue = t.elapsed();
    println!(
        "enqueue    old {:>9.2} ms   new {:>9.2} ms   {:>7.1}x",
        ms(old_enqueue),
        ms(new_enqueue),
        old_enqueue.as_secs_f64() / new_enqueue.as_secs_f64().max(1e-9)
    );

    // ---- drain ----
    let t = Instant::now();
    let mut drained = 0usize;
    while let Some(j) = old.next_job() {
        old.mark_done(j.chapter_id, &j.job_id, true);
        drained += 1;
    }
    let old_drain = t.elapsed();

    let t = Instant::now();
    let mut drained_new = 0usize;
    while let Some(j) = new.next_job() {
        new.mark_done(j.chapter_id, &j.job_id, true);
        drained_new += 1;
    }
    let new_drain = t.elapsed();
    assert_eq!(drained, drained_new);
    println!(
        "drain      old {:>9.2} ms   new {:>9.2} ms   {:>7.1}x  ({drained} jobs)",
        ms(old_drain),
        ms(new_drain),
        old_drain.as_secs_f64() / new_drain.as_secs_f64().max(1e-9)
    );

    // ---- progress while jobs are in flight ----
    let mut old2 = OldQueue::new();
    for (c, jobs) in workload.iter().enumerate() {
        old2.enqueue_chapter(c as i64, jobs.clone());
    }
    for _ in 0..10 {
        old2.next_job();
    }
    let q2 = TranslationQueue::new();
    for (c, jobs) in workload.iter().enumerate() {
        q2.enqueue_chapter(c as i64, jobs.clone());
    }
    for _ in 0..10 {
        q2.next_job();
    }

    const READS: usize = 10_000;
    let t = Instant::now();
    for _ in 0..READS {
        black_box(old2.progress(CHAPTERS / 2));
    }
    let old_progress = t.elapsed();

    let t = Instant::now();
    for _ in 0..READS {
        black_box(q2.progress(CHAPTERS / 2));
    }
    let new_progress = t.elapsed();
    println!(
        "progress   old {:>9.2} ms   new {:>9.2} ms   {:>7.1}x  ({READS} reads)",
        ms(old_progress),
        ms(new_progress),
        old_progress.as_secs_f64() / new_progress.as_secs_f64().max(1e-9)
    );
}
