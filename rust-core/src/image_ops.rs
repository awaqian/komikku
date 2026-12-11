use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GenericImageView, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

/// Guard against decompression bombs on corrupt or adversarial image headers (64 MP cap).
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
const MAX_IMAGE_SIDE: u32 = 16_384;

const FLAG_BRIGHT: u8 = 1 << 0;
const FLAG_BRIDGED: u8 = 1 << 1;
const FLAG_VISITED: u8 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl NormalizedRect {
    pub fn width(&self) -> f32 {
        if !self.left.is_finite() || !self.right.is_finite() {
            return 0.0;
        }
        (self.right - self.left).max(0.0)
    }

    pub fn height(&self) -> f32 {
        if !self.top.is_finite() || !self.bottom.is_finite() {
            return 0.0;
        }
        (self.bottom - self.top).max(0.0)
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    pub fn clamped(self) -> Self {
        let left = sanitize_unit(self.left, 0.0);
        let top = sanitize_unit(self.top, 0.0);
        let right = sanitize_unit(self.right, left).clamp(left, 1.0);
        let bottom = sanitize_unit(self.bottom, top).clamp(top, 1.0);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

fn sanitize_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback.clamp(0.0, 1.0)
    }
}

fn configure_reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Failed to guess image format: {e}"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader)
}

pub fn probe_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.is_empty() {
        return Err("Empty image payload".to_string());
    }
    let reader = configure_reader(bytes)?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| format!("Failed to probe image dimensions: {e}"))?;
    validate_dimensions(w, h)?;
    Ok((w, h))
}

fn validate_dimensions(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("Invalid zero-dimension image".to_string());
    }
    if w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE || (w as u64) * (h as u64) > MAX_IMAGE_PIXELS {
        return Err(format!("Image dimensions {w}x{h} exceed safety limits"));
    }
    Ok(())
}

/// Decodes an image and downscales it only if it exceeds `max_width` or `max_height`,
/// encoding the result as JPEG (fast upload/OCR transfer) or returning original bytes if small enough.
pub fn decode_and_resize(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
    jpeg_quality: u8,
) -> Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("Empty image payload".to_string());
    }

    let (probed_w, probed_h) = probe_dimensions(bytes)?;
    let reader = configure_reader(bytes)?;
    let format = reader.format();

    let max_w = max_width.max(1);
    let max_h = max_height.max(1);
    if probed_w <= max_w
        && probed_h <= max_h
        && matches!(
            format,
            Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
        )
    {
        return Ok(bytes.to_vec());
    }

    let img = reader
        .decode()
        .map_err(|e| format!("Failed to decode image: {e}"))?;

    let (w, h) = img.dimensions();
    validate_dimensions(w, h)?;

    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    let target_w = ((w as f32 * scale).round() as u32).max(1);
    let target_h = ((h as f32 * scale).round() as u32).max(1);

    let resized = if target_w < w || target_h < h {
        img.resize_exact(target_w, target_h, FilterType::Triangle)
    } else {
        img
    };

    let rgb = resized.to_rgb8();
    let mut out = Vec::with_capacity((target_w * target_h / 4).max(4096) as usize);
    let quality = jpeg_quality.clamp(40, 98);
    let mut encoder = JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .encode_image(&rgb)
        .map_err(|e| format!("Failed to encode JPEG: {e}"))?;
    Ok(out)
}

/// Fast pure-Rust heuristic speech-bubble candidate detector.
///
/// Strategy:
/// 1. Downscale to a compact analysis grid (max 420px) in luma.
/// 2. Detect bright speech-bubble interior components (`luma >= 208`) via 4-connected BFS
///    over a single bitflag buffer (`bright | bridged | visited`).
/// 3. Verify each candidate has plausible size/aspect ratio AND internal dark ink density
///    (to reject empty page margins and solid white panels).
/// 4. Merge slightly overlapping / tightly stacked fragments and sort in manga reading order.
pub fn detect_bubble_candidates(
    bytes: &[u8],
    max_regions: usize,
    rtl_reading_order: bool,
) -> Result<Vec<NormalizedRect>, String> {
    if bytes.is_empty() || max_regions == 0 {
        return Ok(Vec::new());
    }

    let (probed_w, probed_h) = probe_dimensions(bytes)?;
    let _ = (probed_w, probed_h);

    let img = configure_reader(bytes)?
        .decode()
        .map_err(|e| format!("Failed to decode image for bubble detection: {e}"))?;

    let (orig_w, orig_h) = img.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return Ok(Vec::new());
    }

    let max_dim = 420u32;
    let scale = (max_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
    let aw = ((orig_w as f32 * scale).round() as u32).max(16) as usize;
    let ah = ((orig_h as f32 * scale).round() as u32).max(16) as usize;

    let gray = if aw as u32 == orig_w && ah as u32 == orig_h {
        img.to_luma8()
    } else {
        img.resize_exact(aw as u32, ah as u32, FilterType::Triangle)
            .to_luma8()
    };
    let pixels = gray.as_raw();
    let total_len = aw * ah;
    let total_px = total_len as f32;

    // Single bitflag grid avoids 3 separate boolean allocations and improves cache locality.
    let mut flags = vec![0u8; total_len];
    for i in 0..total_len {
        if pixels[i] >= 208 {
            flags[i] = FLAG_BRIGHT | FLAG_BRIDGED;
        }
    }

    // Morphological 3x3 closing pass bridges thin black text strokes inside bubbles
    // while preserving the dark bubble border outside.
    for y in 1..(ah - 1) {
        for x in 1..(aw - 1) {
            let idx = y * aw + x;
            if (flags[idx] & FLAG_BRIGHT) == 0 {
                let left = (flags[idx - 1] & FLAG_BRIGHT) != 0;
                let right = (flags[idx + 1] & FLAG_BRIGHT) != 0;
                let up = (flags[idx - aw] & FLAG_BRIGHT) != 0;
                let down = (flags[idx + aw] & FLAG_BRIGHT) != 0;
                if (left && right) || (up && down) {
                    flags[idx] |= FLAG_BRIDGED;
                }
            }
        }
    }

    let mut queue = Vec::with_capacity(1024);
    let mut candidates = Vec::new();

    for start_y in 0..ah {
        for start_x in 0..aw {
            let start_idx = start_y * aw + start_x;
            if (flags[start_idx] & (FLAG_BRIDGED | FLAG_VISITED)) != FLAG_BRIDGED {
                continue;
            }

            flags[start_idx] |= FLAG_VISITED;
            queue.clear();
            queue.push(start_idx);

            let mut head = 0usize;
            let mut min_x = start_x;
            let mut max_x = start_x;
            let mut min_y = start_y;
            let mut max_y = start_y;
            let mut touches_edge = false;
            let mut count = 0usize;

            while head < queue.len() {
                let idx = queue[head];
                head += 1;
                count += 1;

                let x = idx % aw;
                let y = idx / aw;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);

                if x == 0 || y == 0 || x == aw - 1 || y == ah - 1 {
                    touches_edge = true;
                }

                if x > 0 {
                    let n = idx - 1;
                    if (flags[n] & (FLAG_BRIDGED | FLAG_VISITED)) == FLAG_BRIDGED {
                        flags[n] |= FLAG_VISITED;
                        queue.push(n);
                    }
                }
                if x + 1 < aw {
                    let n = idx + 1;
                    if (flags[n] & (FLAG_BRIDGED | FLAG_VISITED)) == FLAG_BRIDGED {
                        flags[n] |= FLAG_VISITED;
                        queue.push(n);
                    }
                }
                if y > 0 {
                    let n = idx - aw;
                    if (flags[n] & (FLAG_BRIDGED | FLAG_VISITED)) == FLAG_BRIDGED {
                        flags[n] |= FLAG_VISITED;
                        queue.push(n);
                    }
                }
                if y + 1 < ah {
                    let n = idx + aw;
                    if (flags[n] & (FLAG_BRIDGED | FLAG_VISITED)) == FLAG_BRIDGED {
                        flags[n] |= FLAG_VISITED;
                        queue.push(n);
                    }
                }
            }

            let bw = (max_x - min_x + 1) as f32;
            let bh = (max_y - min_y + 1) as f32;
            let bbox_area_norm = (bw * bh) / total_px;
            let fill_ratio = count as f32 / (bw * bh);
            let aspect = bw / bh;

            // Reject tiny specks, giant page backgrounds, and edge-bleeding margins unless compact.
            if bbox_area_norm < 0.004 || bbox_area_norm > 0.35 {
                continue;
            }
            if touches_edge && bbox_area_norm > 0.14 {
                continue;
            }
            if !(0.22..=4.5).contains(&aspect) || fill_ratio < 0.45 {
                continue;
            }

            // Check internal ink density on the original downscaled luma pixels inside the bounding box.
            let pad_x = ((bw * 0.12) as usize).min(4);
            let pad_y = ((bh * 0.12) as usize).min(4);
            let ix0 = (min_x + pad_x).min(max_x);
            let ix1 = max_x.saturating_sub(pad_x).max(ix0);
            let iy0 = (min_y + pad_y).min(max_y);
            let iy1 = max_y.saturating_sub(pad_y).max(iy0);

            let mut inner_total = 0usize;
            let mut inner_dark = 0usize;
            for yy in iy0..=iy1 {
                for xx in ix0..=ix1 {
                    inner_total += 1;
                    if pixels[yy * aw + xx] < 135 {
                        inner_dark += 1;
                    }
                }
            }
            if inner_total == 0 {
                continue;
            }
            let ink_ratio = inner_dark as f32 / inner_total as f32;
            if !(0.015..=0.52).contains(&ink_ratio) {
                continue;
            }

            candidates.push(
                NormalizedRect {
                    left: min_x as f32 / aw as f32,
                    top: min_y as f32 / ah as f32,
                    right: (max_x + 1) as f32 / aw as f32,
                    bottom: (max_y + 1) as f32 / ah as f32,
                }
                .clamped(),
            );
        }
    }

    merge_fragment_rects(&mut candidates);

    // Sort in reading order: top band (quantized into ~15% page rows) then RTL or LTR.
    candidates.sort_by(|a, b| {
        let row_a = (a.top * 6.0).floor() as i32;
        let row_b = (b.top * 6.0).floor() as i32;
        if row_a != row_b {
            row_a.cmp(&row_b)
        } else if rtl_reading_order {
            b.right.total_cmp(&a.right)
        } else {
            a.left.total_cmp(&b.left)
        }
    });

    candidates.truncate(max_regions);
    Ok(candidates)
}

/// Merges overlapping or tightly adjacent speech-bubble fragments split by thick divider strokes.
fn merge_fragment_rects(rects: &mut Vec<NormalizedRect>) {
    let gap_x = 0.012f32;
    let gap_y = 0.012f32;
    let mut changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                let a = rects[i];
                let b = rects[j];
                let x_close = a.left <= b.right + gap_x && b.left <= a.right + gap_x;
                let y_close = a.top <= b.bottom + gap_y && b.top <= a.bottom + gap_y;
                if x_close && y_close {
                    let merged = NormalizedRect {
                        left: a.left.min(b.left),
                        top: a.top.min(b.top),
                        right: a.right.max(b.right),
                        bottom: a.bottom.max(b.bottom),
                    }
                    .clamped();
                    let w = merged.width();
                    let h = merged.height();
                    let aspect = if h > 0.0 { w / h } else { 0.0 };
                    if merged.area() <= 0.38 && (0.20..=4.8).contains(&aspect) {
                        rects[i] = merged;
                        rects.remove(j);
                        changed = true;
                        continue;
                    }
                }
                j += 1;
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Luma, Rgb};

    fn encode_test_png(img: &ImageBuffer<Rgb<u8>, Vec<u8>>) -> Vec<u8> {
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .expect("png encode");
        buf
    }

    fn build_two_bubble_page() -> Vec<u8> {
        let mut img = ImageBuffer::from_pixel(400, 600, Luma([24u8]));

        // Bubble 1 (top-right): x=220..360, y=50..180
        for y in 50..180 {
            for x in 220..360 {
                img.put_pixel(x, y, Luma([245u8]));
            }
        }
        for y in 75..155 {
            for x in [255u32, 260, 290, 295, 325, 330] {
                if (y % 12) < 9 {
                    img.put_pixel(x, y, Luma([15u8]));
                    img.put_pixel(x + 1, y, Luma([15u8]));
                }
            }
        }

        // Bubble 2 (bottom-left): x=40..190, y=340..470
        for y in 340..470 {
            for x in 40..190 {
                img.put_pixel(x, y, Luma([248u8]));
            }
        }
        for y in 365..445 {
            for x in [75u32, 80, 110, 115, 145] {
                if (y % 10) < 7 {
                    img.put_pixel(x, y, Luma([20u8]));
                    img.put_pixel(x + 1, y, Luma([20u8]));
                }
            }
        }

        // Empty white box (no text) should be rejected by ink-density check
        for y in 210..290 {
            for x in 40..140 {
                img.put_pixel(x, y, Luma([250u8]));
            }
        }

        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        png
    }

    #[test]
    fn normalized_rect_clamped_handles_nan_infinity_and_inverted_bounds() {
        let r = NormalizedRect {
            left: f32::NAN,
            top: -0.5,
            right: f32::INFINITY,
            bottom: 0.2,
        }
        .clamped();
        assert_eq!(r.left, 0.0);
        assert_eq!(r.top, 0.0);
        assert_eq!(r.right, 0.0);
        assert_eq!(r.bottom, 0.2);

        let inv = NormalizedRect {
            left: 0.8,
            top: 0.7,
            right: 0.2,
            bottom: 0.1,
        }
        .clamped();
        assert_eq!(inv.left, 0.8);
        assert_eq!(inv.right, 0.8);
        assert_eq!(inv.top, 0.7);
        assert_eq!(inv.bottom, 0.7);
        assert_eq!(inv.area(), 0.0);
    }

    #[test]
    fn probe_and_resize_large_image() {
        let img = ImageBuffer::from_pixel(1200, 1800, Rgb([200u8, 190u8, 180u8]));
        let png = encode_test_png(&img);
        assert_eq!(probe_dimensions(&png).unwrap(), (1200, 1800));

        let resized = decode_and_resize(&png, 600, 900, 85).unwrap();
        let (rw, rh) = probe_dimensions(&resized).unwrap();
        assert_eq!((rw, rh), (600, 900));
    }

    #[test]
    fn decode_and_resize_returns_original_bytes_when_already_within_bounds() {
        let img = ImageBuffer::from_pixel(320, 480, Rgb([120u8, 130u8, 140u8]));
        let png = encode_test_png(&img);
        let out = decode_and_resize(&png, 1280, 1920, 82).unwrap();
        assert_eq!(out, png);
    }

    #[test]
    fn decode_and_resize_transcodes_gif_to_jpeg() {
        let img = ImageBuffer::from_pixel(64, 64, Rgb([90u8, 100u8, 110u8]));
        let mut gif = Vec::new();
        img.write_to(&mut Cursor::new(&mut gif), ImageFormat::Gif)
            .expect("gif encode");

        let out = decode_and_resize(&gif, 1280, 1920, 85).unwrap();
        let guessed = ImageReader::new(Cursor::new(&out))
            .with_guessed_format()
            .unwrap()
            .format();
        assert_eq!(guessed, Some(ImageFormat::Jpeg));
    }

    #[test]
    fn probe_and_decode_reject_empty_and_corrupt_bytes() {
        assert!(probe_dimensions(b"").is_err());
        assert!(probe_dimensions(b"not-an-image").is_err());
        assert!(decode_and_resize(b"", 800, 800, 85).is_err());
        assert!(decode_and_resize(b"corrupt", 800, 800, 85).is_err());
    }

    #[test]
    fn validate_dimensions_blocks_decompression_bombs() {
        assert!(validate_dimensions(0, 100).is_err());
        assert!(validate_dimensions(100, 0).is_err());
        assert!(validate_dimensions(20_000, 10_000).is_err());
        assert!(validate_dimensions(10_000, 10_000).is_err()); // 100 MP > 64 MP
        assert!(validate_dimensions(4000, 6000).is_ok()); // 24 MP ok
    }

    #[test]
    fn detect_bubble_candidates_finds_text_bubbles_and_ignores_blank_margin() {
        let png = build_two_bubble_page();
        let bubbles = detect_bubble_candidates(&png, 16, true).unwrap();
        assert_eq!(bubbles.len(), 2, "expected 2 text bubbles, got {bubbles:?}");
        assert!(bubbles[0].left > 0.45 && bubbles[0].top < 0.2);
        assert!(bubbles[1].left < 0.25 && bubbles[1].top > 0.45);
    }

    #[test]
    fn detect_bubble_candidates_respects_rtl_vs_ltr_on_same_row() {
        let mut img = ImageBuffer::from_pixel(420, 420, Luma([20u8]));
        // Left bubble: x=25..175, y=40..170
        for y in 40..170 {
            for x in 25..175 {
                img.put_pixel(x, y, Luma([245u8]));
            }
        }
        for y in 60..150 {
            for x in [60u32, 85, 110, 135] {
                if y % 10 < 7 {
                    img.put_pixel(x, y, Luma([10u8]));
                    img.put_pixel(x + 1, y, Luma([10u8]));
                }
            }
        }
        // Right bubble on same top row: x=240..390, y=45..175
        for y in 45..175 {
            for x in 240..390 {
                img.put_pixel(x, y, Luma([245u8]));
            }
        }
        for y in 65..155 {
            for x in [270u32, 295, 320, 345] {
                if y % 10 < 7 {
                    img.put_pixel(x, y, Luma([10u8]));
                    img.put_pixel(x + 1, y, Luma([10u8]));
                }
            }
        }

        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();

        let rtl = detect_bubble_candidates(&png, 8, true).unwrap();
        let ltr = detect_bubble_candidates(&png, 8, false).unwrap();
        assert_eq!(rtl.len(), 2);
        assert_eq!(ltr.len(), 2);
        assert!(rtl[0].right > rtl[1].right);
        assert!(ltr[0].left < ltr[1].left);
    }

    #[test]
    fn detect_bubble_candidates_handles_empty_zero_max_and_uniform_pages() {
        let png = build_two_bubble_page();
        assert!(detect_bubble_candidates(b"", 8, true).unwrap().is_empty());
        assert!(detect_bubble_candidates(&png, 0, true).unwrap().is_empty());
        assert_eq!(detect_bubble_candidates(&png, 1, true).unwrap().len(), 1);

        let solid_white = encode_test_png(&ImageBuffer::from_pixel(300, 400, Rgb([255u8, 255u8, 255u8])));
        assert!(detect_bubble_candidates(&solid_white, 8, true).unwrap().is_empty());
    }

    #[test]
    fn merge_fragment_rects_combines_adjacent_fragments() {
        let mut rects = vec![
            NormalizedRect {
                left: 0.2,
                top: 0.2,
                right: 0.4,
                bottom: 0.28,
            },
            NormalizedRect {
                left: 0.21,
                top: 0.285,
                right: 0.39,
                bottom: 0.36,
            },
        ];
        merge_fragment_rects(&mut rects);
        assert_eq!(rects.len(), 1);
        assert!((rects[0].top - 0.2).abs() < 1e-4);
        assert!((rects[0].bottom - 0.36).abs() < 1e-4);
    }
}
