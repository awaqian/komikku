# Rust50 domain

Baseline 616163ae, checkpoint d510f8bd dan e4fdd823 bersih. Core punya JNI dan queue, belum punya scaffolding UniFFI. Eksperimen terisolasi di rust-core/domain-rules agar Cargo.lock bersama dan APK tetap utuh.

Rencana per fungsi di src/lib.rs: uji regresi, proptest, cargo test dan cargo clippy, checkpoint. Ukur jadwal, kunci cache, retry, filter dan slicing sebelum aktivasi. Kotlin tetap aktif sampai bukti Android tersedia.
