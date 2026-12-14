//! Standalone binding probe. The app keeps its existing native library.
use komikku_rust_core::{ocr_post, overlay, palette, prefetch};
uniffi::setup_scaffolding!();

#[uniffi::export]
fn reader_prefetch(current: u32, count: u32, forward: u32, backward: u32) -> Vec<u32> {
    prefetch::plan_prefetch(current, count, forward, backward).indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #[test]
        fn prefetch_window(i in 0u32..100, n in 0u32..100) {
            let pages = reader_prefetch(i,n,10,0);
            prop_assert_eq!(pages,(i+1..n).take(10).collect::<Vec<_>>());
        }
    }
}
