//! True-Black OLED Smart Paper & Parallel SWAR 2x Edge-Directed Manga Upscaler.
//!
//! - `apply_oled_smart_paper_rgba`: Zero-`visited`-buffer scanline-span border flood-fill with
//!   vectorizable `u32` alpha-preserving masking (`& 0xFF00_0000`).
//! - `upscale_manga_2x_edge_directed`: 100% safe zero-intermediate-copy SWAR packed-u32 directional
//!   2x upscaler using `as_chunks::<4>()` / `as_chunks_mut::<4>()`, scaling across multi-core
//!   stripes on high-res pages (>= 500k px).

#[inline(always)]
fn is_paper_rgba(p: [u8; 4], thresh: u8) -> bool {
    let min_c = p[0].min(p[1]).min(p[2]);
    let max_c = p[0].max(p[1]).max(p[2]);
    min_c >= thresh && (max_c - min_c) <= 18
}

/// Converts outer bright white margins & gutters connected to page borders into pure
/// `#000000` OLED black while keeping interior panels, speech bubbles, and artwork untouched.
pub fn apply_oled_smart_paper_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    white_threshold: u8,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return rgba.to_vec();
    }

    let mut out = rgba.to_vec();
    let thresh = white_threshold.max(180);
    let (out_px, _) = out[..w * h * 4].as_chunks_mut::<4>();

    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(h * 2 + 64);

    // Seed border spans (top, bottom, left, right)
    for y in [0, h - 1] {
        let row = &out_px[y * w..(y + 1) * w];
        let mut x = 0;
        while x < w {
            if is_paper_rgba(row[x], thresh) {
                stack.push((x, y));
                while x < w && is_paper_rgba(row[x], thresh) {
                    x += 1;
                }
            } else {
                x += 1;
            }
        }
    }
    for y in 1..h.saturating_sub(1) {
        let row_off = y * w;
        if is_paper_rgba(out_px[row_off], thresh) {
            stack.push((0, y));
        }
        if w > 1 && is_paper_rgba(out_px[row_off + w - 1], thresh) {
            stack.push((w - 1, y));
        }
    }

    while let Some((sx, y)) = stack.pop() {
        let row_off = y * w;
        if !is_paper_rgba(out_px[row_off + sx], thresh) {
            continue;
        }

        // Expand span left
        let mut lx = sx;
        while lx > 0 && is_paper_rgba(out_px[row_off + lx - 1], thresh) {
            lx -= 1;
        }
        // Expand span right
        let mut rx = sx;
        while rx + 1 < w && is_paper_rgba(out_px[row_off + rx + 1], thresh) {
            rx += 1;
        }

        // Vectorizable u32 mask: zeroes R,G,B while preserving A
        for px in &mut out_px[row_off + lx..=row_off + rx] {
            let masked = u32::from_le_bytes(*px) & 0xFF00_0000;
            *px = masked.to_le_bytes();
        }

        // Scanline seed rows above and below
        for ny in [y.wrapping_sub(1), y + 1] {
            if ny >= h {
                continue;
            }
            let nrow = &out_px[ny * w..(ny + 1) * w];
            let mut in_span = false;
            for (x, &px) in nrow.iter().enumerate().take(rx + 1).skip(lx) {
                let ok = is_paper_rgba(px, thresh);
                if ok && !in_span {
                    stack.push((x, ny));
                    in_span = true;
                } else if !ok {
                    in_span = false;
                }
            }
        }
    }

    out
}

#[inline(always)]
fn luma_rgba(p: [u8; 4]) -> i32 {
    (p[0] as i32 * 77 + p[1] as i32 * 150 + p[2] as i32 * 29) >> 8
}

/// SWAR (SIMD Within A Register) 4-channel RGBA average in 3 integer instructions.
#[inline(always)]
fn blend2_rgba_u32(a: u32, b: u32) -> u32 {
    (a & b) + (((a ^ b) & 0xFEFE_FEFE) >> 1)
}

fn upscale_stripe(
    src_px: &[[u8; 4]],
    out_stripe: &mut [[u8; 4]],
    w: usize,
    h: usize,
    y_start: usize,
    y_end: usize,
) {
    let ow = w * 2;
    let last_x = w - 1;
    let mut luma_cur = vec![0i32; w];
    let mut luma_nxt = vec![0i32; w];

    let first_row = &src_px[y_start * w..(y_start + 1) * w];
    for (dst, &px) in luma_cur.iter_mut().zip(first_row) {
        *dst = luma_rgba(px);
    }

    for (local_y, y) in (y_start..y_end).enumerate() {
        let y1 = (y + 1).min(h - 1);
        let row0 = &src_px[y * w..(y + 1) * w];
        let row1 = &src_px[y1 * w..(y1 + 1) * w];
        for (dst, &px) in luma_nxt.iter_mut().zip(row1) {
            *dst = luma_rgba(px);
        }

        let (out_top, out_bot) =
            out_stripe[(local_y * 2) * ow..(local_y * 2 + 2) * ow].split_at_mut(ow);

        for x in 0..last_x {
            let x1 = x + 1;
            let p00 = u32::from_le_bytes(row0[x]);
            let p10 = u32::from_le_bytes(row0[x1]);
            let p01 = u32::from_le_bytes(row1[x]);
            let p11 = u32::from_le_bytes(row1[x1]);

            let dx = x * 2;
            out_top[dx] = row0[x];
            out_top[dx + 1] = blend2_rgba_u32(p00, p10).to_le_bytes();
            out_bot[dx] = blend2_rgba_u32(p00, p01).to_le_bytes();

            let g_main = (luma_cur[x] - luma_nxt[x1]).abs();
            let g_anti = (luma_cur[x1] - luma_nxt[x]).abs();
            let diag = if g_main + 12 < g_anti {
                blend2_rgba_u32(p00, p11)
            } else if g_anti + 12 < g_main {
                blend2_rgba_u32(p10, p01)
            } else {
                blend2_rgba_u32(blend2_rgba_u32(p00, p10), blend2_rgba_u32(p01, p11))
            };
            out_bot[dx + 1] = diag.to_le_bytes();
        }

        // Rightmost column
        let p00 = u32::from_le_bytes(row0[last_x]);
        let p01 = u32::from_le_bytes(row1[last_x]);
        let dx = last_x * 2;
        let v_blend = blend2_rgba_u32(p00, p01).to_le_bytes();
        out_top[dx] = row0[last_x];
        out_top[dx + 1] = row0[last_x];
        out_bot[dx] = v_blend;
        out_bot[dx + 1] = v_blend;

        std::mem::swap(&mut luma_cur, &mut luma_nxt);
    }
}

/// Fast 2x edge-directed upscaler tailored for manga line-art & screentones.
/// Zero intermediate image copies; scales across multi-core stripes on high-res pages (>= 500k px).
pub fn upscale_manga_2x_edge_directed(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Vec::new();
    }

    let (src_px, _) = rgba[..w * h * 4].as_chunks::<4>();
    let ow = w * 2;
    let oh = h * 2;
    let mut out = vec![0u8; ow * oh * 4];
    let (out_px, _) = out.as_chunks_mut::<4>();

    let num_threads = if w * h >= 500_000 {
        std::thread::available_parallelism()
            .map(|n| n.get().min(4))
            .unwrap_or(1)
    } else {
        1
    };

    if num_threads <= 1 {
        upscale_stripe(src_px, out_px, w, h, 0, h);
    } else {
        let rows_per_chunk = h.div_ceil(num_threads);
        std::thread::scope(|s| {
            let mut remaining = out_px;
            let mut y_start = 0usize;
            while y_start < h {
                let y_end = (y_start + rows_per_chunk).min(h);
                let out_chunk_len = (y_end - y_start) * 2 * ow;
                let (stripe, rest) = remaining.split_at_mut(out_chunk_len);
                remaining = rest;
                s.spawn(move || {
                    upscale_stripe(src_px, stripe, w, h, y_start, y_end);
                });
                y_start = y_end;
            }
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oled_smart_paper_blackens_margin_but_preserves_interior_bubble() {
        let w = 10usize;
        let h = 10usize;
        let mut rgba = vec![255u8; w * h * 4];
        for y in 2..8 {
            for x in 2..8 {
                if x == 2 || x == 7 || y == 2 || y == 7 {
                    let p = (y * w + x) * 4;
                    rgba[p] = 10;
                    rgba[p + 1] = 10;
                    rgba[p + 2] = 10;
                }
            }
        }
        let out = apply_oled_smart_paper_rgba(&rgba, w as u32, h as u32, 240);
        assert_eq!(&out[0..3], &[0, 0, 0]);
        let p_in = (4 * w + 4) * 4;
        assert_eq!(&out[p_in..p_in + 3], &[255, 255, 255]);
    }

    #[test]
    fn edge_directed_2x_doubles_dimensions_and_preserves_diagonal() {
        let rgba = vec![
            0, 0, 0, 255, 255, 255, 255, 255, // row 0
            128, 128, 128, 255, 0, 0, 0, 255, // row 1
        ];
        let up = upscale_manga_2x_edge_directed(&rgba, 2, 2);
        assert_eq!(up.len(), 4 * 4 * 4);
        let center = (4 + 1) * 4;
        assert_eq!(up[center], 0);
    }
}
