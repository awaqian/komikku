// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! In-process A/B benchmark for Wave 4 optimizations and new Rust modules.
//!
//! Compares verbatim pre-Wave-4 algorithms against the new Wave 4
//! implementations in the exact same process on the exact same inputs.

use std::hint::black_box;
use std::io::{Cursor, Write};
use std::time::Instant;

use komikku_rust_core::comicinfo::parse_comicinfo_patches_batch;
use komikku_rust_core::epub::parse_epub_bytes;
use komikku_rust_core::library_filter::{
    library_search_batch, library_sort_batch, LibraryFilterItem, LibraryQueryComponent,
    LibrarySearchTag, SORT_ALPHABETICAL,
};
use komikku_rust_core::phash::{duplicate_groups, is_near_duplicate};
use komikku_rust_core::search::{
    rank_search_candidates, score_title_similarities, SearchCandidate,
};
use zip::write::SimpleFileOptions;

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Verbatim pre-Wave-4 O(N^2) duplicate_groups baseline.
fn old_duplicate_groups(hashes: &[u64], max_distance: u32) -> Vec<Vec<usize>> {
    let n = hashes.len();
    if n == 0 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for i in 0..n {
        for j in (i + 1)..n {
            if is_near_duplicate(hashes[i], hashes[j], max_distance) {
                let ri = find(&mut parent, i);
                let rj = find(&mut parent, j);
                if ri != rj {
                    parent[ri.max(rj)] = ri.min(rj);
                }
            }
        }
    }
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let root = find(&mut parent, i);
        buckets[root].push(i);
    }
    let mut groups: Vec<Vec<usize>> = buckets.into_iter().filter(|g| g.len() > 1).collect();
    groups.sort_by_key(|g| g[0]);
    groups
}

/// Verbatim pre-Wave-4 library_search_batch baseline (allocating to_lowercase per field).
fn old_library_search_batch(
    items: &[LibraryFilterItem],
    components: &[LibraryQueryComponent],
    check_genre: bool,
    has_track_services: bool,
) -> Vec<i64> {
    fn old_contains_ci(haystack: &str, needle_lower: &str) -> bool {
        haystack.to_lowercase().contains(needle_lower)
    }
    fn old_opt(v: &Option<String>, q: &str) -> bool {
        v.as_deref().is_some_and(|s| old_contains_ci(s, q))
    }
    items
        .iter()
        .filter(|item| {
            components.iter().all(|c| {
                let query = c.text.to_lowercase();
                let source_id_string = if item.source_id == 0 {
                    None
                } else {
                    Some(item.source_id.to_string())
                };
                let genre_hit =
                    check_genre && item.genre.iter().any(|g| old_contains_ci(g, &query));
                let track_hit = has_track_services
                    && item
                        .track_labels
                        .iter()
                        .any(|l| old_contains_ci(l, &query));
                let tag_hit = item
                    .search_tags
                    .iter()
                    .any(|t| old_contains_ci(&t.name, &query));
                let title_hit = item
                    .search_titles
                    .iter()
                    .any(|t| old_contains_ci(t, &query));
                if !c.excluded {
                    old_contains_ci(&item.title, &query)
                        || old_opt(&item.author, &query)
                        || old_opt(&item.artist, &query)
                        || old_opt(&item.description, &query)
                        || old_opt(&item.source_name, &query)
                        || source_id_string.as_deref() == Some(query.as_str())
                        || track_hit
                        || genre_hit
                        || tag_hit
                        || title_hit
                } else {
                    query.trim().is_empty()
                        || (!old_contains_ci(&item.title, &query)
                            && !old_opt(&item.author, &query)
                            && !old_opt(&item.artist, &query)
                            && !old_opt(&item.description, &query)
                            && !old_opt(&item.source_name, &query)
                            && source_id_string.as_deref() != Some(query.as_str())
                            && !track_hit
                            && !genre_hit
                            && !tag_hit
                            && !title_hit)
                }
            })
        })
        .map(|i| i.id)
        .collect()
}

/// Verbatim pre-Wave-4 alphabetical sort (allocates to_lowercase twice per comparison).
#[allow(clippy::unnecessary_sort_by)] // bench baseline: keep the naive comparator verbatim
fn old_library_sort_alpha(mut items: Vec<LibraryFilterItem>) -> Vec<i64> {
    items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    items.iter().map(|i| i.id).collect()
}

/// Verbatim pre-Wave-4 rank_search_candidates (5-pass normalize + Vec<char> DP per candidate).
fn old_rank_search_candidates(
    query: &str,
    candidates: &[SearchCandidate],
    minimum_score: f64,
) -> Vec<usize> {
    fn old_norm(input: &str) -> String {
        input
            .replace(['’', '‘'], "'")
            .replace(['“', '”'], "\"")
            .replace(['–', '—'], "-")
            .replace('…', "...")
            .trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '_' | ',' | ':'))
            .to_lowercase()
    }
    fn old_lev(left: &str, right: &str) -> f64 {
        let l: Vec<char> = left.chars().collect();
        let r: Vec<char> = right.chars().collect();
        let longest = l.len().max(r.len());
        if longest == 0 {
            return 1.0;
        }
        let mut prev: Vec<usize> = (0..=r.len()).collect();
        let mut curr = vec![0; r.len() + 1];
        for (i, lc) in l.iter().enumerate() {
            curr[0] = i + 1;
            for (j, rc) in r.iter().enumerate() {
                let cost = usize::from(lc != rc);
                curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            }
            std::mem::swap(&mut prev, &mut curr);
        }
        1.0 - prev[r.len()] as f64 / longest as f64
    }
    let nq = old_norm(query);
    candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let s = old_lev(&nq, &old_norm(&c.title));
            (s >= minimum_score).then_some(i)
        })
        .collect()
}

/// Verbatim pre-Wave-4 UTF-16 DP Levenshtein for score_title_similarities.
fn old_score_titles_dp(query: &str, titles: &[String]) -> Vec<f64> {
    let q: Vec<u16> = query.encode_utf16().collect();
    let mut t = Vec::new();
    let mut prev = Vec::new();
    let mut curr = Vec::new();
    let mut out = Vec::with_capacity(titles.len());
    for title in titles {
        t.clear();
        t.extend(title.encode_utf16());
        let longest = q.len().max(t.len());
        if longest == 0 {
            out.push(1.0);
            continue;
        }
        prev.clear();
        prev.extend(0..=t.len());
        curr.clear();
        curr.resize(t.len() + 1, 0);
        for (i, lu) in q.iter().enumerate() {
            curr[0] = i + 1;
            for (j, ru) in t.iter().enumerate() {
                let cost = usize::from(lu != ru);
                curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            }
            std::mem::swap(&mut prev, &mut curr);
        }
        out.push(1.0 - prev[t.len()] as f64 / longest as f64);
    }
    out
}

fn main() {
    println!("=== KOMIKKU RUST-CORE WAVE 4 A/B BENCHMARKS (RELEASE) ===\n");

    // 1. phash::duplicate_groups (10,000 random hashes + planted near-duplicates)
    let mut rng = 0x1234_5678_9ABC_DEF0u64;
    let n_hashes = 10_000usize;
    let mut hashes: Vec<u64> = (0..n_hashes).map(|_| splitmix64(&mut rng)).collect();
    // Plant 100 near-duplicate pairs at distance 2 and 6
    for k in 0..50 {
        hashes[k * 100 + 1] = hashes[k * 100] ^ 0b101;
        hashes[k * 100 + 2] = hashes[k * 100] ^ 0x0101_0010_0001_0011;
    }

    for &dist in &[3u32, 6u32, 10u32] {
        let t0 = Instant::now();
        let old_res = black_box(old_duplicate_groups(&hashes, dist));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(duplicate_groups(&hashes, dist));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;

        assert_eq!(old_res, new_res, "MIH parity mismatch at dist={dist}");
        println!(
            "phash::duplicate_groups (N={n_hashes}, d<={dist:>2}): OLD={old_ms:7.2} ms | NEW={new_ms:7.2} ms | SPEEDUP={:6.1}x (groups={})",
            old_ms / new_ms,
            new_res.len()
        );
    }

    let n_big = 25_000usize;
    let mut big_hashes: Vec<u64> = (0..n_big).map(|_| splitmix64(&mut rng)).collect();
    for k in 0..100 {
        big_hashes[k * 100 + 1] = big_hashes[k * 100] ^ 0b101;
    }
    let t0 = Instant::now();
    let old_big = black_box(old_duplicate_groups(&big_hashes, 3));
    let old_big_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let new_big = black_box(duplicate_groups(&big_hashes, 3));
    let new_big_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(old_big, new_big);
    println!(
        "phash::duplicate_groups (N={n_big}, d<= 3): OLD={old_big_ms:7.2} ms | NEW={new_big_ms:7.2} ms | SPEEDUP={:6.1}x (groups={})",
        old_big_ms / new_big_ms,
        new_big.len()
    );

    // 2. library_search_batch & library_sort_batch (10,000 manga)
    let n_lib = 10_000usize;
    let items: Vec<LibraryFilterItem> = (0..n_lib)
        .map(|i| LibraryFilterItem {
            id: i as i64,
            title: format!("Manga Title Series #{:05} Chronicles of Avalon", (i * 7919) % n_lib),
            author: Some("Eiichiro Author".to_string()),
            artist: Some("Studio Artist".to_string()),
            description: Some("An epic adventure through uncharted lands and ancient dungeons with magic and swords.".to_string()),
            genre: vec!["Action".into(), "Adventure".into(), "Fantasy".into(), "Shonen".into()],
            source_id: (i % 20 + 1) as i64,
            source_name: Some("MangaDex".to_string()),
            status: (i % 6) as i64,
            categories: vec![1],
            tracker_ids: vec![1],
            track_statuses: vec![1],
            track_labels: vec!["MyAnimeList".into(), "AniList".into()],
            search_tags: vec![
                LibrarySearchTag { namespace: Some("genre".into()), name: "fantasy".into() },
                LibrarySearchTag { namespace: Some("theme".into()), name: "isekai".into() },
            ],
            search_titles: vec![format!("Alt Title {i}")],
            downloaded: true,
            unread_count: (i % 50) as i64,
            has_started: true,
            has_bookmarks: false,
            fetch_interval: 0,
            lewd: false,
            last_read: i as i64 * 500,
            last_update: i as i64 * 800,
            total_chapters: 80,
            latest_upload: i as i64 * 900,
            chapter_fetched_at: i as i64 * 700,
            date_added: i as i64 * 1000,
            tracker_score: Some(8.5),
        })
        .collect();

    let comps = vec![
        LibraryQueryComponent {
            excluded: false,
            is_namespace: false,
            namespace: String::new(),
            tag: None,
            text: "Chronicles".into(),
        },
        LibraryQueryComponent {
            excluded: false,
            is_namespace: false,
            namespace: String::new(),
            tag: None,
            text: "Fantasy".into(),
        },
    ];

    let t0 = Instant::now();
    let old_s = black_box(old_library_search_batch(&items, &comps, true, true));
    let old_s_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let items_for_search = items.clone();
    let comps_for_search = comps.clone();
    let t1 = Instant::now();
    let new_s = black_box(library_search_batch(items_for_search, comps_for_search, true, true));
    let new_s_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(old_s, new_s);
    println!(
        "\nlibrary_search_batch    (N={n_lib}):       OLD={old_s_ms:7.2} ms | NEW={new_s_ms:7.2} ms | SPEEDUP={:6.1}x (hits={})",
        old_s_ms / new_s_ms,
        new_s.len()
    );

    let items_old_sort = items.clone();
    let t0 = Instant::now();
    let old_sorted = black_box(old_library_sort_alpha(items_old_sort));
    let old_sort_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let new_sorted = black_box(library_sort_batch(items, SORT_ALPHABETICAL, true, vec![]));
    let new_sort_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(old_sorted, new_sorted);
    println!(
        "library_sort_batch      (N={n_lib}):       OLD={old_sort_ms:7.2} ms | NEW={new_sort_ms:7.2} ms | SPEEDUP={:6.1}x",
        old_sort_ms / new_sort_ms
    );

    // 3. search::rank_search_candidates & score_title_similarities (10,000 titles)
    let n_cand = 10_000usize;
    let candidates: Vec<SearchCandidate> = (0..n_cand)
        .map(|i| SearchCandidate {
            id: i.to_string(),
            title: if i % 200 == 0 {
                format!("Solo Leveling: Arise Vol. {i}")
            } else {
                format!("The Reincarnation of the Archmage in Another World Chapter {i}")
            },
        })
        .collect();
    let titles: Vec<String> = candidates.iter().map(|c| c.title.clone()).collect();

    let t0 = Instant::now();
    let old_r = black_box(old_rank_search_candidates("Solo Leveling", &candidates, 0.55));
    let old_r_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let new_r = black_box(rank_search_candidates("Solo Leveling".into(), candidates, 0.55));
    let new_r_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(old_r.len(), new_r.len());
    println!(
        "\nrank_search_candidates  (N={n_cand}):       OLD={old_r_ms:7.2} ms | NEW={new_r_ms:7.2} ms | SPEEDUP={:6.1}x (hits={})",
        old_r_ms / new_r_ms,
        new_r.len()
    );

    let t0 = Instant::now();
    let old_sc = black_box(old_score_titles_dp("Solo Leveling: Arise", &titles));
    let old_sc_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let new_sc = black_box(score_title_similarities("Solo Leveling: Arise".into(), titles));
    let new_sc_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(old_sc.len(), new_sc.len());
    for (a, b) in old_sc.iter().zip(new_sc.iter()) {
        assert!((a - b).abs() < 1e-12, "Myers parity mismatch: {a} vs {b}");
    }
    println!(
        "score_title_similarities(N={n_cand}):       OLD={old_sc_ms:7.2} ms | NEW={new_sc_ms:7.2} ms | SPEEDUP={:6.1}x",
        old_sc_ms / new_sc_ms
    );

    // 4. New Rust modules throughput: ComicInfo.xml & EPUB
    let sample_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>Chapter 1</Title><Series>One Piece &amp; Friends</Series><Number>1</Number>
  <Summary>Grand Line adventure.</Summary><Writer>Eiichiro Oda</Writer>
  <Penciller>Eiichiro Oda</Penciller><Genre>Action, Adventure</Genre><Tags>Shonen</Tags>
  <ty:PublishingStatusTachiyomi>Ongoing</ty:PublishingStatusTachiyomi>
</ComicInfo>"#;
    let xml_batch: Vec<String> = vec![sample_xml.to_string(); 10_000];
    let t0 = Instant::now();
    let patches = black_box(parse_comicinfo_patches_batch(&xml_batch));
    let xml_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "\ncomicinfo::parse_patches_batch (N=10000):  {xml_ms:7.2} ms ({:.0} docs/sec)",
        patches.len() as f64 / (xml_ms / 1000.0)
    );

    // Build sample EPUB once
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default();
        zw.start_file("META-INF/container.xml", opts).unwrap();
        zw.write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#).unwrap();
        zw.start_file("OEBPS/content.opf", opts).unwrap();
        zw.write_all(br#"<package><metadata><dc:title>Vol 1</dc:title><dc:creator>Author</dc:creator><dc:date>2024-03-15T10:30:00Z</dc:date></metadata><manifest><item id="p1" href="img/1.jpg" media-type="image/jpeg"/></manifest><spine><itemref idref="p1"/></spine></package>"#).unwrap();
        zw.finish().unwrap();
    }
    let epub_bytes = buf.into_inner();
    let t0 = Instant::now();
    for _ in 0..1_000 {
        let _ = black_box(parse_epub_bytes(&epub_bytes).unwrap());
    }
    let epub_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "epub::parse_epub_bytes         (N=1000):   {epub_ms:7.2} ms ({:.0} epubs/sec)",
        1000.0 / (epub_ms / 1000.0)
    );
}
