//! Bench for the ONNX OCR pipeline (ML Kit replacement).
//!
//! Without arguments it times the pure-Rust stages (det preprocess, DB
//! post-process, rec preprocess, CTC decode) on a synthetic 800x1200 page —
//! the part that runs regardless of model. With three arguments
//! (`det.onnx rec.onnx dict.txt`) plus an optional page image it also runs
//! real tract inference end to end and prints the recognised blocks, which is
//! the number to compare against ML Kit on device.

use komikku_rust_core::onnx_ocr::*;
use std::time::Instant;

fn bench<T>(name: &str, iters: u32, mut f: impl FnMut() -> T) -> T {
    let start = Instant::now();
    let mut out = f();
    for _ in 1..iters {
        out = f();
    }
    let per = start.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    println!("{name:<28} {per:9.3} ms/iter ({iters} iters)");
    out
}

fn main() {
    // Synthetic page: white with dark text-like bars.
    let mut page = image::RgbImage::from_pixel(800, 1200, image::Rgb([255, 255, 255]));
    for bubble in 0..8 {
        let y0 = 60 + bubble * 140;
        for line in 0..3 {
            for y in y0 + line * 28..y0 + line * 28 + 16 {
                for x in 120..680 {
                    if (x / 12) % 2 == 0 {
                        page.put_pixel(x, y, image::Rgb([20, 20, 20]));
                    }
                }
            }
        }
    }

    let (tensor, iw, ih) = bench("preprocess_det", 20, || preprocess_det(&page));
    println!("det tensor {}x{} ({} floats)", iw, ih, tensor.len());

    // Synthetic probability map with 24 text lines.
    let (mw, mh) = (iw, ih);
    let mut prob = vec![0.05f32; (mw * mh) as usize];
    for line in 0..24 {
        let y0 = 30 + line * (mh / 26);
        for y in y0..(y0 + 14).min(mh) {
            for x in 80..mw - 80 {
                prob[(y * mw + x) as usize] = 0.92;
            }
        }
    }
    let boxes = bench("db_postprocess", 50, || {
        db_postprocess(&prob, mw, mh, DET_THRESHOLD, BOX_THRESHOLD, MAX_BOXES)
    });
    println!("db boxes: {}", boxes.len());

    let crop = image::RgbImage::from_pixel(300, 40, image::Rgb([240, 240, 240]));
    bench("preprocess_rec", 200, || preprocess_rec(&crop));

    let charset = parse_charset(
        &(0..2000)
            .map(|i| format!("字{i}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let classes = charset.len();
    let time = 80usize;
    let mut logits = vec![0.001f32; time * classes];
    for t in 0..time {
        logits[t * classes + (t % 500) + 1] = 0.9;
    }
    let (text, conf) = bench("ctc_decode 80x2002", 200, || {
        ctc_decode(&logits, time, classes, &charset)
    });
    println!("ctc decoded {} chars, conf {conf:.3}", text.chars().count());

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() >= 3 {
        let config = OnnxOcrConfig {
            det_model_path: args[0].clone(),
            rec_model_path: args[1].clone(),
            charset_path: args[2].clone(),
            det_threshold: 0.0,
            box_threshold: 0.0,
            max_boxes: 0,
        };
        let bytes = match args.get(3) {
            Some(path) => std::fs::read(path).expect("read page image"),
            None => {
                let mut png = std::io::Cursor::new(Vec::new());
                page.write_to(&mut png, image::ImageFormat::Png).unwrap();
                png.into_inner()
            }
        };
        let start = Instant::now();
        let first = recognize_page(&bytes, &config);
        // Second run hits the per-process model cache: the warm per-page
        // number to compare against ML Kit on device.
        let warm_start = Instant::now();
        let _ = recognize_page(&bytes, &config);
        println!(
            "recognize_page warm: {:.1} ms",
            warm_start.elapsed().as_secs_f64() * 1000.0
        );
        match first {
            Ok(blocks) => {
                println!(
                    "recognize_page: {} blocks in {:.1} ms, score {}",
                    blocks.len(),
                    start.elapsed().as_secs_f64() * 1000.0,
                    score_texts(blocks.iter().map(|b| b.text.as_str()))
                );
                for b in &blocks {
                    println!(
                        "  [{:.3},{:.3}-{:.3},{:.3}] {:.2} {}",
                        b.rect.left, b.rect.top, b.rect.right, b.rect.bottom, b.confidence, b.text
                    );
                }
            }
            Err(e) => println!("recognize_page failed (ML Kit fallback): {e}"),
        }
    } else {
        println!("no model args: real inference not benched (det.onnx rec.onnx dict.txt [page])");
    }
}
