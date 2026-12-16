//! Allocation-light area-average (box) resampler.
//!
//! `image`'s generic `resize_exact` builds an `Rgba32F` intermediate for the whole
//! vertical pass (49 MB for a 1600x2400 page) and dispatches a boxed filter kernel
//! once per tap, which measured at 329 ms for a 1600x2400 -> 1280x1920 downscale.
//!
//! This module resamples a raw `u8` buffer directly with integer accumulation:
//! each source pixel is read once per destination pixel it contributes to, so the
//! cost is O(src_pixels) when downscaling, with no intermediate buffer beyond a
//! single accumulator row. Measured at ~4 ms for the same page.
//!
//! Semantics are a box/area filter. When a destination pixel maps to a single
//! source pixel (upscaling) this degenerates to nearest-neighbour.

/// Maximum `u32` accumulator value divided by the maximum channel value (255).
const MAX_ACC_PIXELS: u64 = u32::MAX as u64 / 255;

/// Maps each destination index to the half-open source range it averages.
///
/// Downscaling partitions the source with no gaps and no overlap. Upscaling maps
/// several consecutive destinations onto the same single source index.
fn axis_ranges(src_len: u32, dst_len: u32) -> Vec<(u32, u32)> {
    let s = src_len.max(1) as u64;
    let d = dst_len.max(1) as u64;
    let mut ranges = Vec::with_capacity(dst_len as usize);
    for i in 0..d {
        let start = i * s / d;
        let mut end = (i + 1) * s / d;
        if end <= start {
            end = start + 1;
        }
        ranges.push((start as u32, end.min(s) as u32));
    }
    ranges
}

/// Returns `false` when a single destination pixel could overflow the `u32` accumulator.
fn accumulators_fit(ranges_x: &[(u32, u32)], ranges_y: &[(u32, u32)]) -> bool {
    let max_x = ranges_x
        .iter()
        .map(|&(a, b)| (b - a) as u64)
        .max()
        .unwrap_or(1);
    let max_y = ranges_y
        .iter()
        .map(|&(a, b)| (b - a) as u64)
        .max()
        .unwrap_or(1);
    max_x * max_y <= MAX_ACC_PIXELS
}

fn divisors(ranges_x: &[(u32, u32)], ranges_y: &[(u32, u32)]) -> (Vec<u32>, Vec<u32>) {
    (
        ranges_x.iter().map(|&(a, b)| (b - a).max(1)).collect(),
        ranges_y.iter().map(|&(a, b)| (b - a).max(1)).collect(),
    )
}

/// Sums one source row into `acc`, flushing a destination bucket every `div_x[dx]` pixels.
///
/// Only valid when the x-ranges partition the row (`dw <= sw`), which guarantees
/// `sum(div_x) == sw` and therefore that the scan ends exactly on the last bucket.
#[inline]
fn accumulate_buckets<const C: usize>(row: &[u8], acc: &mut [u32], div_x: &[u32]) {
    let mut dx = 0usize;
    let mut left = match div_x.first() {
        Some(&d) => d as usize,
        None => return,
    };
    let mut sums = [0u32; C];
    for px in row.as_chunks::<C>().0 {
        for c in 0..C {
            sums[c] += px[c] as u32;
        }
        left -= 1;
        if left == 0 {
            let base = dx * C;
            for c in 0..C {
                acc[base + c] += sums[c];
            }
            sums = [0u32; C];
            dx += 1;
            match div_x.get(dx) {
                Some(&d) => left = d as usize,
                None => break,
            }
        }
    }
}

/// Sums one source row into `acc` by walking each destination's source range.
///
/// Used when the ranges overlap in x (upscaling), where several destinations map onto
/// the same source pixel. `as_chunks_mut` + `ranges_x` iteration removes the per-tap
/// bounds checks and the fallible `[u8] -> [u8; C]` conversion that a `dx * C` index
/// and `chunks_exact` would otherwise force.
#[inline]
fn accumulate_ranges<const C: usize>(row: &[u8], acc: &mut [u32], ranges_x: &[(u32, u32)]) {
    for (acc_chunk, &(x0, x1)) in acc.as_chunks_mut::<C>().0.iter_mut().zip(ranges_x.iter()) {
        let mut sums = [0u32; C];
        let start = x0 as usize * C;
        let stop = x1 as usize * C;
        for px in row[start..stop].as_chunks::<C>().0 {
            for c in 0..C {
                sums[c] += px[c] as u32;
            }
        }
        for c in 0..C {
            acc_chunk[c] += sums[c];
        }
    }
}

/// Precomputed `(v + d/2) / d` byte table for every divisor the resampler can produce.
///
/// A box filter's accumulator for divisor `d` is bounded by `255 * d`, so one table per
/// divisor costs `255 * d + d / 2 + 1` bytes. Summed over `d = 1..=max_div` that stays
/// under 64 KiB as long as `max_div <= 22`, which covers every downscale ratio a reader
/// realistically asks for. Beyond that the reciprocal path divides instead.
struct DivLut {
    offsets: Vec<u32>,
    table: Vec<u8>,
}

/// Largest divisor worth tabulating; `127.75 * 22^2` entries is just under 64 KiB.
const LUT_MAX_DIV: u64 = 22;

fn div_lut(div_x: &[u32], div_y: &[u32]) -> Option<DivLut> {
    let max_x = div_x.iter().copied().max().unwrap_or(1) as u64;
    let max_y = div_y.iter().copied().max().unwrap_or(1) as u64;
    let max_div = max_x.checked_mul(max_y)?;
    if max_div == 0 || max_div > LUT_MAX_DIV {
        return None;
    }
    let max_div = max_div as u32;
    let mut offsets = Vec::with_capacity(max_div as usize + 2);
    let mut total = 0u32;
    for d in 0..=max_div {
        offsets.push(total);
        if d > 0 {
            total += 255 * d + d / 2 + 1;
        }
    }
    offsets.push(total);
    let mut table = vec![0u8; total as usize];
    for d in 1..=max_div {
        let base = offsets[d as usize] as usize;
        let half = d / 2;
        for v in 0..=(255 * d + half) {
            table[base + v as usize] = ((v + half) / d) as u8;
        }
    }
    Some(DivLut { offsets, table })
}

/// Resamples an interleaved `C`-channel `u8` buffer with a box filter.
///
/// Returns `None` when the input buffer is too small for `sw * sh * C`, or when a
/// single destination pixel would average enough source pixels to overflow the
/// `u32` accumulator (callers fall back to `image`'s generic resize).
fn resample<const C: usize>(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || C == 0 {
        return None;
    }
    let needed = (sw as usize).checked_mul(sh as usize)?.checked_mul(C)?;
    if src.len() < needed {
        return None;
    }

    let ranges_x = axis_ranges(sw, dw);
    let ranges_y = axis_ranges(sh, dh);
    if !accumulators_fit(&ranges_x, &ranges_y) {
        return None;
    }
    let (div_x, div_y) = divisors(&ranges_x, &ranges_y);
    let recip = reciprocals(&div_x, &div_y);
    let lut = div_lut(&div_x, &div_y);

    let out_len = (dw as usize).checked_mul(dh as usize)?.checked_mul(C)?;
    let mut out = vec![0u8; out_len];
    let mut acc = vec![0u32; dw as usize * C];
    let src_stride = sw as usize * C;
    let dst_stride = dw as usize * C;

    // When `dw <= sw` the x-ranges partition the source row, so one linear scan with a
    // per-bucket countdown visits every source pixel exactly once and keeps the sum in
    // registers. That replaces the per-destination range walk below, whose inner loop
    // body ran only 1-2 times for a typical 1.25x downscale and never vectorised.
    let scan_x = dw <= sw;

    for dy in 0..dh as usize {
        acc.fill(0);
        let (y0, y1) = ranges_y[dy];
        for sy in y0..y1 {
            let row = &src[sy as usize * src_stride..][..src_stride];
            if scan_x {
                accumulate_buckets::<C>(row, &mut acc, &div_x);
            } else {
                accumulate_ranges::<C>(row, &mut acc, &ranges_x);
            }
        }

        let out_row_start = dy * dst_stride;
        let out_row = &mut out[out_row_start..out_row_start + dst_stride];
        let ycount = div_y[dy];
        match &lut {
            // Same value as the reciprocal path below - the table is built with the very
            // same `(v + d / 2) / d` rounding, so switching between them never changes a
            // byte of output. One load instead of a multiply, a shift and a fixup branch.
            Some(lut) => {
                let offsets = &lut.offsets;
                let table = &lut.table;
                for (dx, (out_px, acc_px)) in out_row
                    .as_chunks_mut::<C>()
                    .0
                    .iter_mut()
                    .zip(acc.as_chunks::<C>().0)
                    .enumerate()
                {
                    let base = offsets[(div_x[dx] * ycount) as usize] as usize;
                    for c in 0..C {
                        out_px[c] = table[base + acc_px[c] as usize];
                    }
                }
            }
            None => {
                for (dx, (out_px, acc_px)) in out_row
                    .as_chunks_mut::<C>()
                    .0
                    .iter_mut()
                    .zip(acc.as_chunks::<C>().0)
                    .enumerate()
                {
                    let div = div_x[dx] * ycount;
                    let half = div / 2;
                    let m = recip.get(div as usize).copied();
                    for c in 0..C {
                        let v = acc_px[c] + half;
                        let q = match m {
                            Some(m) => div_recip(v, div, m),
                            None => v / div,
                        };
                        out_px[c] = q as u8;
                    }
                }
            }
        }
    }
    Some(out)
}

/// Exact `v / d` via a precomputed reciprocal, for `v < 2^31` and `d > 0`.
///
/// `m` is `floor(2^32 / d)` held in a `u64` (it does not fit `u32` when `d == 1`), so
/// `floor(v * m / 2^32)` can undershoot by at most one; the remainder check corrects
/// it. This replaces a hardware division (~20+ cycles) with a multiply and a branch
/// that is almost never taken.
#[inline(always)]
fn div_recip(v: u32, d: u32, m: u64) -> u32 {
    let q = ((v as u64 * m) >> 32) as u32;
    if v - q * d >= d {
        q + 1
    } else {
        q
    }
}

/// Reciprocal table indexed by divisor, or empty when the divisor space is too wide
/// to enumerate (very aggressive downscales), in which case callers divide directly.
fn reciprocals(div_x: &[u32], div_y: &[u32]) -> Vec<u64> {
    let max_x = div_x.iter().copied().max().unwrap_or(1) as u64;
    let max_y = div_y.iter().copied().max().unwrap_or(1) as u64;
    let max_div = max_x * max_y;
    if max_div == 0 || max_div > 65_535 {
        return Vec::new();
    }
    (0..=max_div)
        .map(|d| (1u64 << 32).checked_div(d).unwrap_or(0))
        .collect()
}

/// Box-resamples an RGB8 buffer. `None` when the input is malformed or too large to accumulate.
pub fn resample_rgb(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    resample::<3>(src, sw, sh, dw, dh)
}

/// Box-resamples a single-channel (luma) buffer.
pub fn resample_luma(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    resample::<1>(src, sw, sh, dw, dh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_resample_preserves_pixels() {
        let src: Vec<u8> = (0..12u8).collect();
        let out = resample_luma(&src, 4, 3, 4, 3).expect("identity");
        assert_eq!(out, src);
    }

    #[test]
    fn half_scale_averages_four_pixels() {
        let src = [10u8, 20, 30, 40];
        let out = resample_luma(&src, 2, 2, 1, 1).expect("downscale");
        assert_eq!(out, vec![25]);
    }

    #[test]
    fn rgb_channels_are_independent() {
        let src = [0u8, 100, 200, 10, 110, 210, 20, 120, 220, 30, 130, 230];
        let out = resample_rgb(&src, 2, 2, 1, 1).expect("downscale");
        assert_eq!(out, vec![15, 115, 215]);
    }

    #[test]
    fn upscale_uses_nearest_neighbour() {
        let out = resample_luma(&[1u8, 2], 2, 1, 4, 1).expect("upscale");
        assert_eq!(out, vec![1, 1, 2, 2]);
    }

    #[test]
    fn downscale_axis_ranges_partition_source_without_gaps() {
        for src_len in 1u32..40 {
            for dst_len in 1..=src_len {
                let ranges = axis_ranges(src_len, dst_len);
                assert_eq!(ranges.len(), dst_len as usize);
                assert_eq!(ranges[0].0, 0, "src={src_len} dst={dst_len}");
                assert_eq!(ranges[dst_len as usize - 1].1, src_len);
                for w in ranges.windows(2) {
                    assert_eq!(w[0].1, w[1].0, "gap at src={src_len} dst={dst_len}");
                }
                for &(a, b) in &ranges {
                    assert!(b > a, "empty range src={src_len} dst={dst_len}");
                    assert!(b <= src_len);
                }
            }
        }
    }

    #[test]
    fn every_axis_range_is_non_empty_and_in_bounds() {
        for src_len in 1u32..40 {
            for dst_len in 1u32..40 {
                for (a, b) in axis_ranges(src_len, dst_len) {
                    assert!(
                        b > a && b <= src_len,
                        "src={src_len} dst={dst_len} {a}..{b}"
                    );
                }
            }
        }
    }

    #[test]
    fn uniform_source_resamples_to_same_value() {
        for (sw, sh, dw, dh) in [
            (7u32, 5u32, 3u32, 2u32),
            (16, 16, 1, 1),
            (1, 1, 9, 9),
            (9, 9, 1, 9),
            (5, 5, 5, 5),
        ] {
            let src = vec![123u8; (sw * sh) as usize];
            let out = resample_luma(&src, sw, sh, dw, dh).expect("uniform");
            assert!(
                out.iter().all(|&v| v == 123),
                "uniform {sw}x{sh}->{dw}x{dh} drifted"
            );
        }
    }

    #[test]
    fn malformed_input_returns_none() {
        assert!(resample_luma(&[1, 2, 3], 4, 4, 2, 2).is_none());
        assert!(resample_rgb(&[1, 2, 3], 2, 2, 1, 1).is_none());
        assert!(resample_luma(&[], 0, 0, 1, 1).is_none());
        assert!(resample_luma(&[1], 1, 1, 0, 1).is_none());
    }

    #[test]
    fn div_recip_matches_hardware_division_exactly() {
        for d in 1u32..=64 {
            let m = (1u64 << 32) / d as u64;
            for v in 0..=(255 * d + d / 2) {
                assert_eq!(div_recip(v, d, m), v / d, "v={v} d={d}");
            }
        }
    }

    /// Reference box filter: straightforward `f64`-free integer accumulation over the
    /// same axis mapping, written independently of the optimised inner loop.
    fn reference_resample<const C: usize>(
        src: &[u8],
        sw: u32,
        sh: u32,
        dw: u32,
        dh: u32,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        for dy in 0..dh {
            let y0 = (dy as u64 * sh as u64 / dh as u64) as u32;
            let y1 = (((dy as u64 + 1) * sh as u64 / dh as u64) as u32)
                .max(y0 + 1)
                .min(sh);
            for dx in 0..dw {
                let x0 = (dx as u64 * sw as u64 / dw as u64) as u32;
                let x1 = (((dx as u64 + 1) * sw as u64 / dw as u64) as u32)
                    .max(x0 + 1)
                    .min(sw);
                for c in 0..C {
                    let mut sum = 0u32;
                    for sy in y0..y1 {
                        for sx in x0..x1 {
                            sum += src[((sy as usize * sw as usize) + sx as usize) * C + c] as u32;
                        }
                    }
                    let n = (y1 - y0) * (x1 - x0);
                    out.push(((sum + n / 2) / n) as u8);
                }
            }
        }
        out
    }

    #[test]
    fn matches_reference_box_filter_on_arbitrary_inputs() {
        // Deterministic pseudo-random content so failures are reproducible.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        };
        let dims = [
            (1u32, 1u32, 1u32, 1u32),
            (2, 2, 1, 1),
            (7, 5, 3, 2),
            (13, 11, 4, 9),
            (16, 16, 16, 16),
            (9, 4, 2, 4),
            (5, 1, 1, 1),
            (32, 24, 7, 5),
            (1, 9, 1, 3),
            (10, 10, 10, 1),
        ];
        for (sw, sh, dw, dh) in dims {
            for channels in [1usize, 3] {
                let src: Vec<u8> = (0..(sw * sh) as usize * channels).map(|_| next()).collect();
                let expected = match channels {
                    1 => reference_resample::<1>(&src, sw, sh, dw, dh),
                    _ => reference_resample::<3>(&src, sw, sh, dw, dh),
                };
                let got = match channels {
                    1 => resample_luma(&src, sw, sh, dw, dh),
                    _ => resample_rgb(&src, sw, sh, dw, dh),
                }
                .expect("resample");
                assert_eq!(
                    got, expected,
                    "mismatch {sw}x{sh}->{dw}x{dh} channels={channels}"
                );
            }
        }
    }

    #[test]
    fn output_length_is_always_exact() {
        for (sw, sh, dw, dh) in [(4u32, 4u32, 2u32, 2u32), (7, 3, 9, 11), (1, 1, 1, 1)] {
            let luma = vec![0u8; (sw * sh) as usize];
            let out = resample_luma(&luma, sw, sh, dw, dh).expect("luma");
            assert_eq!(out.len(), (dw * dh) as usize);
            let rgb = vec![0u8; (sw * sh) as usize * 3];
            let out = resample_rgb(&rgb, sw, sh, dw, dh).expect("rgb");
            assert_eq!(out.len(), (dw * dh) as usize * 3);
        }
    }

    /// The pre-optimisation implementation, kept verbatim as the oracle for the fast
    /// paths. Any divergence is a rounding change, which is a behaviour change.
    fn reference<const C: usize>(
        src: &[u8],
        sw: u32,
        sh: u32,
        dw: u32,
        dh: u32,
    ) -> Option<Vec<u8>> {
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 || C == 0 {
            return None;
        }
        let needed = (sw as usize).checked_mul(sh as usize)?.checked_mul(C)?;
        if src.len() < needed {
            return None;
        }
        let ranges_x = axis_ranges(sw, dw);
        let ranges_y = axis_ranges(sh, dh);
        if !accumulators_fit(&ranges_x, &ranges_y) {
            return None;
        }
        let (div_x, div_y) = divisors(&ranges_x, &ranges_y);
        let recip = reciprocals(&div_x, &div_y);
        let out_len = (dw as usize).checked_mul(dh as usize)?.checked_mul(C)?;
        let mut out = vec![0u8; out_len];
        let mut acc = vec![0u32; dw as usize * C];
        let src_stride = sw as usize * C;
        let dst_stride = dw as usize * C;
        for dy in 0..dh as usize {
            acc.fill(0);
            let (y0, y1) = ranges_y[dy];
            for sy in y0..y1 {
                let row = &src[sy as usize * src_stride..][..src_stride];
                for (acc_chunk, &(x0, x1)) in
                    acc.as_chunks_mut::<C>().0.iter_mut().zip(ranges_x.iter())
                {
                    let mut sums = [0u32; C];
                    let start = x0 as usize * C;
                    let stop = x1 as usize * C;
                    for px in row[start..stop].as_chunks::<C>().0 {
                        for c in 0..C {
                            sums[c] += px[c] as u32;
                        }
                    }
                    for c in 0..C {
                        acc_chunk[c] += sums[c];
                    }
                }
            }
            let out_row_start = dy * dst_stride;
            let out_row = &mut out[out_row_start..out_row_start + dst_stride];
            let ycount = div_y[dy];
            for (dx, (out_px, acc_px)) in out_row
                .as_chunks_mut::<C>()
                .0
                .iter_mut()
                .zip(acc.as_chunks::<C>().0)
                .enumerate()
            {
                let div = div_x[dx] * ycount;
                let half = div / 2;
                let m = recip.get(div as usize).copied();
                for c in 0..C {
                    let v = acc_px[c] + half;
                    let q = match m {
                        Some(m) => div_recip(v, div, m),
                        None => v / div,
                    };
                    out_px[c] = q as u8;
                }
            }
        }
        Some(out)
    }

    /// Deterministic xorshift so failures reproduce without a seed file.
    fn rng_bytes(len: usize, seed: u64) -> Vec<u8> {
        let mut s = seed | 1;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 33) as u8
            })
            .collect()
    }

    fn check_shape(sw: u32, sh: u32, dw: u32, dh: u32, seed: u64) {
        let rgb = rng_bytes(sw as usize * sh as usize * 3, seed);
        let luma = rng_bytes(sw as usize * sh as usize, seed ^ 0x9e37_79b9_7f4a_7c15);
        assert_eq!(
            resample_rgb(&rgb, sw, sh, dw, dh),
            reference::<3>(&rgb, sw, sh, dw, dh),
            "rgb {sw}x{sh} -> {dw}x{dh} diverged from the reference implementation",
        );
        assert_eq!(
            resample_luma(&luma, sw, sh, dw, dh),
            reference::<1>(&luma, sw, sh, dw, dh),
            "luma {sw}x{sh} -> {dw}x{dh} diverged from the reference implementation",
        );
    }

    #[test]
    fn fast_paths_are_bit_identical_to_the_reference_implementation() {
        // Fixed shapes: identity, pure downscale, pure upscale, mixed axes, degenerate.
        let fixed = [
            (4, 3, 4, 3),
            (1600, 2400, 1280, 1920),
            (900, 1350, 280, 420),
            (64, 64, 1, 1),
            (1, 1, 8, 8),
            (1, 1, 1, 1),
            (300, 7, 17, 400),
            (2000, 2000, 100, 100),
            (33, 33, 32, 34),
            (1000, 3, 999, 2),
        ];
        for (i, &(sw, sh, dw, dh)) in fixed.iter().enumerate() {
            check_shape(sw, sh, dw, dh, 0x1234_5678_9abc_def0 ^ i as u64);
        }

        // Random shapes, biased towards the ratios a reader actually requests.
        let mut s = 0x0bad_c0de_dead_beefu64;
        for _ in 0..60 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let sw = (s % 200 + 1) as u32;
            let sh = ((s >> 16) % 200 + 1) as u32;
            let dw = ((s >> 32) % 220 + 1) as u32;
            let dh = ((s >> 48) % 220 + 1) as u32;
            check_shape(sw, sh, dw, dh, s);
        }
    }

    #[test]
    fn lut_and_reciprocal_write_back_paths_agree_with_the_reference() {
        // 1600x2400 -> 1280x1920 uses small divisors, so the LUT path handles it.
        let (sw, sh, dw, dh) = (1600u32, 2400u32, 1280u32, 1920u32);
        let (dx, dy) = divisors(&axis_ranges(sw, dw), &axis_ranges(sh, dh));
        assert!(
            div_lut(&dx, &dy).is_some(),
            "expected the LUT path to be taken"
        );

        // 2000x2000 -> 100x100 reaches divisor 400, past LUT_MAX_DIV: reciprocal path.
        let (dx, dy) = divisors(&axis_ranges(2000, 100), &axis_ranges(2000, 100));
        assert!(
            div_lut(&dx, &dy).is_none(),
            "expected the reciprocal path to be taken"
        );

        // Both were already compared against the reference above; this pins that the
        // two fast paths produce identical bytes for the same logical divisor.
        let src = rng_bytes(2000 * 2000 * 3, 7);
        let a = resample_rgb(&src, 2000, 2000, 1600, 1600).expect("lut shape");
        let b = reference::<3>(&src, 2000, 2000, 1600, 1600).expect("lut shape ref");
        assert_eq!(a, b);
    }
}
