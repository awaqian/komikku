//! Optional UniFFI adapter for the archive and cache kernels.
use komikku_rust_core::{cbz, image_cache};

uniffi::setup_scaffolding!();

#[uniffi::export]
fn cbz_entries(bytes: Vec<u8>) -> Option<Vec<String>> {
    cbz::cbz_entries(&bytes)
}

#[uniffi::export]
fn cbz_valid(bytes: Vec<u8>) -> bool {
    cbz::cbz_valid(&bytes)
}

#[uniffi::export]
fn cbz_page(bytes: Vec<u8>, name: String) -> Option<Vec<u8>> {
    cbz::cbz_page(&bytes, &name)
}

#[uniffi::export]
fn image_cache_key(key: String) -> String {
    image_cache::image_cache_key(&key)
}

#[uniffi::export]
fn eviction_count(sizes: Vec<u64>, budget: u64) -> u64 {
    image_cache::eviction_count(&sizes, budget)
}
