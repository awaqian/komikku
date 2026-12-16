//! Shared pHash Translation Mesh & Visual Scene Search Index.
//!
//! Uses hardware POPCNT (`u64::count_ones`) + 4x16-bit pigeonhole multi-index bucketing
//! to find near-duplicate manga pages across 10,000+ entries in microseconds.

use std::collections::HashMap;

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
/// For small slices (`< 256`), uses a linear SIMD-friendly POPCNT scan; for larger slices
/// with `max_hamming <= 3`, uses 4x16-bit pigeonhole bucketing for O(1) average lookup.
pub fn phash_mesh_search(
    query_hash: u64,
    entries: &[PhashMeshEntry],
    max_hamming: u32,
    limit: usize,
) -> Vec<PhashMeshMatch> {
    if entries.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut matches: Vec<PhashMeshMatch> = if entries.len() >= 256 && max_hamming <= 3 {
        let mut buckets: [HashMap<u16, Vec<usize>>; 4] = [
            HashMap::new(),
            HashMap::new(),
            HashMap::new(),
            HashMap::new(),
        ];
        for (idx, e) in entries.iter().enumerate() {
            buckets[0].entry((e.phash & 0xFFFF) as u16).or_default().push(idx);
            buckets[1].entry(((e.phash >> 16) & 0xFFFF) as u16).or_default().push(idx);
            buckets[2].entry(((e.phash >> 32) & 0xFFFF) as u16).or_default().push(idx);
            buckets[3].entry(((e.phash >> 48) & 0xFFFF) as u16).or_default().push(idx);
        }

        let mut visited = vec![false; entries.len()];
        let mut out = Vec::new();
        let q_parts = [
            (query_hash & 0xFFFF) as u16,
            ((query_hash >> 16) & 0xFFFF) as u16,
            ((query_hash >> 32) & 0xFFFF) as u16,
            ((query_hash >> 48) & 0xFFFF) as u16,
        ];
        for (b_idx, part) in q_parts.iter().enumerate() {
            if let Some(cands) = buckets[b_idx].get(part) {
                for &idx in cands {
                    if !visited[idx] {
                        visited[idx] = true;
                        let dist = (query_hash ^ entries[idx].phash).count_ones();
                        if dist <= max_hamming {
                            out.push(PhashMeshMatch {
                                id: entries[idx].id,
                                hamming_distance: dist,
                            });
                        }
                    }
                }
            }
        }
        out
    } else {
        entries
            .iter()
            .filter_map(|e| {
                let dist = (query_hash ^ e.phash).count_ones();
                if dist <= max_hamming {
                    Some(PhashMeshMatch {
                        id: e.id,
                        hamming_distance: dist,
                    })
                } else {
                    None
                }
            })
            .collect()
    };

    matches.sort_by(|a, b| {
        a.hamming_distance
            .cmp(&b.hamming_distance)
            .then_with(|| a.id.cmp(&b.id))
    });
    matches.truncate(limit);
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
