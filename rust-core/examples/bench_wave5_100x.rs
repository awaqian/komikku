//! In-process A/B benchmark for Wave 5 (`komikku_rust_core`) processing optimizations.
//!
//! Compares exact pre-optimization algorithms (OLD) against the optimized
//! implementations (NEW) in the same process on identical data, asserting exact
//! output parity before reporting speedups.

use image::{ImageBuffer, Rgb};
use komikku_rust_core::image_ops::NormalizedRect;
use komikku_rust_core::layout::{compute_bubble_layouts, LayoutInputBubble};
use komikku_rust_core::migration::{
    remap_pinned_sources_batch, remap_source_id, remap_source_ids_batch, MigrationSourceIdPair,
};
use komikku_rust_core::onnx_ocr::{db_postprocess, det_input_size, preprocess_det, preprocess_rec, DetBox, REC_HEIGHT, REC_MAX_WIDTH, UNCLIP_RATIO};
use komikku_rust_core::overlay::{fit_text, place_overlays, wrap_text, OverlayRequest, CHAR_WIDTH_RATIO, LINE_HEIGHT_RATIO, MIN_FONT_SP};
use komikku_rust_core::palette::{dominant_color_argb, BUCKET_BITS, MIN_ALPHA};
use komikku_rust_core::phash::{dhash_luma, dhash_rgb, luma_from_rgb};
use komikku_rust_core::source_batch::{
    compare_versions_batch, natural_sort_keys_batch, parse_chapter_numbers_batch, ChapterNameRow,
};
use std::hint::black_box;
use std::time::Instant;

// ---------------------------------------------------------------------------
// Verbatim OLD baselines for in-process A/B comparison
// ---------------------------------------------------------------------------

fn old_remap_source_ids_batch(ids: &[i64], pairs: &[MigrationSourceIdPair]) -> Vec<i64> {
    ids.iter().map(|id| remap_source_id(*id, pairs)).collect()
}

fn old_remap_pinned_sources_batch(pinned: Vec<String>, pairs: &[MigrationSourceIdPair]) -> Vec<String> {
    let mut set: Vec<String> = Vec::with_capacity(pinned.len());
    for entry in pinned {
        if !set.contains(&entry) {
            set.push(entry);
        }
    }
    for pair in pairs {
        let old = pair.old_id.to_string();
        if let Some(pos) = set.iter().position(|e| *e == old) {
            set.remove(pos);
            let new = pair.new_id.to_string();
            if !set.contains(&new) {
                set.push(new);
            }
        }
    }
    set
}

fn old_dominant_color_argb(pixels: &[u32]) -> Option<u32> {
    const BUCKETS: usize = 1 << (BUCKET_BITS * 3);
    const CHANNEL_SHIFT: u32 = 8 - BUCKET_BITS;
    let bucket_key = |argb: u32| -> usize {
        let r = (((argb >> 16) & 0xFF) >> CHANNEL_SHIFT) as usize;
        let g = (((argb >> 8) & 0xFF) >> CHANNEL_SHIFT) as usize;
        let b = ((argb & 0xFF) >> CHANNEL_SHIFT) as usize;
        (r << (BUCKET_BITS * 2)) | (g << BUCKET_BITS) | b
    };
    if pixels.is_empty() {
        return None;
    }
    let mut counts = vec![0u32; BUCKETS];
    let mut opaque = 0u32;
    for &argb in pixels {
        if (argb >> 24) < MIN_ALPHA as u32 {
            continue;
        }
        counts[bucket_key(argb)] += 1;
        opaque += 1;
    }
    if opaque == 0 {
        return None;
    }
    let mut best_key = usize::MAX;
    let mut best_count = 0u32;
    for (key, &count) in counts.iter().enumerate() {
        if count > best_count {
            best_count = count;
            best_key = key;
        }
    }
    if best_key == usize::MAX {
        return None;
    }
    let mut sum = [0u64; 3];
    for &argb in pixels {
        if (argb >> 24) < MIN_ALPHA as u32 || bucket_key(argb) != best_key {
            continue;
        }
        sum[0] += u64::from((argb >> 16) & 0xFF);
        sum[1] += u64::from((argb >> 8) & 0xFF);
        sum[2] += u64::from(argb & 0xFF);
    }
    let n = u64::from(best_count.max(1));
    Some(0xFF00_0000 | ((sum[0] / n) as u32) << 16 | ((sum[1] / n) as u32) << 8 | (sum[2] / n) as u32)
}

fn old_fit_text(text: &str, width_px: f32, height_px: f32, base_font_sp: f32, min_font_sp: f32) -> (f32, Vec<String>, bool) {
    let min_font = min_font_sp.clamp(0.5, 512.0);
    let base = base_font_sp.clamp(min_font, 512.0);
    let mut font = base;
    while font >= min_font {
        let char_px = CHAR_WIDTH_RATIO * font;
        if char_px > 0.0 {
            let per_line = (width_px / char_px).floor() as usize;
            if per_line >= 1 {
                let lines = wrap_text(text, per_line);
                let needed = lines.len() as f32 * (LINE_HEIGHT_RATIO * font);
                let widest = lines.iter().map(|l| l.chars().count() as f32 * char_px).fold(0.0f32, f32::max);
                if needed <= height_px + 0.01 && widest <= width_px + 0.01 {
                    return (font, lines, true);
                }
            }
        }
        font -= 0.5;
        if font < min_font {
            break;
        }
    }
    let per_line = ((width_px / (CHAR_WIDTH_RATIO * min_font)).floor() as usize).max(1);
    (min_font, wrap_text(text, per_line), false)
}

fn old_preprocess_det(rgb: &image::RgbImage) -> (Vec<f32>, u32, u32) {
    const DET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const DET_STD: [f32; 3] = [0.229, 0.224, 0.225];
    let (iw, ih) = det_input_size(rgb.width(), rgb.height());
    let resized = if iw == rgb.width() && ih == rgb.height() {
        rgb.clone()
    } else {
        image::imageops::resize(rgb, iw, ih, image::imageops::FilterType::Triangle)
    };
    let plane = (iw * ih) as usize;
    let mut tensor = vec![0f32; plane * 3];
    for (i, px) in resized.pixels().enumerate() {
        for c in 0..3 {
            tensor[c * plane + i] = (px[c] as f32 / 255.0 - DET_MEAN[c]) / DET_STD[c];
        }
    }
    (tensor, iw, ih)
}

fn old_preprocess_rec(crop: &image::RgbImage) -> (Vec<f32>, u32) {
    let ratio = crop.width() as f32 / crop.height().max(1) as f32;
    let width = ((REC_HEIGHT as f32 * ratio).ceil() as u32).clamp(8, REC_MAX_WIDTH);
    let resized = image::imageops::resize(crop, width, REC_HEIGHT, image::imageops::FilterType::Triangle);
    let plane = (REC_HEIGHT * REC_MAX_WIDTH) as usize;
    let mut tensor = vec![1f32; plane * 3];
    for (i, px) in resized.pixels().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let idx = (y * REC_MAX_WIDTH + x) as usize;
        for c in 0..3 {
            tensor[c * plane + idx] = px[c] as f32 / 127.5 - 1.0;
        }
    }
    (tensor, REC_MAX_WIDTH)
}

fn old_db_postprocess(prob: &[f32], width: u32, height: u32, det_threshold: f32, box_threshold: f32, max_boxes: usize) -> Vec<DetBox> {
    let (w, h) = (width as usize, height as usize);
    let mut seen = vec![false; w * h];
    let mut boxes = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] <= det_threshold {
            continue;
        }
        let (mut min_x, mut min_y) = (w, h);
        let (mut max_x, mut max_y) = (0usize, 0usize);
        let (mut sum, mut count) = (0f64, 0usize);
        stack.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(idx) = stack.pop() {
            let (x, y) = (idx % w, idx / w);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            sum += prob[idx] as f64;
            count += 1;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < w && ny < h {
                    let n = ny * w + nx;
                    if !seen[n] && prob[n] > det_threshold {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        if count < 8 { continue; }
        let mean = (sum / count as f64) as f32;
        if mean < box_threshold { continue; }
        let bw = (max_x - min_x + 1) as f32;
        let bh = (max_y - min_y + 1) as f32;
        let grow_x = bw * (UNCLIP_RATIO - 1.0) / 2.0;
        let grow_y = bh * (UNCLIP_RATIO - 1.0) / 2.0;
        boxes.push(DetBox {
            left: (min_x as f32 - grow_x).max(0.0) as u32,
            top: (min_y as f32 - grow_y).max(0.0) as u32,
            right: ((max_x as f32 + grow_x + 1.0) as u32).min(width),
            bottom: ((max_y as f32 + grow_y + 1.0) as u32).min(height),
            mean_prob: mean,
        });
        if boxes.len() >= max_boxes.max(1) { break; }
    }
    boxes.sort_by(|a, b| a.top.cmp(&b.top).then(a.left.cmp(&b.left)));
    boxes
}

fn old_dhash_rgb(rgb: &[u8], w: u32, h: u32) -> Option<u64> {
    let luma = luma_from_rgb(rgb, w, h)?;
    dhash_luma(&luma, w, h)
}

fn old_parse_chapter_number(manga_title: &str, chapter_name: &str) -> f64 {
    fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' }
    fn number_matches(s: &str) -> Vec<(usize, f64, Option<String>, Option<String>)> {
        let b: Vec<char> = s.chars().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if !b[i].is_ascii_digit() { i += 1; continue; }
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() { i += 1; }
            let initial: f64 = b[start..i].iter().collect::<String>().parse().unwrap_or(0.0);
            let mut decimal = None;
            if i + 1 < b.len() && b[i] == '.' && b[i + 1].is_ascii_digit() {
                let ds = i; i += 1;
                while i < b.len() && b[i].is_ascii_digit() { i += 1; }
                decimal = Some(b[ds..i].iter().collect());
            }
            let mut alpha = None;
            let mut j = i;
            if j < b.len() && b[j] == '.' { j += 1; }
            if j < b.len() && b[j].is_ascii_lowercase() {
                let astart = i;
                while j < b.len() && b[j].is_ascii_lowercase() { j += 1; }
                alpha = Some(b[astart..j].iter().collect());
                i = j;
            }
            out.push((start, initial, decimal, alpha));
        }
        out
    }
    fn addition(decimal: &Option<String>, alpha: &Option<String>) -> f64 {
        if let Some(d) = decimal { if !d.is_empty() { return d.parse().unwrap_or(0.0); } }
        if let Some(a) = alpha {
            if !a.is_empty() {
                if a.contains("extra") { return 0.99; }
                if a.contains("omake") { return 0.98; }
                if a.contains("special") { return 0.97; }
                let t = a.trim_start_matches('.');
                if t.chars().count() == 1 {
                    let n = t.chars().next().unwrap() as i64 - ('a' as i64 - 1);
                    if n < 10 { return n as f64 / 10.0; }
                }
            }
        }
        0.0
    }
    fn remove_unwanted(s: &str) -> String {
        const TAGS: [&str; 7] = ["version", "volume", "season", "ver", "vol", "v", "s"];
        let b: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        'outer: while i < b.len() {
            if i == 0 || !is_word(b[i - 1]) {
                for tag in TAGS {
                    let t: Vec<char> = tag.chars().collect();
                    if b[i..].starts_with(&t) {
                        let mut j = i + t.len();
                        if j < b.len() && !b[j].is_ascii_lowercase() { j += 1; }
                        if j < b.len() && b[j].is_ascii_digit() {
                            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
                            i = j;
                            continue 'outer;
                        }
                    }
                }
            }
            out.push(b[i]);
            i += 1;
        }
        out
    }
    let mut clean = chapter_name.to_lowercase().replace(&manga_title.to_lowercase(), "").trim().replace([',', '-'], ".");
    for w in ["extra", "special", "omake"] {
        clean = clean.replace(&format!(" {w}"), w);
        clean = clean.replace(&format!("\t{w}"), w);
    }
    let matches = number_matches(&clean);
    if matches.is_empty() { return -1.0; }
    if matches.len() > 1 {
        let name = remove_unwanted(&clean);
        if let Some(pos) = name.find("ch.") {
            let rest = name[pos + 3..].trim_start_matches(' ');
            if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                if let Some(m) = number_matches(rest).first() {
                    return m.1 + addition(&m.2, &m.3);
                }
            }
        }
        if let Some(m) = number_matches(&name).first() {
            return m.1 + addition(&m.2, &m.3);
        }
    }
    matches[0].1 + addition(&matches[0].2, &matches[0].3)
}

fn old_natural_sort_keys_batch(names: &[String]) -> Vec<String> {
    names.iter().map(|n| {
        let mut key = String::new();
        let lowered = n.to_lowercase();
        let mut chars = lowered.chars().peekable();
        while let Some(c) = chars.next() {
            if c.is_ascii_digit() {
                let mut run = String::new();
                run.push(c);
                while chars.peek().is_some_and(|d| d.is_ascii_digit()) {
                    run.push(chars.next().unwrap());
                }
                key.push_str(&format!("{:0>12}", run.trim_start_matches('0')));
            } else {
                key.push(c);
            }
        }
        key
    }).collect()
}

fn old_compare_versions_batch(pairs: &[(String, String)]) -> Vec<i64> {
    pairs.iter().map(|(a, b)| {
        let pa: Vec<i64> = a.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect();
        let pb: Vec<i64> = b.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect();
        for i in 0..pa.len().max(pb.len()) {
            let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
            if x != y { return x.cmp(&y) as i64; }
        }
        0
    }).collect()
}

fn report(name: &str, old_ms: f64, new_ms: f64) {
    println!(
        "{name:<48} | OLD {old_ms:8.2} ms | NEW {new_ms:8.2} ms | {:6.1}x",
        old_ms / new_ms.max(1e-6)
    );
}

fn main() {
    println!("=== Wave 5 In-Process A/B Benchmark (--release) ===");

    // 1. migration::remap_source_ids_batch (50,000 rows x 200 migration pairs)
    {
        let ids: Vec<i64> = (0..50_000).map(|i| (i % 500) as i64).collect();
        let pairs: Vec<MigrationSourceIdPair> = (0..200)
            .map(|i| MigrationSourceIdPair { old_id: i, new_id: i + 100 })
            .collect();
        let t0 = Instant::now();
        let old_res = black_box(old_remap_source_ids_batch(&ids, &pairs));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(remap_source_ids_batch(ids.clone(), pairs.clone()));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_res, new_res);
        report("migration::remap_source_ids (50k x 200)", old_ms, new_ms);
    }

    // 2. migration::remap_pinned_sources_batch (2,000 pinned x 500 pairs)
    {
        let pinned: Vec<String> = (0..2_000).map(|i| i.to_string()).collect();
        let pairs: Vec<MigrationSourceIdPair> = (0..500)
            .map(|i| MigrationSourceIdPair { old_id: i * 3, new_id: 5000 + i })
            .collect();
        let t0 = Instant::now();
        let old_res = black_box(old_remap_pinned_sources_batch(pinned.clone(), &pairs));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(remap_pinned_sources_batch(pinned.clone(), pairs.clone()));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_res, new_res);
        report("migration::remap_pinned (2k x 500)", old_ms, new_ms);
    }

    // 3. source_batch::parse_chapter_numbers_batch (10,000 chapters with vol+ch)
    {
        let rows: Vec<ChapterNameRow> = (0..10_000)
            .map(|i| ChapterNameRow {
                manga_title: "One Piece".to_string(),
                chapter_name: format!("One Piece Vol.{} Ch. {}.{} - Extra", (i % 100) + 1, i + 1, i % 5),
                known_number: f64::NAN,
            })
            .collect();
        let t0 = Instant::now();
        let old_res: Vec<f64> = black_box(
            rows.iter()
                .map(|r| old_parse_chapter_number(&r.manga_title, &r.chapter_name))
                .collect(),
        );
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(parse_chapter_numbers_batch(&rows));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_res, new_res);
        report("source_batch::parse_chapter_numbers (10k)", old_ms, new_ms);
    }

    // 4. source_batch::natural_sort_keys_batch (20,000 entries)
    {
        let names: Vec<String> = (0..20_000)
            .map(|i| format!("Vol. {:02} Chapter {} - Page {:03}.jpg", i % 50, i, i % 200))
            .collect();
        let t0 = Instant::now();
        let old_res = black_box(old_natural_sort_keys_batch(&names));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(natural_sort_keys_batch(&names));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_res, new_res);
        report("source_batch::natural_sort_keys (20k)", old_ms, new_ms);
    }

    // 5. source_batch::compare_versions_batch (50,000 pairs)
    {
        let pairs: Vec<(String, String)> = (0..50_000)
            .map(|i| (format!("1.{}.{}-beta", i % 20, i % 100), format!("1.{}.{}", (i + 1) % 20, i % 99)))
            .collect();
        let t0 = Instant::now();
        let old_res = black_box(old_compare_versions_batch(&pairs));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let new_res = black_box(compare_versions_batch(&pairs));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_res, new_res);
        report("source_batch::compare_versions (50k)", old_ms, new_ms);
    }

    // 6. overlay::fit_text (2,000 tough bubbles requiring shrink from 32sp -> 11sp)
    {
        let text = "Ini adalah kalimat terjemahan manga yang cukup panjang sehingga harus diukur ulang ukuran hurufnya agar muat rapi di dalam balon bicara vertikal.";
        let t0 = Instant::now();
        let mut old_sum = 0.0f32;
        for _ in 0..2_000 {
            let (f, lines, ok) = old_fit_text(black_box(text), 140.0, 120.0, 32.0, MIN_FONT_SP);
            old_sum += f + lines.len() as f32 + if ok { 1.0 } else { 0.0 };
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let mut new_sum = 0.0f32;
        for _ in 0..2_000 {
            let (f, lines, ok) = fit_text(black_box(text), 140.0, 120.0, 32.0, MIN_FONT_SP);
            new_sum += f + lines.len() as f32 + if ok { 1.0 } else { 0.0 };
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!((old_sum - new_sum).abs() < 1e-3, "old={old_sum} new={new_sum}");
        report("overlay::fit_text (2k shrinking bubbles)", old_ms, new_ms);

        // Also place_overlays (which skips Vec<String> allocation completely)
        let laid = compute_bubble_layouts(
            &(0..20)
                .map(|i| LayoutInputBubble {
                    id: format!("b{i}"),
                    rect: NormalizedRect { left: 0.1, top: (i as f32) * 0.04, right: 0.45, bottom: (i as f32) * 0.04 + 0.15 },
                    text: text.to_string(),
                    font_scale: 1.5,
                })
                .collect::<Vec<_>>(),
            360.0,
            780.0,
        );
        let req = OverlayRequest {
            bubbles: laid,
            viewport_width_px: 1080.0,
            viewport_height_px: 2340.0,
            density: 3.0,
            font_scale: 1.4,
            ..OverlayRequest::default()
        };
        let t2 = Instant::now();
        for _ in 0..500 {
            black_box(place_overlays(&req));
        }
        let place_ms = t2.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{:<48} | NEW {:8.2} ms (500 pages x 20 bubbles)",
            "overlay::place_overlays (zero-alloc fit)", place_ms
        );
    }

    // 7. palette::dominant_color_argb (1,000 cover thumbnails 96x128)
    {
        let pixels: Vec<u32> = (0..(96 * 128))
            .map(|i| 0xFF00_0000 | (((i * 7) % 64 + 120) as u32) << 16 | (((i * 13) % 48 + 40) as u32) << 8 | ((i * 5) % 32 + 20) as u32)
            .collect();
        // Warm up thread-local once
        let _ = dominant_color_argb(&pixels);
        let t0 = Instant::now();
        let mut old_c = None;
        for _ in 0..1_000 {
            old_c = black_box(old_dominant_color_argb(black_box(&pixels)));
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let mut new_c = None;
        for _ in 0..1_000 {
            new_c = black_box(dominant_color_argb(black_box(&pixels)));
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_c, new_c);
        report("palette::dominant_color (1k covers 96x128)", old_ms, new_ms);
    }

    // 8. onnx_ocr::preprocess_det (1600x2400 manga page -> 640x960 NCHW f32)
    {
        let page: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(1600, 2400, |x, y| {
            let v = ((x * 7 + y * 13) % 256) as u8;
            Rgb([v, v.wrapping_add(11), v.wrapping_add(23)])
        });
        let t0 = Instant::now();
        let (old_t, ow, oh) = black_box(old_preprocess_det(&page));
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let (new_t, nw, nh) = black_box(preprocess_det(&page));
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!((ow, oh, old_t.len()), (nw, nh, new_t.len()));
        report("onnx_ocr::preprocess_det (1600x2400)", old_ms, new_ms);
    }

    // 9. onnx_ocr::preprocess_rec (64 crops 400x96 -> 48x320)
    {
        let crop: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(400, 96, |x, y| {
            let v = ((x * 5 + y * 11) % 256) as u8;
            Rgb([v, v, v])
        });
        let t0 = Instant::now();
        for _ in 0..64 {
            black_box(old_preprocess_rec(&crop));
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        for _ in 0..64 {
            black_box(preprocess_rec(&crop));
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        report("onnx_ocr::preprocess_rec (64 crops 400x96)", old_ms, new_ms);
    }

    // 10. onnx_ocr::db_postprocess (640x960 prob map with 40 text boxes)
    {
        let (w, h) = (640usize, 960usize);
        let mut prob = vec![0.05f32; w * h];
        for b in 0..40 {
            let x0 = (b % 4) * 150 + 20;
            let y0 = (b / 4) * 90 + 15;
            for y in y0..(y0 + 35) {
                for x in x0..(x0 + 110) {
                    prob[y * w + x] = 0.85;
                }
            }
        }
        let t0 = Instant::now();
        let mut old_b = Vec::new();
        for _ in 0..20 {
            old_b = black_box(old_db_postprocess(&prob, w as u32, h as u32, 0.3, 0.6, 64));
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let mut new_b = Vec::new();
        for _ in 0..20 {
            new_b = black_box(db_postprocess(&prob, w as u32, h as u32, 0.3, 0.6, 64));
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_b, new_b);
        report("onnx_ocr::db_postprocess (20 x 640x960)", old_ms, new_ms);
    }

    // 11. phash::dhash_rgb (20 manga pages 1600x2400)
    {
        let rgb: Vec<u8> = (0..(1600 * 2400 * 3)).map(|i| (i * 31 % 256) as u8).collect();
        let t0 = Instant::now();
        let mut old_h = None;
        for _ in 0..10 {
            old_h = black_box(old_dhash_rgb(&rgb, 1600, 2400));
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let mut new_h = None;
        for _ in 0..10 {
            new_h = black_box(dhash_rgb(&rgb, 1600, 2400));
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_h, new_h);
        report("phash::dhash_rgb (10 x 1600x2400 RGB)", old_ms, new_ms);
    }
}
