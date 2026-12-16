//! Serverless LAN/P2P Sync CRDT engine (LWW-Element-Set + Max-Register).
//!
//! Deterministically merges reading progress, bookmarks, and favorite states across
//! two devices (e.g. phone <-> tablet over local Wi-Fi) with zero conflicts and zero
//! central cloud server required.

use std::collections::HashMap;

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

/// Deterministically merges `local` and `remote` chapter states using Last-Write-Wins
/// (`updated_at_ms`) with monotonic tie-breaking (`read` OR, `max(last_page_read)`).
/// Commutative, associative, and idempotent (true state-based CRDT join).
pub fn crdt_merge_chapter_states(
    local: &[CrdtChapterState],
    remote: &[CrdtChapterState],
) -> CrdtMergeResult {
    let mut map: HashMap<&str, (CrdtChapterState, bool)> =
        HashMap::with_capacity(local.len() + remote.len());

    for l in local {
        map.insert(l.chapter_key.as_str(), (l.clone(), true));
    }

    let mut local_wins = 0u32;
    let mut remote_wins = 0u32;

    for r in remote {
        if let Some((cur, is_local)) = map.get_mut(r.chapter_key.as_str()) {
            if r.updated_at_ms > cur.updated_at_ms {
                *cur = r.clone();
                *is_local = false;
                remote_wins += 1;
            } else if r.updated_at_ms == cur.updated_at_ms {
                // Monotonic join on identical timestamps guarantees strict commutativity
                cur.read = cur.read || r.read;
                cur.bookmark = cur.bookmark || r.bookmark;
                cur.last_page_read = cur.last_page_read.max(r.last_page_read);
                local_wins += 1;
            } else {
                local_wins += 1;
            }
        } else {
            map.insert(r.chapter_key.as_str(), (r.clone(), false));
            remote_wins += 1;
        }
    }

    let mut merged: Vec<CrdtChapterState> = map.into_values().map(|(s, _)| s).collect();
    merged.sort_by(|a, b| a.chapter_key.cmp(&b.chapter_key));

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
