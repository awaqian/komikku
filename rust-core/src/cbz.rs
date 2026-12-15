//! In-memory ZIP subset. No filesystem paths or Android handles cross the boundary.
use std::io::Cursor;
use zip::ZipArchive;

const MAX_ARCHIVE_BYTES: usize = 64 << 20;
const MAX_ENTRY_COUNT: usize = 4096;
const MAX_NAME_BYTES: usize = 1024;
const MAX_ENTRY_BYTES: u64 = 32 << 20;
const MAX_TOTAL_DECOMPRESSED_BYTES: u64 = 128 << 20;

/// Result of listing entries for a single archive in a batch call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CbzEntriesOutcome {
    pub ok: bool,
    pub entries: Vec<String>,
}

/// Result of inspecting (listing + optional CRC validation) a single archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CbzInspectOutcome {
    pub valid: bool,
    pub entries: Vec<String>,
}

/// Extracted non-directory entry from a CBZ archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CbzPageEntry {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Central-directory order, excluding directories. Payload integrity is checked separately.
pub fn cbz_entries(bytes: &[u8]) -> Option<Vec<String>> {
    let mut archive = open(bytes)?;
    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).ok()?;
        if !file.is_dir() {
            names.push(file.name().to_owned());
        }
    }
    Some(names)
}

/// List non-directory entries for a batch of in-memory CBZ archives in one call.
pub fn cbz_entries_batch(archives: &[Vec<u8>]) -> Vec<CbzEntriesOutcome> {
    let mut out = Vec::with_capacity(archives.len());
    for archive in archives {
        match cbz_entries(archive) {
            Some(entries) => out.push(CbzEntriesOutcome { ok: true, entries }),
            None => out.push(CbzEntriesOutcome {
                ok: false,
                entries: Vec::new(),
            }),
        }
    }
    out
}

fn open(bytes: &[u8]) -> Option<ZipArchive<Cursor<&[u8]>>> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return None;
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > MAX_ENTRY_COUNT {
        return None;
    }
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).ok()?;
        let name = file.name();
        let path = name.strip_suffix('/').unwrap_or(name);
        if name.len() > MAX_NAME_BYTES
            || name.contains(['\\', ':', '\0'])
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            || file.is_symlink()
            || file.encrypted()
            || file.size() > MAX_ENTRY_BYTES
            || file.data_start().checked_add(file.compressed_size())? > bytes.len() as u64
        {
            return None;
        }
    }
    Some(archive)
}

fn read_checked_entry<R: std::io::Read>(file: zip::read::ZipFile<'_, R>) -> Option<Vec<u8>> {
    use std::io::Read;
    if file.is_dir() {
        return None;
    }
    let size = file.size();
    let mut page = Vec::with_capacity(size as usize + 1);
    file.take(size + 1).read_to_end(&mut page).ok()?;
    (page.len() as u64 == size).then_some(page)
}

/// Read through EOF for CRC verification, allowing one extra byte to detect oversize output.
pub fn cbz_page(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut archive = open(bytes)?;
    let file = archive.by_name(name).ok()?;
    read_checked_entry(file)
}

/// Open the archive once and extract all requested entry names with CRC checks.
///
/// Returns `None` if the archive itself fails validation or cumulative extracted bytes
/// would exceed the 128 MiB safety budget. Individual missing/directory/corrupt entries
/// yield `None` in their corresponding slot, matching `cbz_page`.
pub fn cbz_extract_pages(bytes: &[u8], names: &[String]) -> Option<Vec<Option<Vec<u8>>>> {
    let mut archive = open(bytes)?;
    let mut budget = MAX_TOTAL_DECOMPRESSED_BYTES;
    let mut pages = Vec::with_capacity(names.len());
    for name in names {
        let extracted = match archive.by_name(name) {
            Ok(file) => {
                if file.is_dir() {
                    None
                } else {
                    let size = file.size();
                    if size > budget {
                        return None;
                    }
                    let page = read_checked_entry(file);
                    if page.is_some() {
                        budget -= size;
                    }
                    page
                }
            }
            Err(_) => None,
        };
        pages.push(extracted);
    }
    Some(pages)
}

/// Open the archive once and extract every non-directory entry in central-directory order.
///
/// Validates CRC and enforces the 128 MiB total output budget; returns `None` if any entry
/// fails CRC or the archive violates safety limits.
pub fn cbz_extract_all(bytes: &[u8]) -> Option<Vec<CbzPageEntry>> {
    let mut archive = open(bytes)?;
    let mut budget = MAX_TOTAL_DECOMPRESSED_BYTES;
    let mut pages = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let file = archive.by_index(index).ok()?;
        let is_dir = file.is_dir();
        let size = file.size();
        if size > budget {
            return None;
        }
        if is_dir {
            // Still verify directory payload is empty (size == 0) like cbz_valid.
            if size != 0 {
                return None;
            }
            continue;
        }
        let name = file.name().to_owned();
        let data = read_checked_entry(file)?;
        budget -= size;
        pages.push(CbzPageEntry { name, bytes: data });
    }
    Some(pages)
}

/// Stream every indexed payload through the CRC reader, capped at 128 MiB total.
pub fn cbz_valid(bytes: &[u8]) -> bool {
    use std::io::{copy, sink, Read};
    let Some(mut archive) = open(bytes) else {
        return false;
    };
    let mut budget = MAX_TOTAL_DECOMPRESSED_BYTES;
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

/// Validate a batch of in-memory CBZ archives in one call.
pub fn cbz_valid_batch(archives: &[Vec<u8>]) -> Vec<bool> {
    archives.iter().map(|archive| cbz_valid(archive)).collect()
}

/// Inspect a single archive in one open handle: list entries and optionally verify every CRC.
pub fn cbz_inspect(bytes: &[u8], verify_crc: bool) -> CbzInspectOutcome {
    use std::io::{copy, sink, Read};
    let Some(mut archive) = open(bytes) else {
        return CbzInspectOutcome {
            valid: false,
            entries: Vec::new(),
        };
    };
    let mut entries = Vec::with_capacity(archive.len());
    if !verify_crc {
        for index in 0..archive.len() {
            let Ok(file) = archive.by_index_raw(index) else {
                return CbzInspectOutcome {
                    valid: false,
                    entries: Vec::new(),
                };
            };
            if !file.is_dir() {
                entries.push(file.name().to_owned());
            }
        }
        return CbzInspectOutcome {
            valid: true,
            entries,
        };
    }

    let mut budget = MAX_TOTAL_DECOMPRESSED_BYTES;
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index(index) else {
            return CbzInspectOutcome {
                valid: false,
                entries: Vec::new(),
            };
        };
        let is_dir = file.is_dir();
        let name = if is_dir {
            None
        } else {
            Some(file.name().to_owned())
        };
        let size = file.size();
        if size > budget || copy(&mut file.take(size + 1), &mut sink()).ok() != Some(size) {
            return CbzInspectOutcome {
                valid: false,
                entries: Vec::new(),
            };
        }
        budget -= size;
        if let Some(name) = name {
            entries.push(name);
        }
    }
    CbzInspectOutcome {
        valid: true,
        entries,
    }
}

/// Inspect a batch of in-memory CBZ archives in one call.
pub fn cbz_inspect_batch(archives: &[Vec<u8>], verify_crc: bool) -> Vec<CbzInspectOutcome> {
    archives
        .iter()
        .map(|archive| cbz_inspect(archive, verify_crc))
        .collect()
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

    fn multi_fixture(files: &[(String, Vec<u8>, bool)]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body, deflate) in files {
            let method = if *deflate {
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
        }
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
        #[test]
        fn batch_entries_and_valid_match_per_item(
            specs in prop::collection::vec(
                (
                    "[a-z]{1,8}/[0-9]{1,3}\\.jpg",
                    prop::collection::vec(any::<u8>(), 0..256),
                    any::<bool>(),
                    0u8..4,
                ),
                0..16,
            )
        ) {
            let archives: Vec<Vec<u8>> = specs
                .iter()
                .map(|(name, body, deflate, mode)| match mode {
                    0 => fixture(name, body, *deflate),
                    1 => {
                        // Corrupt CRC if non-empty, else valid
                        let mut z = fixture(name, body, false);
                        if !body.is_empty() {
                            let start = super::open(&z).unwrap().by_index_raw(0).unwrap().data_start();
                            z[start as usize] ^= 1;
                        }
                        z
                    }
                    2 => {
                        // Unsafe path traversal
                        fixture(&format!("../{name}"), body, false)
                    }
                    _ => body.clone(), // Raw non-ZIP bytes
                })
                .collect();

            let batch_entries = super::cbz_entries_batch(&archives);
            let batch_valid = super::cbz_valid_batch(&archives);
            let batch_inspect_fast = super::cbz_inspect_batch(&archives, false);
            let batch_inspect_crc = super::cbz_inspect_batch(&archives, true);

            prop_assert_eq!(batch_entries.len(), archives.len());
            prop_assert_eq!(batch_valid.len(), archives.len());
            prop_assert_eq!(batch_inspect_fast.len(), archives.len());
            prop_assert_eq!(batch_inspect_crc.len(), archives.len());

            for (i, bytes) in archives.iter().enumerate() {
                let single_entries = super::cbz_entries(bytes);
                let single_valid = super::cbz_valid(bytes);

                prop_assert_eq!(batch_entries[i].ok, single_entries.is_some());
                prop_assert_eq!(
                    &batch_entries[i].entries,
                    &single_entries.clone().unwrap_or_default()
                );
                prop_assert_eq!(batch_valid[i], single_valid);

                prop_assert_eq!(batch_inspect_fast[i].valid, single_entries.is_some());
                prop_assert_eq!(
                    &batch_inspect_fast[i].entries,
                    &single_entries.clone().unwrap_or_default()
                );

                prop_assert_eq!(batch_inspect_crc[i].valid, single_valid);
                if single_valid {
                    prop_assert_eq!(&batch_inspect_crc[i].entries, &single_entries.unwrap());
                } else {
                    prop_assert!(batch_inspect_crc[i].entries.is_empty());
                }
            }
        }
        #[test]
        fn extract_pages_and_all_match_per_item(
            bodies in prop::collection::vec(
                (prop::collection::vec(any::<u8>(), 0..512), any::<bool>()),
                1..12,
            ),
            query_indices in prop::collection::vec(0usize..16, 0..16),
        ) {
            let files: Vec<(String, Vec<u8>, bool)> = bodies
                .into_iter()
                .enumerate()
                .map(|(idx, (body, deflate))| (format!("p/{idx:03}.jpg"), body, deflate))
                .collect();
            let bytes = multi_fixture(&files);

            let queries: Vec<String> = query_indices
                .into_iter()
                .map(|idx| format!("p/{idx:03}.jpg"))
                .collect();

            let batch_pages = super::cbz_extract_pages(&bytes, &queries).unwrap();
            let per_item: Vec<Option<Vec<u8>>> = queries
                .iter()
                .map(|name| super::cbz_page(&bytes, name))
                .collect();
            prop_assert_eq!(batch_pages, per_item);

            let all_pages = super::cbz_extract_all(&bytes).unwrap();
            let expected_names = super::cbz_entries(&bytes).unwrap();
            prop_assert_eq!(all_pages.len(), expected_names.len());
            for (entry, expected_name) in all_pages.iter().zip(expected_names.iter()) {
                prop_assert_eq!(&entry.name, expected_name);
                prop_assert_eq!(Some(entry.bytes.clone()), super::cbz_page(&bytes, expected_name));
            }
        }
    }
}
