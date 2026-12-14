/// DiskUtil-compatible filename only. MD5 is not an authenticity check.
pub fn image_cache_key(key: &str) -> String {
    use md5::Digest;
    format!("{:x}", md5::Md5::digest(key.as_bytes()))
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
        fn lowercase_utf8(key in any::<String>()) {
            use md5::Digest;
            let bytes = md5::Md5::digest(key.as_bytes());
            let expected: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            prop_assert_eq!(super::image_cache_key(&key), expected);
        }
    }
}
