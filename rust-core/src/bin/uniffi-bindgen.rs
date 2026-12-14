//! `cargo run --features uniffi --bin uniffi-bindgen -- generate --library <so> --language kotlin`
//!
//! The binary declared in `Cargo.toml` as `required-features = ["uniffi"]`; without
//! the feature this file is not compiled at all, so the default build never pays
//! for the bindgen CLI.

fn main() {
    uniffi::uniffi_bindgen_main()
}
