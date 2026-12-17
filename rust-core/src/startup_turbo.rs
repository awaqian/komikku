//! Extreme cold-start & Frame #1 acceleration engine:
//! - OS page-cache prefetching (`posix_fadvise(POSIX_FADV_WILLNEED)`) for SQLite DB & caches
//! - Compact BLAKE3-verified binary snapshot for instant Frame #1 Library hydration
//! - Single-draw-call RGB565 Cover Texture Atlas packer

use std::fs::File;

const SNAPSHOT_MAGIC: &[u8; 4] = b"KMK1";
const SNAPSHOT_HEADER_LEN: usize = 4 + 4 + 16; // magic + count + blake3-128

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySnapshotItem {
    pub manga_id: i64,
    pub category_id: i64,
    pub unread_count: i32,
    pub dominant_color: i32,
    pub title: String,
    pub cover_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasTileRect {
    pub index: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverAtlasResult {
    pub width: u32,
    pub height: u32,
    /// Little-endian RGB565 pixel data (`width * height * 2` bytes).
    pub rgb565_bytes: Vec<u8>,
    pub tiles: Vec<AtlasTileRect>,
}

/// Advises the OS kernel to asynchronously prefetch hot files (e.g. `tachiyomi.db`,
/// `tachiyomi.db-wal`, cover snapshot) into the page cache before SQLite/Coil reads them.
/// Returns the number of files successfully prefetched.
pub fn prefetch_hot_files(paths: &[String], max_bytes_per_file: u64) -> u32 {
    let mut prefetched = 0u32;
    let cap = max_bytes_per_file.min(64 * 1024 * 1024);

    for path in paths {
        if path.is_empty() {
            continue;
        }
        let Ok(file) = File::open(path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else {
            continue;
        };
        let len = meta.len().min(cap);
        if len == 0 {
            continue;
        }
        if advise_willneed(&file, len) {
            prefetched += 1;
        }
    }
    prefetched
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn advise_willneed(file: &File, len: u64) -> bool {
    use std::os::unix::io::AsRawFd;
    const POSIX_FADV_WILLNEED: i32 = 3;

    extern "C" {
        fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
    }

    let clamped = i64::try_from(len).unwrap_or(i64::MAX);
    // SAFETY: `file.as_raw_fd()` is a valid open file descriptor for the duration of the call,
    // and `posix_fadvise` is a pure kernel hint with no memory safety preconditions.
    let rc = unsafe { posix_fadvise(file.as_raw_fd(), 0, clamped, POSIX_FADV_WILLNEED) };
    rc == 0
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn advise_willneed(_file: &File, _len: u64) -> bool {
    true
}

/// Encodes top visible library rows into a compact BLAKE3-verified binary snapshot
/// that decodes in microseconds for instant Frame #1 hydration.
pub fn encode_library_snapshot(items: &[LibrarySnapshotItem]) -> Vec<u8> {
    let est_size = SNAPSHOT_HEADER_LEN
        + items
            .iter()
            .map(|it| 28 + it.title.len() + it.cover_url.len())
            .sum::<usize>();
    let mut buf = Vec::with_capacity(est_size);
    buf.extend_from_slice(SNAPSHOT_MAGIC);
    buf.extend_from_slice(&(items.len() as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]); // placeholder for BLAKE3-128

    for it in items {
        buf.extend_from_slice(&it.manga_id.to_le_bytes());
        buf.extend_from_slice(&it.category_id.to_le_bytes());
        buf.extend_from_slice(&it.unread_count.to_le_bytes());
        buf.extend_from_slice(&it.dominant_color.to_le_bytes());

        let title_bytes = it.title.as_bytes();
        let title_len = title_bytes.len().min(u16::MAX as usize);
        buf.extend_from_slice(&(title_len as u16).to_le_bytes());
        buf.extend_from_slice(&title_bytes[..title_len]);

        let url_bytes = it.cover_url.as_bytes();
        let url_len = url_bytes.len().min(u16::MAX as usize);
        buf.extend_from_slice(&(url_len as u16).to_le_bytes());
        buf.extend_from_slice(&url_bytes[..url_len]);
    }

    let hash = blake3::hash(&buf[SNAPSHOT_HEADER_LEN..]);
    buf[8..24].copy_from_slice(&hash.as_bytes()[..16]);
    buf
}

/// Decodes and integrity-verifies a binary library snapshot produced by [`encode_library_snapshot`].
/// Returns `None` if corrupted, truncated, or magic mismatches.
pub fn decode_library_snapshot(bytes: &[u8]) -> Option<Vec<LibrarySnapshotItem>> {
    if bytes.len() < SNAPSHOT_HEADER_LEN || &bytes[0..4] != SNAPSHOT_MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    let expected_hash = &bytes[8..24];
    let payload = &bytes[SNAPSHOT_HEADER_LEN..];
    let actual_hash = blake3::hash(payload);
    if actual_hash.as_bytes()[..16] != *expected_hash {
        return None;
    }

    let mut out = Vec::with_capacity(count.min(4096));
    let mut pos = 0usize;
    for _ in 0..count {
        if pos + 24 > payload.len() {
            return None;
        }
        let manga_id = i64::from_le_bytes(payload[pos..pos + 8].try_into().ok()?);
        pos += 8;
        let category_id = i64::from_le_bytes(payload[pos..pos + 8].try_into().ok()?);
        pos += 8;
        let unread_count = i32::from_le_bytes(payload[pos..pos + 4].try_into().ok()?);
        pos += 4;
        let dominant_color = i32::from_le_bytes(payload[pos..pos + 4].try_into().ok()?);
        pos += 4;

        if pos + 2 > payload.len() {
            return None;
        }
        let title_len = u16::from_le_bytes(payload[pos..pos + 2].try_into().ok()?) as usize;
        pos += 2;
        if pos + title_len > payload.len() {
            return None;
        }
        let title = std::str::from_utf8(&payload[pos..pos + title_len])
            .ok()?
            .to_owned();
        pos += title_len;

        if pos + 2 > payload.len() {
            return None;
        }
        let url_len = u16::from_le_bytes(payload[pos..pos + 2].try_into().ok()?) as usize;
        pos += 2;
        if pos + url_len > payload.len() {
            return None;
        }
        let cover_url = std::str::from_utf8(&payload[pos..pos + url_len])
            .ok()?
            .to_owned();
        pos += url_len;

        out.push(LibrarySnapshotItem {
            manga_id,
            category_id,
            unread_count,
            dominant_color,
            title,
            cover_url,
        });
    }
    Some(out)
}

/// Packs fixed-size RGBA8888 cover thumbnails (`tile_w * tile_h * 4` bytes each) into a single
/// compact RGB565 texture atlas for 1-upload / 1-draw-call Frame #1 cover rendering.
///
/// Uses statically-sized `as_chunks::<4>()` / `as_chunks_mut::<2>()` row streaming so LLVM
/// auto-vectorizes the RGBA8888 -> RGB565 conversion cleanly across x86_64 AVX/SSE and ARM NEON.
pub fn build_cover_atlas_rgb565(
    rgba_tiles: &[Vec<u8>],
    tile_w: u32,
    tile_h: u32,
    columns: u32,
) -> CoverAtlasResult {
    if rgba_tiles.is_empty() || tile_w == 0 || tile_h == 0 {
        return CoverAtlasResult {
            width: 0,
            height: 0,
            rgb565_bytes: Vec::new(),
            tiles: Vec::new(),
        };
    }

    let cols = columns.max(1).min(rgba_tiles.len() as u32);
    let rows = (rgba_tiles.len() as u32).div_ceil(cols);
    let atlas_w = cols * tile_w;
    let atlas_h = rows * tile_h;
    let tw = tile_w as usize;
    let th = tile_h as usize;
    let aw = atlas_w as usize;
    let src_row_bytes = tw * 4;
    let dst_row_bytes = tw * 2;
    let expected_tile_bytes = src_row_bytes * th;

    let mut rgb565 = vec![0u8; aw * (atlas_h as usize) * 2];
    let mut tiles = Vec::with_capacity(rgba_tiles.len());

    for (idx, rgba) in rgba_tiles.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let dst_x = col * tile_w;
        let dst_y = row * tile_h;

        if rgba.len() >= expected_tile_bytes {
            let dx = dst_x as usize;
            let dy = dst_y as usize;
            for y in 0..th {
                let src_start = y * src_row_bytes;
                let dst_start = ((dy + y) * aw + dx) * 2;
                let (src_px, _) = rgba[src_start..src_start + src_row_bytes].as_chunks::<4>();
                let (dst_px, _) =
                    rgb565[dst_start..dst_start + dst_row_bytes].as_chunks_mut::<2>();

                for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
                    let px = (((s[0] as u16) & 0xF8) << 8)
                        | (((s[1] as u16) & 0xFC) << 3)
                        | ((s[2] as u16) >> 3);
                    *d = px.to_le_bytes();
                }
            }
        }

        tiles.push(AtlasTileRect {
            index: idx as u32,
            x: dst_x,
            y: dst_y,
            width: tile_w,
            height: tile_h,
        });
    }

    CoverAtlasResult {
        width: atlas_w,
        height: atlas_h,
        rgb565_bytes: rgb565,
        tiles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_roundtrip_and_corruption_detection() {
        let items = vec![
            LibrarySnapshotItem {
                manga_id: 42,
                category_id: 1,
                unread_count: 7,
                dominant_color: -16777216,
                title: "One Piece".to_string(),
                cover_url: "https://example.com/op.jpg".to_string(),
            },
            LibrarySnapshotItem {
                manga_id: 99,
                category_id: 2,
                unread_count: 0,
                dominant_color: 0x112233,
                title: "Berserk".to_string(),
                cover_url: "https://example.com/berserk.webp".to_string(),
            },
        ];
        let encoded = encode_library_snapshot(&items);
        let decoded = decode_library_snapshot(&encoded).expect("valid snapshot");
        assert_eq!(decoded, items);

        // Flip 1 bit in payload -> BLAKE3 integrity check must reject
        let mut corrupted = encoded.clone();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0x01;
        assert!(decode_library_snapshot(&corrupted).is_none());
    }

    #[test]
    fn atlas_rgb565_packs_tiles_accurately() {
        // Pure red (255,0,0,255) -> RGB565 0xF800
        let red_tile = [255u8, 0, 0, 255].repeat(4);
        // Pure blue (0,0,255,255) -> RGB565 0x001F
        let blue_tile = [0u8, 0, 255, 255].repeat(4);
        let atlas = build_cover_atlas_rgb565(&[red_tile, blue_tile], 2, 2, 2);
        assert_eq!(atlas.width, 4);
        assert_eq!(atlas.height, 2);
        assert_eq!(atlas.tiles.len(), 2);
        // Pixel (0,0) should be 0xF800 (little-endian: 0x00, 0xF8)
        assert_eq!(
            u16::from_le_bytes([atlas.rgb565_bytes[0], atlas.rgb565_bytes[1]]),
            0xF800
        );
        // Pixel (2,0) should be 0x001F
        assert_eq!(
            u16::from_le_bytes([atlas.rgb565_bytes[4], atlas.rgb565_bytes[5]]),
            0x001F
        );
    }

    #[test]
    fn prefetch_ignores_missing_files_safely() {
        let count = prefetch_hot_files(&["/nonexistent/path/db.sqlite".to_string()], 1024 * 1024);
        assert_eq!(count, 0);
    }
}
