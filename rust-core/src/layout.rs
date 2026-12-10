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

fn wrap_words(text: &str, max_chars_per_line: usize) -> Vec<String> {
    let limit = max_chars_per_line.max(4);
    let mut lines = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        if current.is_empty() {
            if word_len <= limit {
                current.push_str(word);
            } else {
                // Break extra-long word cleanly so it doesn't overflow narrow vertical manga bubbles.
                let mut chunk = String::new();
                for ch in word.chars() {
                    chunk.push(ch);
                    if chunk.chars().count() >= limit {
                        lines.push(std::mem::take(&mut chunk));
                    }
                }
                if !chunk.is_empty() {
                    current = chunk;
                }
            }
        } else if current.chars().count() + 1 + word_len <= limit {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            if word_len <= limit {
                current.push_str(word);
            } else {
                let mut chunk = String::new();
                for ch in word.chars() {
                    chunk.push(ch);
                    if chunk.chars().count() >= limit {
                        lines.push(std::mem::take(&mut chunk));
                    }
                }
                if !chunk.is_empty() {
                    current = chunk;
                }
            }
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

/// Computes wrapped lines, optimal font size, slight expansion for longer translations,
/// and overlap nudging for a page's speech bubbles.
pub fn compute_bubble_layouts(
    bubbles: &[LayoutInputBubble],
    viewport_width_dp: f32,
    viewport_height_dp: f32,
) -> Vec<LaidOutBubble> {
    let vw = viewport_width_dp.max(240.0);
    let vh = viewport_height_dp.max(320.0);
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
        let user_scale = item.font_scale.clamp(0.7, 1.6);

        let mut chosen_size = 11.0f32 * user_scale;
        let mut chosen_lines = wrap_words(&item.text, (box_w_dp / (chosen_size * 0.56)) as usize);

        // Search largest comfortable font size from 17sp down to 10sp.
        let mut candidate = 17.0f32 * user_scale;
        while candidate >= 10.0 * user_scale {
            let chars_per_line = (box_w_dp / (candidate * 0.56)).floor().max(4.0) as usize;
            let lines = wrap_words(&item.text, chars_per_line);
            let line_h = candidate * 1.24;
            let needed_h = lines.len() as f32 * line_h;
            if needed_h <= box_h_dp {
                chosen_size = candidate;
                chosen_lines = lines;
                break;
            }
            candidate -= 0.75;
        }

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

    // Light vertical overlap resolution so stacked bubbles never obscure one another.
    for i in 0..out.len() {
        for j in (i + 1)..out.len() {
            let a = out[i].rect;
            let b = out[j].rect;
            let x_overlap = a.left < b.right && b.left < a.right;
            let y_overlap = a.top < b.bottom && b.top < a.bottom;
            if x_overlap && y_overlap {
                let shift = (a.bottom - b.top + 0.008).min(0.06);
                let h = out[j].rect.height();
                out[j].rect.top = (out[j].rect.top + shift).min(0.99 - h);
                out[j].rect.bottom = (out[j].rect.top + h).min(0.99);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_indonesian_translation_and_resolves_overlap() {
        let input = vec![
            LayoutInputBubble {
                id: "b1".into(),
                rect: NormalizedRect {
                    left: 0.5,
                    top: 0.1,
                    right: 0.85,
                    bottom: 0.2,
                },
                text: "Apa yang sebenarnya terjadi di kota ini semalam?!".into(),
                font_scale: 1.0,
            },
            LayoutInputBubble {
                id: "b2".into(),
                rect: NormalizedRect {
                    left: 0.52,
                    top: 0.18,
                    right: 0.86,
                    bottom: 0.28,
                },
                text: "Kita harus segera pergi sebelum fajar!".into(),
                font_scale: 1.0,
            },
        ];

        let laid = compute_bubble_layouts(&input, 390.0, 844.0);
        assert_eq!(laid.len(), 2);
        assert!(!laid[0].lines.is_empty());
        assert!(laid[0].font_size_sp >= 9.5);
        assert!(laid[1].rect.top >= laid[0].rect.bottom - 0.03);
    }
}
