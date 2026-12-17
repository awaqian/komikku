//! Serverless LAN/P2P Sync CRDT engine (LWW-Element-Set + Max-Register).
//!
//! Features an O(N) zero-hash two-pointer merge fast-path when inputs are already sorted by
//! `chapter_key` (e.g. SQLite `ORDER BY chapter_key`), plus a fast FNV-1a HashMap fallback
//! for arbitrarily ordered inputs.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrdtChapterState {
    pub chapter_key: String,
    pub read: bool,
    pub bookmark: bool,
    pub last_page_read: i32,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrdtMergeResult {
    pub merged: Vec<CrdtChapterState>,
    pub local_wins: u32,
    pub remote_wins: u32,
}

#[derive(Default)]
struct Fnv1aHasher(u64);

impl Hasher for Fnv1aHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325u64
        } else {
            self.0
        };
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }
}

#[derive(Clone, Copy)]
struct CompactState {
    read: bool,
    bookmark: bool,
    last_page_read: i32,
    updated_at_ms: i64,
}

#[inline]
fn is_strictly_sorted_unique(slice: &[CrdtChapterState]) -> bool {
    slice
        .windows(2)
        .all(|w| w[0].chapter_key.as_bytes() < w[1].chapter_key.as_bytes())
}

/// Deterministically merges `local` and `remote` chapter states using Last-Write-Wins
/// (`updated_at_ms`) with monotonic tie-breaking (`read` OR, `max(last_page_read)`).
/// Commutative, associative, and idempotent (true state-based CRDT join).
pub fn crdt_merge_chapter_states(
    local: &[CrdtChapterState],
    remote: &[CrdtChapterState],
) -> CrdtMergeResult {
    // Fast-path: O(N) zero-hash, zero-sort two-pointer merge when both slices are sorted & unique
    if is_strictly_sorted_unique(local) && is_strictly_sorted_unique(remote) {
        let mut merged = Vec::with_capacity(local.len().max(remote.len()));
        let mut local_wins = 0u32;
        let mut remote_wins = 0u32;
        let (mut i, mut j) = (0usize, 0usize);

        while i < local.len() && j < remote.len() {
            let l = &local[i];
            let r = &remote[j];
            match l.chapter_key.as_bytes().cmp(r.chapter_key.as_bytes()) {
                Ordering::Less => {
                    merged.push(l.clone());
                    i += 1;
                }
                Ordering::Greater => {
                    merged.push(r.clone());
                    remote_wins += 1;
                    j += 1;
                }
                Ordering::Equal => {
                    if r.updated_at_ms > l.updated_at_ms {
                        merged.push(r.clone());
                        remote_wins += 1;
                    } else if r.updated_at_ms == l.updated_at_ms {
                        merged.push(CrdtChapterState {
                            chapter_key: l.chapter_key.clone(),
                            read: l.read || r.read,
                            bookmark: l.bookmark || r.bookmark,
                            last_page_read: l.last_page_read.max(r.last_page_read),
                            updated_at_ms: l.updated_at_ms,
                        });
                        local_wins += 1;
                    } else {
                        merged.push(l.clone());
                        local_wins += 1;
                    }
                    i += 1;
                    j += 1;
                }
            }
        }
        while i < local.len() {
            merged.push(local[i].clone());
            i += 1;
        }
        while j < remote.len() {
            merged.push(remote[j].clone());
            remote_wins += 1;
            j += 1;
        }

        return CrdtMergeResult {
            merged,
            local_wins,
            remote_wins,
        };
    }

    // General fallback: FNV-1a HashMap with Copy CompactState + single-allocation output
    let mut map: HashMap<&str, CompactState, BuildHasherDefault<Fnv1aHasher>> =
        HashMap::with_capacity_and_hasher(
            local.len().saturating_add(remote.len()),
            BuildHasherDefault::default(),
        );

    for l in local {
        map.insert(
            l.chapter_key.as_str(),
            CompactState {
                read: l.read,
                bookmark: l.bookmark,
                last_page_read: l.last_page_read,
                updated_at_ms: l.updated_at_ms,
            },
        );
    }

    let mut local_wins = 0u32;
    let mut remote_wins = 0u32;

    for r in remote {
        if let Some(cur) = map.get_mut(r.chapter_key.as_str()) {
            if r.updated_at_ms > cur.updated_at_ms {
                cur.read = r.read;
                cur.bookmark = r.bookmark;
                cur.last_page_read = r.last_page_read;
                cur.updated_at_ms = r.updated_at_ms;
                remote_wins += 1;
            } else if r.updated_at_ms == cur.updated_at_ms {
                cur.read |= r.read;
                cur.bookmark |= r.bookmark;
                cur.last_page_read = cur.last_page_read.max(r.last_page_read);
                local_wins += 1;
            } else {
                local_wins += 1;
            }
        } else {
            map.insert(
                r.chapter_key.as_str(),
                CompactState {
                    read: r.read,
                    bookmark: r.bookmark,
                    last_page_read: r.last_page_read,
                    updated_at_ms: r.updated_at_ms,
                },
            );
            remote_wins += 1;
        }
    }

    let mut entries: Vec<(&str, CompactState)> = map.into_iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));

    let mut merged = Vec::with_capacity(entries.len());
    for (k, s) in entries {
        merged.push(CrdtChapterState {
            chapter_key: k.to_owned(),
            read: s.read,
            bookmark: s.bookmark,
            last_page_read: s.last_page_read,
            updated_at_ms: s.updated_at_ms,
        });
    }

    CrdtMergeResult {
        merged,
        local_wins,
        remote_wins,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crdt_merge_is_commutative_and_picks_newest_progress() {
        let a = vec![CrdtChapterState {
            chapter_key: "op:1100".to_string(),
            read: false,
            bookmark: false,
            last_page_read: 5,
            updated_at_ms: 1000,
        }];
        let b = vec![
            CrdtChapterState {
                chapter_key: "op:1100".to_string(),
                read: true,
                bookmark: true,
                last_page_read: 19,
                updated_at_ms: 2000,
            },
            CrdtChapterState {
                chapter_key: "op:1101".to_string(),
                read: false,
                bookmark: false,
                last_page_read: 2,
                updated_at_ms: 1500,
            },
        ];

        let ab = crdt_merge_chapter_states(&a, &b);
        let ba = crdt_merge_chapter_states(&b, &a);
        assert_eq!(ab.merged, ba.merged);
        assert_eq!(ab.merged.len(), 2);
        assert!(ab.merged[0].read);
        assert_eq!(ab.merged[0].last_page_read, 19);
    }
}
