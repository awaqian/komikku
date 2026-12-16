use crate::image_ops::NormalizedRect;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutInputBubble {
    pub id: String,
    pub rect: NormalizedRect,
    pub text: String,
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
}

fn default_font_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaidOutBubble {
    pub id: String,
    pub rect: NormalizedRect,
    pub lines: Vec<String>,
    pub font_size_sp: f32,
    pub line_height_sp: f32,
    pub horizontal_padding_dp: f32,
    pub vertical_padding_dp: f32,
}

fn push_word_or_chunks(
    word: &str,
    limit: usize,
    lines: &mut Vec<String>,
    current: &mut String,
    current_chars: &mut usize,
) {
    let word_chars = word.chars().count();
    if word_chars <= limit {
        current.push_str(word);
        *current_chars = word_chars;
        return;
    }

    // Break extra-long word cleanly so it doesn't overflow narrow vertical manga bubbles.
    let mut chunk = String::new();
    let mut chunk_chars = 0usize;
    for ch in word.chars() {
        chunk.push(ch);
        chunk_chars += 1;
        if chunk_chars >= limit {
            lines.push(std::mem::take(&mut chunk));
            chunk_chars = 0;
        }
    }
    if !chunk.is_empty() {
        *current = chunk;
        *current_chars = chunk_chars;
    } else {
        *current_chars = 0;
    }
}

/// Zero-allocation line counter matching [`wrap_words`] exactly.
#[inline]
fn count_wrapped_lines(word_lens: &[usize], max_chars_per_line: usize) -> usize {
    let limit = max_chars_per_line.max(4);
    let mut lines = 0usize;
    let mut current_chars = 0usize;

    for &word_len in word_lens {
        if current_chars == 0 {
            if word_len <= limit {
                current_chars = word_len;
            } else {
                lines += word_len / limit;
                current_chars = word_len % limit;
            }
        } else if current_chars + 1 + word_len <= limit {
            current_chars += 1 + word_len;
        } else {
            lines += 1;
            if word_len <= limit {
                current_chars = word_len;
            } else {
                lines += word_len / limit;
                current_chars = word_len % limit;
            }
        }
    }
    if current_chars > 0 {
        lines += 1;
    }
    lines.max(1)
}

fn wrap_words(text: &str, max_chars_per_line: usize) -> Vec<String> {
    let limit = max_chars_per_line.max(4);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0usize;

    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        if current.is_empty() {
            push_word_or_chunks(word, limit, &mut lines, &mut current, &mut current_chars);
        } else if current_chars + 1 + word_len <= limit {
            current.push(' ');
            current.push_str(word);
            current_chars += 1 + word_len;
        } else {
            lines.push(std::mem::take(&mut current));
            current_chars = 0;
            push_word_or_chunks(word, limit, &mut lines, &mut current, &mut current_chars);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn sanitize_finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Computes wrapped lines, optimal font size, slight expansion for longer translations,
/// and overlap nudging for a page's speech bubbles.
pub fn compute_bubble_layouts(
    bubbles: &[LayoutInputBubble],
    viewport_width_dp: f32,
    viewport_height_dp: f32,
) -> Vec<LaidOutBubble> {
    let vw = sanitize_finite(viewport_width_dp, 360.0).max(240.0);
    let vh = sanitize_finite(viewport_height_dp, 640.0).max(320.0);
    let h_pad = 6.0f32;
    let v_pad = 5.0f32;

    let mut out = Vec::with_capacity(bubbles.len());

    for item in bubbles {
        let mut rect = item.rect.clamped();
        // Ensure minimum legible overlay box for tiny OCR spans.
        if rect.width() < 0.14 {
            let cx = (rect.left + rect.right) * 0.5;
            rect.left = (cx - 0.07).max(0.01);
            rect.right = (cx + 0.07).min(0.99);
        }
        if rect.height() < 0.055 {
            let cy = (rect.top + rect.bottom) * 0.5;
            rect.top = (cy - 0.0275).max(0.01);
            rect.bottom = (cy + 0.0275).min(0.99);
        }

        let box_w_dp = (rect.width() * vw - h_pad * 2.0).max(28.0);
        let box_h_dp = (rect.height() * vh - v_pad * 2.0).max(20.0);
        let user_scale = sanitize_finite(item.font_scale, 1.0).clamp(0.7, 1.6);

        let min_size = 10.0f32 * user_scale;
        let mut chosen_size = min_size;

        // Precompute word char lengths once (stack-allocated for typical bubbles)
        // so font-size search allocates zero Strings and `wrap_words` runs only once.
        let mut stack_lens = [0usize; 64];
        let mut stack_n = 0usize;
        let mut heap_lens: Vec<usize> = Vec::new();
        let is_ascii = item.text.is_ascii();
        for word in item.text.split_whitespace() {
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

        // Search largest comfortable font size from 17sp down to 10sp.
        let mut candidate = 17.0f32 * user_scale;
        while candidate >= min_size {
            let chars_per_line = (box_w_dp / (candidate * 0.56)).floor().max(4.0) as usize;
            let line_count = count_wrapped_lines(word_lens, chars_per_line);
            let line_h = candidate * 1.24;
            let needed_h = line_count as f32 * line_h;
            if needed_h <= box_h_dp {
                chosen_size = candidate;
                break;
            }
            candidate -= 0.75;
        }
        let chosen_lines = wrap_words(
            &item.text,
            (box_w_dp / (chosen_size * 0.56)).floor().max(4.0) as usize,
        );

        let line_height = chosen_size * 1.24;
        let needed_total_h_dp = chosen_lines.len() as f32 * line_height + v_pad * 2.0;
        let needed_norm_h = needed_total_h_dp / vh;
        if needed_norm_h > rect.height() {
            let extra = (needed_norm_h - rect.height()).min(0.12);
            let half = extra * 0.5;
            rect.top = (rect.top - half).max(0.01);
            rect.bottom = (rect.bottom + half).min(0.99);
        }

        out.push(LaidOutBubble {
            id: item.id.clone(),
            rect: rect.clamped(),
            lines: chosen_lines,
            font_size_sp: chosen_size,
            line_height_sp: line_height,
            horizontal_padding_dp: h_pad,
            vertical_padding_dp: v_pad,
        });
    }

    // Vertical overlap resolution so stacked bubbles never obscure one another.
    //
    // Moving a box down can put it back under a box that an earlier pair already
    // checked, so this sweeps to a fixed point instead of running once. Each box may
    // travel at most `OVERLAP_MAX_SHIFT` from where the text fit put it: past that the
    // translation is closer to its neighbour's bubble than to its own, and a nudge that
    // keeps it legible beats a box that teleports across the page. When the page is too
    // crowded for both constraints the box stops at its limit and the overlap stays.
    const OVERLAP_GAP: f32 = 0.008;
    const OVERLAP_MAX_SHIFT: f32 = 0.35;
    const OVERLAP_PASSES: usize = 8;

    let origin_top: Vec<f32> = out.iter().map(|b| b.rect.top).collect();
    for _ in 0..OVERLAP_PASSES {
        let mut moved = false;
        for i in 0..out.len() {
            for j in (i + 1)..out.len() {
                let a = out[i].rect;
                let b = out[j].rect;
                let x_overlap = a.left < b.right && b.left < a.right;
                let y_overlap = a.top < b.bottom && b.top < a.bottom;
                if !(x_overlap && y_overlap) {
                    continue;
                }
                let h = b.height().min(0.98);
                let page_limit = (0.99 - h).max(0.01);
                let budget_limit = origin_top[j] + OVERLAP_MAX_SHIFT;
                let target = (a.bottom + OVERLAP_GAP).min(page_limit).min(budget_limit);
                if target <= b.top + 1e-6 {
                    continue;
                }
                out[j].rect.top = target;
                out[j].rect.bottom = (target + h).min(0.99);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bubble(
        id: &str,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        text: &str,
    ) -> LayoutInputBubble {
        LayoutInputBubble {
            id: id.into(),
            rect: NormalizedRect {
                left,
                top,
                right,
                bottom,
            },
            text: text.into(),
            font_scale: 1.0,
        }
    }

    #[test]
    fn wraps_long_indonesian_translation_and_resolves_overlap() {
        let input = vec![
            sample_bubble(
                "b1",
                0.5,
                0.1,
                0.85,
                0.2,
                "Apa yang sebenarnya terjadi di kota ini semalam?!",
            ),
            sample_bubble(
                "b2",
                0.52,
                0.18,
                0.86,
                0.28,
                "Kita harus segera pergi sebelum fajar!",
            ),
        ];

        let laid = compute_bubble_layouts(&input, 390.0, 844.0);
        assert_eq!(laid.len(), 2);
        assert!(!laid[0].lines.is_empty());
        assert!(laid[0].font_size_sp >= 9.5);
        assert!(laid[1].rect.top >= laid[0].rect.bottom - 0.03);
    }

    /// Found by `layout_outputs_do_not_overlap` (seed 253373244, case 0).
    ///
    /// `b0` is a tall bubble whose text forces the box down to 0.797; `b1` sat at 0.527
    /// and needed to travel 0.278 to clear it, but the old pass capped every shift at
    /// 0.06 and ran a single sweep, so `b1` landed on 0.587 — still covering `b0`. The
    /// overlay then drew one translation on top of the other.
    #[test]
    fn deep_overlap_is_cleared_instead_of_nudged_by_six_percent() {
        let input = vec![
            sample_bubble(
                "b0",
                0.352,
                0.0,
                0.559,
                0.797,
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ),
            sample_bubble("b1", 0.553, 0.527, 0.868, 0.602, "halo"),
        ];

        let out = compute_bubble_layouts(&input, 290.0, 755.0);
        assert_eq!(out.len(), 2);
        let (a, b) = (out[0].rect, out[1].rect);
        assert!(
            b.top >= a.bottom - 1e-4,
            "b1 must clear b0: b0.bottom={}, b1.top={}",
            a.bottom,
            b.top
        );
        assert!(b.bottom <= 0.99 + 1e-4);
    }

    #[test]
    fn empty_input_returns_empty_and_blank_text_produces_single_empty_line() {
        assert!(compute_bubble_layouts(&[], 390.0, 844.0).is_empty());

        let blank = vec![sample_bubble("empty", 0.2, 0.2, 0.5, 0.3, "   \n\t ")];
        let out = compute_bubble_layouts(&blank, 390.0, 844.0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].lines, vec![""]);
    }

    #[test]
    fn expands_tiny_rect_to_minimum_legible_dimensions() {
        let tiny = vec![sample_bubble("tiny", 0.5, 0.5, 0.51, 0.51, "Hai!")];
        let out = compute_bubble_layouts(&tiny, 390.0, 844.0);
        assert!(out[0].rect.width() >= 0.139);
        assert!(out[0].rect.height() >= 0.054);
    }

    #[test]
    fn breaks_extra_long_word_cleanly_and_handles_unicode() {
        let lines = wrap_words("supercalifragilisticexpialidocious", 8);
        assert!(lines.len() >= 4);
        assert!(lines.iter().all(|l| l.chars().count() <= 8));

        let unicode = wrap_words("これはテストの長い日本語メッセージです", 6);
        assert!(unicode.len() >= 3);
        assert!(unicode.iter().all(|l| l.chars().count() <= 6));
    }

    #[test]
    fn sanitizes_nan_and_clamps_font_scale_and_tall_overlap_boxes() {
        let mut b1 = sample_bubble("nan", f32::NAN, -1.0, 0.4, 0.95, "Teks panjang");
        b1.font_scale = f32::NAN;
        let mut b2 = sample_bubble("tall", 0.1, 0.1, 0.4, 0.98, "Teks kedua");
        b2.font_scale = 99.0;

        let out = compute_bubble_layouts(&[b1, b2], f32::NAN, -100.0);
        assert_eq!(out.len(), 2);
        for b in &out {
            assert!(b.font_size_sp.is_finite());
            assert!(b.line_height_sp.is_finite());
            assert!(b.rect.left >= 0.0 && b.rect.top >= 0.0);
            assert!(b.rect.right <= 1.0 && b.rect.bottom <= 1.0);
            assert!(b.rect.top <= b.rect.bottom);
        }
        assert!((out[1].font_size_sp - 17.0 * 1.6).abs() < 0.01);
    }
}
