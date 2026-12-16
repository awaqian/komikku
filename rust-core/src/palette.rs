//! Dominant colour extraction for cover thumbnails.
//!
//! `MangaCoverMetadata` currently asks androidx `Palette` for two things: the dominant swatch (the
//! library grid tints each card with it) and the swatch's `titleTextColor`. `Palette` is a general
//! purpose colour-quantisation library — it builds a `ColorCutQuantizer`, allocates a list of
//! `Swatch` objects, scores them for vibrancy, and runs its own downscaling pass before any of that.
//! For the dominant colour specifically, all of that is more machinery than the question needs:
//! "which 5-bit-per-channel bucket contains the most opaque pixels, and what is their mean?"
//!
//! That question is a histogram, which is exactly what this module is. It runs in two linear passes
//! over an `IntArray` the caller already has (the cover bitmap is decoded and subsampled anyway),
//! allocates one `[u32; 32768]` counter table, and is deterministic — the same pixels always give
//! the same colour, on every device, which is not true of `Palette`'s `ResizeBitmapTask` path.
//!
//! The vibrancy scoring (`palette.getBestColor()`) deliberately stays on `Palette`; see
//! `RUST50-REPORT-reader.md`.
//!
//! Invariants (see `prop_tests`):
//! 1. Permutation invariance: shuffling the pixel array cannot change the result.
//! 2. Fully transparent pixels (`alpha < 125`) never influence the result.
//! 3. The result is opaque and each channel is within the winning bucket's 8-value band of the
//!    bucket mean, so the colour actually occurs in the image.
//! 4. A single-colour image yields exactly that colour.
//! 5. An empty or fully transparent image yields `None`, never a default like black.

/// Pixels with an alpha below this are ignored, mirroring androidx `Palette`'s default filter's
/// intent (a nearly invisible pixel should not decide a card's tint).
pub const MIN_ALPHA: u8 = 125;

/// Bits kept per channel when bucketing. 5 bits => 32 buckets per channel => 32768 buckets.
pub const BUCKET_BITS: u32 = 5;
const BUCKETS: usize = 1 << (BUCKET_BITS * 3);
const CHANNEL_SHIFT: u32 = 8 - BUCKET_BITS;
/// Half of a bucket's value range; the bucket mean can never be further than this from any member.
#[cfg(test)]
const BUCKET_HALF_SPAN: i32 = (1 << CHANNEL_SHIFT) - 1;

#[inline]
fn bucket_key(argb: u32) -> usize {
    let r = (argb >> 16) & 0xFF;
    let g = (argb >> 8) & 0xFF;
    let b = argb & 0xFF;
    let r = (r >> CHANNEL_SHIFT) as usize;
    let g = (g >> CHANNEL_SHIFT) as usize;
    let b = (b >> CHANNEL_SHIFT) as usize;
    (r << (BUCKET_BITS * 2)) | (g << BUCKET_BITS) | b
}

/// The most populous 5-bit colour bucket of `pixels`, as an opaque ARGB int.
///
/// Ties are broken toward the lowest bucket key, so the result does not depend on pixel order.
/// Returns `None` when every pixel is below [`MIN_ALPHA`] (or the slice is empty).
#[derive(Debug, Clone, Copy, Default)]
struct BucketAcc {
    count: u32,
    sum_r: u32,
    sum_g: u32,
    sum_b: u32,
}

struct PaletteScratch {
    buckets: Box<[BucketAcc; BUCKETS]>,
    touched: Vec<u16>,
}

thread_local! {
    static PALETTE_SCRATCH: std::cell::RefCell<PaletteScratch> = std::cell::RefCell::new(
        PaletteScratch {
            buckets: vec![BucketAcc::default(); BUCKETS]
                .into_boxed_slice()
                .try_into()
                .unwrap(),
            touched: Vec::with_capacity(1024),
        }
    );
}

/// Safe pixel count ceiling for single-pass `u32` channel sums (`u32::MAX / 255 = 16,843,009`).
const SINGLE_PASS_MAX_PIXELS: usize = 16_000_000;

pub fn dominant_color_argb(pixels: &[u32]) -> Option<u32> {
    if pixels.is_empty() {
        return None;
    }

    if pixels.len() <= SINGLE_PASS_MAX_PIXELS {
        return PALETTE_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let PaletteScratch { buckets, touched } = &mut *scratch;
            touched.clear();
            for &argb in pixels {
                if (argb >> 24) < MIN_ALPHA as u32 {
                    continue;
                }
                let r = (argb >> 16) & 0xFF;
                let g = (argb >> 8) & 0xFF;
                let b = argb & 0xFF;
                let key = (((r >> CHANNEL_SHIFT) as usize) << (BUCKET_BITS * 2))
                    | (((g >> CHANNEL_SHIFT) as usize) << BUCKET_BITS)
                    | ((b >> CHANNEL_SHIFT) as usize);
                let slot = &mut buckets[key];
                if slot.count == 0 {
                    touched.push(key as u16);
                }
                slot.count += 1;
                slot.sum_r += r;
                slot.sum_g += g;
                slot.sum_b += b;
            }
            if touched.is_empty() {
                return None;
            }
            let mut best_key = usize::MAX;
            let mut best = BucketAcc::default();
            for &k in touched.iter() {
                let key = k as usize;
                let acc = buckets[key];
                buckets[key] = BucketAcc::default();
                if acc.count > best.count || (acc.count == best.count && key < best_key) {
                    best = acc;
                    best_key = key;
                }
            }
            touched.clear();
            let n = best.count.max(1);
            let r = best.sum_r / n;
            let g = best.sum_g / n;
            let b = best.sum_b / n;
            Some(0xFF00_0000 | (r << 16) | (g << 8) | b)
        });
    }

    // Fallback for >16 MP buffers where u32 channel sums could overflow.
    let mut counts = vec![0u32; BUCKETS];
    let mut opaque = 0u32;
    for &argb in pixels {
        if (argb >> 24) < MIN_ALPHA as u32 {
            continue;
        }
        counts[bucket_key(argb)] += 1;
        opaque += 1;
    }
    if opaque == 0 {
        return None;
    }
    let mut best_key = usize::MAX;
    let mut best_count = 0u32;
    for (key, &count) in counts.iter().enumerate() {
        if count > best_count {
            best_count = count;
            best_key = key;
        }
    }
    if best_key == usize::MAX {
        return None;
    }
    let target_masked = ((((best_key >> (BUCKET_BITS * 2)) & 0x1F) << (16 + CHANNEL_SHIFT))
        | (((best_key >> BUCKET_BITS) & 0x1F) << (8 + CHANNEL_SHIFT))
        | ((best_key & 0x1F) << CHANNEL_SHIFT)) as u32;
    let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
    for &argb in pixels {
        if (argb >> 24) >= MIN_ALPHA as u32 && (argb & 0x00F8_F8F8) == target_masked {
            sr += u64::from((argb >> 16) & 0xFF);
            sg += u64::from((argb >> 8) & 0xFF);
            sb += u64::from(argb & 0xFF);
        }
    }
    let n = u64::from(best_count.max(1));
    Some(0xFF00_0000 | ((sr / n) as u32) << 16 | ((sg / n) as u32) << 8 | (sb / n) as u32)
}

/// WCAG relative luminance of an opaque-ish ARGB colour, in `0.0..=1.0`.
pub fn relative_luminance_argb(argb: u32) -> f32 {
    fn linearise(channel: u32) -> f32 {
        let c = channel as f32 / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    let r = linearise((argb >> 16) & 0xFF);
    let g = linearise((argb >> 8) & 0xFF);
    let b = linearise(argb & 0xFF);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Text colour to draw on top of `background`: black on light backgrounds, white on dark ones.
///
/// Choose whichever opaque colour has the higher WCAG contrast ratio.
pub fn title_text_color_argb(background: u32) -> u32 {
    if relative_luminance_argb(background) > 0.179_128_78 {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    }
}

/// Convenience pair used by the Kotlin side: `(dominant, title text colour)`.
pub fn dominant_pair_argb(pixels: &[u32]) -> Option<(u32, u32)> {
    let dominant = dominant_color_argb(pixels)?;
    Some((dominant, title_text_color_argb(dominant)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPAQUE: u32 = 0xFF00_0000;

    #[test]
    fn empty_and_transparent_inputs_yield_nothing() {
        assert_eq!(dominant_color_argb(&[]), None);
        assert_eq!(
            dominant_color_argb(&[0x00FF_0000, 0x10_00FF00, 0x7C_0000FF]),
            None
        );
    }

    #[test]
    fn a_flat_colour_is_returned_verbatim() {
        let pixels = vec![OPAQUE | 0x0012_3456; 64];
        assert_eq!(dominant_color_argb(&pixels), Some(OPAQUE | 0x0012_3456));
    }

    #[test]
    fn the_majority_bucket_wins() {
        let mut pixels = vec![OPAQUE | 0x00FF_0000; 10];
        pixels.extend(vec![OPAQUE | 0x0000_FF00; 3]);
        let dominant = dominant_color_argb(&pixels).unwrap();
        assert_eq!(dominant, OPAQUE | 0x00FF_0000);
    }

    #[test]
    fn title_text_flips_at_the_luminance_threshold() {
        assert_eq!(title_text_color_argb(0xFFFF_FFFF), 0xFF00_0000);
        assert_eq!(title_text_color_argb(0xFF00_0000), 0xFFFF_FFFF);
        // Mid grey: luminance ~0.216, so black text.
        assert_eq!(title_text_color_argb(0xFF80_8080), 0xFF00_0000);
    }

    #[test]
    fn luminance_is_monotone_in_brightness() {
        let mut last = -1.0f32;
        for v in [0x00u32, 0x20, 0x40, 0x60, 0x80, 0xA0, 0xC0, 0xE0, 0xFF] {
            let l = relative_luminance_argb(OPAQUE | (v << 16) | (v << 8) | v);
            assert!(l >= last, "luminance went down at {v:#x}");
            last = l;
        }
        assert!((last - 1.0).abs() < 1e-4);
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::prop::{check, Rng};

    fn random_pixels(r: &mut Rng) -> Vec<u32> {
        let n = r.below(300);
        // A small palette so that buckets actually collide, plus a few fully transparent pixels.
        let palette: Vec<u32> = (0..4)
            .map(|_| {
                0xFF00_0000
                    | ((r.below(256) as u32) << 16)
                    | ((r.below(256) as u32) << 8)
                    | r.below(256) as u32
            })
            .collect();
        (0..n)
            .map(|_| {
                if r.below(10) == 0 {
                    (r.below(120) as u32) << 24 | (r.below(0x100_0000) as u32)
                } else {
                    *r.pick(&palette)
                }
            })
            .collect()
    }

    /// Invariant 1: the answer is a property of the pixel multiset, not of its order.
    #[test]
    fn result_is_permutation_invariant() {
        check(
            "result_is_permutation_invariant",
            0x9A_11,
            random_pixels,
            |pixels| {
                let expected = dominant_color_argb(pixels);
                let mut shuffled = pixels.clone();
                // Fisher-Yates with a deterministic generator derived from the input length.
                let mut rng = Rng::new(pixels.len() as u64 + 1);
                for i in (1..shuffled.len()).rev() {
                    let j = rng.below(i + 1);
                    shuffled.swap(i, j);
                }
                let actual = dominant_color_argb(&shuffled);
                if expected != actual {
                    return Err(format!(
                        "order changed the colour: {expected:?} vs {actual:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    /// Invariant 2: adding fully transparent pixels cannot change the answer.
    #[test]
    fn transparent_pixels_are_ignored() {
        check(
            "transparent_pixels_are_ignored",
            0x4B_2C,
            random_pixels,
            |pixels| {
                let expected = dominant_color_argb(pixels);
                let mut padded = pixels.clone();
                padded
                    .extend((0..50).map(|i| ((i % MIN_ALPHA as usize) as u32) << 24 | 0x00AB_CDEF));
                let actual = dominant_color_argb(&padded);
                if expected != actual {
                    return Err(format!(
                        "transparent pixels changed the colour: {expected:?} vs {actual:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    /// Invariant 3: the colour is opaque and really occurs in the image (within its bucket band).
    #[test]
    fn result_is_opaque_and_present_in_the_input() {
        check(
            "result_is_opaque_and_present_in_the_input",
            0x7E_3D,
            random_pixels,
            |pixels| {
                let Some(dominant) = dominant_color_argb(pixels) else {
                    return Ok(());
                };
                if dominant >> 24 != 0xFF {
                    return Err(format!("result is not opaque: {dominant:#010x}"));
                }
                let (r, g, b) = (
                    ((dominant >> 16) & 0xFF) as i32,
                    ((dominant >> 8) & 0xFF) as i32,
                    (dominant & 0xFF) as i32,
                );
                let close = pixels.iter().any(|&p| {
                    (p >> 24) >= MIN_ALPHA as u32
                        && ((((p >> 16) & 0xFF) as i32) - r).abs() <= BUCKET_HALF_SPAN
                        && ((((p >> 8) & 0xFF) as i32) - g).abs() <= BUCKET_HALF_SPAN
                        && (((p & 0xFF) as i32) - b).abs() <= BUCKET_HALF_SPAN
                });
                if !close {
                    return Err(format!(
                        "colour {dominant:#010x} does not occur in the input"
                    ));
                }
                Ok(())
            },
        );
    }

    /// Invariant 5: nothing usable in, nothing out — never a silent default.
    #[test]
    fn result_is_none_exactly_when_no_pixel_is_opaque_enough() {
        check(
            "result_is_none_exactly_when_no_pixel_is_opaque_enough",
            0x11_99,
            |r| {
                let n = r.below(40);
                (0..n)
                    .map(|_| (r.below(MIN_ALPHA as usize) as u32) << 24 | 0x00FF_FFFF)
                    .collect::<Vec<u32>>()
            },
            |pixels| {
                if dominant_color_argb(pixels).is_some() {
                    return Err(format!(
                        "transparent-only input produced a colour: {pixels:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    /// The title text colour always has enough contrast against the dominant colour to be legible:
    /// at least 4.5:1, the WCAG AA threshold for body text.
    #[test]
    fn title_text_has_wcag_aa_contrast() {
        check(
            "title_text_has_wcag_aa_contrast",
            0x2F_0B,
            |r| 0xFF00_0000 | (r.below(0x100_0000) as u32),
            |&background| {
                let text = title_text_color_argb(background);
                let l1 = relative_luminance_argb(background);
                let l2 = relative_luminance_argb(text);
                let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
                let ratio = (hi + 0.05) / (lo + 0.05);
                if ratio < 4.5 {
                    return Err(format!(
                        "contrast {ratio:.2} too low for background {background:#010x}"
                    ));
                }
                Ok(())
            },
        );
    }
}
