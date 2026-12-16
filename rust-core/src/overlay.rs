//! Overlay geometry: where a translated bubble is painted, and how big its text can be.
//!
//! `TranslationOverlayLayer` used to do this inline in Compose:
//!
//! ```text
//! targetWidthDp = (laid.rect.width * vwDp).dp.coerceIn(76.dp, 260.dp)
//! offset        = IntOffset((laid.rect.left * vwPx).roundToInt(), (laid.rect.top * vhPx).roundToInt())
//! ```
//!
//! The width was clamped but the *offset* was not, and the font size was whatever `layout.rs`
//! picked before the box was clamped. Two consequences that show up on real pages:
//!
//! * A bubble near the right edge (narration boxes at `left ≈ 0.85`) gets a 260dp box that starts at
//!   `0.85 * viewport` and therefore paints past the screen edge — the tail of the sentence is cut
//!   off with no way to read it.
//! * A bubble that is tall in the source but was clamped to the 260dp maximum width now holds text
//!   laid out for the *unclamped* width, so the last line can spill below the bubble.
//!
//! Doing the placement here means the numbers the renderer uses are already inside the viewport and
//! already fitted to the box that will actually be drawn, and — unlike the Compose version — they
//! can be property-tested without an Android runtime.
//!
//! Invariants (see `prop_tests`):
//! 1. Every placed box lies inside the viewport inset by `inset_px`, on all four sides.
//! 2. When `fits` is true, the chosen font really does fit: `lines * line_height <= box_height`
//!    and the widest line fits the box width.
//! 3. When `fits` is false, the font is exactly `min_font_sp` — the smallest size on offer.
//! 4. Monotone: for a fixed box, a longer text never gets a *larger* font.
//! 5. `text_scale` is in `0.0..=1.0` and equals `font_size_sp / requested_font_sp`.

use crate::layout::LaidOutBubble;
use serde::{Deserialize, Serialize};

/// Narrowest a bubble box may get, in dp. Matches the Compose clamp that this replaces.
pub const MIN_WIDTH_DP: f32 = 76.0;
/// Widest a bubble box may get, in dp.
pub const MAX_WIDTH_DP: f32 = 260.0;
/// Smallest font the fitter will shrink to before giving up, in sp.
pub const MIN_FONT_SP: f32 = 10.0;
/// Advance width of one character as a fraction of the font size (same heuristic as `layout.rs`).
pub const CHAR_WIDTH_RATIO: f32 = 0.56;
/// Line height as a multiple of the font size (same heuristic as `layout.rs`).
pub const LINE_HEIGHT_RATIO: f32 = 1.24;
/// Font search step, in sp. Coarse on purpose: sub-pixel steps are invisible and only add work.
const FONT_STEP_SP: f32 = 0.5;
/// Slack for float comparisons in the fitter, in px.
const FIT_EPSILON_PX: f32 = 0.01;

/// A request to place one page's worth of translated bubbles.
#[derive(Debug, Clone, Deserialize)]
pub struct OverlayRequest {
    /// Bubbles as produced by `layout::compute_bubble_layouts`.
    #[serde(default)]
    pub bubbles: Vec<LaidOutBubble>,
    /// Viewport width in physical pixels.
    #[serde(default)]
    pub viewport_width_px: f32,
    /// Viewport height in physical pixels.
    #[serde(default)]
    pub viewport_height_px: f32,
    /// Pixels per dp for the current configuration.
    #[serde(default = "default_density")]
    pub density: f32,
    /// User font scale multiplier (1.0 = as laid out).
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
    #[serde(default = "default_min_width_dp")]
    pub min_width_dp: f32,
    #[serde(default = "default_max_width_dp")]
    pub max_width_dp: f32,
    #[serde(default = "default_min_font_sp")]
    pub min_font_sp: f32,
    /// Margin kept free on every side, in physical pixels.
    #[serde(default)]
    pub inset_px: f32,
}

fn default_density() -> f32 {
    1.0
}

fn default_font_scale() -> f32 {
    1.0
}

fn default_min_width_dp() -> f32 {
    MIN_WIDTH_DP
}

fn default_max_width_dp() -> f32 {
    MAX_WIDTH_DP
}

fn default_min_font_sp() -> f32 {
    MIN_FONT_SP
}

impl Default for OverlayRequest {
    fn default() -> Self {
        Self {
            bubbles: Vec::new(),
            viewport_width_px: 0.0,
            viewport_height_px: 0.0,
            density: default_density(),
            font_scale: default_font_scale(),
            min_width_dp: default_min_width_dp(),
            max_width_dp: default_max_width_dp(),
            min_font_sp: default_min_font_sp(),
            inset_px: 0.0,
        }
    }
}

/// One bubble, placed: a box fully inside the viewport plus the font size that fits it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedOverlay {
    pub id: String,
    /// Left edge in pixels, `>= inset_px` and `x + width <= viewport_width_px - inset_px`.
    pub x: i32,
    /// Top edge in pixels.
    pub y: i32,
    /// Box width in pixels.
    pub width: i32,
    /// Vertical space the box may use before hitting the bottom inset.
    pub height: i32,
    /// Font size to render with, in sp.
    pub font_size_sp: f32,
    /// `font_size_sp / requested font size`, in `0.0..=1.0`.
    pub text_scale: f32,
    /// Whether the text fits the box at `font_size_sp`.
    pub fits: bool,
    /// Whether the box had to be moved or shrunk to stay inside the viewport.
    pub clamped: bool,
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Greedy word wrap at `max_chars_per_line`, chunking words that are longer than a whole line.
///
/// Mirrors `layout::wrap_words` so that the fitter measures the same lines the renderer will draw.
pub fn wrap_text(text: &str, max_chars_per_line: usize) -> Vec<String> {
    let limit = max_chars_per_line.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0usize;

    for word in text.split_whitespace() {
        let word_chars = word.chars().count();
        if word_chars > limit {
            // Flush what we have, then hard-chunk the long word.
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let mut chunk = String::new();
            let mut chunk_chars = 0usize;
            for ch in word.chars() {
                if chunk_chars == limit {
                    lines.push(std::mem::take(&mut chunk));
                    chunk_chars = 0;
                }
                chunk.push(ch);
                chunk_chars += 1;
            }
            current = chunk;
            current_chars = chunk_chars;
            continue;
        }
        let needed = if current.is_empty() {
            word_chars
        } else {
            current_chars + 1 + word_chars
        };
        if needed > limit && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        if !current.is_empty() {
            current.push(' ');
            current_chars += 1;
        }
        current.push_str(word);
        current_chars += word_chars;
    }

    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Zero-allocation wrap measurement matching [`wrap_text`] exactly.
/// Returns `(line_count, max_line_chars)`.
#[inline]
fn measure_wrap(word_lens: &[usize], max_chars_per_line: usize) -> (usize, usize) {
    let limit = max_chars_per_line.max(1);
    let mut line_count = 0usize;
    let mut max_chars = 0usize;
    let mut current_chars = 0usize;

    for &word_chars in word_lens {
        if word_chars > limit {
            if current_chars > 0 {
                line_count += 1;
                max_chars = max_chars.max(current_chars);
            }
            let full_chunks = (word_chars - 1) / limit;
            line_count += full_chunks;
            if full_chunks > 0 {
                max_chars = max_chars.max(limit);
            }
            current_chars = word_chars - full_chunks * limit;
            continue;
        }
        let needed = if current_chars == 0 {
            word_chars
        } else {
            current_chars + 1 + word_chars
        };
        if needed > limit && current_chars > 0 {
            line_count += 1;
            max_chars = max_chars.max(current_chars);
            current_chars = 0;
        }
        if current_chars > 0 {
            current_chars += 1 + word_chars;
        } else {
            current_chars = word_chars;
        }
    }

    if current_chars > 0 {
        line_count += 1;
        max_chars = max_chars.max(current_chars);
    }
    (line_count, max_chars)
}

#[inline]
fn font_fits_words(
    word_lens: &[usize],
    width_px: f32,
    height_px: f32,
    font: f32,
) -> bool {
    let char_px = CHAR_WIDTH_RATIO * font;
    if char_px <= 0.0 {
        return false;
    }
    let per_line = (width_px / char_px).floor() as usize;
    if per_line < 1 {
        return false;
    }
    let (lines, max_line_chars) = measure_wrap(word_lens, per_line);
    let needed = lines as f32 * (LINE_HEIGHT_RATIO * font);
    let widest = max_line_chars as f32 * char_px;
    needed <= height_px + FIT_EPSILON_PX && widest <= width_px + FIT_EPSILON_PX
}

/// Zero-allocation font-size solver used by both [`fit_text`] and [`place_overlays`].
fn fit_font_size(
    text: &str,
    width_px: f32,
    height_px: f32,
    base_font_sp: f32,
    min_font_sp: f32,
) -> (f32, usize, bool) {
    let width_px = finite_or(width_px, 0.0).max(0.0);
    let height_px = finite_or(height_px, 0.0).max(0.0);
    let min_font = finite_or(min_font_sp, MIN_FONT_SP).clamp(0.5, 512.0);
    let base = finite_or(base_font_sp, min_font).clamp(min_font, 512.0);

    let mut stack_lens = [0usize; 64];
    let mut stack_n = 0usize;
    let mut heap_lens: Vec<usize> = Vec::new();
    let is_ascii = text.is_ascii();
    for word in text.split_whitespace() {
        let wlen = if is_ascii {
            word.len()
        } else {
            word.chars().count()
        };
        if heap_lens.is_empty() && stack_n < stack_lens.len() {
            stack_lens[stack_n] = wlen;
            stack_n += 1;
        } else {
            if heap_lens.is_empty() {
                heap_lens.reserve(stack_n + 16);
                heap_lens.extend_from_slice(&stack_lens[..stack_n]);
            }
            heap_lens.push(wlen);
        }
    }
    let word_lens: &[usize] = if heap_lens.is_empty() {
        &stack_lens[..stack_n]
    } else {
        &heap_lens
    };

    // Fast path: check base font first (most bubbles fit immediately).
    if font_fits_words(word_lens, width_px, height_px, base) {
        let per_line = ((width_px / (CHAR_WIDTH_RATIO * base)).floor() as usize).max(1);
        return (base, per_line, true);
    }

    // Binary search over discrete 0.5sp step index k in 1..=max_steps.
    // Because FONT_STEP_SP == 0.5 (exact power of 2), `base - k * 0.5` is exact in f32.
    let max_steps = ((base - min_font) / FONT_STEP_SP).floor() as usize;
    if max_steps >= 1 {
        let mut lo = 1usize;
        let mut hi = max_steps;
        // Quick check at smallest valid step to reject impossible boxes in O(1).
        let lowest_font = base - (max_steps as f32) * FONT_STEP_SP;
        if lowest_font >= min_font && font_fits_words(word_lens, width_px, height_px, lowest_font) {
            let mut best_k = max_steps;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let font = base - (mid as f32) * FONT_STEP_SP;
                if font >= min_font && font_fits_words(word_lens, width_px, height_px, font) {
                    best_k = mid;
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            let font = base - (best_k as f32) * FONT_STEP_SP;
            let per_line = ((width_px / (CHAR_WIDTH_RATIO * font)).floor() as usize).max(1);
            return (font, per_line, true);
        }
    }

    let char_px = CHAR_WIDTH_RATIO * min_font;
    let per_line = ((width_px / char_px).floor() as usize).max(1);
    (min_font, per_line, false)
}

/// Largest font in `[min_font_sp, base_font_sp]` at which `text` fits `width_px` x `height_px`.
///
/// Returns `(font_sp, lines)`. When nothing fits, returns `min_font_sp` and the lines it produces,
/// so the caller can still draw something (clipped by the box) rather than nothing.
pub fn fit_text(
    text: &str,
    width_px: f32,
    height_px: f32,
    base_font_sp: f32,
    min_font_sp: f32,
) -> (f32, Vec<String>, bool) {
    let (font, per_line, fits) =
        fit_font_size(text, width_px, height_px, base_font_sp, min_font_sp);
    (font, wrap_text(text, per_line), fits)
}

/// Place every bubble of one page inside the viewport.
///
/// A degenerate request (zero viewport, non-finite numbers) yields an empty list: better a page
/// with no overlay than overlay boxes at `NaN` coordinates, which Compose renders as invisible
/// anyway but which poison every downstream `==` comparison.
pub fn place_overlays(request: &OverlayRequest) -> Vec<PlacedOverlay> {
    let vw = finite_or(request.viewport_width_px, 0.0);
    let vh = finite_or(request.viewport_height_px, 0.0);
    if vw <= 0.0 || vh <= 0.0 || request.bubbles.is_empty() {
        return Vec::new();
    }

    let density = finite_or(request.density, 1.0).max(0.5);
    let inset = finite_or(request.inset_px, 0.0).max(0.0);
    // Keep at least one pixel of drawable area even if the caller passes a silly inset.
    let inset = inset.min((vw.min(vh) - 1.0).max(0.0) / 2.0);
    let min_width_dp = finite_or(request.min_width_dp, MIN_WIDTH_DP).max(1.0);
    let max_width_dp = finite_or(request.max_width_dp, MAX_WIDTH_DP).max(min_width_dp);
    let min_font_sp = finite_or(request.min_font_sp, MIN_FONT_SP).max(0.5);
    let font_scale = finite_or(request.font_scale, 1.0).clamp(0.5, 3.0);

    let usable_w = (vw - inset * 2.0).max(1.0);
    let usable_h = (vh - inset * 2.0).max(1.0);

    let mut placed = Vec::with_capacity(request.bubbles.len());
    for bubble in &request.bubbles {
        let mut clamped = false;

        // Width: the bubble's own width, clamped to the dp window, then to the viewport.
        let raw_width_dp = finite_or(bubble.rect.width(), 0.0) * vw / density;
        let mut width_px = raw_width_dp.clamp(min_width_dp, max_width_dp) * density;
        if width_px > usable_w {
            width_px = usable_w;
            clamped = true;
        }
        if (width_px - raw_width_dp * density).abs() > FIT_EPSILON_PX {
            clamped = true;
        }

        // Horizontal placement: keep the whole box on screen.
        let raw_x = finite_or(bubble.rect.left, 0.0) * vw;
        let max_x = (vw - inset - width_px).max(inset);
        let x = raw_x.clamp(inset, max_x);
        if (x - raw_x).abs() > FIT_EPSILON_PX {
            clamped = true;
        }

        // Vertical placement: the box starts at the bubble's top and may run to the bottom inset.
        let raw_y = finite_or(bubble.rect.top, 0.0) * vh;
        let y = raw_y.clamp(inset, (vh - inset - 1.0).max(inset));
        if (y - raw_y).abs() > FIT_EPSILON_PX {
            clamped = true;
        }
        let height_px = (vh - inset - y).clamp(0.0, usable_h);

        // Round to whole pixels, then re-clamp: rounding x and width independently could push the
        // right edge one pixel past the inset, which is exactly the class of bug this module fixes.
        let width_i = (width_px.round() as i32).max(0);
        let right_limit = ((vw - inset).floor() as i32).max(0);
        let x_i = (x.round() as i32)
            .min(right_limit - width_i)
            .max((inset.ceil() as i32).min(right_limit.saturating_sub(width_i)));
        let height_i = (height_px.round() as i32).max(0);
        let bottom_limit = ((vh - inset).floor() as i32).max(0);
        let y_i = (y.round() as i32)
            .min(bottom_limit - height_i)
            .max((inset.ceil() as i32).min(bottom_limit.saturating_sub(height_i)));
        let height_i = height_i.min((bottom_limit - y_i).max(0));

        // KMK -->
        // Clip to the source bubble too. Shared edges must round identically so
        // a minimum width or a tall translation cannot cover a neighbour.
        let left = (finite_or(bubble.rect.left, 0.) * vw).round() as i32;
        let top = (finite_or(bubble.rect.top, 0.) * vh).round() as i32;
        let right = (finite_or(bubble.rect.right, 0.) * vw).round() as i32;
        let bottom = (finite_or(bubble.rect.bottom, 0.) * vh).round() as i32;
        let clipped_x = x_i.max(left).max(inset.ceil() as i32).min(right_limit);
        let clipped_y = y_i.max(top).max(inset.ceil() as i32).min(bottom_limit);
        let w = (x_i + width_i).min(right).saturating_sub(clipped_x).max(0);
        let h = (y_i + height_i)
            .min(bottom)
            .saturating_sub(clipped_y)
            .max(0);
        clamped |= w != width_i || h != height_i;
        let (x_i, y_i, width_i, height_i) = (clipped_x, clipped_y, w, h);
        // KMK <--

        // Text fit inside the box, minus the bubble's own padding.
        let h_pad = finite_or(bubble.horizontal_padding_dp, 0.0).max(0.0) * density;
        let v_pad = finite_or(bubble.vertical_padding_dp, 0.0).max(0.0) * density;
        let content_w = (width_i as f32 / density - h_pad * 2.0 / density).max(0.0);
        let content_h = (height_i as f32 / density - v_pad * 2.0 / density).max(0.0);
        let base_font = finite_or(bubble.font_size_sp, min_font_sp).max(min_font_sp) * font_scale;
        let (font_size_sp, _per_line, fits) = fit_font_size(
            &bubble.text_for_fit(),
            content_w,
            content_h,
            base_font,
            min_font_sp,
        );

        placed.push(PlacedOverlay {
            id: bubble.id.clone(),
            x: x_i,
            y: y_i,
            width: width_i,
            height: height_i,
            font_size_sp: (font_size_sp * 100.0).round() / 100.0,
            text_scale: (font_size_sp / base_font.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0),
            fits,
            clamped,
        });
    }

    placed
}

impl LaidOutBubble {
    /// The text the fitter measures. `lines` is already wrapped at the *unclamped* width, so it is
    /// joined back up and re-wrapped for the box that will actually be drawn.
    fn text_for_fit(&self) -> String {
        self.lines.join(" ")
    }
}

/// JSON entry point for the JNI bridge.
pub fn place_overlays_json(raw: &str) -> String {
    let request: OverlayRequest = serde_json::from_str(raw).unwrap_or_default();
    let placed = place_overlays(&request);
    serde_json::to_string(&placed).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_ops::NormalizedRect;

    fn bubble(id: &str, rect: NormalizedRect, text: &str, font: f32) -> LaidOutBubble {
        LaidOutBubble {
            id: id.to_string(),
            rect,
            lines: vec![text.to_string()],
            font_size_sp: font,
            line_height_sp: font * LINE_HEIGHT_RATIO,
            horizontal_padding_dp: 6.0,
            vertical_padding_dp: 5.0,
        }
    }

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> NormalizedRect {
        NormalizedRect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn request(bubbles: Vec<LaidOutBubble>) -> OverlayRequest {
        OverlayRequest {
            bubbles,
            viewport_width_px: 1080.0,
            viewport_height_px: 1920.0,
            density: 3.0,
            font_scale: 1.0,
            min_width_dp: MIN_WIDTH_DP,
            max_width_dp: MAX_WIDTH_DP,
            min_font_sp: MIN_FONT_SP,
            inset_px: 12.0,
        }
    }

    // KMK -->
    proptest::proptest! {
        #[test]
        fn adjacent_boxes_stay_separate(cut in 0.05f32..0.95, vertical in proptest::bool::ANY) {
            let (x,y) = if vertical { (1.,cut) } else { (cut,1.) };
            let boxes = place_overlays(&request(vec![
                bubble("a", rect(0.,0.,x,y), "A", 16.),
                bubble("b", rect(if vertical {0.} else {cut}, if vertical {cut} else {0.},1.,1.), "B", 16.),
            ]));
            assert_eq!(boxes.len(),2);
            let (a,b) = (&boxes[0],&boxes[1]);
            assert!(a.width.min(a.height).min(b.width).min(b.height)>0);
            assert!(a.x + a.width <= b.x || a.y + a.height <= b.y);
        }
    }
    // KMK <--

    #[test]
    fn wide_bubble_at_the_right_edge_is_pulled_back_on_screen() {
        let placed = place_overlays(&request(vec![bubble(
            "b0",
            rect(0.85, 0.2, 1.0, 0.3),
            "narration box at the edge",
            17.0,
        )]));
        assert_eq!(placed.len(), 1);
        let p = &placed[0];
        assert!(p.x as f32 + p.width as f32 <= 1080.0 - 12.0 + 1.0, "{p:?}");
        assert!(p.clamped, "the box had to move, so it must report clamped");
    }

    #[test]
    fn degenerate_viewport_yields_no_overlays() {
        let mut req = request(vec![bubble("b0", rect(0.1, 0.1, 0.4, 0.3), "halo", 17.0)]);
        req.viewport_width_px = 0.0;
        assert!(place_overlays(&req).is_empty());
        req.viewport_width_px = f32::NAN;
        req.viewport_height_px = 1920.0;
        assert!(place_overlays(&req).is_empty());
    }

    #[test]
    fn text_that_cannot_fit_reports_the_minimum_font() {
        let (font, lines, fits) = fit_text(
            "kata yang sangat panjang sekali dan tidak akan muat di kotak kecil",
            20.0,
            10.0,
            17.0,
            MIN_FONT_SP,
        );
        assert!(!fits);
        assert!((font - MIN_FONT_SP).abs() < 1e-3);
        assert!(!lines.is_empty());
    }

    #[test]
    fn short_text_keeps_the_requested_font() {
        let (font, lines, fits) = fit_text("halo", 400.0, 300.0, 17.0, MIN_FONT_SP);
        assert!(fits);
        assert!((font - 17.0).abs() < 1e-3);
        assert_eq!(lines, vec!["halo".to_string()]);
    }

    #[test]
    fn wrapping_chunks_words_longer_than_a_line() {
        let lines = wrap_text("aaaaaaaaaaaa bb", 4);
        assert_eq!(lines, vec!["aaaa", "aaaa", "aaaa", "bb"]);
    }

    #[test]
    fn json_entry_point_survives_malformed_payloads() {
        assert_eq!(place_overlays_json(""), "[]");
        assert_eq!(place_overlays_json("null"), "[]");
        assert_eq!(place_overlays_json("[1,2,3]"), "[]");
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::image_ops::NormalizedRect;
    use crate::prop::{check, Rng};

    fn random_bubble(r: &mut Rng, idx: usize, text: &str) -> LaidOutBubble {
        let left = r.range(0, 95) as f32 / 100.0;
        let top = r.range(0, 95) as f32 / 100.0;
        let w = r.range(2, 60) as f32 / 100.0;
        let h = r.range(2, 60) as f32 / 100.0;
        let font = r.range(10, 26) as f32;
        LaidOutBubble {
            id: format!("b{idx}"),
            rect: NormalizedRect {
                left,
                top,
                right: (left + w).min(1.0),
                bottom: (top + h).min(1.0),
            },
            lines: vec![text.to_string()],
            font_size_sp: font,
            line_height_sp: font * LINE_HEIGHT_RATIO,
            horizontal_padding_dp: 6.0,
            vertical_padding_dp: 5.0,
        }
    }

    fn random_request(r: &mut Rng) -> OverlayRequest {
        let words = [
            "halo", "dunia", "ini", "sebuah", "kalimat", "panjang", "sekali", "x",
        ];
        let n = r.below(6);
        let bubbles = (0..n)
            .map(|i| {
                let count = 1 + r.below(6);
                let text = (0..count)
                    .map(|_| *r.pick(&words))
                    .collect::<Vec<_>>()
                    .join(" ");
                random_bubble(r, i, &text)
            })
            .collect();
        OverlayRequest {
            bubbles,
            viewport_width_px: r.range(200, 1400) as f32,
            viewport_height_px: r.range(300, 2400) as f32,
            density: r.range(1, 4) as f32,
            font_scale: r.range(70, 160) as f32 / 100.0,
            min_width_dp: MIN_WIDTH_DP,
            max_width_dp: MAX_WIDTH_DP,
            min_font_sp: MIN_FONT_SP,
            inset_px: r.range(0, 40) as f32,
        }
    }

    /// Invariant 1: no overlay is ever painted outside the viewport.
    #[test]
    fn placed_boxes_stay_inside_the_viewport() {
        check(
            "placed_boxes_stay_inside_the_viewport",
            0x00A1_10E7,
            random_request,
            |req| {
                let vw = req.viewport_width_px;
                let vh = req.viewport_height_px;
                let inset = req.inset_px.min((vw.min(vh) - 1.0).max(0.0) / 2.0);
                for p in place_overlays(req) {
                    if p.x as f32 + p.width as f32 > vw - inset + 1.0 {
                        return Err(format!(
                            "right edge out of bounds: {p:?} (vw={vw}, inset={inset})"
                        ));
                    }
                    if p.y as f32 + p.height as f32 > vh - inset + 1.0 {
                        return Err(format!("bottom edge out of bounds: {p:?} (vh={vh})"));
                    }
                    if (p.x as f32) < inset - 1.0 {
                        return Err(format!("left edge out of bounds: {p:?}"));
                    }
                    if (p.y as f32) < inset - 1.0 {
                        return Err(format!("top edge out of bounds: {p:?}"));
                    }
                    if p.width < 0 || p.height < 0 {
                        return Err(format!("negative box: {p:?}"));
                    }
                }
                Ok(())
            },
        );
    }

    /// Invariant 2 + 3: `fits` means what it says, and giving up means the minimum font.
    #[test]
    fn fit_flag_and_minimum_font_are_honest() {
        check(
            "fit_flag_and_minimum_font_are_honest",
            0x2C_0DE,
            |r| {
                (
                    r.range(20, 600) as f32,
                    r.range(10, 600) as f32,
                    r.range(10, 30) as f32,
                    r.below(8),
                )
            },
            |&(width, height, base, words)| {
                let text = (0..words)
                    .map(|i| format!("kata{i}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let (font, lines, fits) = fit_text(&text, width, height, base, MIN_FONT_SP);
                if font < MIN_FONT_SP - 1e-3 || font > base + 1e-3 {
                    return Err(format!("font {font} outside [{MIN_FONT_SP}, {base}]"));
                }
                if !fits {
                    if (font - MIN_FONT_SP).abs() > 1e-3 {
                        return Err(format!("gave up at {font} instead of the minimum"));
                    }
                    return Ok(());
                }
                let line_height = LINE_HEIGHT_RATIO * font;
                let needed = lines.len() as f32 * line_height;
                if needed > height + FIT_EPSILON_PX {
                    return Err(format!("claims to fit but needs {needed} in {height}"));
                }
                let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32
                    * CHAR_WIDTH_RATIO
                    * font;
                if widest > width + FIT_EPSILON_PX {
                    return Err(format!("claims to fit but is {widest} wide in {width}"));
                }
                Ok(())
            },
        );
    }

    /// Invariant 4: the mandated "text fits, or the scale shrinks monotonically" property.
    #[test]
    fn longer_text_never_gets_a_bigger_font() {
        check(
            "longer_text_never_gets_a_bigger_font",
            0x77_1E5,
            |r| {
                (
                    r.range(60, 500) as f32,
                    r.range(20, 400) as f32,
                    r.range(10, 30) as f32,
                    r.below(6),
                    r.below(10),
                )
            },
            |&(width, height, base, short_words, extra_words)| {
                let short = (0..short_words)
                    .map(|i| format!("kata{i}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let long = format!(
                    "{short} {}",
                    (0..extra_words)
                        .map(|i| format!("tambahan{i}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                let (short_font, _, _) = fit_text(&short, width, height, base, MIN_FONT_SP);
                let (long_font, _, _) = fit_text(&long, width, height, base, MIN_FONT_SP);
                if long_font > short_font + 1e-3 {
                    return Err(format!(
                        "longer text got a bigger font: {short_font} -> {long_font} (box {width}x{height})"
                    ));
                }
                Ok(())
            },
        );
    }

    /// Invariant 5: the reported scale is exactly `font_size_sp / requested_font_sp`, and the font
    /// never grows past what the user asked for.
    #[test]
    fn text_scale_is_a_ratio_of_the_requested_font() {
        check(
            "text_scale_is_a_ratio_of_the_requested_font",
            0x3D_9A2,
            random_request,
            |req| {
                let font_scale = req.font_scale.clamp(0.5, 3.0);
                let by_id: std::collections::HashMap<&str, &LaidOutBubble> =
                    req.bubbles.iter().map(|b| (b.id.as_str(), b)).collect();
                for p in place_overlays(req) {
                    if !(0.0..=1.0).contains(&p.text_scale) {
                        return Err(format!("text_scale out of range: {p:?}"));
                    }
                    let requested =
                        (by_id[p.id.as_str()].font_size_sp * font_scale).max(req.min_font_sp);
                    if p.font_size_sp > requested + 1e-3 {
                        return Err(format!(
                            "font {} exceeds requested {requested}: {p:?}",
                            p.font_size_sp
                        ));
                    }
                    let expected = p.font_size_sp / requested.max(f32::MIN_POSITIVE);
                    if (p.text_scale - expected).abs() > 1e-3 {
                        return Err(format!(
                            "text_scale {} != {expected} for {p:?}",
                            p.text_scale
                        ));
                    }
                }
                Ok(())
            },
        );
    }
}
