//! Perceptual hashing for duplicate page / cover detection.
//!
//! Complements the title-based library query. Similarity is heuristic.
//! This module provides the missing primitive:
//!
//! * [`dhash_luma`] / [`dhash_rgb`] — 64-bit difference hash: box-resample to
//!   9x8, then one bit per horizontal neighbour comparison. Invariant to scale,
//!   to global brightness offset, and (within a small Hamming radius) to lossy
//!   recompression.
//! * [`ahash_luma`] — 64-bit average hash, cheaper to reason about and useful as
//!   a second opinion for flat images where dHash has no gradient to latch onto.
//! * [`hamming`] / [`is_near_duplicate`] — 64-bit popcount distance.
//! * [`duplicate_groups`] — connected components of the "distance <= threshold"
//!   graph, i.e. the actual grouping a library scan needs.
//!
//! Everything is integer math, so the hash of a page is identical on arm64 and on
//! the host used to verify it.

use crate::resample::resample_luma;

/// Bits in a perceptual hash.
pub const HASH_BITS: u32 = 64;

/// dHash grid: one extra column of samples gives 8 horizontal comparisons per row.
const DHASH_COLS: u32 = 9;
const DHASH_ROWS: u32 = 8;

/// aHash grid.
const AHASH_SIDE: u32 = 8;

/// Hamming distance under which two 64-bit dHashes are treated as the same
/// artwork. 10/64 ≈ 15 % of bits, the usual operating point for dHash: tighter
/// (4) misses recompression, looser (16) starts merging different pages of the
/// same chapter, which share layout and tone.
pub const DEFAULT_MAX_DISTANCE: u32 = 10;

/// Converts packed RGB8 to luma with the integer BT.601 weights used by libjpeg
/// (`(77 R + 150 G + 29 B) >> 8`), so the result matches what an Android
/// `Bitmap.getPixels` + `ColorMatrix` path would produce within rounding.
pub fn luma_from_rgb(rgb: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgb.len() != pixels.checked_mul(3)? {
        return None;
    }
    let mut out = Vec::with_capacity(pixels);
    for chunk in rgb.as_chunks::<3>().0 {
        let y = (77 * chunk[0] as u32 + 150 * chunk[1] as u32 + 29 * chunk[2] as u32 + 128) >> 8;
        out.push(y.min(255) as u8);
    }
    Some(out)
}

fn normalize_luma(luma: &[u8], width: u32, height: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || luma.len() != (width as usize).checked_mul(height as usize)? {
        return None;
    }
    if width == dw && height == dh {
        return Some(luma.to_vec());
    }
    resample_luma(luma, width, height, dw, dh)
}

/// 64-bit difference hash of a single-channel image.
///
/// Bit `row * 8 + col` is set when the sample at `(col, row)` is brighter than its
/// right neighbour in the 9x8 grid. Bit order is fixed, so hashes are comparable
/// across processes and platforms.
pub fn dhash_luma(luma: &[u8], width: u32, height: u32) -> Option<u64> {
    let grid = normalize_luma(luma, width, height, DHASH_COLS, DHASH_ROWS)?;
    let stride = DHASH_COLS as usize;
    let mut hash = 0u64;
    for row in 0..DHASH_ROWS as usize {
        let base = row * stride;
        for col in 0..(DHASH_COLS as usize - 1) {
            let left = grid[base + col];
            let right = grid[base + col + 1];
            if left > right {
                hash |= 1u64 << (row * 8 + col);
            }
        }
    }
    Some(hash)
}

/// 64-bit difference hash of a packed RGB8 image.
///
/// Fuses BT.601 luma conversion directly into the 9x8 box-average grid when
/// downscaling (`width >= 9 && height >= 8`), eliminating the multi-megabyte
/// intermediate luma allocation while remaining bit-exact with
/// `dhash_luma(&luma_from_rgb(...))`.
pub fn dhash_rgb(rgb: &[u8], width: u32, height: u32) -> Option<u64> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgb.len() != pixels.checked_mul(3)? {
        return None;
    }
    if width < DHASH_COLS || height < DHASH_ROWS {
        let luma = luma_from_rgb(rgb, width, height)?;
        return dhash_luma(&luma, width, height);
    }

    let sw = width as u64;
    let sh = height as u64;
    let mut rx = [(0usize, 0usize); DHASH_COLS as usize];
    for (dx, slot) in rx.iter_mut().enumerate() {
        let x0 = (dx as u64 * sw / DHASH_COLS as u64) as usize;
        let x1 = (((dx as u64 + 1) * sw / DHASH_COLS as u64) as usize).max(x0 + 1);
        *slot = (x0, x1);
    }
    let mut grid = [0u8; (DHASH_COLS * DHASH_ROWS) as usize];
    let row_stride = width as usize * 3;
    for dy in 0..DHASH_ROWS as usize {
        let y0 = (dy as u64 * sh / DHASH_ROWS as u64) as usize;
        let y1 = (((dy as u64 + 1) * sh / DHASH_ROWS as u64) as usize).max(y0 + 1);
        let y_count = (y1 - y0) as u64;
        let mut acc = [0u64; DHASH_COLS as usize];
        for sy in y0..y1 {
            let row = &rgb[sy * row_stride..(sy + 1) * row_stride];
            for dx in 0..DHASH_COLS as usize {
                let (x0, x1) = rx[dx];
                let mut s = 0u64;
                for px in row[x0 * 3..x1 * 3].as_chunks::<3>().0 {
                    let y = (77 * px[0] as u32 + 150 * px[1] as u32 + 29 * px[2] as u32 + 128) >> 8;
                    s += y.min(255) as u64;
                }
                acc[dx] += s;
            }
        }
        let base = dy * DHASH_COLS as usize;
        for dx in 0..DHASH_COLS as usize {
            let (x0, x1) = rx[dx];
            let div = (x1 - x0) as u64 * y_count;
            grid[base + dx] = ((acc[dx] + div / 2) / div) as u8;
        }
    }

    let stride = DHASH_COLS as usize;
    let mut hash = 0u64;
    for row in 0..DHASH_ROWS as usize {
        let base = row * stride;
        for col in 0..(DHASH_COLS as usize - 1) {
            if grid[base + col] > grid[base + col + 1] {
                hash |= 1u64 << (row * 8 + col);
            }
        }
    }
    Some(hash)
}

/// 64-bit average hash: bit set when the 8x8 sample is above the mean.
pub fn ahash_luma(luma: &[u8], width: u32, height: u32) -> Option<u64> {
    let grid = normalize_luma(luma, width, height, AHASH_SIDE, AHASH_SIDE)?;
    let total: u64 = grid.iter().map(|&v| v as u64).sum();
    let count = grid.len() as u64;
    let mut hash = 0u64;
    for (i, &v) in grid.iter().enumerate() {
        // `v > mean` without dividing: v * count > total.
        if (v as u64) * count > total {
            hash |= 1u64 << i;
        }
    }
    Some(hash)
}

/// Hamming distance between two 64-bit hashes.
pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// True when the two hashes are within `max_distance` bits.
pub fn is_near_duplicate(a: u64, b: u64, max_distance: u32) -> bool {
    hamming(a, b) <= max_distance
}

/// Indexes of every hash within `max_distance` of `target`.
pub fn nearest_matches(hashes: &[u64], target: u64, max_distance: u32) -> Vec<usize> {
    hashes
        .iter()
        .enumerate()
        .filter(|(_, &h)| is_near_duplicate(h, target, max_distance))
        .map(|(i, _)| i)
        .collect()
}

/// Groups indexes whose hashes are connected at `max_distance`.
///
/// Connected components, not cliques: a chain of near-duplicates can pull in an
/// item that is farther than `max_distance` from the group's first member. That is
/// the behaviour a library scan wants (A≈B, B≈C ⇒ one group), and it is the
/// reason [`duplicate_groups`] reports index lists rather than a representative
/// hash. Singletons are omitted; groups are ordered by their smallest index.
///
/// Cost is O(n²) popcounts — 10 000 hashes is ~50 M comparisons, measured in the
/// `bench_backup` example.
/// Groups indexes whose hashes are connected at `max_distance`.
///
/// Uses exact Multi-Index Hashing (MIH, Norouzi et al.) over 4x16-bit flat CSR
/// tables for `max_distance <= 11` after O(N) exact-hash deduplication:
/// - `max_distance == 0`: O(N) hash grouping.
/// - `1..=3`: by pigeonhole principle, at least 1 of 4 16-bit chunks is exact (0 bit flips).
/// - `4..=7`: at least 1 of 4 16-bit chunks has Hamming distance <= 1 (17 probes/table).
/// - `8..=11`: at least 1 of 4 16-bit chunks has Hamming distance <= 2 (137 probes/table).
///
/// Mathematically 100% exact (zero false negatives / zero false positives),
/// yielding identical connected components to the O(n^2) baseline.
pub fn duplicate_groups(hashes: &[u64], max_distance: u32) -> Vec<Vec<usize>> {
    let n = hashes.len();
    if n < 2 {
        return Vec::new();
    }

    // Step 1: O(N) deduplication of identical hashes.
    let mut unique_map: std::collections::HashMap<u64, usize> =
        std::collections::HashMap::with_capacity(n);
    let mut unique_hashes: Vec<u64> = Vec::with_capacity(n);
    let mut unique_members: Vec<Vec<usize>> = Vec::with_capacity(n);

    for (idx, &h) in hashes.iter().enumerate() {
        if let Some(&u_idx) = unique_map.get(&h) {
            unique_members[u_idx].push(idx);
        } else {
            let u_idx = unique_hashes.len();
            unique_map.insert(h, u_idx);
            unique_hashes.push(h);
            unique_members.push(vec![idx]);
        }
    }

    let u = unique_hashes.len();
    if max_distance == 0 {
        let mut groups: Vec<Vec<usize>> = unique_members
            .into_iter()
            .filter(|g| g.len() > 1)
            .collect();
        groups.sort_by_key(|g| g[0]);
        return groups;
    }

    let mut parent: Vec<usize> = (0..u).collect();
    #[inline(always)]
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    #[inline(always)]
    fn unite(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[ra.max(rb)] = ra.min(rb);
        }
    }

    // Use Multi-Index Hashing when N is large enough to amortize the 4x65536 CSR tables.
    if u >= 256 && max_distance <= 11 {
        let max_chunk_dist = max_distance / 4; // 0 for <=3, 1 for 4..=7, 2 for 8..=11
        const SLOTS: usize = 65_536;
        let mut counts = vec![0u32; SLOTS];
        let mut offsets = vec![0u32; SLOTS + 1];
        let mut entries = vec![0u32; u];

        for chunk in 0..4usize {
            let shift = chunk * 16;
            counts.fill(0);
            for &h in &unique_hashes {
                let key = ((h >> shift) & 0xFFFF) as usize;
                counts[key] += 1;
            }
            let mut sum = 0u32;
            for k in 0..SLOTS {
                offsets[k] = sum;
                sum += counts[k];
            }
            offsets[SLOTS] = sum;
            counts.copy_from_slice(&offsets[..SLOTS]);
            for (idx, &h) in unique_hashes.iter().enumerate() {
                let key = ((h >> shift) & 0xFFFF) as usize;
                let pos = counts[key] as usize;
                entries[pos] = idx as u32;
                counts[key] += 1;
            }

            // Probe each unique hash against candidate buckets in this chunk table.
            for (i, &hi) in unique_hashes.iter().enumerate() {
                let base_key = ((hi >> shift) & 0xFFFF) as usize;

                // Distance 0 in this chunk
                {
                    let start = offsets[base_key] as usize;
                    let end = offsets[base_key + 1] as usize;
                    for &j_u32 in &entries[start..end] {
                        let j = j_u32 as usize;
                        if j > i && is_near_duplicate(hi, unique_hashes[j], max_distance) {
                            unite(&mut parent, i, j);
                        }
                    }
                }

                // Distance 1 in this chunk
                if max_chunk_dist >= 1 {
                    for b1 in 0..16usize {
                        let k1 = base_key ^ (1 << b1);
                        let start = offsets[k1] as usize;
                        let end = offsets[k1 + 1] as usize;
                        if start == end {
                            continue;
                        }
                        for &j_u32 in &entries[start..end] {
                            let j = j_u32 as usize;
                            if j > i && is_near_duplicate(hi, unique_hashes[j], max_distance) {
                                unite(&mut parent, i, j);
                            }
                        }
                    }
                }

                // Distance 2 in this chunk
                if max_chunk_dist >= 2 {
                    for b1 in 0..16usize {
                        let k1 = base_key ^ (1 << b1);
                        for b2 in (b1 + 1)..16usize {
                            let k2 = k1 ^ (1 << b2);
                            let start = offsets[k2] as usize;
                            let end = offsets[k2 + 1] as usize;
                            if start == end {
                                continue;
                            }
                            for &j_u32 in &entries[start..end] {
                                let j = j_u32 as usize;
                                if j > i
                                    && is_near_duplicate(hi, unique_hashes[j], max_distance)
                                {
                                    unite(&mut parent, i, j);
                                }
                            }
                        }
                    }
                }
            }
        }
    } else {
        for (i, &hi) in unique_hashes.iter().enumerate() {
            for (j, &hj) in unique_hashes.iter().enumerate().skip(i + 1) {
                if is_near_duplicate(hi, hj, max_distance) {
                    unite(&mut parent, i, j);
                }
            }
        }
    }

    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); u];
    for (u_idx, members) in unique_members.into_iter().enumerate() {
        let root = find(&mut parent, u_idx);
        buckets[root].extend(members);
    }
    let mut groups: Vec<Vec<usize>> = buckets
        .into_iter()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort_unstable();
            g
        })
        .collect();
    groups.sort_by_key(|g| g[0]);
    groups
}

/// Serializes groups as a compact JSON array of index arrays, the shape the JNI
/// bridge hands to Kotlin.
pub fn groups_to_json(groups: &[Vec<usize>]) -> String {
    let mut out = String::with_capacity(groups.len() * 8 + 2);
    out.push('[');
    for (gi, group) in groups.iter().enumerate() {
        if gi > 0 {
            out.push(',');
        }
        out.push('[');
        for (i, idx) in group.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&idx.to_string());
        }
        out.push(']');
    }
    out.push(']');
    out
}

// KMK -->
/// One luma image in a batch hash request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LumaImage {
    pub luma: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// dHash of every image in one call, order preserved; a malformed image
/// yields `None` in its slot instead of failing the whole library scan.
pub fn dhash_luma_batch(images: &[LumaImage]) -> Vec<Option<u64>> {
    images
        .iter()
        .map(|image| dhash_luma(&image.luma, image.width, image.height))
        .collect()
}

/// Hash-then-group in one call: the duplicate scan a library of covers needs,
/// without shipping every hash back across the bridge first. Images whose
/// hash fails are excluded; group indices refer to positions in `images`.
pub fn duplicate_groups_from_luma_batch(
    images: &[LumaImage],
    max_distance: u32,
) -> Vec<Vec<usize>> {
    let hashes = dhash_luma_batch(images);
    let kept: Vec<usize> = hashes
        .iter()
        .enumerate()
        .filter_map(|(i, hash)| hash.map(|_| i))
        .collect();
    let values: Vec<u64> = hashes.into_iter().flatten().collect();
    duplicate_groups(&values, max_distance)
        .into_iter()
        .map(|group| group.into_iter().map(|i| kept[i]).collect())
        .collect()
}
// KMK <--

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;

    /// Vertical gradient: every row is constant, every row is brighter than the
    /// one above. dHash only compares horizontal neighbours, so all bits are 0.
    fn vertical_gradient(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            let v = ((y + 1) * 255 / height) as u8;
            for _ in 0..width {
                out.push(v);
            }
        }
        out
    }

    /// Horizontal gradient: strictly brighter to the right, so every comparison
    /// is `left < right` and all 64 bits stay clear too — mirrored below.
    fn horizontal_gradient(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(width as usize * height as usize);
        for _ in 0..height {
            for x in 0..width {
                out.push(((x + 1) * 255 / width) as u8);
            }
        }
        out
    }

    fn inverted_horizontal_gradient(width: u32, height: u32) -> Vec<u8> {
        horizontal_gradient(width, height)
            .into_iter()
            .map(|v| 255 - v)
            .collect()
    }

    fn synthetic_page(width: u32, height: u32) -> Vec<u8> {
        // Deterministic "manga page": dark background, bright speech bubbles with
        // dark text strokes, plus a noisy panel so dHash has real gradients.
        let mut img = vec![24u8; width as usize * height as usize];
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for y in height / 8..height * 3 / 8 {
            for x in width / 2..width * 9 / 10 {
                img[(y * width + x) as usize] = 246;
            }
        }
        for y in height / 2..height * 7 / 8 {
            for x in width / 10..width * 4 / 5 {
                let n = next();
                img[(y * width + x) as usize] = if n % 5 == 0 { 18 } else { 246 - (n % 40) as u8 };
            }
        }
        img
    }

    #[test]
    fn flat_image_has_no_gradient_bits() {
        let flat = vec![128u8; 32 * 32];
        assert_eq!(dhash_luma(&flat, 32, 32), Some(0));
    }

    #[test]
    fn gradient_direction_is_encoded() {
        let up = horizontal_gradient(64, 64);
        let down = inverted_horizontal_gradient(64, 64);
        let hu = dhash_luma(&up, 64, 64).unwrap();
        let hd = dhash_luma(&down, 64, 64).unwrap();
        assert_eq!(hu, 0, "left < right everywhere means no bit is set");
        assert_eq!(hd, u64::MAX, "left > right everywhere sets every bit");
        assert_eq!(hamming(hu, hd), HASH_BITS);
        assert_eq!(dhash_luma(&vertical_gradient(64, 64), 64, 64), Some(0));
    }

    #[test]
    fn rejects_bad_buffer_sizes() {
        assert_eq!(dhash_luma(&[], 0, 0), None);
        assert_eq!(dhash_luma(&[0; 10], 4, 4), None);
        assert_eq!(dhash_rgb(&[0; 10], 4, 4), None);
        assert_eq!(ahash_luma(&[0; 10], 4, 4), None);
    }

    #[test]
    fn ahash_matches_mean_definition() {
        // Half black, half white: bits on the white half are set.
        let mut img = vec![0u8; 16 * 16];
        for y in 0..16 {
            for x in 8..16 {
                img[y * 16 + x] = 255;
            }
        }
        let h = ahash_luma(&img, 16, 16).unwrap();
        // 8x8 grid, columns 4..8 are white -> bits at row*8+4..row*8+7.
        let mut want = 0u64;
        for row in 0..8u64 {
            for col in 4..8u64 {
                want |= 1u64 << (row * 8 + col);
            }
        }
        assert_eq!(h, want, "ahash {h:#x} != {want:#x}");
    }

    #[test]
    fn groups_are_connected_components() {
        let base = 0x0000_0000_0000_0000u64;
        let near = base | 0b1111; // distance 4
        let chain = base | 0b1111_1111; // distance 8 from base, 4 from `near`
        let far = u64::MAX; // distance 64 from base
        let groups = duplicate_groups(&[base, far, near, chain], 4);
        assert_eq!(groups, vec![vec![0, 2, 3]]);
    }

    #[test]
    fn exact_duplicates_always_group() {
        let h = 0xDEAD_BEEF_1234_5678u64;
        let groups = duplicate_groups(&[h, h, h], 0);
        assert_eq!(groups, vec![vec![0, 1, 2]]);
        assert!(duplicate_groups(&[], 0).is_empty());
        assert!(duplicate_groups(&[1, 2], 0).is_empty());
    }

    #[test]
    fn json_shape_is_stable() {
        assert_eq!(groups_to_json(&[]), "[]");
        assert_eq!(groups_to_json(&[vec![0, 3], vec![7]]), "[[0,3],[7]]");
    }

    #[test]
    fn jpeg_round_trip_stays_within_threshold() {
        use image::{ImageBuffer, ImageFormat, Luma};
        let page = synthetic_page(720, 1024);
        let img: ImageBuffer<Luma<u8>, _> =
            ImageBuffer::from_raw(720, 1024, page.clone()).expect("buffer");
        let mut jpeg = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .expect("encode jpeg");
        let decoded = image::load_from_memory(&jpeg)
            .expect("decode jpeg")
            .to_luma8();
        let (w, h) = decoded.dimensions();
        let recompressed = decoded.into_raw();

        let a = dhash_luma(&page, 720, 1024).unwrap();
        let b = dhash_luma(&recompressed, w, h).unwrap();
        let d = hamming(a, b);
        assert!(
            d <= DEFAULT_MAX_DISTANCE,
            "jpeg round-trip distance was {d}"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

        #[test]
        fn hash_is_stable_under_resize(
            seed in any::<u64>(),
            sw in 16u32..320,
            sh in 16u32..320,
            dw in 16u32..320,
            dh in 16u32..320,
        ) {
            let src = pseudo_page(seed, sw, sh);
            let hash_a = dhash_luma(&src, sw, sh).unwrap();
            let resized = resample_luma(&src, sw, sh, dw, dh).unwrap();
            let hash_b = dhash_luma(&resized, dw, dh).unwrap();
            let d = hamming(hash_a, hash_b);
            prop_assert!(d <= DEFAULT_MAX_DISTANCE, "resize {sw}x{sh}->{dw}x{dh} distance {d}");
        }

        #[test]
        fn extreme_rgb_dimensions_are_invalid(side in 3_000_000_000u32..=u32::MAX) {
            prop_assert!(luma_from_rgb(&[], side, side).is_none());
        }

        #[test]
        fn light_jpeg(seed in any::<u64>(), quality in 85u8..=97) {
            let src = pseudo_page(seed, 96, 128);
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
                .encode(&src, 96, 128, image::ColorType::L8.into()).unwrap();
            let decoded = image::load_from_memory(&jpeg).unwrap().to_luma8();
            let hash = dhash_luma(&src, 96, 128).unwrap();
            let other = dhash_luma(&decoded, 96, 128).unwrap();
            prop_assert!(is_near_duplicate(hash, other, DEFAULT_MAX_DISTANCE));
            prop_assert_eq!(nearest_matches(&[other], hash, DEFAULT_MAX_DISTANCE), vec![0]);
            prop_assert!(hamming(ahash_luma(&src, 96, 128).unwrap(), ahash_luma(&decoded, 96, 128).unwrap()) <= DEFAULT_MAX_DISTANCE);
        }

        #[test]
        fn hash_ignores_global_brightness_offset(
            seed in any::<u64>(),
            offset in -40i32..40,
        ) {
            let w = 64u32;
            let h = 64u32;
            let src: Vec<u8> = pseudo_page(seed, w, h)
                .into_iter()
                .map(|value| value.clamp(48, 207))
                .collect();
            let shifted: Vec<u8> = src
                .iter()
                .map(|&v| (v as i32 + offset).clamp(0, 255) as u8)
                .collect();
            prop_assert_eq!(dhash_luma(&src, w, h), dhash_luma(&shifted, w, h));
        }

        #[test]
        fn hash_is_stable_under_light_noise(seed in any::<u64>(), noise in 1u8..8) {
            let w = 96u32;
            let h = 128u32;
            let src = pseudo_page(seed, w, h);
            let mut state = seed | 1;
            let noisy: Vec<u8> = src
                .iter()
                .map(|&v| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let delta = (state % (noise as u64 * 2 + 1)) as i32 - noise as i32;
                    (v as i32 + delta).clamp(0, 255) as u8
                })
                .collect();
            let d = hamming(dhash_luma(&src, w, h).unwrap(), dhash_luma(&noisy, w, h).unwrap());
            prop_assert!(d <= DEFAULT_MAX_DISTANCE, "noise {noise} distance {d}");
        }

        #[test]
        fn rgb_and_luma_hashes_agree(rgb in vec(any::<u8>(), 32 * 32 * 3)) {
            let luma = luma_from_rgb(&rgb, 32, 32).unwrap();
            prop_assert_eq!(dhash_rgb(&rgb, 32, 32), dhash_luma(&luma, 32, 32));
        }

        #[test]
        fn hamming_is_a_metric(a in any::<u64>(), b in any::<u64>(), c in any::<u64>()) {
            prop_assert_eq!(hamming(a, a), 0);
            prop_assert_eq!(hamming(a, b), hamming(b, a));
            prop_assert!(hamming(a, c) <= hamming(a, b) + hamming(b, c));
            prop_assert!(hamming(a, b) <= HASH_BITS);
        }

        #[test]
        fn groups_are_disjoint_and_cover_every_match(
            hashes in vec(0u64..65536, 0..24),
            max_distance in 0u32..12,
        ) {
            let groups = duplicate_groups(&hashes, max_distance);
            let mut seen = vec![false; hashes.len()];
            for group in &groups {
                prop_assert!(group.len() > 1);
                for &i in group {
                    prop_assert!(!seen[i], "index {i} in two groups");
                    seen[i] = true;
                }
            }
            // Every pair within the threshold must share a group.
            for i in 0..hashes.len() {
                for j in (i + 1)..hashes.len() {
                    if is_near_duplicate(hashes[i], hashes[j], max_distance) {
                        let gi = groups.iter().position(|g| g.contains(&i));
                        prop_assert!(gi.is_some());
                        prop_assert_eq!(gi, groups.iter().position(|g| g.contains(&j)));
                    }
                }
            }
        }
    }

    fn pseudo_page(seed: u64, w: u32, h: u32) -> Vec<u8> {
        let mut state = seed | 1;
        let mut out = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h {
            for x in 0..w {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                // Blend a low-frequency structure with per-pixel noise so the hash
                // has something stable to latch onto.
                let base = ((x * 255 / w) as u64 + (y * 127 / h) as u64) % 256;
                let jitter = (state >> 40) % 24;
                out.push(((base + jitter) % 256) as u8);
            }
        }
        out
    }
}

// KMK -->
#[cfg(test)]
mod batch_tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;

    fn image(seed: u8, width: u32, height: u32) -> LumaImage {
        let luma = (0..width * height)
            .map(|i| seed.wrapping_add((i % 251) as u8))
            .collect();
        LumaImage { luma, width, height }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn dhash_batch_equals_per_item(seeds in vec(any::<u8>(), 0..16)) {
            let images: Vec<LumaImage> = seeds.iter().map(|s| image(*s, 36, 32)).collect();
            let batch = dhash_luma_batch(&images);
            for (img, hash) in images.iter().zip(&batch) {
                prop_assert_eq!(*hash, dhash_luma(&img.luma, img.width, img.height));
            }
            // Grouping from images equals grouping the per-item hashes.
            let values: Vec<u64> = batch.iter().flatten().copied().collect();
            prop_assert_eq!(
                duplicate_groups_from_luma_batch(&images, DEFAULT_MAX_DISTANCE),
                duplicate_groups(&values, DEFAULT_MAX_DISTANCE),
            );
        }
    }

    #[test]
    fn batch_isolates_bad_images_and_keeps_indices() {
        let a = image(7, 36, 32);
        let bad = LumaImage { luma: vec![0; 5], width: 36, height: 32 };
        let images = vec![a.clone(), bad, a];
        let hashes = dhash_luma_batch(&images);
        assert!(hashes[0].is_some() && hashes[1].is_none() && hashes[2] == hashes[0]);
        assert_eq!(duplicate_groups_from_luma_batch(&images, 0), vec![vec![0, 2]]);
        assert!(dhash_luma_batch(&[]).is_empty());
    }
}
// KMK <--
