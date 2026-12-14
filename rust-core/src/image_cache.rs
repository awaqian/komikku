/// DiskUtil-compatible filename only. MD5 is not an authenticity check.
pub fn image_cache_key(key: &str) -> String {
    use md5::Digest;
    format!("{:x}", md5::Md5::digest(key.as_bytes()))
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
    }
}
