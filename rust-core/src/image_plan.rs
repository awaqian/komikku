// KMK -->
//! Reader image pipeline planning: decode sample-size, wide-page split
//! rectangles and prefetch priority, planned for a whole page list in one
//! call. Pure planning only — bitmap decode itself stays Android/Coil.

/// One page decode request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodePlanRequest {
    pub src_width: u32,
    pub src_height: u32,
    /// Keep doubling the sample size while the next step still reaches
    /// either target dimension (mirrors the legacy Kotlin OCR loop).
    pub target_width: u32,
    pub target_height: u32,
    /// Hard cap for either decoded dimension; 0 means no cap.
    pub max_dimension: u32,
    pub split_wide: bool,
    pub side_padding: u32,
}

/// Planned decode for one page. Rects are `(x, y, width, height)` in
/// decoded coordinates; second rect is zero-sized when not split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodePlan {
    pub sample_size: u32,
    pub decoded_width: u32,
    pub decoded_height: u32,
    pub is_wide: bool,
    pub first_rect: [u32; 4],
    pub second_rect: [u32; 4],
    pub est_bytes: u64,
    pub valid: bool,
}

pub fn plan_decode(req: &DecodePlanRequest) -> DecodePlan {
    if req.src_width == 0 || req.src_height == 0 {
        return DecodePlan {
            sample_size: 1,
            decoded_width: 0,
            decoded_height: 0,
            is_wide: false,
            first_rect: [0; 4],
            second_rect: [0; 4],
            est_bytes: 0,
            valid: false,
        };
    }
    let mut sample: u32 = 1;
    loop {
        let next = sample.saturating_mul(2);
        if next == sample {
            break;
        }
        let over_target = (req.target_width > 0 && req.src_width / next >= req.target_width)
            || (req.target_height > 0 && req.src_height / next >= req.target_height);
        let over_cap = req.max_dimension > 0
            && (req.src_width / sample > req.max_dimension
                || req.src_height / sample > req.max_dimension);
        if over_target || over_cap {
            sample = next;
        } else {
            break;
        }
    }
    let decoded_width = (req.src_width / sample).max(1);
    let decoded_height = (req.src_height / sample).max(1);
    let is_wide = req.src_width > req.src_height;
    let (first_rect, second_rect) = if req.split_wide && is_wide && decoded_width >= 2 {
        let half = decoded_width / 2;
        let first_w = (half + req.side_padding).min(decoded_width);
        (
            [0, 0, first_w, decoded_height],
            [half, 0, decoded_width - half, decoded_height],
        )
    } else {
        ([0, 0, decoded_width, decoded_height], [0; 4])
    };
    DecodePlan {
        sample_size: sample,
        decoded_width,
        decoded_height,
        is_wide,
        first_rect,
        second_rect,
        est_bytes: u64::from(decoded_width) * u64::from(decoded_height) * 4,
        valid: true,
    }
}

pub fn plan_decode_batch(requests: &[DecodePlanRequest]) -> Vec<DecodePlan> {
    requests.iter().map(plan_decode).collect()
}

/// Page state for prefetch planning: 0 ready, 1 queued, 2 missing, 3 error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrefetchCandidate {
    pub index: u32,
    /// Signed distance from the current page; positive is forward.
    pub distance: i32,
    pub state: u32,
    pub est_bytes: u64,
}

/// Order candidates for prefetch: missing before error, forward before
/// backward, nearer first, index tiebreak. Ready/queued/current pages are
/// dropped. Stops at `max_count` (0 = unlimited) or when the next page
/// would exceed `budget_bytes` (0 = unlimited); the first page is always
/// taken so a tiny budget cannot starve prefetch entirely.
pub fn plan_prefetch_priority(
    candidates: &[PrefetchCandidate],
    max_count: u32,
    budget_bytes: u64,
) -> Vec<u32> {
    let mut pool: Vec<&PrefetchCandidate> = candidates
        .iter()
        .filter(|c| c.distance != 0 && (c.state == 2 || c.state == 3))
        .collect();
    pool.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then_with(|| (a.distance < 0).cmp(&(b.distance < 0)))
            .then_with(|| a.distance.unsigned_abs().cmp(&b.distance.unsigned_abs()))
            .then_with(|| a.index.cmp(&b.index))
    });
    let mut out = Vec::new();
    let mut spent: u64 = 0;
    for c in pool {
        if max_count > 0 && out.len() >= max_count as usize {
            break;
        }
        if budget_bytes > 0 && !out.is_empty() && spent.saturating_add(c.est_bytes) > budget_bytes {
            continue;
        }
        spent = spent.saturating_add(c.est_bytes);
        out.push(c.index);
    }
    out
}

pub fn plan_prefetch_priority_batch(
    batches: &[(Vec<PrefetchCandidate>, u32, u64)],
) -> Vec<Vec<u32>> {
    batches
        .iter()
        .map(|(c, max, budget)| plan_prefetch_priority(c, *max, *budget))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn req(w: u32, h: u32) -> DecodePlanRequest {
        DecodePlanRequest {
            src_width: w,
            src_height: h,
            target_width: 1600,
            target_height: 2400,
            max_dimension: 0,
            split_wide: true,
            side_padding: 0,
        }
    }

    #[test]
    fn mirrors_legacy_ocr_sample_loop() {
        // Legacy: while (w/(s*2) >= 1600 || h/(s*2) >= 2400) s *= 2
        for (w, h) in [(800, 1200), (3200, 4800), (6400, 2000), (10000, 15000), (1600, 2400)] {
            let mut s = 1u32;
            while w / (s * 2) >= 1600 || h / (s * 2) >= 2400 {
                s *= 2;
            }
            assert_eq!(plan_decode(&req(w, h)).sample_size, s, "{w}x{h}");
        }
    }

    #[test]
    fn wide_split_rects_cover_page() {
        let p = plan_decode(&req(2000, 1000));
        assert!(p.is_wide);
        assert_eq!(p.first_rect, [0, 0, 1000, 1000]);
        assert_eq!(p.second_rect, [1000, 0, 1000, 1000]);
    }

    #[test]
    fn prefetch_orders_forward_missing_first() {
        let c = |index, distance, state| PrefetchCandidate {
            index,
            distance,
            state,
            est_bytes: 10,
        };
        let pool = vec![c(9, -1, 2), c(11, 1, 3), c(12, 2, 2), c(10, 0, 2), c(13, 3, 0)];
        assert_eq!(plan_prefetch_priority(&pool, 0, 0), vec![12, 9, 11]);
        assert_eq!(plan_prefetch_priority(&pool, 0, 15), vec![12]);
    }

    proptest! {
        #[test]
        fn decode_batch_matches_per_item(
            raw in prop::collection::vec((0u32..20000, 0u32..20000, 0u32..4000, 0u32..4000, 0u32..20000, any::<bool>(), 0u32..64), 0..64),
        ) {
            let reqs: Vec<DecodePlanRequest> = raw.into_iter().map(|(w,h,tw,th,cap,split,pad)| DecodePlanRequest{
                src_width:w, src_height:h, target_width:tw, target_height:th,
                max_dimension:cap, split_wide:split, side_padding:pad,
            }).collect();
            let batch = plan_decode_batch(&reqs);
            let single: Vec<DecodePlan> = reqs.iter().map(plan_decode).collect();
            prop_assert_eq!(&batch, &single);
            for (r, p) in reqs.iter().zip(&batch) {
                prop_assert!(p.sample_size.is_power_of_two());
                if p.valid {
                    prop_assert!(p.decoded_width >= 1 && p.decoded_height >= 1);
                    prop_assert_eq!(p.est_bytes, u64::from(p.decoded_width)*u64::from(p.decoded_height)*4);
                    if r.max_dimension > 0 {
                        prop_assert!(p.decoded_width <= r.max_dimension.max(1) || r.src_width / p.sample_size <= r.max_dimension);
                    }
                }
            }
        }

        #[test]
        fn prefetch_batch_matches_per_item(
            raw in prop::collection::vec(
                prop::collection::vec((0u32..200, -50i32..50, 0u32..4, 0u64..1_000_000), 0..40),
                0..16,
            ),
            max_count in 0u32..20,
            budget in 0u64..5_000_000,
        ) {
            let batches: Vec<(Vec<PrefetchCandidate>, u32, u64)> = raw.into_iter().map(|pool| {
                (pool.into_iter().map(|(index,distance,state,est_bytes)| PrefetchCandidate{index,distance,state,est_bytes}).collect(), max_count, budget)
            }).collect();
            let batch = plan_prefetch_priority_batch(&batches);
            let single: Vec<Vec<u32>> = batches.iter().map(|(c,m,b)| plan_prefetch_priority(c,*m,*b)).collect();
            prop_assert_eq!(batch, single);
        }
    }
}
// KMK <--
