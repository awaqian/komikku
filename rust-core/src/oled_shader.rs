//! True-Black OLED Smart Paper & Fast 2x Edge-Directed Manga Upscaler.
//!
//! - `apply_oled_smart_paper_rgba`: Border-seeded flood-fill converts only outer white
//!   page margins and gutters to pure `#000000` OLED black without inverting artwork.
//! - `upscale_manga_2x_edge_directed`: Directional 2x upscaling + ink edge sharpening
//!   that preserves crisp comic line-art instead of blurring like bilinear interpolation.

use std::collections::VecDeque;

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
    let mut visited = vec![false; w * h];
    let mut queue: VecDeque<(usize, usize)> = VecDeque::with_capacity(w * 2 + h * 2);

    let is_paper = |idx: usize| -> bool {
        let p = idx * 4;
        let r = rgba[p];
        let g = rgba[p + 1];
        let b = rgba[p + 2];
        let min_c = r.min(g).min(b);
        let max_c = r.max(g).max(b);
        min_c >= thresh && (max_c - min_c) <= 18
    };

    // Seed all 4 borders
    for x in 0..w {
        for y in [0, h - 1] {
            let idx = y * w + x;
            if !visited[idx] && is_paper(idx) {
                visited[idx] = true;
                queue.push_back((x, y));
            }
        }
    }
    for y in 0..h {
        for x in [0, w - 1] {
            let idx = y * w + x;
            if !visited[idx] && is_paper(idx) {
                visited[idx] = true;
                queue.push_back((x, y));
            }
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let p = (y * w + x) * 4;
        out[p] = 0;
        out[p + 1] = 0;
        out[p + 2] = 0;

        if x > 0 {
            let n = y * w + (x - 1);
            if !visited[n] && is_paper(n) {
                visited[n] = true;
                queue.push_back((x - 1, y));
            }
        }
        if x + 1 < w {
            let n = y * w + (x + 1);
            if !visited[n] && is_paper(n) {
                visited[n] = true;
                queue.push_back((x + 1, y));
            }
        }
        if y > 0 {
            let n = (y - 1) * w + x;
            if !visited[n] && is_paper(n) {
                visited[n] = true;
                queue.push_back((x, y - 1));
            }
        }
        if y + 1 < h {
            let n = (y + 1) * w + x;
            if !visited[n] && is_paper(n) {
                visited[n] = true;
                queue.push_back((x, y + 1));
            }
        }
    }

    out
}

#[inline]
fn luma_u8(rgba: &[u8], off: usize) -> i32 {
    (rgba[off] as i32 * 77 + rgba[off + 1] as i32 * 150 + rgba[off + 2] as i32 * 29) >> 8
}

#[inline]
fn blend2(a: u8, b: u8) -> u8 {
    ((a as u16 + b as u16 + 1) >> 1) as u8
}

/// Fast 2x edge-directed upscaler tailored for manga line-art & screentones.
/// Output dimensions are `(width * 2, height * 2)` in RGBA8888.
pub fn upscale_manga_2x_edge_directed(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Vec::new();
    }

    let ow = w * 2;
    let oh = h * 2;
    let mut out = vec![0u8; ow * oh * 4];

    for y in 0..h {
        let y1 = (y + 1).min(h - 1);
        for x in 0..w {
            let x1 = (x + 1).min(w - 1);

            let o00 = (y * w + x) * 4;
            let o10 = (y * w + x1) * 4;
            let o01 = (y1 * w + x) * 4;
            let o11 = (y1 * w + x1) * 4;

            let d00 = ((y * 2) * ow + (x * 2)) * 4;
            let d10 = ((y * 2) * ow + (x * 2 + 1)) * 4;
            let d01 = ((y * 2 + 1) * ow + (x * 2)) * 4;
            let d11 = ((y * 2 + 1) * ow + (x * 2 + 1)) * 4;

            // Top-left: exact source pixel
            out[d00..d00 + 4].copy_from_slice(&rgba[o00..o00 + 4]);

            // Horizontal & vertical midpoints
            for c in 0..4 {
                out[d10 + c] = blend2(rgba[o00 + c], rgba[o10 + c]);
                out[d01 + c] = blend2(rgba[o00 + c], rgba[o01 + c]);
            }

            // Center pixel: follow the smoother diagonal to keep diagonal ink lines sharp
            let g_main = (luma_u8(rgba, o00) - luma_u8(rgba, o11)).abs();
            let g_anti = (luma_u8(rgba, o10) - luma_u8(rgba, o01)).abs();
            if g_main + 12 < g_anti {
                for c in 0..4 {
                    out[d11 + c] = blend2(rgba[o00 + c], rgba[o11 + c]);
                }
            } else if g_anti + 12 < g_main {
                for c in 0..4 {
                    out[d11 + c] = blend2(rgba[o10 + c], rgba[o01 + c]);
                }
            } else {
                for c in 0..4 {
                    let sum = rgba[o00 + c] as u16
                        + rgba[o10 + c] as u16
                        + rgba[o01 + c] as u16
                        + rgba[o11 + c] as u16
                        + 2;
                    out[d11 + c] = (sum >> 2) as u8;
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oled_smart_paper_blackens_margin_but_preserves_interior_bubble() {
        // 10x10 white canvas with a black box border from (2,2)..(8,8) enclosing white interior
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
        // Outer corner (0,0) must be true OLED black
        assert_eq!(&out[0..3], &[0, 0, 0]);
        // Interior bubble pixel (4,4) must stay pure white
        let p_in = (4 * w + 4) * 4;
        assert_eq!(&out[p_in..p_in + 3], &[255, 255, 255]);
    }

    #[test]
    fn edge_directed_2x_doubles_dimensions_and_preserves_diagonal() {
        // 2x2 diagonal black line from (0,0) to (1,1)
        let rgba = vec![
            0, 0, 0, 255, 255, 255, 255, 255, // row 0
            128, 128, 128, 255, 0, 0, 0, 255, // row 1
        ];
        let up = upscale_manga_2x_edge_directed(&rgba, 2, 2);
        assert_eq!(up.len(), 4 * 4 * 4);
        // Center pixel (1,1) should follow the black main diagonal
        let center = (4 + 1) * 4;
        assert_eq!(up[center], 0);
    }
}
