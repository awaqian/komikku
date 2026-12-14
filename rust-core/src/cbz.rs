//! In-memory ZIP subset. No filesystem paths or Android handles cross the boundary.
use std::io::Cursor;
use zip::ZipArchive;

/// Central-directory order, excluding directories. Payload integrity is checked separately.
pub fn cbz_entries(bytes: &[u8]) -> Option<Vec<String>> {
    let mut archive = open(bytes)?;
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).ok()?;
        if !file.is_dir() {
            names.push(file.name().to_owned());
        }
    }
    Some(names)
}

fn open(bytes: &[u8]) -> Option<ZipArchive<Cursor<&[u8]>>> {
    if bytes.len() > 64 << 20 {
        return None;
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > 4096 {
        return None;
    }
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).ok()?;
        let name = file.name();
        let path = name.strip_suffix('/').unwrap_or(name);
        if name.len() > 1024
            || name.contains(['\\', ':', '\0'])
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            || file.is_symlink()
            || file.encrypted()
            || file.size() > 32 << 20
            || file.data_start().checked_add(file.compressed_size())? > bytes.len() as u64
        {
            return None;
        }
    }
    Some(archive)
}

/// Read through EOF for CRC verification, allowing one extra byte to detect oversize output.
pub fn cbz_page(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut archive = open(bytes)?;
    let file = archive.by_name(name).ok()?;
    if file.is_dir() {
        return None;
    }
    let size = file.size();
    let mut page = Vec::with_capacity(size as usize + 1);
    file.take(size + 1).read_to_end(&mut page).ok()?;
    (page.len() as u64 == size).then_some(page)
}

/// Stream every indexed payload through the CRC reader, capped at 128 MiB total.
pub fn cbz_valid(bytes: &[u8]) -> bool {
    use std::io::{copy, sink, Read};
    let Some(mut archive) = open(bytes) else {
        return false;
    };
    let mut budget = 128_u64 << 20;
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index(index) else {
            return false;
        };
        let size = file.size();
        if size > budget || copy(&mut file.take(size + 1), &mut sink()).ok() != Some(size) {
            return false;
        }
        budget -= size;
    }
    true
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    pub fn fixture(name: &str, body: &[u8], deflate: bool) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let method = if deflate {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        w.start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        w.write_all(body).unwrap();
        w.finish().unwrap().into_inner()
    }

    proptest! {
        #[test]
        fn round_trip(body in prop::collection::vec(any::<u8>(), 0..2048), deflate in any::<bool>()) {
            let bytes = fixture("p.jpg", &body, deflate);
            prop_assert_eq!(super::cbz_page(&bytes, "p.jpg"), Some(body));
            prop_assert!(super::cbz_page(&bytes, "missing").is_none());
        }
        #[test]
        fn validate_all(body in prop::collection::vec(any::<u8>(), 1..128)) {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            for name in ["2.jpg", "1.jpg"] {
                w.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
                w.write_all(&body).unwrap();
            }
            let mut bytes = w.finish().unwrap().into_inner();
            prop_assert_eq!(super::cbz_entries(&bytes).unwrap(), ["2.jpg", "1.jpg"]);
            prop_assert!(super::cbz_valid(&bytes));
            let offset = super::open(&bytes).unwrap().by_index_raw(1).unwrap().data_start();
            bytes[offset as usize] ^= 1;
            prop_assert_eq!(super::cbz_page(&bytes, "2.jpg"), Some(body));
            prop_assert!(!super::cbz_valid(&bytes));
        }
        #[test]
        fn bad_crc(body in prop::collection::vec(any::<u8>(), 1..128)) {
            let mut bytes = fixture("p.jpg", &body, false);
            let start = super::open(&bytes).unwrap().by_index_raw(0).unwrap().data_start();
            bytes[start as usize] ^= 1;
            prop_assert!(super::cbz_page(&bytes, "p.jpg").is_none());
        }
        #[test]
        fn index(name in "[a-z]{1,12}/[0-9]{1,4}\\.jpg") {
            let bytes = fixture(&name, b"abc", false);
            prop_assert_eq!(super::cbz_entries(&bytes), Some(vec![name]));
            prop_assert!(super::cbz_entries(&bytes[..bytes.len()-22]).is_none());
        }
        #[test]
        fn traversal(leaf in "[a-z]{1,12}\\.jpg") {
            for prefix in ["../", "a/../", "..\\", "/", "C:/"] {
                let bytes = fixture(&format!("{prefix}{leaf}"), b"abc", false);
                prop_assert!(super::cbz_entries(&bytes).is_none());
            }
        }
    }
}
