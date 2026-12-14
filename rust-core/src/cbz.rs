#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    pub fn fixture(name: &str, body: &[u8], deflate: bool) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let method = if deflate { CompressionMethod::Deflated } else { CompressionMethod::Stored };
        w.start_file(name, SimpleFileOptions::default().compression_method(method)).unwrap();
        w.write_all(body).unwrap();
        w.finish().unwrap().into_inner()
    }

    proptest! {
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
