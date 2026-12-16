//! Single-file indexed `.kpack` container with automatic BLAKE3 deduplication.
//!
//! Replaces tens of thousands of tiny per-page files on Android SAF/Scoped Storage
//! with one flat binary packfile offering O(1) page extraction and zero duplicate
//! storage for repeated blank/credit pages.

use std::collections::HashMap;

const KPACK_MAGIC: &[u8; 4] = b"KPK1";
const KPACK_HEADER_LEN: usize = 4 + 4 + 4; // magic + page_count + unique_blob_count
const INDEX_ENTRY_LEN: usize = 8 + 4; // offset (u64) + length (u32)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KpackPackStats {
    pub page_count: u32,
    pub unique_blobs: u32,
    pub deduplicated_bytes: u64,
    pub pack_bytes: Vec<u8>,
}

/// Packs raw page byte slices into a single BLAKE3-deduplicated `.kpack` binary container.
pub fn pack_pages_kpack(pages: &[Vec<u8>]) -> KpackPackStats {
    let mut seen: HashMap<[u8; 32], (u64, u32)> = HashMap::with_capacity(pages.len());
    let mut index_entries: Vec<(u64, u32)> = Vec::with_capacity(pages.len());
    let mut blob_store: Vec<u8> = Vec::new();
    let mut dedup_bytes: u64 = 0;

    let data_base = (KPACK_HEADER_LEN + pages.len() * INDEX_ENTRY_LEN) as u64;

    for page in pages {
        let hash = *blake3::hash(page).as_bytes();
        if let Some(&(offset, len)) = seen.get(&hash) {
            index_entries.push((offset, len));
            dedup_bytes += page.len() as u64;
        } else {
            let offset = data_base + blob_store.len() as u64;
            let len = page.len() as u32;
            blob_store.extend_from_slice(page);
            seen.insert(hash, (offset, len));
            index_entries.push((offset, len));
        }
    }

    let unique_blobs = seen.len() as u32;
    let total_size = data_base as usize + blob_store.len();
    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(KPACK_MAGIC);
    out.extend_from_slice(&(pages.len() as u32).to_le_bytes());
    out.extend_from_slice(&unique_blobs.to_le_bytes());

    for (offset, len) in index_entries {
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
    }
    out.extend_from_slice(&blob_store);

    KpackPackStats {
        page_count: pages.len() as u32,
        unique_blobs,
        deduplicated_bytes: dedup_bytes,
        pack_bytes: out,
    }
}

/// Returns the number of pages stored in a `.kpack` buffer in O(1).
pub fn read_kpack_page_count(kpack: &[u8]) -> Option<u32> {
    if kpack.len() < KPACK_HEADER_LEN || &kpack[0..4] != KPACK_MAGIC {
        return None;
    }
    Some(u32::from_le_bytes(kpack[4..8].try_into().ok()?))
}

/// Extracts a single page slice from a `.kpack` buffer in O(1) without scanning.
pub fn extract_kpack_page(kpack: &[u8], page_index: u32) -> Option<Vec<u8>> {
    let count = read_kpack_page_count(kpack)?;
    if page_index >= count {
        return None;
    }
    let entry_off = KPACK_HEADER_LEN + (page_index as usize) * INDEX_ENTRY_LEN;
    if entry_off + INDEX_ENTRY_LEN > kpack.len() {
        return None;
    }
    let offset = u64::from_le_bytes(kpack[entry_off..entry_off + 8].try_into().ok()?) as usize;
    let len = u32::from_le_bytes(kpack[entry_off + 8..entry_off + 12].try_into().ok()?) as usize;
    let end = offset.checked_add(len)?;
    if end > kpack.len() {
        return None;
    }
    Some(kpack[offset..end].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kpack_deduplicates_and_extracts_o1() {
        let p0 = vec![0xAA; 1024];
        let p1 = vec![0xBB; 512];
        let p2 = vec![0xAA; 1024]; // identical to p0
        let stats = pack_pages_kpack(&[p0.clone(), p1.clone(), p2.clone()]);
        assert_eq!(stats.page_count, 3);
        assert_eq!(stats.unique_blobs, 2);
        assert_eq!(stats.deduplicated_bytes, 1024);

        assert_eq!(read_kpack_page_count(&stats.pack_bytes), Some(3));
        assert_eq!(extract_kpack_page(&stats.pack_bytes, 0).as_deref(), Some(p0.as_slice()));
        assert_eq!(extract_kpack_page(&stats.pack_bytes, 1).as_deref(), Some(p1.as_slice()));
        assert_eq!(extract_kpack_page(&stats.pack_bytes, 2).as_deref(), Some(p2.as_slice()));
        assert!(extract_kpack_page(&stats.pack_bytes, 3).is_none());
    }
}
