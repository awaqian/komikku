//! Queue scaling benchmark: enqueue, drain, reprioritise and progress at a size
//! where the O(n) paths actually matter (200 chapters x 200 pages = 40k jobs).

use komikku_rust_core::{TranslationJob, TranslationQueue};
use std::time::Instant;

fn job(chapter: i64, page: usize) -> TranslationJob {
    TranslationJob {
        job_id: format!("c{chapter}-p{page}"),
        chapter_id: chapter,
        page_index: page,
        cache_key: format!("hash{page}"),
        priority: 100,
    }
}

fn main() {
    let chapters = 200i64;
    let pages = 200usize;

    // 1. Enqueue everything, one chapter at a time.
    let q = TranslationQueue::new();
    let t = Instant::now();
    for c in 0..chapters {
        q.enqueue_chapter(c, (0..pages).map(|p| job(c, p)).collect());
    }
    let enqueue = t.elapsed();
    println!(
        "enqueue {chapters}x{pages} = {} jobs: {:.2} ms",
        q.pending_count(),
        enqueue.as_secs_f64() * 1000.0
    );

    // 2. Reprioritise a chapter mid-queue.
    let t = Instant::now();
    for _ in 0..20 {
        q.reprioritize(chapters / 2, pages / 2);
    }
    println!(
        "reprioritize x20: {:.2} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );

    // 3. Drain the whole queue.
    let t = Instant::now();
    let mut drained = 0usize;
    while let Some(j) = q.next_job() {
        q.mark_done(j.chapter_id, &j.job_id, true);
        drained += 1;
    }
    println!(
        "drain {drained} jobs: {:.2} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );

    // 4. Progress reads while jobs are in flight.
    let q2 = TranslationQueue::new();
    for c in 0..chapters {
        q2.enqueue_chapter(c, (0..pages).map(|p| job(c, p)).collect());
    }
    for _ in 0..10 {
        q2.next_job();
    }
    let t = Instant::now();
    for _ in 0..10_000 {
        std::hint::black_box(q2.progress(chapters / 2));
    }
    println!(
        "progress x10000: {:.2} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
}
