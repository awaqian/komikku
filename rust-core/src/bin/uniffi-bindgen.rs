// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! `uniffi-bindgen` entry point for the Komikku native core.
//!
//! Only built with `--features uniffi`:
//!
//! ```sh
//! cargo build --features uniffi --example komikku_rust_core
//! cargo run --features uniffi --bin uniffi-bindgen -- \
//!     generate --library target/debug/examples/libkomikku_rust_core.so \
//!     --language kotlin --out-dir uniffi/kotlin
//! ```

fn main() {
    uniffi::uniffi_bindgen_main()
}
