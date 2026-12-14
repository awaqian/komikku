//! Reader prefetch policy: which neighbouring pages to warm up next, and in what order.
//!
//! Before this module the policy lived inline in `HttpPageLoader.prefetchChapterPages`: take
//! `startIndex`, clamp it, and enqueue the contiguous window `[start, start + count)`. Two problems
//! with that, both visible from the call sites:
//!
//! * The window is forward-only, so a reader who scrolls *back* one page always pays a full network
//!   round trip. Manga readers go backwards constantly (re-reading the previous panel).
//! * The window is not a priority list. Every page in it is enqueued with the same `ADJACENT`
//!   priority, so the page the reader will actually see next is not ordered ahead of page
//!   `start + 7`. `PriorityPage` then breaks the tie on insertion order, which happens to be
//!   ascending — but only because the loop is ascending, and only until a retry re-enters the queue.
//!
//! This module turns that into an explicit, testable plan: a bounded window in both directions,
//! ordered nearest-first, forward before backward, never containing the page that is already being
//! loaded. The loader keeps its own queue and its own `PriorityPage`; it just enqueues in plan order.
//!
//! Invariants (see `prop_tests`):
//! 1. Every index is `< page_count` and no index repeats.
//! 2. The current page is never in the plan — it is already being loaded by the caller.
//! 3. The plan is at most `forward + backward` long (both capped at [`MAX_WINDOW`]).
//! 4. The forward half is strictly ascending and all `> current`; the backward half is strictly
//!    descending and all `< current`. Nearest first in both directions.
//! 5. Monotone: widening `forward` never removes a forward index from the plan.
//! 6. Exact coverage: a page `p` is in the plan iff `p` is within the requested distance in its
//!    direction and inside `0..page_count`.

use serde::{Deserialize, Serialize};

/// Upper bound on each direction of the window. `ReaderViewModel` asks for the preload size (2-5
/// pages in practice); the cap exists so a corrupt preference cannot turn one page turn into a
/// thousand network requests.
pub const MAX_WINDOW: u32 = 32;

/// A prefetch plan: the page indices to warm, already in the order they should be requested.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefetchPlan {
    /// Indices in request order: forward nearest-first, then backward nearest-first.
    pub indices: Vec<u32>,
    /// How many leading entries of [`Self::indices`] belong to the forward half.
    pub forward_len: usize,
}

impl PrefetchPlan {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

/// Source x for a crop of width / 2. Odd spreads skip the centre pixel like ImageUtil.
pub fn reader_half_start(width: u32, rtl: bool, inserted: bool, invert: bool) -> u32 {
    if rtl ^ inserted ^ invert {
        width - width / 2
    } else {
        0
    }
}

/// Build the prefetch plan for a reader sitting on `current_index`.
///
/// `forward` and `backward` are the requested window sizes in each direction; both are clamped to
/// [`MAX_WINDOW`]. A `page_count` of zero yields an empty plan, as does a `current_index` outside
/// the chapter (the caller is then looking at something that is not a page of this chapter).
pub fn plan_prefetch(
    current_index: u32,
    page_count: u32,
    forward: u32,
    backward: u32,
) -> PrefetchPlan {
    if page_count == 0 || current_index >= page_count {
        return PrefetchPlan {
            indices: Vec::new(),
            forward_len: 0,
        };
    }

    let forward = forward.min(MAX_WINDOW);
    let backward = backward.min(MAX_WINDOW);
    let mut indices = Vec::with_capacity((forward + backward) as usize);

    // Forward half: nearest first, stops at the last page.
    let mut ahead = current_index;
    let mut taken = 0u32;
    while taken < forward {
        let Some(next) = ahead.checked_add(1) else {
            break;
        };
        if next >= page_count {
            break;
        }
        indices.push(next);
        ahead = next;
        taken += 1;
    }
    let forward_len = indices.len();

    // Backward half: nearest first, stops at page 0.
    let mut behind = current_index;
    let mut taken = 0u32;
    while taken < backward {
        let Some(prev) = behind.checked_sub(1) else {
            break;
        };
        indices.push(prev);
        behind = prev;
        taken += 1;
    }

    PrefetchPlan {
        indices,
        forward_len,
    }
}

/// JSON entry point for the JNI bridge: `{"current":3,"page_count":20,"forward":2,"backward":2}`.
pub fn plan_prefetch_json(raw: &str) -> String {
    #[derive(Deserialize)]
    struct Request {
        #[serde(default)]
        current: i64,
        #[serde(default)]
        page_count: i64,
        #[serde(default)]
        forward: i64,
        #[serde(default)]
        backward: i64,
    }

    let req: Request = if raw.trim().is_empty() {
        Request {
            current: 0,
            page_count: 0,
            forward: 0,
            backward: 0,
        }
    } else {
        match serde_json::from_str(raw) {
            Ok(req) => req,
            Err(_) => {
                return serde_json::to_string(&PrefetchPlan {
                    indices: Vec::new(),
                    forward_len: 0,
                })
                .unwrap_or_else(|_| "{\"indices\":[],\"forward_len\":0}".to_string())
            }
        }
    };

    let to_u32 = |v: i64| -> Option<u32> { u32::try_from(v).ok() };
    let plan = match (
        to_u32(req.current),
        to_u32(req.page_count),
        to_u32(req.forward),
        to_u32(req.backward),
    ) {
        (Some(current), Some(page_count), Some(forward), Some(backward)) => {
            plan_prefetch(current, page_count, forward, backward)
        }
        // Negative or absurd inputs are treated as "nothing to prefetch", never as a panic.
        _ => PrefetchPlan {
            indices: Vec::new(),
            forward_len: 0,
        },
    };
    serde_json::to_string(&plan)
        .unwrap_or_else(|_| "{\"indices\":[],\"forward_len\":0}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_bounded_by_the_chapter() {
        assert_eq!(plan_prefetch(0, 0, 3, 2).indices, Vec::<u32>::new());
        assert_eq!(plan_prefetch(5, 3, 3, 2).indices, Vec::<u32>::new());
        assert_eq!(plan_prefetch(0, 1, 3, 2).indices, Vec::<u32>::new());
        assert_eq!(plan_prefetch(0, 5, 2, 2).indices, vec![1, 2]);
        assert_eq!(plan_prefetch(4, 5, 2, 2).indices, vec![3, 2]);
    }

    #[test]
    fn forward_pages_come_before_backward_pages() {
        let plan = plan_prefetch(10, 20, 2, 3);
        assert_eq!(plan.indices, vec![11, 12, 9, 8, 7]);
        assert_eq!(plan.forward_len, 2);
    }

    #[test]
    fn huge_windows_are_capped_not_allocated() {
        let plan = plan_prefetch(500, 1000, u32::MAX, u32::MAX);
        assert_eq!(plan.indices.len(), (MAX_WINDOW * 2) as usize);
        assert_eq!(plan.forward_len, MAX_WINDOW as usize);
    }

    #[test]
    fn json_entry_point_handles_hostile_payloads() {
        let ok = plan_prefetch_json(r#"{"current":2,"page_count":6,"forward":2,"backward":1}"#);
        assert_eq!(ok, r#"{"indices":[3,4,1],"forward_len":2}"#);
        assert_eq!(plan_prefetch_json(""), r#"{"indices":[],"forward_len":0}"#);
        assert_eq!(
            plan_prefetch_json("{bad"),
            r#"{"indices":[],"forward_len":0}"#
        );
        assert_eq!(
            plan_prefetch_json(r#"{"current":-4,"page_count":6,"forward":2,"backward":1}"#),
            r#"{"indices":[],"forward_len":0}"#
        );
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::prop::check;

    #[test]
    fn plan_is_in_bounds_deduplicated_and_never_the_current_page() {
        check(
            "plan_is_in_bounds_deduplicated_and_never_the_current_page",
            0x9E_1F0,
            |r| {
                (
                    r.range(0, 40) as u32,
                    r.range(0, 40) as u32,
                    r.range(0, 6) as u32,
                    r.range(0, 6) as u32,
                )
            },
            |&(current, count, forward, backward)| {
                let plan = plan_prefetch(current, count, forward, backward);
                if plan.indices.len() > (forward + backward) as usize {
                    return Err(format!("plan longer than the request: {plan:?}"));
                }
                let mut seen = std::collections::HashSet::new();
                for &idx in &plan.indices {
                    if idx >= count {
                        return Err(format!("index {idx} >= page_count {count}"));
                    }
                    if idx == current {
                        return Err(format!("plan contains the current page {current}"));
                    }
                    if !seen.insert(idx) {
                        return Err(format!("duplicate index {idx} in {plan:?}"));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn halves_are_ordered_nearest_first() {
        check(
            "halves_are_ordered_nearest_first",
            0x2B_77,
            |r| {
                (
                    r.range(0, 40) as u32,
                    r.range(1, 41) as u32,
                    r.range(0, 6) as u32,
                    r.range(0, 6) as u32,
                )
            },
            |&(current, count, forward, backward)| {
                let plan = plan_prefetch(current, count, forward, backward);
                let (fwd, bwd) = plan.indices.split_at(plan.forward_len);
                if fwd.windows(2).any(|w| w[1] != w[0] + 1) {
                    return Err(format!("forward half not ascending: {fwd:?}"));
                }
                if bwd.windows(2).any(|w| w[1] + 1 != w[0]) {
                    return Err(format!("backward half not descending: {bwd:?}"));
                }
                if fwd.iter().any(|&i| i <= current) {
                    return Err(format!(
                        "forward half contains {fwd:?} for current {current}"
                    ));
                }
                if bwd.iter().any(|&i| i >= current) {
                    return Err(format!(
                        "backward half contains {bwd:?} for current {current}"
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn widening_the_window_never_drops_a_page() {
        check(
            "widening_the_window_never_drops_a_page",
            0x4C_0DE,
            |r| {
                (
                    r.range(0, 40) as u32,
                    r.range(1, 41) as u32,
                    r.range(0, 5) as u32,
                    r.range(0, 5) as u32,
                )
            },
            |&(current, count, forward, backward)| {
                let narrow = plan_prefetch(current, count, forward, backward);
                let wider = plan_prefetch(current, count, forward + 1, backward);
                for idx in &narrow.indices {
                    if !wider.indices.contains(idx) {
                        return Err(format!(
                            "widening forward dropped {idx}: {narrow:?} -> {wider:?}"
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn plan_covers_exactly_the_requested_neighbourhood() {
        check(
            "plan_covers_exactly_the_requested_neighbourhood",
            0x5A_5A5,
            |r| {
                (
                    r.range(0, 30) as u32,
                    r.range(1, 31) as u32,
                    r.range(0, 4) as u32,
                    r.range(0, 4) as u32,
                )
            },
            |&(current, count, forward, backward)| {
                let plan = plan_prefetch(current, count, forward, backward);
                for p in 0..count {
                    let expected = if current >= count {
                        false
                    } else if p > current {
                        p - current <= forward
                    } else if p < current {
                        current - p <= backward
                    } else {
                        false
                    };
                    let actual = plan.indices.contains(&p);
                    if expected != actual {
                        return Err(format!(
                            "page {p} expected={expected} actual={actual} in {plan:?} (current={current}, count={count})"
                        ));
                    }
                }
                Ok(())
            },
        );
    }
}
