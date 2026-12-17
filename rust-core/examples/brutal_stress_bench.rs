use komikku_rust_core::ambient_synth::synthesize_ambient_pcm16;
use komikku_rust_core::etag_cache::{etag_clear_all, etag_lookup, etag_record_response};
use komikku_rust_core::library_filter::{library_item_matches_filter, LibraryFilterConfig, LibraryFilterItem};
use komikku_rust_core::network_shield::{
    domain_rate_limit_acquire, domain_rate_limit_report, select_best_mirror_chapter,
    MirrorChapterCandidate,
};
use komikku_rust_core::oled_shader::{apply_oled_smart_paper_rgba, upscale_manga_2x_edge_directed};
use komikku_rust_core::p2p_crdt::{crdt_merge_chapter_states, CrdtChapterState};
use komikku_rust_core::pack_storage::{extract_kpack_page, pack_pages_kpack};
use komikku_rust_core::panel_cinema::detect_panels_luma;
use komikku_rust_core::phash_mesh::{phash_mesh_search, PhashMeshEntry};
use komikku_rust_core::search::score_title_similarities;
use komikku_rust_core::startup_turbo::{
    build_cover_atlas_rgb565, decode_library_snapshot, encode_library_snapshot, LibrarySnapshotItem,
};
use std::hint::black_box;
use std::thread;
use std::time::Instant;

fn run_brutal_edge_and_concurrency_stress() {
    // 1. Edge cases: empty, zero-size, corrupted, extreme inputs (must never panic!)
    assert!(decode_library_snapshot(&[]).is_none());
    assert!(decode_library_snapshot(&[0xFF; 32]).is_none());
    assert!(extract_kpack_page(&[], 0).is_none());
    assert!(extract_kpack_page(b"KPK1\xFF\xFF\xFF\xFF\x00\x00\x00\x00", 0).is_none());
    assert!(detect_panels_luma(&[], 0, 0, true).panels.is_empty());
    assert!(detect_panels_luma(&[0; 10], 100, 100, false).panels.is_empty());
    assert!(apply_oled_smart_paper_rgba(&[], 0, 0, 240).is_empty());
    assert!(upscale_manga_2x_edge_directed(&[], 0, 0).is_empty());
    assert!(phash_mesh_search(0, &[], 3, 5).is_empty());
    assert!(select_best_mirror_chapter(1.0, "", "", &[]).is_none());
    assert!(build_cover_atlas_rgb565(&[], 0, 0, 0).rgb565_bytes.is_empty());
    let _ = synthesize_ambient_pcm16(99, 1, 1, 99.0);

    // 2. 8-thread brutal concurrency stress (200 iterations x 8 threads = 1,600 concurrent ops)
    let mut handles = Vec::new();
    for tid in 0..8u64 {
        handles.push(thread::spawn(move || {
            for iter in 0..200u64 {
                let host = format!("host-{}.example.com", (tid + iter) % 16);
                let _ = domain_rate_limit_acquire(&host, 1000 + iter * 50);
                let status = if iter % 17 == 0 { 429 } else { 200 };
                let _ = domain_rate_limit_report(&host, status, iter % 23 == 0, None, 1020 + iter * 50);
                let url = format!("https://{host}/manga/{iter}");
                let _ = etag_record_response(&url, "\"e1\"", "Wed", b"body");
                let _ = etag_lookup(&url);
            }
        }));
    }
    for h in handles {
        h.join().expect("thread must not panic");
    }
    let _ = etag_clear_all();
    println!("[STRESS] Edge cases + 1,600 concurrent multithread ops: PASS (0 panics)");
}

fn main() {
    run_brutal_edge_and_concurrency_stress();

    // 1. pHash Mesh Search (10,000 indexed pages x 200 queries)
    let mesh: Vec<PhashMeshEntry> = (0..10_000u64)
        .map(|i| PhashMeshEntry {
            id: i as i64,
            phash: i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        })
        .collect();
    let q = mesh[5000].phash ^ 0b101;
    let t = Instant::now();
    for _ in 0..200 {
        let hits = phash_mesh_search(black_box(q), black_box(&mesh), 3, 5);
        debug_assert_eq!(hits[0].id, 5000);
    }
    let phash_mesh_us = t.elapsed().as_secs_f64() * 1e6 / 200.0;

    // 2. OLED Smart Paper (512x768 with interior panel x 100 runs)
    let (ow, oh) = (512usize, 768usize);
    let mut rgba = vec![255u8; ow * oh * 4];
    for y in 40..720 {
        for x in 40..470 {
            if x == 40 || x == 469 || y == 40 || y == 719 {
                let p = (y * ow + x) * 4;
                rgba[p] = 15;
                rgba[p + 1] = 15;
                rgba[p + 2] = 15;
            }
        }
    }
    let t = Instant::now();
    for _ in 0..100 {
        black_box(apply_oled_smart_paper_rgba(black_box(&rgba), ow as u32, oh as u32, 240));
    }
    let oled_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;

    // 3. 2x Edge-Directed Upscaler (512x768 x 50 runs)
    let t = Instant::now();
    for _ in 0..50 {
        black_box(upscale_manga_2x_edge_directed(black_box(&rgba), ow as u32, oh as u32));
    }
    let upscale_us = t.elapsed().as_secs_f64() * 1e6 / 50.0;

    // 4. Guided Panel Cinema (1200x1800 manga page x 100 runs)
    let (pw, ph) = (1200usize, 1800usize);
    let mut luma = vec![255u8; pw * ph];
    for &(x0, y0, x1, y1) in &[
        (40, 40, 560, 840),
        (640, 40, 1160, 840),
        (40, 920, 560, 1760),
        (640, 920, 1160, 1760),
    ] {
        for y in y0..y1 {
            for x in x0..x1 {
                luma[y * pw + x] = 25;
            }
        }
    }
    let t = Instant::now();
    for _ in 0..100 {
        let plan = detect_panels_luma(black_box(&luma), pw as u32, ph as u32, true);
        debug_assert_eq!(plan.panels.len(), 4);
    }
    let panel_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;

    // 5. Network Shield: AIMD Acquire + Auto-Mirror Match (500 candidates x 500 runs)
    let cands: Vec<MirrorChapterCandidate> = (0..500)
        .map(|i| MirrorChapterCandidate {
            chapter_id: i,
            chapter_number: i as f64,
            name: format!("Chapter {i}: The Great Battle of Arc {i}"),
            scanlator: "ScanGroupAlpha".to_string(),
        })
        .collect();
    let t = Instant::now();
    for i in 0..500u64 {
        black_box(domain_rate_limit_acquire("mangadex.org", 10_000 + i));
        let m = select_best_mirror_chapter(
            250.0,
            "Chapter 250: The Great Battle of Arc 250",
            "ScanGroupAlpha",
            black_box(&cands),
        );
        debug_assert_eq!(m.unwrap().chapter_id, 250);
    }
    let net_us = t.elapsed().as_secs_f64() * 1e6 / 500.0;

    // 6. Cover Texture Atlas RGB565 (20 tiles @ 128x180 x 200 runs)
    let tiles: Vec<Vec<u8>> = (0..20).map(|i| vec![(i * 11) as u8; 128 * 180 * 4]).collect();
    let t = Instant::now();
    for _ in 0..200 {
        black_box(build_cover_atlas_rgb565(black_box(&tiles), 128, 180, 5));
    }
    let atlas_us = t.elapsed().as_secs_f64() * 1e6 / 200.0;

    // 7. Kpack pack (40 pages x 64KB, 25% duplicates x 100 runs)
    let pages: Vec<Vec<u8>> = (0..40).map(|i| vec![(i % 30) as u8; 64 * 1024]).collect();
    let t = Instant::now();
    for _ in 0..100 {
        black_box(pack_pages_kpack(black_box(&pages)));
    }
    let kpack_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;

    // 8. Library Snapshot decode (200 items + BLAKE3 x 1000 runs)
    let snap_items: Vec<LibrarySnapshotItem> = (0..200)
        .map(|i| LibrarySnapshotItem {
            manga_id: i,
            category_id: i % 5,
            unread_count: (i % 12) as i32,
            dominant_color: 0x112233,
            title: format!("Manga Title #{i}"),
            cover_url: format!("https://cdn.example.com/covers/{i}.webp"),
        })
        .collect();
    let snap_bytes = encode_library_snapshot(&snap_items);
    let t = Instant::now();
    for _ in 0..1000 {
        black_box(decode_library_snapshot(black_box(&snap_bytes)));
    }
    let snap_us = t.elapsed().as_secs_f64() * 1e6 / 1000.0;

    // 9. P2P CRDT Merge (2,000 chapters local + 2,000 remote x 100 runs)
    let local_crdt: Vec<CrdtChapterState> = (0..2000)
        .map(|i| CrdtChapterState {
            chapter_key: format!("m:{}:c:{}", i / 50, i),
            read: i % 2 == 0,
            bookmark: false,
            last_page_read: (i % 20) as i32,
            updated_at_ms: 1000 + i,
        })
        .collect();
    let remote_crdt: Vec<CrdtChapterState> = (0..2000)
        .map(|i| CrdtChapterState {
            chapter_key: format!("m:{}:c:{}", i / 50, i),
            read: i % 3 == 0,
            bookmark: i % 7 == 0,
            last_page_read: ((i + 5) % 20) as i32,
            updated_at_ms: 1000 + (i ^ 1),
        })
        .collect();
    let t = Instant::now();
    for _ in 0..100 {
        black_box(crdt_merge_chapter_states(black_box(&local_crdt), black_box(&remote_crdt)));
    }
    let crdt_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;

    // 10. Ambient Synth (22050Hz, 3000ms x 100 runs)
    let t = Instant::now();
    for _ in 0..100 {
        black_box(synthesize_ambient_pcm16(0, 22050, 3000, 0.35));
    }
    let synth_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;

    // 11. Existing core hot paths: Library Filter (2000 items) & Search Similarity (1000 pairs)
    let lib_items: Vec<LibraryFilterItem> = (0..2000)
        .map(|i| LibraryFilterItem {
            id: i,
            title: String::new(),
            author: None,
            artist: None,
            description: None,
            genre: Vec::new(),
            source_id: i % 10,
            source_name: None,
            status: 1,
            categories: vec![i % 4],
            tracker_ids: vec![1],
            track_statuses: Vec::new(),
            track_labels: Vec::new(),
            search_tags: Vec::new(),
            search_titles: Vec::new(),
            downloaded: i % 2 == 0,
            unread_count: i % 5,
            has_started: true,
            has_bookmarks: i % 3 == 0,
            fetch_interval: 0,
            lewd: false,
            last_read: 0,
            last_update: 0,
            total_chapters: 50,
            latest_upload: 0,
            chapter_fetched_at: 0,
            date_added: 0,
            tracker_score: None,
        })
        .collect();
    let cfg = LibraryFilterConfig {
        filter_downloaded: 1,
        filter_unread: 1,
        filter_started: 0,
        filter_bookmarked: 0,
        filter_completed: 0,
        filter_interval_custom: 0,
        filter_lewd: 0,
        skip_outside_release_period: false,
        included_trackers: Vec::new(),
        excluded_trackers: Vec::new(),
        tracking_logged_in: false,
        filter_categories: true,
        included_categories: vec![1],
        excluded_categories: Vec::new(),
    };
    let t = Instant::now();
    for _ in 0..500 {
        for it in &lib_items { black_box(library_item_matches_filter(black_box(it), black_box(&cfg))); }
    }
    let lib_filter_us = t.elapsed().as_secs_f64() * 1e6 / 500.0;

    let t = Instant::now();
    for _ in 0..1000 {
        black_box(score_title_similarities("One Piece: Egghead Arc".to_string(), vec!["One Piece Egghead".to_string()]));
    }
    let search_us = t.elapsed().as_secs_f64() * 1e6 / 1000.0;

    println!("=== BRUTAL BENCHMARK RESULTS (per call) ===");
    println!(" 1. phash_mesh_search (10k):      {phash_mesh_us:9.2} us");
    println!(" 2. oled_smart_paper (512x768):   {oled_us:9.2} us");
    println!(" 3. upscale_manga_2x (512x768):   {upscale_us:9.2} us");
    println!(" 4. panel_cinema (1200x1800):     {panel_us:9.2} us");
    println!(" 5. net_aimd + mirror (500 ch):   {net_us:9.2} us");
    println!(" 6. cover_atlas_rgb565 (20x):     {atlas_us:9.2} us");
    println!(" 7. kpack_pack (40x64KB):         {kpack_us:9.2} us");
    println!(" 8. snapshot_decode (200 items):  {snap_us:9.2} us");
    println!(" 9. p2p_crdt_merge (2k+2k):       {crdt_us:9.2} us");
    println!("10. ambient_synth (3s 22kHz):     {synth_us:9.2} us");
    println!("11. library_filter (2000 items):  {lib_filter_us:9.2} us");
    println!("12. search_similarity (1 pair):   {search_us:9.2} us");
}
