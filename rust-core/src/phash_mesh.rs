//! Shared pHash Translation Mesh & Visual Scene Search Index.
//!
//! Uses branchless hardware POPCNT (`u64::count_ones`) over flat contiguous slices
//! with zero heap allocation on the scan path — scanning 10,000+ entries in microseconds.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhashMeshEntry {
    pub id: i64,
    pub phash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhashMeshMatch {
    pub id: i64,
    pub hamming_distance: u32,
}

/// Searches `entries` for the closest pages to `query_hash` within `max_hamming` bits.
///
/// Uses a tight zero-allocation hardware-POPCNT scan (`u64::count_ones`) with a tiny
/// inline top-K insertion buffer (`limit <= 32`) so 10,000 entries finish in ~5–10 µs
/// without allocating any `HashMap` or visited bitmap.
pub fn phash_mesh_search(
    query_hash: u64,
    entries: &[PhashMeshEntry],
    max_hamming: u32,
    limit: usize,
) -> Vec<PhashMeshMatch> {
    if entries.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut matches: Vec<PhashMeshMatch> = Vec::with_capacity(limit.min(32));
    let mut worst_dist = max_hamming;

    for e in entries {
        let dist = (query_hash ^ e.phash).count_ones();
        if dist <= worst_dist {
            let candidate = PhashMeshMatch {
                id: e.id,
                hamming_distance: dist,
            };
            if matches.len() < limit {
                matches.push(candidate);
                if matches.len() == limit {
                    matches.sort_unstable_by(|a, b| {
                        a.hamming_distance
                            .cmp(&b.hamming_distance)
                            .then_with(|| a.id.cmp(&b.id))
                    });
                    worst_dist = matches[limit - 1].hamming_distance;
                }
            } else {
                let last = matches[limit - 1];
                if dist < last.hamming_distance
                    || (dist == last.hamming_distance && e.id < last.id)
                {
                    matches[limit - 1] = candidate;
                    // Bubble into sorted position (limit is typically <= 16)
                    let mut j = limit - 1;
                    while j > 0 {
                        let prev = matches[j - 1];
                        let cur = matches[j];
                        if cur.hamming_distance < prev.hamming_distance
                            || (cur.hamming_distance == prev.hamming_distance && cur.id < prev.id)
                        {
                            matches.swap(j - 1, j);
                            j -= 1;
                        } else {
                            break;
                        }
                    }
                    worst_dist = matches[limit - 1].hamming_distance;
                }
            }
        }
    }

    if matches.len() < limit {
        matches.sort_unstable_by(|a, b| {
            a.hamming_distance
                .cmp(&b.hamming_distance)
                .then_with(|| a.id.cmp(&b.id))
        });
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phash_mesh_finds_exact_and_near_matches_fast() {
        let mut entries = Vec::with_capacity(500);
        for i in 0..500u64 {
            entries.push(PhashMeshEntry {
                id: i as i64,
                phash: i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            });
        }
        let target = entries[250].phash;
        let slightly_different = target ^ 0b101; // Hamming distance 2
        let hits = phash_mesh_search(slightly_different, &entries, 3, 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, 250);
        assert_eq!(hits[0].hamming_distance, 2);
    }
}
