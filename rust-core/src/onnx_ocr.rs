//! On-device ONNX OCR (PP-OCR style DB detection + CRNN/CTC recognition) in pure Rust.
//!
//! This is the replacement path for ML Kit Text Recognition in the translate pipeline
//! (OCR on-device -> text only to the LLM -> overlay; page images never leave the phone).
//! Inference runs through `tract-onnx`, a pure-Rust ONNX runtime, so the shipped cdylib
//! gains no extra native `.so` and the same code runs on arm64 Android and on the host
//! for tests/benches. The `onnx-ocr` cargo feature gates the runtime; without it every
//! entry point returns an error and the Kotlin side falls back to ML Kit exactly as
//! before.
//!
//! Model contract (PP-OCRv3/v4 exports, e.g. RapidOCR `*_det_infer.onnx` /
//! `*_rec_infer.onnx` plus the matching `*_dict.txt` charset):
//! * Detection: input `1x3xHxW` f32, ImageNet mean/std, H/W multiples of 32;
//!   output `1x1xHxW` text probability map (DBNet).
//! * Recognition: input `1x3x48xW` f32 normalised to `[-1, 1]`;
//!   output `1xTxC` CTC logits/probabilities, class 0 = blank, then charset order,
//!   with a trailing space class (PaddleOCR convention).
//!
//! Everything except the two `tract` calls is plain, unit-tested Rust: preprocessing,
//! DB post-processing (threshold + connected components + unclip expansion), vertical
//! (manga) crop rotation, CTC greedy decoding and the engine-selection score that
//! mirrors the Kotlin ML Kit sweep (`chars + 2 * CJK chars`), so ONNX and ML Kit
//! results are comparable with the same yardstick.

use crate::image_ops::NormalizedRect;
use serde::{Deserialize, Serialize};

/// Longest detection input side; PP-OCR `limit_side_len` default for comic pages.
pub const DET_LIMIT_SIDE: u32 = 960;
/// Recognition input height (PP-OCR fixed).
pub const REC_HEIGHT: u32 = 48;
/// Recognition input width cap; wider crops are squeezed (PP-OCR behaviour).
pub const REC_MAX_WIDTH: u32 = 320;
/// DB binarisation threshold on the probability map.
pub const DET_THRESHOLD: f32 = 0.3;
/// Minimum mean probability inside a component for it to count as text.
pub const BOX_THRESHOLD: f32 = 0.6;
/// Box expansion factor (DB `unclip_ratio`); axis-aligned approximation.
pub const UNCLIP_RATIO: f32 = 1.5;
/// Hard cap on recognised boxes per page (a dense page stays bounded).
pub const MAX_BOXES: usize = 64;

const DET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const DET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// Where the model files live plus the knobs Kotlin may tune. Paths are plain files
/// (app `filesDir/onnx-ocr/` on Android) so model bytes never cross UniFFI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnnxOcrConfig {
    pub det_model_path: String,
    pub rec_model_path: String,
    pub charset_path: String,
    #[serde(default)]
    pub det_threshold: f32,
    #[serde(default)]
    pub box_threshold: f32,
    #[serde(default)]
    pub max_boxes: i32,
}

impl OnnxOcrConfig {
    fn det_threshold(&self) -> f32 {
        if self.det_threshold > 0.0 && self.det_threshold < 1.0 {
            self.det_threshold
        } else {
            DET_THRESHOLD
        }
    }
    fn box_threshold(&self) -> f32 {
        if self.box_threshold > 0.0 && self.box_threshold < 1.0 {
            self.box_threshold
        } else {
            BOX_THRESHOLD
        }
    }
    fn max_boxes(&self) -> usize {
        if self.max_boxes > 0 {
            (self.max_boxes as usize).min(MAX_BOXES)
        } else {
            MAX_BOXES
        }
    }
}

/// One recognised text block: page-normalised rect, text, mean CTC confidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnnxOcrBlock {
    pub rect: NormalizedRect,
    pub text: String,
    pub confidence: f32,
}

/// Engine-selection score, identical to the Kotlin ML Kit sweep in `PageOcrEngine`:
/// trimmed character count plus twice the CJK character count. Keeping one yardstick
/// is what makes the ONNX-vs-ML-Kit bench (and the runtime fallback decision) honest.
pub fn score_texts<'a>(texts: impl Iterator<Item = &'a str>) -> i64 {
    let mut score = 0i64;
    for text in texts {
        let trimmed = text.trim();
        score += trimmed.chars().count() as i64;
        score += 2 * trimmed
            .chars()
            .filter(|ch| {
                let c = *ch as u32;
                (0x3040..=0x30FF).contains(&c)
                    || (0x4E00..=0x9FFF).contains(&c)
                    || (0xAC00..=0xD7AF).contains(&c)
            })
            .count() as i64;
    }
    score
}

/// Detection input size: longest side capped at [`DET_LIMIT_SIDE`], both sides
/// rounded to a multiple of 32 (DBNet stride), never below 32.
pub fn det_input_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let scale = (DET_LIMIT_SIDE as f32 / w.max(h)).min(1.0);
    let round32 = |v: f32| (((v * scale) / 32.0).round() as u32 * 32).max(32);
    (round32(w), round32(h))
}

#[inline]
fn build_det_lut(channel: usize) -> [f32; 256] {
    let mean = DET_MEAN[channel];
    let inv_std = 1.0 / DET_STD[channel];
    let mut lut = [0.0f32; 256];
    let mut v = 0usize;
    while v < 256 {
        lut[v] = (v as f32 / 255.0 - mean) * inv_std;
        v += 1;
    }
    lut
}

/// RGB image -> detection tensor (NCHW f32, ImageNet normalisation), resized to
/// [`det_input_size`]. Returns `(tensor, input_width, input_height)`.
pub fn preprocess_det(rgb: &image::RgbImage) -> (Vec<f32>, u32, u32) {
    let (src_w, src_h) = (rgb.width(), rgb.height());
    let (iw, ih) = det_input_size(src_w, src_h);
    let owned_buf: Option<Vec<u8>> = if iw == src_w && ih == src_h {
        None
    } else if iw <= src_w && ih <= src_h {
        crate::resample::resample_rgb(rgb.as_raw(), src_w, src_h, iw, ih).or_else(|| {
            Some(
                image::imageops::resize(rgb, iw, ih, image::imageops::FilterType::Triangle)
                    .into_raw(),
            )
        })
    } else {
        Some(
            image::imageops::resize(rgb, iw, ih, image::imageops::FilterType::Triangle).into_raw(),
        )
    };
    let raw: &[u8] = owned_buf.as_deref().unwrap_or_else(|| rgb.as_raw());

    let plane = (iw * ih) as usize;
    let mut tensor = vec![0f32; plane * 3];
    let (p0, rest) = tensor.split_at_mut(plane);
    let (p1, p2) = rest.split_at_mut(plane);
    let lut0 = build_det_lut(0);
    let lut1 = build_det_lut(1);
    let lut2 = build_det_lut(2);

    for (i, px) in raw.as_chunks::<3>().0.iter().enumerate() {
        p0[i] = lut0[px[0] as usize];
        p1[i] = lut1[px[1] as usize];
        p2[i] = lut2[px[2] as usize];
    }
    (tensor, iw, ih)
}

/// One detection component before recognition: pixel rect in probability-map space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetBox {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub mean_prob: f32,
}

/// DB post-processing: threshold the probability map, take 4-connected components,
/// keep those whose mean probability clears `box_threshold`, expand each box by the
/// unclip ratio, and return them in reading order (top-to-bottom, then left-to-right;
/// the caller re-sorts for RTL through the existing region merger).
pub fn db_postprocess(
    prob: &[f32],
    width: u32,
    height: u32,
    det_threshold: f32,
    box_threshold: f32,
    max_boxes: usize,
) -> Vec<DetBox> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || prob.len() < w * h {
        return Vec::new();
    }
    let mut seen = vec![0u8; w * h];
    let mut boxes = Vec::new();
    let mut stack: Vec<(usize, usize, usize)> = Vec::with_capacity(256);
    for sy in 0..h {
        let row_off = sy * w;
        for sx in 0..w {
            let start = row_off + sx;
            if seen[start] != 0 || prob[start] <= det_threshold {
                continue;
            }
            // Flood fill carrying (x, y, idx) directly to avoid per-pixel `% w` / `/ w`.
            let (mut min_x, mut min_y) = (sx, sy);
            let (mut max_x, mut max_y) = (sx, sy);
            let (mut sum, mut count) = (0f64, 0usize);
            stack.clear();
            stack.push((sx, sy, start));
            seen[start] = 1;
            while let Some((x, y, idx)) = stack.pop() {
                if x < min_x { min_x = x; }
                if x > max_x { max_x = x; }
                if y < min_y { min_y = y; }
                if y > max_y { max_y = y; }
                sum += prob[idx] as f64;
                count += 1;
                if x > 0 {
                    let n = idx - 1;
                    if seen[n] == 0 && prob[n] > det_threshold {
                        seen[n] = 1;
                        stack.push((x - 1, y, n));
                    }
                }
                if x + 1 < w {
                    let n = idx + 1;
                    if seen[n] == 0 && prob[n] > det_threshold {
                        seen[n] = 1;
                        stack.push((x + 1, y, n));
                    }
                }
                if y > 0 {
                    let n = idx - w;
                    if seen[n] == 0 && prob[n] > det_threshold {
                        seen[n] = 1;
                        stack.push((x, y - 1, n));
                    }
                }
                if y + 1 < h {
                    let n = idx + w;
                    if seen[n] == 0 && prob[n] > det_threshold {
                        seen[n] = 1;
                        stack.push((x, y + 1, n));
                    }
                }
            }
        if count < 8 {
            continue; // speckle, not a glyph run
        }
        let mean = (sum / count as f64) as f32;
        if mean < box_threshold {
            continue;
        }
        // Unclip: grow the axis-aligned box around its centre.
        let bw = (max_x - min_x + 1) as f32;
        let bh = (max_y - min_y + 1) as f32;
        let grow_x = bw * (UNCLIP_RATIO - 1.0) / 2.0;
        let grow_y = bh * (UNCLIP_RATIO - 1.0) / 2.0;
        boxes.push(DetBox {
            left: (min_x as f32 - grow_x).max(0.0) as u32,
            top: (min_y as f32 - grow_y).max(0.0) as u32,
            right: ((max_x as f32 + grow_x + 1.0) as u32).min(width),
            bottom: ((max_y as f32 + grow_y + 1.0) as u32).min(height),
            mean_prob: mean,
        });
            if boxes.len() >= max_boxes.max(1) {
                break;
            }
        }
        if boxes.len() >= max_boxes.max(1) {
            break;
        }
    }
    boxes.sort_by(|a, b| a.top.cmp(&b.top).then(a.left.cmp(&b.left)));
    boxes
}

/// Crop one detected box out of the page. Tall narrow crops (vertical manga text)
/// are rotated 90 degrees so the recogniser sees a horizontal line; the returned
/// flag says whether that happened (the rect reported to Kotlin stays unrotated).
pub fn crop_box(
    rgb: &image::RgbImage,
    b: &DetBox,
    map_w: u32,
    map_h: u32,
) -> (image::RgbImage, bool) {
    let sx = rgb.width() as f32 / map_w.max(1) as f32;
    let sy = rgb.height() as f32 / map_h.max(1) as f32;
    let x = ((b.left as f32 * sx) as u32).min(rgb.width().saturating_sub(1));
    let y = ((b.top as f32 * sy) as u32).min(rgb.height().saturating_sub(1));
    let w = (((b.right - b.left) as f32 * sx) as u32)
        .max(1)
        .min(rgb.width() - x);
    let h = (((b.bottom - b.top) as f32 * sy) as u32)
        .max(1)
        .min(rgb.height() - y);
    let crop = image::imageops::crop_imm(rgb, x, y, w, h).to_image();
    if h > w.saturating_mul(3) / 2 && h >= 24 {
        (image::imageops::rotate90(&crop), true)
    } else {
        (crop, false)
    }
}

/// Recognition tensor for one crop: height [`REC_HEIGHT`], width proportional and
/// capped at [`REC_MAX_WIDTH`], values in `[-1, 1]`, right-padded with the
/// normalised white value. Returns `(tensor, width)`.
pub fn preprocess_rec(crop: &image::RgbImage) -> (Vec<f32>, u32) {
    let (cw, ch) = (crop.width(), crop.height());
    let ratio = cw as f32 / ch.max(1) as f32;
    let width = ((REC_HEIGHT as f32 * ratio).ceil() as u32).clamp(8, REC_MAX_WIDTH);
    let owned_buf: Option<Vec<u8>> = if width == cw && REC_HEIGHT == ch {
        None
    } else if width <= cw && REC_HEIGHT <= ch {
        crate::resample::resample_rgb(crop.as_raw(), cw, ch, width, REC_HEIGHT).or_else(|| {
            Some(
                image::imageops::resize(crop, width, REC_HEIGHT, image::imageops::FilterType::Triangle)
                    .into_raw(),
            )
        })
    } else {
        Some(
            image::imageops::resize(crop, width, REC_HEIGHT, image::imageops::FilterType::Triangle)
                .into_raw(),
        )
    };
    let raw: &[u8] = owned_buf.as_deref().unwrap_or_else(|| crop.as_raw());

    let mut lut = [0.0f32; 256];
    let mut v = 0usize;
    while v < 256 {
        lut[v] = v as f32 / 127.5 - 1.0;
        v += 1;
    }

    let plane = (REC_HEIGHT * REC_MAX_WIDTH) as usize;
    // Pad value: normalised white (1.0), matching PP-OCR's padding of the canvas.
    let mut tensor = vec![1f32; plane * 3];
    let (p0, rest) = tensor.split_at_mut(plane);
    let (p1, p2) = rest.split_at_mut(plane);
    let w_usize = width as usize;
    let stride = REC_MAX_WIDTH as usize;
    let src_row_bytes = w_usize * 3;
    for y in 0..REC_HEIGHT as usize {
        let src_row = &raw[y * src_row_bytes..(y + 1) * src_row_bytes];
        let dst_off = y * stride;
        let d0 = &mut p0[dst_off..dst_off + w_usize];
        let d1 = &mut p1[dst_off..dst_off + w_usize];
        let d2 = &mut p2[dst_off..dst_off + w_usize];
        for (x, px) in src_row.as_chunks::<3>().0.iter().enumerate() {
            d0[x] = lut[px[0] as usize];
            d1[x] = lut[px[1] as usize];
            d2[x] = lut[px[2] as usize];
        }
    }
    (tensor, REC_MAX_WIDTH)
}

/// Parse a PaddleOCR charset file: one character per line. Class 0 is the CTC
/// blank and the final class is a space, per the PP-OCR export convention; both
/// are added here so callers pass the raw dict file contents.
pub fn parse_charset(dict_text: &str) -> Vec<char> {
    let mut charset = vec!['\0']; // blank placeholder at index 0
    for line in dict_text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(ch) = line.chars().next() {
            charset.push(ch);
        }
    }
    charset.push(' ');
    charset
}

/// CTC greedy decode of `logits` shaped `[time][classes]` (row-major). Accepts raw
/// logits or probabilities (softmax is applied only when values fall outside
/// `[0, 1]` or rows do not sum to ~1). Returns text and mean winning probability.
pub fn ctc_decode(logits: &[f32], time: usize, classes: usize, charset: &[char]) -> (String, f32) {
    if time == 0 || classes == 0 || logits.len() < time * classes {
        return (String::new(), 0.0);
    }
    let mut text = String::new();
    let (mut conf_sum, mut conf_count) = (0f64, 0usize);
    let mut prev = usize::MAX;
    for t in 0..time {
        let row = &logits[t * classes..(t + 1) * classes];
        let (best, &best_val) = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or((0, &0.0));
        let prob = if (0.0..=1.0).contains(&best_val) {
            best_val as f64
        } else {
            let max = row.iter().cloned().fold(f32::MIN, f32::max);
            let denom: f64 = row.iter().map(|v| ((v - max) as f64).exp()).sum();
            if denom > 0.0 {
                ((best_val - max) as f64).exp() / denom
            } else {
                0.0
            }
        };
        if best != 0 && best != prev {
            if let Some(&ch) = charset.get(best) {
                if ch != '\0' {
                    text.push(ch);
                    conf_sum += prob;
                    conf_count += 1;
                }
            }
        }
        prev = best;
    }
    let confidence = if conf_count > 0 {
        (conf_sum / conf_count as f64) as f32
    } else {
        0.0
    };
    (text.trim().to_string(), confidence)
}

/// Recognise one encoded page image (JPEG/PNG/WebP bytes, same input ML Kit gets).
/// `Err` means "fall back to ML Kit" — missing model, disabled feature, decode
/// failure — never a panic across the bridge.
pub fn recognize_page(
    image_bytes: &[u8],
    config: &OnnxOcrConfig,
) -> Result<Vec<OnnxOcrBlock>, String> {
    let rgb = image::load_from_memory(image_bytes)
        .map_err(|e| format!("decode-failed: {e}"))?
        .to_rgb8();
    recognize_rgb(&rgb, config)
}

/// Batch form: one call carries a whole chapter window, results stay in request
/// order and a failing page yields `Err` for that page only.
pub fn recognize_pages_batch(
    pages: &[Vec<u8>],
    config: &OnnxOcrConfig,
) -> Vec<Result<Vec<OnnxOcrBlock>, String>> {
    pages.iter().map(|p| recognize_page(p, config)).collect()
}

#[cfg(feature = "onnx-ocr")]
mod runtime {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use tract_onnx::prelude::*;

    type Model = TypedRunnableModel<Graph<TypedFact, Box<dyn TypedOp>>>;

    fn model_cache() -> &'static Mutex<HashMap<String, Model>> {
        static CACHE: OnceLock<Mutex<HashMap<String, Model>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn load_model(path: &str, input_shape: &[usize]) -> Result<Model, String> {
        if let Some(model) = model_cache()
            .lock()
            .map_err(|_| "model cache poisoned".to_string())?
            .get(path)
        {
            return Ok(model.clone());
        }
        // Paddle2ONNX exports name dynamic dims `p2o.DynamicDimension.N`
        // (RapidOCR ModelScope exports: `DynamicDimension.N`), whose dots
        // tract's symbol parser rejects. Rewrite them in-place (same byte
        // length, protobuf stays valid) to plain symbols before parsing.
        let mut bytes = std::fs::read(path).map_err(|e| format!("model-read {path}: {e}"))?;
        for (needle, replacement) in [
            (&b"p2o.DynamicDimension."[..], &b"dyn__________________"[..]),
            (&b"DynamicDimension."[..], &b"dyn______________"[..]),
        ] {
            if bytes.len() >= needle.len() {
                for i in 0..=bytes.len() - needle.len() {
                    if &bytes[i..i + needle.len()] == needle {
                        bytes[i..i + needle.len()].copy_from_slice(replacement);
                    }
                }
            }
        }
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(bytes))
            .map_err(|e| format!("model-load {path}: {e}"))?
            .with_input_fact(0, f32::fact(input_shape).into())
            .map_err(|e| format!("model-fact {path}: {e}"))?
            .into_optimized()
            .map_err(|e| format!("model-opt {path}: {e}"))?
            .into_runnable()
            .map_err(|e| format!("model-run {path}: {e}"))?;
        model_cache()
            .lock()
            .map_err(|_| "model cache poisoned".to_string())?
            .insert(path.to_string(), model.clone());
        Ok(model)
    }

    fn run(
        model: &Model,
        tensor: Vec<f32>,
        shape: &[usize],
    ) -> Result<(Vec<f32>, Vec<usize>), String> {
        let input = Tensor::from_shape(shape, &tensor).map_err(|e| format!("tensor: {e}"))?;
        let outputs = model
            .run(tvec!(input.into()))
            .map_err(|e| format!("inference: {e}"))?;
        let out = outputs
            .first()
            .ok_or_else(|| "inference: no output".to_string())?;
        let shape = out.shape().to_vec();
        let data = out
            .as_slice::<f32>()
            .map_err(|e| format!("output: {e}"))?
            .to_vec();
        Ok((data, shape))
    }

    pub fn recognize_rgb(
        rgb: &image::RgbImage,
        config: &OnnxOcrConfig,
    ) -> Result<Vec<OnnxOcrBlock>, String> {
        let charset_text = std::fs::read_to_string(&config.charset_path)
            .map_err(|e| format!("charset {}: {e}", config.charset_path))?;
        let charset = parse_charset(&charset_text);

        let (det_tensor, iw, ih) = preprocess_det(rgb);
        let det_model = load_model(&config.det_model_path, &[1, 3, ih as usize, iw as usize])?;
        let (prob, shape) = run(&det_model, det_tensor, &[1, 3, ih as usize, iw as usize])?;
        let (map_h, map_w) = match shape.as_slice() {
            [1, 1, h, w] => (*h as u32, *w as u32),
            _ => (ih, iw),
        };
        let boxes = db_postprocess(
            &prob,
            map_w,
            map_h,
            config.det_threshold(),
            config.box_threshold(),
            config.max_boxes(),
        );
        if boxes.is_empty() {
            return Ok(Vec::new());
        }
        let rec_model = load_model(
            &config.rec_model_path,
            &[1, 3, REC_HEIGHT as usize, REC_MAX_WIDTH as usize],
        )?;
        let mut blocks = Vec::with_capacity(boxes.len());
        for b in &boxes {
            let (crop, _rotated) = crop_box(rgb, b, map_w, map_h);
            let (tensor, width) = preprocess_rec(&crop);
            let (logits, shape) = run(
                &rec_model,
                tensor,
                &[1, 3, REC_HEIGHT as usize, width as usize],
            )?;
            let (time, classes) = match shape.as_slice() {
                [1, t, c] => (*t, *c),
                [t, c] => (*t, *c),
                _ => continue,
            };
            let (text, confidence) = ctc_decode(&logits, time, classes, &charset);
            if text.trim().chars().count() < 2 {
                continue; // same single-glyph SFX floor as the region merger
            }
            blocks.push(OnnxOcrBlock {
                rect: NormalizedRect {
                    left: b.left as f32 / map_w as f32,
                    top: b.top as f32 / map_h as f32,
                    right: b.right as f32 / map_w as f32,
                    bottom: b.bottom as f32 / map_h as f32,
                },
                text,
                confidence,
            });
        }
        Ok(blocks)
    }
}

#[cfg(feature = "onnx-ocr")]
fn recognize_rgb(
    rgb: &image::RgbImage,
    config: &OnnxOcrConfig,
) -> Result<Vec<OnnxOcrBlock>, String> {
    runtime::recognize_rgb(rgb, config)
}

#[cfg(not(feature = "onnx-ocr"))]
fn recognize_rgb(
    _rgb: &image::RgbImage,
    _config: &OnnxOcrConfig,
) -> Result<Vec<OnnxOcrBlock>, String> {
    Err("onnx-ocr feature disabled".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_size_caps_and_rounds_to_32() {
        assert_eq!(det_input_size(800, 1200), (640, 960));
        assert_eq!(det_input_size(100, 100), (96, 96));
        assert_eq!(det_input_size(1, 1), (32, 32));
        let (w, h) = det_input_size(4000, 500);
        assert_eq!(w % 32, 0);
        assert_eq!(h % 32, 0);
        assert!(w <= DET_LIMIT_SIDE);
    }

    #[test]
    fn preprocess_det_normalises() {
        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([255, 0, 128]));
        let (tensor, w, h) = preprocess_det(&img);
        assert_eq!((w, h), (64, 64));
        assert_eq!(tensor.len(), 64 * 64 * 3);
        let expect_r = (1.0 - DET_MEAN[0]) / DET_STD[0];
        assert!((tensor[0] - expect_r).abs() < 1e-6);
    }

    #[test]
    fn db_postprocess_finds_two_boxes_and_drops_speckle() {
        let (w, h) = (100u32, 80u32);
        let mut prob = vec![0.05f32; (w * h) as usize];
        let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, v: f32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    prob[(y * w + x) as usize] = v;
                }
            }
        };
        fill(10, 10, 40, 20, 0.9);
        fill(50, 50, 90, 62, 0.85);
        fill(0, 70, 2, 72, 0.95); // 4px speckle at threshold edge
        fill(60, 5, 80, 15, 0.4); // above det, below box threshold
        let boxes = db_postprocess(&prob, w, h, DET_THRESHOLD, BOX_THRESHOLD, MAX_BOXES);
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].top < boxes[1].top);
        assert!(boxes[0].left <= 10 && boxes[0].right >= 40); // unclip grew it
        assert!(boxes.iter().all(|b| b.mean_prob >= BOX_THRESHOLD));
    }

    #[test]
    fn ctc_decode_collapses_repeats_and_skips_blank() {
        let charset = parse_charset("あ\nい\nう");
        assert_eq!(charset, vec!['\0', 'あ', 'い', 'う', ' ']);
        // time steps: あ あ blank い blank う う  -> あいう
        let classes = charset.len();
        let mut logits = vec![0.01f32; 7 * classes];
        for (t, best) in [1usize, 1, 0, 2, 0, 3, 3].iter().enumerate() {
            logits[t * classes + best] = 0.9;
        }
        let (text, conf) = ctc_decode(&logits, 7, classes, &charset);
        assert_eq!(text, "あいう");
        assert!((conf - 0.9).abs() < 1e-6);
    }

    #[test]
    fn ctc_decode_handles_raw_logits() {
        let charset = parse_charset("a\nb");
        let classes = charset.len();
        let mut logits = vec![-5f32; 2 * classes];
        logits[1] = 5.0;
        logits[classes + 2] = 5.0;
        let (text, conf) = ctc_decode(&logits, 2, classes, &charset);
        assert_eq!(text, "ab");
        assert!(conf > 0.99);
    }

    #[test]
    fn score_matches_kotlin_sweep() {
        // "あいう" = 3 chars + 2*3 CJK bonus; "hello" = 5.
        assert_eq!(score_texts(["あいう", "hello"].into_iter()), 9 + 5);
        assert_eq!(score_texts(["  "].into_iter()), 0);
    }

    #[test]
    fn vertical_crop_rotates() {
        let img = image::RgbImage::from_pixel(200, 400, image::Rgb([255, 255, 255]));
        let tall = DetBox {
            left: 90,
            top: 50,
            right: 110,
            bottom: 350,
            mean_prob: 0.9,
        };
        let (crop, rotated) = crop_box(&img, &tall, 200, 400);
        assert!(rotated);
        assert!(crop.width() > crop.height());
        let wide = DetBox {
            left: 10,
            top: 10,
            right: 190,
            bottom: 40,
            mean_prob: 0.9,
        };
        let (_, rotated) = crop_box(&img, &wide, 200, 400);
        assert!(!rotated);
    }

    #[test]
    fn rec_tensor_shape_and_range() {
        let crop = image::RgbImage::from_pixel(120, 40, image::Rgb([0, 128, 255]));
        let (tensor, width) = preprocess_rec(&crop);
        assert_eq!(width, REC_MAX_WIDTH);
        assert_eq!(tensor.len(), 3 * (REC_HEIGHT * REC_MAX_WIDTH) as usize);
        assert!(tensor.iter().all(|v| (-1.0..=1.0).contains(v)));
    }

    #[test]
    fn missing_model_is_an_error_not_a_panic() {
        let config = OnnxOcrConfig {
            det_model_path: "/nonexistent/det.onnx".into(),
            rec_model_path: "/nonexistent/rec.onnx".into(),
            charset_path: "/nonexistent/dict.txt".into(),
            det_threshold: 0.0,
            box_threshold: 0.0,
            max_boxes: 0,
        };
        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([255, 255, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert!(recognize_page(png.get_ref(), &config).is_err());
        let batch = recognize_pages_batch(&[png.into_inner()], &config);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].is_err());
    }

    #[cfg(test)]
    mod prop_tests {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            /// CTC output never contains the blank placeholder and is never longer
            /// than the number of time steps.
            #[test]
            fn ctc_output_is_bounded(
                steps in proptest::collection::vec(0usize..6, 0..40),
            ) {
                let charset = parse_charset("a\nb\nc\nd");
                let classes = charset.len();
                let mut logits = vec![0.01f32; steps.len() * classes];
                for (t, best) in steps.iter().enumerate() {
                    logits[t * classes + best % classes] = 0.9;
                }
                let (text, _) = ctc_decode(&logits, steps.len(), classes, &charset);
                prop_assert!(!text.contains('\0'));
                prop_assert!(text.chars().count() <= steps.len());
            }

            /// DB boxes always stay inside the probability map.
            #[test]
            fn db_boxes_stay_in_bounds(
                seed in proptest::collection::vec(0.0f32..1.0, 64 * 48),
            ) {
                let boxes = db_postprocess(&seed, 64, 48, DET_THRESHOLD, BOX_THRESHOLD, MAX_BOXES);
                for b in boxes {
                    prop_assert!(b.right <= 64 && b.bottom <= 48);
                    prop_assert!(b.left < b.right && b.top < b.bottom);
                }
            }
        }
    }
}
