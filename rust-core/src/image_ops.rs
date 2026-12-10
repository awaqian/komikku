use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GenericImageView, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl NormalizedRect {
    pub fn width(&self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    pub fn clamped(self) -> Self {
        let left = self.left.clamp(0.0, 1.0);
        let top = self.top.clamp(0.0, 1.0);
        let right = self.right.clamp(left, 1.0);
        let bottom = self.bottom.clamp(top, 1.0);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

pub fn probe_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Failed to guess image format: {e}"))?;
    reader
        .into_dimensions()
        .map_err(|e| format!("Failed to probe image dimensions: {e}"))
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
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Failed to identify image format: {e}"))?;
    let format = reader.format();
    let img = reader
        .decode()
        .map_err(|e| format!("Failed to decode image: {e}"))?;

    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err("Invalid zero-dimension image".to_string());
    }

    let max_w = max_width.max(1);
    let max_h = max_height.max(1);
    if w <= max_w && h <= max_h && matches!(format, Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) {
        return Ok(bytes.to_vec());
    }

    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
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
/// 1. Downscale to a compact analysis grid (max 480px) in luma.
/// 2. Detect bright speech-bubble interior components (`luma >= 208`) via 4-connected BFS.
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

    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Failed to guess image format: {e}"))?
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

    let gray = img
        .resize_exact(aw as u32, ah as u32, FilterType::Triangle)
        .to_luma8();
    let pixels = gray.as_raw();
    let total_px = (aw * ah) as f32;

    // Bright mask for bubble paper interior; allow small text islands by dilating bright pixels 1px.
    let mut bright = vec![false; aw * ah];
    for y in 0..ah {
        for x in 0..aw {
            if pixels[y * aw + x] >= 208 {
                bright[y * aw + x] = true;
            }
        }
    }

    // Morphological 3x3 closing pass (dilate then mark) bridges thin black text strokes inside bubbles
    // while preserving the dark bubble border outside.
    let mut bridged = bright.clone();
    for y in 1..(ah - 1) {
        for x in 1..(aw - 1) {
            let idx = y * aw + x;
            if !bright[idx] {
                let left = bright[idx - 1];
                let right = bright[idx + 1];
                let up = bright[idx - aw];
                let down = bright[idx + aw];
                if (left && right) || (up && down) {
                    bridged[idx] = true;
                }
            }
        }
    }

    let mut visited = vec![false; aw * ah];
    let mut queue = Vec::with_capacity(1024);
    let mut candidates = Vec::new();

    for start_y in 0..ah {
        for start_x in 0..aw {
            let start_idx = start_y * aw + start_x;
            if !bridged[start_idx] || visited[start_idx] {
                continue;
            }

            visited[start_idx] = true;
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
                    if bridged[n] && !visited[n] {
                        visited[n] = true;
                        queue.push(n);
                    }
                }
                if x + 1 < aw {
                    let n = idx + 1;
                    if bridged[n] && !visited[n] {
                        visited[n] = true;
                        queue.push(n);
                    }
                }
                if y > 0 {
                    let n = idx - aw;
                    if bridged[n] && !visited[n] {
                        visited[n] = true;
                        queue.push(n);
                    }
                }
                if y + 1 < ah {
                    let n = idx + aw;
                    if bridged[n] && !visited[n] {
                        visited[n] = true;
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
    fn detect_bubble_candidates_finds_text_bubbles_and_ignores_blank_margin() {
        // Dark manga panel background with two white speech bubbles containing dark text strokes.
        let mut img = ImageBuffer::from_pixel(400, 600, Luma([24u8]));

        // Bubble 1 (top-right): x=220..360, y=50..180
        for y in 50..180 {
            for x in 220..360 {
                img.put_pixel(x, y, Luma([245u8]));
            }
        }
        // Dark ink strokes inside Bubble 1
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

        let bubbles = detect_bubble_candidates(&png, 16, true).unwrap();
        assert_eq!(bubbles.len(), 2, "expected 2 text bubbles, got {bubbles:?}");
        assert!(bubbles[0].left > 0.45 && bubbles[0].top < 0.2);
        assert!(bubbles[1].left < 0.25 && bubbles[1].top > 0.45);
    }
}
