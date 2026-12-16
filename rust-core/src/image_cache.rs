use md5::{Digest, Md5};

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn encode_hex_16(digest: &[u8]) -> String {
    let mut out = [0u8; 32];
    for (i, &b) in digest.iter().take(16).enumerate() {
        out[i * 2] = HEX_LOWER[(b >> 4) as usize];
        out[i * 2 + 1] = HEX_LOWER[(b & 0x0f) as usize];
    }
    String::from_utf8(out.to_vec()).expect("ascii hex")
}

/// DiskUtil-compatible filename only. MD5 is not an authenticity check.
pub fn image_cache_key(key: &str) -> String {
    let digest = Md5::digest(key.as_bytes());
    encode_hex_16(&digest)
}

/// Compute DiskUtil-compatible MD5 hex cache keys for a whole list of keys in one call.
pub fn image_cache_keys_batch(keys: &[String]) -> Vec<String> {
    let mut hasher = Md5::new();
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        hasher.update(key.as_bytes());
        let digest = hasher.finalize_reset();
        out.push(encode_hex_16(&digest));
    }
    out
}

/// Oldest first. Keep the longest recent suffix without summing beyond u64.
pub fn eviction_count(sizes: &[u64], mut budget: u64) -> u64 {
    for (i, &size) in sizes.iter().enumerate().rev() {
        if size > budget {
            return i as u64 + 1;
        }
        budget -= size;
    }
    0
}

/// One eviction query inside a batch request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictionBatchRequest {
    pub sizes: Vec<u64>,
    pub budget: u64,
}

/// Evaluate multiple eviction-count queries in one call.
pub fn eviction_counts_batch(requests: &[EvictionBatchRequest]) -> Vec<u64> {
    requests
        .iter()
        .map(|req| eviction_count(&req.sizes, req.budget))
        .collect()
}

/// Metadata for a single on-disk cache file used when planning LRU eviction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntryMeta {
    pub key: String,
    pub size_bytes: u64,
    pub last_modified_ms: i64,
}

/// Eviction plan for a cache directory under a byte budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEvictionPlan {
    pub evict_keys: Vec<String>,
    pub evicted_bytes: u64,
    pub remaining_bytes: u64,
}

/// Sort cache entries oldest-first by `(last_modified_ms, key)` and choose the minimal
/// oldest prefix to evict so remaining bytes fit within `budget`.
pub fn plan_cache_eviction(entries: &[CacheEntryMeta], budget: u64) -> CacheEvictionPlan {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&a, &b| {
        entries[a]
            .last_modified_ms
            .cmp(&entries[b].last_modified_ms)
            .then_with(|| entries[a].key.cmp(&entries[b].key))
    });

    let mut remaining_budget = budget;
    let mut evict_n = 0usize;
    let mut remaining_bytes = 0u64;
    for (pos, &idx) in order.iter().enumerate().rev() {
        let size = entries[idx].size_bytes;
        if size > remaining_budget {
            evict_n = pos + 1;
            break;
        }
        remaining_budget -= size;
        remaining_bytes += size;
    }

    let mut evict_keys = Vec::with_capacity(evict_n);
    let mut evicted_bytes = 0u64;
    for &idx in &order[..evict_n] {
        evict_keys.push(entries[idx].key.clone());
        evicted_bytes = evicted_bytes.saturating_add(entries[idx].size_bytes);
    }

    CacheEvictionPlan {
        evict_keys,
        evicted_bytes,
        remaining_bytes,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    #[test]
    fn known_key() {
        assert_eq!(
            super::image_cache_key("abc"),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }
    proptest! {
        #[test]
        fn minimal_prefix(sizes in prop::collection::vec(any::<u64>(), 0..128), limit in any::<u64>()) {
            let n = super::eviction_count(&sizes, limit) as usize;
            let remaining: u128 = sizes[n..].iter().copied().map(u128::from).sum();
            prop_assert!(remaining <= limit as u128);
            prop_assert!(n == 0 || remaining + sizes[n-1] as u128 > limit as u128);
        }

        #[test]
        fn lowercase_utf8(key in any::<String>()) {
            use md5::Digest;
            let bytes = md5::Md5::digest(key.as_bytes());
            let expected: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            prop_assert_eq!(super::image_cache_key(&key), expected);
        }

        #[test]
        fn batch_keys_match_per_item(keys in prop::collection::vec(any::<String>(), 0..128)) {
            let batch = super::image_cache_keys_batch(&keys);
            let single: Vec<String> = keys.iter().map(|k| super::image_cache_key(k)).collect();
            prop_assert_eq!(batch, single);
        }

        #[test]
        fn batch_eviction_matches_per_item(
            reqs in prop::collection::vec(
                (prop::collection::vec(any::<u64>(), 0..64), any::<u64>()),
                0..32,
            )
        ) {
            let inputs: Vec<super::EvictionBatchRequest> = reqs
                .into_iter()
                .map(|(sizes, budget)| super::EvictionBatchRequest { sizes, budget })
                .collect();
            let batch = super::eviction_counts_batch(&inputs);
            let single: Vec<u64> = inputs
                .iter()
                .map(|r| super::eviction_count(&r.sizes, r.budget))
                .collect();
            prop_assert_eq!(batch, single);
        }

        #[test]
        fn plan_eviction_matches_sorted_eviction_count(
            raw in prop::collection::vec(
                ("[a-z0-9_]{1,16}", 0u64..10_000_000u64, -1_000_000i64..1_000_000i64),
                0..128,
            ),
            budget in 0u64..50_000_000u64,
        ) {
            let entries: Vec<super::CacheEntryMeta> = raw
                .into_iter()
                .map(|(key, size_bytes, last_modified_ms)| super::CacheEntryMeta {
                    key,
                    size_bytes,
                    last_modified_ms,
                })
                .collect();
            let plan = super::plan_cache_eviction(&entries, budget);

            let mut sorted = entries.clone();
            sorted.sort_by(|a, b| {
                a.last_modified_ms
                    .cmp(&b.last_modified_ms)
                    .then_with(|| a.key.cmp(&b.key))
            });
            let sorted_sizes: Vec<u64> = sorted.iter().map(|e| e.size_bytes).collect();
            let expected_n = super::eviction_count(&sorted_sizes, budget) as usize;
            let expected_keys: Vec<String> = sorted[..expected_n]
                .iter()
                .map(|e| e.key.clone())
                .collect();
            let expected_evicted: u64 = sorted[..expected_n].iter().map(|e| e.size_bytes).sum();
            let expected_remaining: u64 = sorted[expected_n..].iter().map(|e| e.size_bytes).sum();

            prop_assert_eq!(plan.evict_keys, expected_keys);
            prop_assert_eq!(plan.evicted_bytes, expected_evicted);
            prop_assert_eq!(plan.remaining_bytes, expected_remaining);
            prop_assert!(plan.remaining_bytes <= budget);
        }
    }
}
