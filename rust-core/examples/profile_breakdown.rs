//! Stage-level breakdown profiler for rust-core hot paths.
//!
//! Prints per-stage timings so optimisation work is driven by measurement
//! instead of guesses. Run with:
//!     cargo run --release --example profile_breakdown

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GenericImageView, ImageBuffer, ImageFormat, ImageReader, Luma, Rgb};
use std::io::Cursor;
use std::time::{Duration, Instant};

fn time_it<F: FnMut()>(iters: u32, mut f: F) -> Duration {
    // warmup
    f();
    let t = Instant::now();
    for _ in 0..iters {
        f();
    }
    t.elapsed() / iters
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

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
    println!("=== decode_and_resize breakdown (1600x2400 PNG -> 1280x1920 JPEG q82) ===");
    let rgb_img = ImageBuffer::from_pixel(1600u32, 2400u32, Rgb([210u8, 205u8, 195u8]));
    let mut big_png = Vec::new();
    rgb_img
        .write_to(&mut Cursor::new(&mut big_png), ImageFormat::Png)
        .expect("encode big png");
    println!("  png bytes: {}", big_png.len());

    let header = time_it(50, || {
        let r = ImageReader::new(Cursor::new(&big_png[..]))
            .with_guessed_format()
            .expect("guess");
        let d = r.into_dimensions().expect("dims");
        std::hint::black_box(d);
    });
    println!("  header parse (into_dimensions): {:>8.3} ms", ms(header));

    let full = time_it(10, || {
        let img = ImageReader::new(Cursor::new(&big_png[..]))
            .with_guessed_format()
            .expect("guess")
            .decode()
            .expect("decode");
        std::hint::black_box(img);
    });
    println!("  header parse + full decode  : {:>8.3} ms", ms(full));

    let decoded = ImageReader::new(Cursor::new(&big_png[..]))
        .with_guessed_format()
        .expect("guess")
        .decode()
        .expect("decode");
    let resized = time_it(10, || {
        let r = decoded.resize_exact(1280, 1920, FilterType::Triangle);
        std::hint::black_box(r);
    });
    println!("  resize_exact Triangle       : {:>8.3} ms", ms(resized));

    let small = decoded.resize_exact(1280, 1920, FilterType::Triangle);
    let to_rgb = time_it(10, || {
        let r = small.to_rgb8();
        std::hint::black_box(r);
    });
    println!("  to_rgb8() copy              : {:>8.3} ms", ms(to_rgb));

    let rgb = small.to_rgb8();
    let encode = time_it(10, || {
        let mut out = Vec::with_capacity(4 * 1024 * 1024);
        let mut enc = JpegEncoder::new_with_quality(&mut out, 82);
        enc.encode_image(&rgb).expect("jpeg");
        std::hint::black_box(out.len());
    });
    println!("  JPEG encode q82 (2.46 MP)   : {:>8.3} ms", ms(encode));

    // Same buffer through `jpeg-encoder` for a head-to-head comparison.
    let alt = time_it(10, || {
        let mut out = Vec::with_capacity(4 * 1024 * 1024);
        let enc = jpeg_encoder::Encoder::new(&mut out, 82);
        enc.encode(
            rgb.as_raw(),
            rgb.width() as u16,
            rgb.height() as u16,
            jpeg_encoder::ColorType::Rgb,
        )
        .expect("jpeg-encoder");
        std::hint::black_box(out.len());
    });
    println!("  JPEG encode q82 (alt crate) : {:>8.3} ms", ms(alt));

    // Stage costs of the current hand-written pipeline.
    let full_rgb = decoded.to_rgb8();
    let to_rgb_full = time_it(10, || {
        let r = decoded.to_rgb8();
        std::hint::black_box(r);
    });
    println!(
        "  to_rgb8() full 1600x2400    : {:>8.3} ms",
        ms(to_rgb_full)
    );

    let rs = time_it(20, || {
        let r =
            komikku_rust_core::resample::resample_rgb(full_rgb.as_raw(), 1600, 2400, 1280, 1920)
                .expect("resample");
        std::hint::black_box(r);
    });
    println!("  resample_rgb 1600x2400->1280x1920: {:>8.3} ms", ms(rs));

    println!();
    println!("=== detect_bubble_candidates breakdown (900x1350 PNG) ===");
    let manga_png = make_synthetic_manga_png(900, 1350);
    println!("  png bytes: {}", manga_png.len());

    let d_header = time_it(50, || {
        let r = ImageReader::new(Cursor::new(&manga_png[..]))
            .with_guessed_format()
            .expect("guess");
        let d = r.into_dimensions().expect("dims");
        std::hint::black_box(d);
    });
    println!("  header parse                : {:>8.3} ms", ms(d_header));

    let d_decode = time_it(10, || {
        let img = ImageReader::new(Cursor::new(&manga_png[..]))
            .with_guessed_format()
            .expect("guess")
            .decode()
            .expect("decode");
        std::hint::black_box(img);
    });
    println!("  full decode                 : {:>8.3} ms", ms(d_decode));

    let dimg = ImageReader::new(Cursor::new(&manga_png[..]))
        .with_guessed_format()
        .expect("guess")
        .decode()
        .expect("decode");
    println!("  decoded dims                : {:?}", dimg.dimensions());

    let d_resize = time_it(10, || {
        let g = dimg.resize_exact(280, 420, FilterType::Triangle).to_luma8();
        std::hint::black_box(g);
    });
    println!("  resize 280x420 + to_luma8   : {:>8.3} ms", ms(d_resize));

    let d_luma_only = time_it(10, || {
        let g = dimg.to_luma8();
        std::hint::black_box(g);
    });
    println!(
        "  to_luma8 full (no resize)   : {:>8.3} ms",
        ms(d_luma_only)
    );

    let d_luma = dimg.to_luma8();
    let d_new = time_it(20, || {
        let g = komikku_rust_core::resample::resample_luma(d_luma.as_raw(), 900, 1350, 280, 420)
            .expect("resample");
        std::hint::black_box(g);
    });
    println!("  resample_luma 900x1350->280x420: {:>8.3} ms", ms(d_new));

    appended_probe();
}

// --- appended: end-to-end + grayscale branch probe ---

fn appended_probe() {
    let (w, h) = (1600u32, 2400u32);
    let big = make_synthetic_manga_png(w, h);
    let reader = image::ImageReader::new(std::io::Cursor::new(&big[..]))
        .with_guessed_format()
        .unwrap();
    let img = reader.decode().unwrap();
    println!("\n=== branch probe ===");
    println!("  DynamicImage variant: {:?}", img.color());
    let luma = img.to_luma8();
    let rgb = img.to_rgb8();
    let t = time_it(3, || {
        std::hint::black_box(komikku_rust_core::resample_luma(
            luma.as_raw(),
            w,
            h,
            1280,
            1920,
        ));
    });
    println!("  resample_luma 1600x2400->1280x1920: {:>8.3} ms", ms(t));
    let t = time_it(3, || {
        std::hint::black_box(komikku_rust_core::resample_rgb(
            rgb.as_raw(),
            w,
            h,
            1280,
            1920,
        ));
    });
    println!("  resample_rgb  1600x2400->1280x1920: {:>8.3} ms", ms(t));
    let t = time_it(3, || {
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 82)
            .encode(luma.as_raw(), 1280, 1920, jpeg_encoder::ColorType::Luma)
            .unwrap();
        std::hint::black_box(out);
    });
    println!("  jpeg luma 1280x1920 q82            : {:>8.3} ms", ms(t));
    let t = time_it(3, || {
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 82)
            .encode(rgb.as_raw(), 1280, 1920, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        std::hint::black_box(out);
    });
    println!("  jpeg rgb  1280x1920 q82            : {:>8.3} ms", ms(t));
    let t = time_it(5, || {
        std::hint::black_box(komikku_rust_core::decode_and_resize(&big, 1280, 1920, 82).unwrap());
    });
    println!("  decode_and_resize end-to-end       : {:>8.3} ms", ms(t));
    achromatic_page_ab();
}

/// Measures the achromatic-page path against the colour path it replaced.
///
/// A manga page stored as RGB but carrying no colour now encodes single-channel. The
/// comparison below runs both pipelines in one process on the same pixels, so the ratio
/// does not depend on machine load.
/// Interleaved min-of-N A/B.
///
/// This machine runs several agents at once, so a single timing of variant A followed by
/// variant B can invert the true ratio. Alternating the variants and keeping each one's
/// minimum cancels the load: the minimum is the run that got an uncontended core.
fn min_ab<A: FnMut(), B: FnMut()>(rounds: u32, mut a: A, mut b: B) -> (Duration, Duration) {
    let mut best_a = Duration::MAX;
    let mut best_b = Duration::MAX;
    a();
    b();
    for _ in 0..rounds {
        let t = Instant::now();
        a();
        best_a = best_a.min(t.elapsed());
        let t = Instant::now();
        b();
        best_b = best_b.min(t.elapsed());
    }
    (best_a, best_b)
}

fn achromatic_page_ab() {
    let (w, h) = (1600u32, 2400u32);
    let (tw, th) = (1280u32, 1920u32);
    // Decode once: PNG decoding is identical on both sides and would dominate.
    let mut png = Vec::new();
    ImageBuffer::from_fn(w, h, |x, y| {
        let v = ((x * 7 + y * 13) % 256) as u8;
        Rgb([v, v, v])
    })
    .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
    .unwrap();
    let rgb = ImageReader::new(Cursor::new(&png))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
        .to_rgb8();
    let rgb_raw = rgb.as_raw();

    println!("=== achromatic page ({w}x{h} RGB gray -> {tw}x{th} JPEG q82, decode excluded) ===");

    let (detect, _) = min_ab(
        15,
        || {
            std::hint::black_box(achromatic_scan(rgb_raw));
        },
        || {},
    );
    println!(
        "  achromatic detection pass          : {:>8.3} ms",
        ms(detect)
    );

    let (after, before) = min_ab(
        15,
        || {
            let luma = achromatic_scan(rgb_raw).unwrap();
            let resized = komikku_rust_core::resample_luma(&luma, w, h, tw, th).unwrap();
            let mut out = Vec::new();
            jpeg_encoder::Encoder::new(&mut out, 82)
                .encode(
                    &resized,
                    tw as u16,
                    th as u16,
                    jpeg_encoder::ColorType::Luma,
                )
                .unwrap();
            std::hint::black_box(out);
        },
        || {
            let resized = komikku_rust_core::resample_rgb(rgb_raw, w, h, tw, th).unwrap();
            let mut out = Vec::new();
            jpeg_encoder::Encoder::new(&mut out, 82)
                .encode(&resized, tw as u16, th as u16, jpeg_encoder::ColorType::Rgb)
                .unwrap();
            std::hint::black_box(out);
        },
    );
    println!(
        "  before (resample_rgb + jpeg_rgb)   : {:>8.3} ms  ->  after (detect + luma + jpeg_luma): {:>8.3} ms  = {:.2}x",
        ms(before),
        ms(after),
        ms(before) / ms(after)
    );
}

fn achromatic_scan(rgb: &[u8]) -> Option<Vec<u8>> {
    let (px, rest) = rgb.as_chunks::<3>();
    if !rest.is_empty() {
        return None;
    }
    let mut luma = Vec::with_capacity(px.len());
    for p in px {
        if p[0] != p[1] || p[1] != p[2] {
            return None;
        }
        luma.push(p[0]);
    }
    Some(luma)
}
