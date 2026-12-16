use komikku_rust_core::network_shield::{
    domain_rate_limit_acquire, domain_rate_limit_report, select_best_mirror_chapter,
    MirrorChapterCandidate,
};
use komikku_rust_core::oled_shader::{apply_oled_smart_paper_rgba, upscale_manga_2x_edge_directed};
use komikku_rust_core::pack_storage::{extract_kpack_page, pack_pages_kpack};
use komikku_rust_core::panel_cinema::detect_panels_luma;
use komikku_rust_core::phash_mesh::{phash_mesh_search, PhashMeshEntry};
use komikku_rust_core::startup_turbo::{
    build_cover_atlas_rgb565, decode_library_snapshot, encode_library_snapshot, LibrarySnapshotItem,
};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    // 1. Library Snapshot (100 items encode + BLAKE3-verified decode)
    let items: Vec<LibrarySnapshotItem> = (0..100)
        .map(|i| LibrarySnapshotItem {
            manga_id: i,
            category_id: i % 5,
            unread_count: (i % 12) as i32,
            dominant_color: 0x112233,
            title: format!("Manga Title #{i}"),
            cover_url: format!("https://cdn.example.com/covers/{i}.webp"),
        })
        .collect();
    let encoded = encode_library_snapshot(&items);
    let t0 = Instant::now();
    for _ in 0..1000 {
        black_box(decode_library_snapshot(black_box(&encoded)));
    }
    let snap_us = t0.elapsed().as_secs_f64() * 1e6 / 1000.0;

    // 2. Cover Texture Atlas RGB565 (20 tiles @ 128x180)
    let tiles: Vec<Vec<u8>> = (0..20).map(|i| vec![(i * 11) as u8; 128 * 180 * 4]).collect();
    let t1 = Instant::now();
    for _ in 0..50 {
        black_box(build_cover_atlas_rgb565(black_box(&tiles), 128, 180, 5));
    }
    let atlas_ms = t1.elapsed().as_secs_f64() * 1e3 / 50.0;

    // 3. Kpack single-file container (40 pages @ 64KB, 25% duplicates) + O(1) extract
    let pages: Vec<Vec<u8>> = (0..40)
        .map(|i| vec![(i % 30) as u8; 64 * 1024])
        .collect();
    let t2 = Instant::now();
    let packed = pack_pages_kpack(black_box(&pages));
    let kpack_pack_ms = t2.elapsed().as_secs_f64() * 1e3;
    let t2b = Instant::now();
    for i in 0..40u32 {
        black_box(extract_kpack_page(black_box(&packed.pack_bytes), i));
    }
    let kpack_get_us = t2b.elapsed().as_secs_f64() * 1e6 / 40.0;

    // 4. Panel Cinema (800x1200 manga page)
    let mut luma = vec![255u8; 800 * 1200];
    for &(x0, y0, x1, y1) in &[
        (30, 30, 380, 560),
        (420, 30, 770, 560),
        (30, 610, 380, 1160),
        (420, 610, 770, 1160),
    ] {
        for y in y0..y1 {
            for x in x0..x1 {
                luma[y * 800 + x] = 30;
            }
        }
    }
    let t3 = Instant::now();
    for _ in 0..50 {
        black_box(detect_panels_luma(black_box(&luma), 800, 1200, true));
    }
    let panel_ms = t3.elapsed().as_secs_f64() * 1e3 / 50.0;

    // 5. OLED Smart Paper + 2x Edge-Directed Upscaler (512x768)
    let rgba = vec![255u8; 512 * 768 * 4];
    let t4 = Instant::now();
    black_box(apply_oled_smart_paper_rgba(black_box(&rgba), 512, 768, 240));
    let oled_ms = t4.elapsed().as_secs_f64() * 1e3;
    let t5 = Instant::now();
    black_box(upscale_manga_2x_edge_directed(black_box(&rgba), 512, 768));
    let up2x_ms = t5.elapsed().as_secs_f64() * 1e3;

    // 6. pHash Mesh Search (10,000 indexed pages)
    let mesh: Vec<PhashMeshEntry> = (0..10_000u64)
        .map(|i| PhashMeshEntry {
            id: i as i64,
            phash: i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        })
        .collect();
    let q = mesh[5000].phash ^ 0b11;
    let t6 = Instant::now();
    for _ in 0..20 {
        black_box(phash_mesh_search(q, black_box(&mesh), 3, 5));
    }
    let mesh_ms = t6.elapsed().as_secs_f64() * 1e3 / 20.0;

    // 7. Network Shield (AIMD + Auto-Mirror)
    let cands: Vec<MirrorChapterCandidate> = (0..200)
        .map(|i| MirrorChapterCandidate {
            chapter_id: i,
            chapter_number: i as f64,
            name: format!("Chapter {i}: Arc"),
            scanlator: "ScanGroup".to_string(),
        })
        .collect();
    let t7 = Instant::now();
    for _ in 0..1000 {
        black_box(domain_rate_limit_acquire("manga.example.com", 1000));
        black_box(domain_rate_limit_report("manga.example.com", 200, false, None, 1050));
        black_box(select_best_mirror_chapter(142.0, "Chapter 142: Arc", "ScanGroup", &cands));
    }
    let net_us = t7.elapsed().as_secs_f64() * 1e6 / 1000.0;

    println!("=== WAVE 6 HYPER-ENGINE RELEASE BENCHMARKS ===");
    println!("1. Library Snapshot decode (100 items + BLAKE3): {snap_us:.1} us");
    println!("2. Cover Texture Atlas RGB565 (20x 128x180):     {atlas_ms:.2} ms");
    println!("3. Kpack pack (40x64KB, dedup={}KB):             {kpack_pack_ms:.2} ms | O(1) extract: {kpack_get_us:.1} us", packed.deduplicated_bytes / 1024);
    println!("4. Guided Panel Cinema (800x1200 RTL):           {panel_ms:.2} ms");
    println!("5. OLED Smart Paper (512x768) / 2x Upscale:      {oled_ms:.2} ms / {up2x_ms:.2} ms");
    println!("6. pHash Translation Mesh (10,000 pages):        {mesh_ms:.2} ms");
    println!("7. Network Shield AIMD + Mirror Match (200 ch):  {net_us:.1} us");
}
