//! Host-only measurements. Does not include Kotlin or crossing the ABI.
use komikku_rust_core::{download_plan::*, sync_diff::*, tracker_payload::*};
use komikku_sync::{anilist_body, chapter_patch, download_ids};
use std::{hint::black_box, time::Instant};

fn main() {
    macro_rules! measure {
        ($label:literal, $n:literal, $op:expr) => {{
            black_box($op);
            let mut samples = [0; 7];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..$n {
                    black_box($op);
                }
                *sample = start.elapsed().as_nanos() / $n;
            }
            samples.sort_unstable();
            println!("{} {} ns/op", $label, samples[3]);
        }};
    }
    let batch = EnqueueInput {
        candidates: (0..1000)
            .map(|i| QueueCandidate::new(i, i % 17, i % 5 == 0))
            .collect(),
        queued: (0..200).map(|i| QueuedEntry::new(i, 1, false)).collect(),
        new_source_id: 1,
        new_source_unmetered: false,
        warn_queued_threshold: 30,
        warn_per_source_threshold: 15,
    };
    let json = serde_json::to_string(&batch).unwrap();
    let ids = download_ids(json.clone()).unwrap();
    assert_eq!(ids.len(), 640);
    measure!("plan", 100, plan_enqueue(black_box(&batch)));
    measure!(
        "download_ids",
        100,
        download_ids(black_box(json.clone())).unwrap()
    );
    measure!("front", 1000, move_to_front(black_box(&ids), ids[500]));
    let a: Vec<_> = (0..1000)
        .map(|i| ChapterKey::new(i.to_string(), 1, i))
        .collect();
    let mut b = a.clone();
    for row in b.iter_mut().step_by(10) {
        row.version += 1;
    }
    let x = serde_json::to_string(&a).unwrap();
    let y = serde_json::to_string(&b).unwrap();
    let p = diff_chapters(&a, &b);
    assert_eq!(p.updated.len(), 100);
    measure!("diff", 50, diff_chapters(black_box(&a), &b));
    measure!(
        "chapter_patch",
        50,
        chapter_patch(black_box(x.clone()), y.clone()).unwrap()
    );
    measure!("apply", 50, apply_patch(black_box(&a), &p));
    measure!("merge", 50, merge_chapters(black_box(&a), &b));
    let q = "query ($id: Int) { Media(id: $id) { id } }";
    let v = r#"{"id":42}"#;
    measure!("payload", 10000, anilist_payload(black_box(q), v).unwrap());
    measure!(
        "anilist_body",
        10000,
        anilist_body(black_box(q.to_owned()), v.to_owned()).unwrap()
    );
}
