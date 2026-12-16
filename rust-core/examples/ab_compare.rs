//! Before/after comparison for `decode_and_resize`.
//!
//! `baseline` reproduces the pre-optimisation body exactly: decode -> `to_rgb8` ->
//! `resize_exact(Triangle)` -> `image` JPEG encoder. `current` calls the shipped
//! function. Both are timed on a colour page and on a grayscale page, because the
//! grayscale fast path only applies to the latter.

use image::{ImageBuffer, ImageFormat, Luma, Rgb};
use komikku_rust_core::{decode_and_resize, detect_bubble_candidates};
use std::io::Cursor;
use std::time::{Duration, Instant};

fn png_rgb(w: u32, h: u32) -> Vec<u8> {
    let img = ImageBuffer::from_pixel(w, h, Rgb([210u8, 205u8, 195u8]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("png");
    out
}

fn png_luma(w: u32, h: u32) -> Vec<u8> {
    let img = ImageBuffer::from_pixel(w, h, Luma([210u8]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("png");
    out
}

/// The original implementation, byte for byte.
fn baseline(bytes: &[u8], max_w: u32, max_h: u32, quality: u8) -> Vec<u8> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("reader");
    let img = reader.decode().expect("decode");
    let (w, h) = (img.width(), img.height());
    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let resized = img
        .resize_exact(tw, th, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&resized)
        .expect("encode");
    out
}

fn time_it<F: FnMut()>(iters: u32, mut f: F) -> Duration {
    f();
    f();
    let mut best = Duration::MAX;
    for _ in 0..iters {
        let t = Instant::now();
        f();
        best = best.min(t.elapsed());
    }
    best
}

fn row(label: &str, before: Duration, after: Duration) {
    println!(
        "  {label:<34} {:>8.2} ms -> {:>8.2} ms   {:>5.2}x",
        before.as_secs_f64() * 1000.0,
        after.as_secs_f64() * 1000.0,
        before.as_secs_f64() / after.as_secs_f64()
    );
}

/// The original detector resize: `resize_exact(Triangle)` on the decoded image, then
/// `to_luma8()`. The optimised version converts first and box-resamples.
fn detect_baseline_gray(bytes: &[u8], max_side: u32) -> Vec<u8> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("reader");
    let img = reader.decode().expect("decode");
    let (w, h) = (img.width(), img.height());
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    let aw = ((w as f32 * scale).round() as u32).max(16);
    let ah = ((h as f32 * scale).round() as u32).max(16);
    img.resize_exact(aw, ah, image::imageops::FilterType::Triangle)
        .to_luma8()
        .into_raw()
}

fn main() {
    println!("=== decode_and_resize: 1600x2400 -> 1280x1920 q82 ===");
    let cases = [
        ("colour page (RGB8)", png_rgb(1600, 2400)),
        ("grayscale page (Luma8)", png_luma(1600, 2400)),
    ];
    for (label, png) in &cases {
        let before = time_it(10, || {
            std::hint::black_box(baseline(png, 1280, 1920, 82));
        });
        let after = time_it(10, || {
            std::hint::black_box(decode_and_resize(png, 1280, 1920, 82).expect("current"));
        });
        row(label, before, after);
    }

    println!();
    println!("=== detect_bubble_candidates: 900x1350, max_side 420 ===");
    let page = png_luma(900, 1350);
    let before = time_it(20, || {
        std::hint::black_box(detect_baseline_gray(&page, 420));
    });
    let after = time_it(20, || {
        std::hint::black_box(detect_bubble_candidates(&page, 24, true).expect("detect"));
    });
    row("resize stage only (luma)", before, after);
    println!();
    let before = time_it(20, || {
        std::hint::black_box(detect_bubble_candidates(&page, 24, true).expect("detect"));
    });
    println!(
        "  full detector, current            {:>8.2} ms",
        before.as_secs_f64() * 1000.0
    );
}
