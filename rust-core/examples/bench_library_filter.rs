// KMK -->
//! Host bench: library filter/search/sort/group batch vs per-item loop
//! (the Kotlin-equivalent predicate applied item by item in Rust; JVM
//! numbers need kotlinc, unavailable on this VM — see report).
use komikku_rust_core::library_filter::*;
use std::time::Instant;

fn items(n: i64) -> Vec<LibraryFilterItem> {
    (0..n)
        .map(|i| LibraryFilterItem {
            id: i,
            title: format!("Manga Title Number {i}"),
            author: Some(format!("Author {}", i % 97)),
            artist: None,
            description: Some("A long description of the story and its heroes".into()),
            genre: vec!["Action".into(), "Drama".into()],
            source_id: i % 23,
            source_name: Some("Source".into()),
            status: i % 6,
            categories: vec![i % 9, 0],
            tracker_ids: vec![i % 5],
            track_statuses: vec![(i % 7) as i32],
            track_labels: vec![],
            search_tags: vec![],
            search_titles: vec![],
            downloaded: i % 3 == 0,
            unread_count: i % 40,
            has_started: i % 2 == 0,
            has_bookmarks: i % 11 == 0,
            fetch_interval: 7,
            lewd: false,
            last_read: i * 1000,
            last_update: i * 2000,
            total_chapters: i % 300,
            latest_upload: i * 3000,
            chapter_fetched_at: i * 500,
            date_added: i * 100,
            tracker_score: Some((i % 10) as f64),
        })
        .collect()
}

fn median_ms(mut f: impl FnMut()) -> f64 {
    let mut times = Vec::new();
    for _ in 0..9 {
        let t = Instant::now();
        f();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    times[4]
}

fn main() {
    let cfg = LibraryFilterConfig {
        filter_downloaded: TRI_ENABLED_IS,
        filter_unread: TRI_ENABLED_IS,
        filter_started: TRI_DISABLED,
        filter_bookmarked: TRI_DISABLED,
        filter_completed: TRI_DISABLED,
        filter_interval_custom: TRI_DISABLED,
        filter_lewd: TRI_ENABLED_NOT,
        skip_outside_release_period: false,
        included_trackers: vec![1, 2],
        excluded_trackers: vec![],
        tracking_logged_in: true,
        filter_categories: true,
        included_categories: vec![],
        excluded_categories: vec![8],
    };
    let comps = vec![LibraryQueryComponent {
        excluded: false,
        is_namespace: false,
        text: "title number 42".into(),
        namespace: String::new(),
        tag: None,
    }];
    for n in [100i64, 1000, 5000] {
        let data = items(n);
        let batch = median_ms(|| {
            std::hint::black_box(library_filter_batch(data.clone(), cfg.clone()));
        });
        let per_item = median_ms(|| {
            let kept: Vec<i64> = data
                .iter()
                .filter(|i| library_item_matches_filter(i, &cfg))
                .map(|i| i.id)
                .collect();
            std::hint::black_box(kept);
        });
        let search = median_ms(|| {
            std::hint::black_box(library_search_batch(
                data.clone(),
                comps.clone(),
                true,
                false,
            ));
        });
        let sort = median_ms(|| {
            std::hint::black_box(library_sort_batch(
                data.clone(),
                SORT_ALPHABETICAL,
                true,
                vec![],
            ));
        });
        let group = median_ms(|| {
            std::hint::black_box(library_group_batch(data.clone(), GROUP_BY_DEFAULT));
        });
        println!(
            "n={n} filter_batch={batch:.3}ms filter_per_item={per_item:.3}ms search_batch={search:.3}ms sort_batch={sort:.3}ms group_batch={group:.3}ms"
        );
    }
}
// KMK <--
