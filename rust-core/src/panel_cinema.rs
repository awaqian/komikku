//! Guided Panel Cinema: fast recursive XY-cut comic panel detector & reading-order camera path.
//!
//! Splits manga pages along bright/dark uniform gutters, filters small noise fragments,
//! detects double-page spreads, and returns normalized `[0..1]` panel rectangles ordered
//! in exact RTL (Japanese manga) or LTR (Western/webtoon) reading order.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub reading_order: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PanelCinemaPlan {
    pub is_double_spread: bool,
    pub panels: Vec<PanelRect>,
}

#[derive(Debug, Clone, Copy)]
struct BoxI {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl BoxI {
    fn w(self) -> usize {
        self.x1.saturating_sub(self.x0)
    }
    fn h(self) -> usize {
        self.y1.saturating_sub(self.y0)
    }
}

/// Detects panels on an 8-bit grayscale (`luma`) manga page.
pub fn detect_panels_luma(luma: &[u8], width: u32, height: u32, rtl: bool) -> PanelCinemaPlan {
    let w = width as usize;
    let h = height as usize;
    if w < 16 || h < 16 || luma.len() < w * h {
        return PanelCinemaPlan {
            is_double_spread: false,
            panels: Vec::new(),
        };
    }

    let is_double_spread = w as f32 > h as f32 * 1.18;
    // Estimate paper background luminance from the 4 border edges
    let bg_luma = estimate_border_luma(luma, w, h);
    let tolerance: i32 = 22;

    let root = trim_box(luma, w, BoxI { x0: 0, y0: 0, x1: w, y1: h }, bg_luma, tolerance);
    let min_w = (w / 8).max(16);
    let min_h = (h / 10).max(16);
    let min_gutter = ((w.min(h)) / 90).max(3);

    let mut boxes = Vec::new();
    recursive_xy_cut(luma, w, root, bg_luma, tolerance, min_w, min_h, min_gutter, 0, &mut boxes);

    if boxes.is_empty() {
        boxes.push(root);
    }

    // Sort in reading order: top-to-bottom bands, then RTL or LTR within overlapping Y bands.
    boxes.sort_by(|a, b| {
        let overlap_y = a.y1.min(b.y1).saturating_sub(a.y0.max(b.y0));
        let min_band = a.h().min(b.h()).max(1);
        if overlap_y * 2 >= min_band {
            if rtl {
                b.x0.cmp(&a.x0)
            } else {
                a.x0.cmp(&b.x0)
            }
        } else {
            a.y0.cmp(&b.y0)
        }
    });

    let inv_w = 1.0 / w as f32;
    let inv_h = 1.0 / h as f32;
    let panels = boxes
        .into_iter()
        .enumerate()
        .map(|(i, b)| PanelRect {
            left: (b.x0 as f32 * inv_w).clamp(0.0, 1.0),
            top: (b.y0 as f32 * inv_h).clamp(0.0, 1.0),
            right: (b.x1 as f32 * inv_w).clamp(0.0, 1.0),
            bottom: (b.y1 as f32 * inv_h).clamp(0.0, 1.0),
            reading_order: i as u32,
        })
        .collect();

    PanelCinemaPlan {
        is_double_spread,
        panels,
    }
}

fn estimate_border_luma(luma: &[u8], w: usize, h: usize) -> i32 {
    let mut sum = 0u64;
    let mut cnt = 0u64;
    for x in (0..w).step_by(2) {
        sum += luma[x] as u64 + luma[(h - 1) * w + x] as u64;
        cnt += 2;
    }
    for y in (0..h).step_by(2) {
        sum += luma[y * w] as u64 + luma[y * w + (w - 1)] as u64;
        cnt += 2;
    }
    sum.checked_div(cnt).map_or(255, |v| v as i32)
}

#[inline]
fn is_bg(px: u8, bg: i32, tol: i32) -> bool {
    (px as i32 - bg).abs() <= tol
}

fn is_row_gutter(luma: &[u8], stride: usize, b: BoxI, y: usize, bg: i32, tol: i32) -> bool {
    let row = &luma[y * stride + b.x0..y * stride + b.x1];
    let allowed_ink = (row.len() / 50).max(1); // <= 2% ink allowed (dust/page numbers)
    let mut ink = 0usize;
    for &px in row {
        if !is_bg(px, bg, tol) {
            ink += 1;
            if ink > allowed_ink {
                return false;
            }
        }
    }
    true
}

fn is_col_gutter(luma: &[u8], stride: usize, b: BoxI, x: usize, bg: i32, tol: i32) -> bool {
    let allowed_ink = (b.h() / 50).max(1);
    let mut ink = 0usize;
    for y in b.y0..b.y1 {
        if !is_bg(luma[y * stride + x], bg, tol) {
            ink += 1;
            if ink > allowed_ink {
                return false;
            }
        }
    }
    true
}

fn trim_box(luma: &[u8], stride: usize, mut b: BoxI, bg: i32, tol: i32) -> BoxI {
    while b.y0 + 1 < b.y1 && is_row_gutter(luma, stride, b, b.y0, bg, tol) {
        b.y0 += 1;
    }
    while b.y1 > b.y0 + 1 && is_row_gutter(luma, stride, b, b.y1 - 1, bg, tol) {
        b.y1 -= 1;
    }
    while b.x0 + 1 < b.x1 && is_col_gutter(luma, stride, b, b.x0, bg, tol) {
        b.x0 += 1;
    }
    while b.x1 > b.x0 + 1 && is_col_gutter(luma, stride, b, b.x1 - 1, bg, tol) {
        b.x1 -= 1;
    }
    b
}

#[allow(clippy::too_many_arguments)]
fn recursive_xy_cut(
    luma: &[u8],
    stride: usize,
    raw_box: BoxI,
    bg: i32,
    tol: i32,
    min_w: usize,
    min_h: usize,
    min_gutter: usize,
    depth: u32,
    out: &mut Vec<BoxI>,
) {
    let b = trim_box(luma, stride, raw_box, bg, tol);
    if b.w() < min_w || b.h() < min_h {
        return;
    }
    if depth >= 5 || out.len() >= 16 {
        out.push(b);
        return;
    }

    // Try horizontal gutter splits first (standard manga row bands)
    if let Some((cut_start, cut_end)) = find_best_h_gutter(luma, stride, b, bg, tol, min_gutter, min_h) {
        let top = BoxI { x0: b.x0, y0: b.y0, x1: b.x1, y1: cut_start };
        let bot = BoxI { x0: b.x0, y0: cut_end, x1: b.x1, y1: b.y1 };
        recursive_xy_cut(luma, stride, top, bg, tol, min_w, min_h, min_gutter, depth + 1, out);
        recursive_xy_cut(luma, stride, bot, bg, tol, min_w, min_h, min_gutter, depth + 1, out);
        return;
    }

    // Then try vertical gutter splits
    if let Some((cut_start, cut_end)) = find_best_v_gutter(luma, stride, b, bg, tol, min_gutter, min_w) {
        let left = BoxI { x0: b.x0, y0: b.y0, x1: cut_start, y1: b.y1 };
        let right = BoxI { x0: cut_end, y0: b.y0, x1: b.x1, y1: b.y1 };
        recursive_xy_cut(luma, stride, left, bg, tol, min_w, min_h, min_gutter, depth + 1, out);
        recursive_xy_cut(luma, stride, right, bg, tol, min_w, min_h, min_gutter, depth + 1, out);
        return;
    }

    out.push(b);
}

fn find_best_h_gutter(
    luma: &[u8],
    stride: usize,
    b: BoxI,
    bg: i32,
    tol: i32,
    min_gutter: usize,
    min_h: usize,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None; // (width, start, end)
    let mut y = b.y0 + min_h;
    let limit = b.y1.saturating_sub(min_h);
    while y < limit {
        if is_row_gutter(luma, stride, b, y, bg, tol) {
            let start = y;
            while y < limit && is_row_gutter(luma, stride, b, y, bg, tol) {
                y += 1;
            }
            let span = y - start;
            if span >= min_gutter && best.is_none_or(|(bw, _, _)| span > bw) {
                best = Some((span, start, y));
            }
        } else {
            y += 1;
        }
    }
    best.map(|(_, s, e)| (s, e))
}

fn find_best_v_gutter(
    luma: &[u8],
    stride: usize,
    b: BoxI,
    bg: i32,
    tol: i32,
    min_gutter: usize,
    min_w: usize,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    let mut x = b.x0 + min_w;
    let limit = b.x1.saturating_sub(min_w);
    while x < limit {
        if is_col_gutter(luma, stride, b, x, bg, tol) {
            let start = x;
            while x < limit && is_col_gutter(luma, stride, b, x, bg, tol) {
                x += 1;
            }
            let span = x - start;
            if span >= min_gutter && best.is_none_or(|(bw, _, _)| span > bw) {
                best = Some((span, start, x));
            }
        } else {
            x += 1;
        }
    }
    best.map(|(_, s, e)| (s, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_four_panels_in_rtl_reading_order() {
        // 200x300 white page with 4 black panels (2x2 grid)
        let w = 200usize;
        let h = 300usize;
        let mut luma = vec![255u8; w * h];
        let draw_rect = |buf: &mut [u8], x0: usize, y0: usize, x1: usize, y1: usize| {
            for y in y0..y1 {
                for x in x0..x1 {
                    buf[y * w + x] = 20;
                }
            }
        };
        draw_rect(&mut luma, 10, 10, 90, 140); // top-left
        draw_rect(&mut luma, 110, 10, 190, 140); // top-right
        draw_rect(&mut luma, 10, 160, 90, 290); // bottom-left
        draw_rect(&mut luma, 110, 160, 190, 290); // bottom-right

        let plan = detect_panels_luma(&luma, w as u32, h as u32, true);
        assert!(!plan.is_double_spread);
        assert_eq!(plan.panels.len(), 4);
        // RTL: panel 0 is top-right, panel 1 is top-left
        assert!(plan.panels[0].left > plan.panels[1].left);
        assert!(plan.panels[0].top < plan.panels[2].top);
    }
}
