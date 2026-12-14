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
    let queue = serde_json::to_string(&ids).unwrap();
    measure!(
        "plan_json",
        100,
        plan_enqueue_json(black_box(&json)).unwrap()
    );
    measure!(
        "front_json",
        1000,
        move_to_front_json(black_box(&queue), ids[500]).unwrap()
    );
    let merged = merge_chapters(&a, &b);
    measure!("resolve", 50, resolve_merge(black_box(&merged), &a, &b));
    measure!("differ", 50, chapters_differ(black_box(&a), &b));
    measure!(
        "differ_json",
        50,
        chapters_differ_json(black_box(&x), &y).unwrap()
    );
    measure!(
        "merge_json",
        50,
        merge_chapters_json(black_box(&x), &y).unwrap()
    );
    let add = AnilistAddVars {
        manga_id: 42,
        progress: 3,
        status: "CURRENT".into(),
        private: false,
    };
    let update = AnilistUpdateVars {
        list_id: 42,
        progress: 3,
        status: "COMPLETED".into(),
        score: 80,
        private: false,
        started_at: FuzzyDate::new(2025, 1, 1),
        completed_at: FuzzyDate::new(2025, 2, 1),
    };
    let mal = MalUpdateFields {
        status: "reading".into(),
        is_rereading: false,
        score: 8.0,
        last_chapter_read: 3.5,
        start_date: Some("2025-01-01".into()),
        finish_date: None,
    };
    let fields = serde_json::to_string(&mal).unwrap();
    measure!(
        "add",
        10000,
        anilist_add_vars_json(black_box(&add)).unwrap()
    );
    measure!(
        "update",
        10000,
        anilist_update_vars_json(black_box(&update)).unwrap()
    );
    measure!("mal", 10000, mal_update_form_pairs(black_box(&mal)));
    measure!(
        "mal_json",
        10000,
        mal_update_form_pairs_json(black_box(&fields)).unwrap()
    );
    measure!(
        "status",
        100000,
        anilist_status_to_api(black_box(1)).unwrap()
    );
    measure!(
        "mal_status",
        100000,
        mal_status_to_api(black_box(1)).unwrap()
    );
    measure!(
        "mal_parse",
        100000,
        mal_status_from_api(black_box(Some("reading")))
    );
    let scale = "POINT_10";
    measure!(
        "score",
        10000,
        anilist_score_to_api_json(black_box(80.0), scale).unwrap()
    );
    measure!(
        "display",
        10000,
        anilist_display_score_json(black_box(80.0), scale).unwrap()
    );
    measure!(
        "index",
        10000,
        anilist_index_to_score(black_box(8), scale).unwrap()
    );
    measure!(
        "index_json",
        10000,
        anilist_index_to_score_json(black_box(8), scale).unwrap()
    );
    measure!("list", 10000, anilist_score_list(black_box(scale)).unwrap());
    measure!(
        "list_json",
        10000,
        anilist_score_list_json(black_box(scale)).unwrap()
    );
    let q = "query ($id: Int) { Media(id: $id) { id } }";
    let v = r#"{"id":42}"#;
    measure!("payload", 10000, anilist_payload(black_box(q), v).unwrap());
    measure!(
        "anilist_body",
        10000,
        anilist_body(black_box(q.to_owned()), v.to_owned()).unwrap()
    );
}
