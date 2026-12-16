use image::{ImageBuffer, ImageFormat, Luma, Rgb};
use komikku_rust_core::{
    compute_bubble_layouts, decode_and_resize, detect_bubble_candidates, hash_page_bytes,
    LayoutInputBubble, NormalizedRect, TranslationJob, TranslationQueue,
};
use std::io::Cursor;
use std::time::Instant;

fn make_synthetic_manga_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = ImageBuffer::from_pixel(width, height, Luma([24u8]));
    let boxes = [
        (width / 2, height / 10, width * 9 / 10, height * 3 / 10),
        (
            width / 10,
            height * 4 / 10,
            width * 45 / 100,
            height * 6 / 10,
        ),
        (
            width * 55 / 100,
            height * 65 / 100,
            width * 9 / 10,
            height * 85 / 100,
        ),
    ];
    for (x0, y0, x1, y1) in boxes {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, Luma([246u8]));
            }
        }
        for y in (y0 + 18)..(y1 - 18) {
            for x in ((x0 + 18)..(x1 - 18)).step_by(14) {
                if y % 12 < 8 {
                    img.put_pixel(x, y, Luma([18u8]));
                    img.put_pixel(x + 1, y, Luma([18u8]));
                }
            }
        }
    }
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("encode png");
    out
}

fn main() {
    // 1. BLAKE3 page hashing benchmark (1.5 MiB payload)
    let page_payload = vec![0x5Au8; 1_500_000];
    let hash_iters = 50;
    let t0 = Instant::now();
    for _ in 0..hash_iters {
        let h = hash_page_bytes(&page_payload);
        std::hint::black_box(h);
    }
    let hash_elapsed = t0.elapsed();
    let hash_mb_per_s =
        (page_payload.len() * hash_iters) as f64 / (1024.0 * 1024.0) / hash_elapsed.as_secs_f64();
    println!(
        "hash_page_bytes (1.5 MiB x {hash_iters}): {:.2} ms total ({:.2} ms/op, {:.1} MiB/s)",
        hash_elapsed.as_secs_f64() * 1000.0,
        hash_elapsed.as_secs_f64() * 1000.0 / hash_iters as f64,
        hash_mb_per_s
    );

    // 2. Decode + resize benchmark (1600x2400 -> 1280x1920 JPEG)
    let rgb_img = ImageBuffer::from_pixel(1600, 2400, Rgb([210u8, 205u8, 195u8]));
    let mut big_png = Vec::new();
    rgb_img
        .write_to(&mut Cursor::new(&mut big_png), ImageFormat::Png)
        .expect("encode big png");
    let resize_iters = 10;
    let t1 = Instant::now();
    for _ in 0..resize_iters {
        let out = decode_and_resize(&big_png, 1280, 1920, 82).expect("resize");
        std::hint::black_box(out);
    }
    let resize_elapsed = t1.elapsed();
    println!(
        "decode_and_resize (1600x2400 PNG -> 1280x1920 JPEG x {resize_iters}): {:.2} ms total ({:.2} ms/op)",
        resize_elapsed.as_secs_f64() * 1000.0,
        resize_elapsed.as_secs_f64() * 1000.0 / resize_iters as f64
    );

    // 3. Bubble candidate detection benchmark (900x1350 manga page)
    let manga_png = make_synthetic_manga_png(900, 1350);
    let detect_iters = 10;
    let t2 = Instant::now();
    let mut last_count = 0usize;
    for _ in 0..detect_iters {
        let rects = detect_bubble_candidates(&manga_png, 24, true).expect("detect");
        last_count = rects.len();
        std::hint::black_box(rects);
    }
    let detect_elapsed = t2.elapsed();
    println!(
        "detect_bubble_candidates (900x1350 x {detect_iters}, found {last_count}): {:.2} ms total ({:.2} ms/op)",
        detect_elapsed.as_secs_f64() * 1000.0,
        detect_elapsed.as_secs_f64() * 1000.0 / detect_iters as f64
    );

    // 4. Bubble layout benchmark (20 bubbles x 200 runs)
    let bubbles: Vec<LayoutInputBubble> = (0..20)
        .map(|i| LayoutInputBubble {
            id: format!("b-{i}"),
            rect: NormalizedRect {
                left: 0.1 + (i % 3) as f32 * 0.25,
                top: 0.05 + (i as f32) * 0.04,
                right: 0.32 + (i % 3) as f32 * 0.25,
                bottom: 0.11 + (i as f32) * 0.04,
            },
            text: "Apa yang sebenarnya terjadi di balik gerbang kota tua malam ini?".into(),
            font_scale: 1.0,
        })
        .collect();
    let layout_iters = 200;
    let t3 = Instant::now();
    for _ in 0..layout_iters {
        let laid = compute_bubble_layouts(&bubbles, 390.0, 844.0);
        std::hint::black_box(laid);
    }
    let layout_elapsed = t3.elapsed();
    println!(
        "compute_bubble_layouts (20 bubbles x {layout_iters}): {:.2} ms total ({:.3} ms/op)",
        layout_elapsed.as_secs_f64() * 1000.0,
        layout_elapsed.as_secs_f64() * 1000.0 / layout_iters as f64
    );

    // 5. Queue throughput benchmark (2000 jobs)
    let q = TranslationQueue::new();
    let t4 = Instant::now();
    for ch in 1..=50i64 {
        let jobs = (0..40)
            .map(|p| TranslationJob {
                job_id: format!("c{ch}-p{p}"),
                chapter_id: ch,
                page_index: p,
                cache_key: format!("k{p}"),
                priority: 100,
            })
            .collect();
        q.enqueue_chapter(ch, jobs);
        q.reprioritize(ch, 12);
    }
    while let Some(job) = q.next_job() {
        q.mark_done(job.chapter_id, &job.job_id, true);
    }
    let queue_elapsed = t4.elapsed();
    println!(
        "TranslationQueue (50 chapters x 40 pages = 2000 jobs): {:.2} ms total",
        queue_elapsed.as_secs_f64() * 1000.0
    );
}
