// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! UniFFI binding generator.
//!
//! Run through `rust-core/generate-bindings.sh`, which pins the output path:
//!
//! ```text
//! cargo run --features cli --bin uniffi-bindgen -- generate --library <cdylib> \
//!     --language kotlin --out-dir <dir>
//! ```
//!
//! The binary is behind the `cli` feature so the production cdylib never links
//! clap.

fn main() {
    uniffi::uniffi_bindgen_main()
}
