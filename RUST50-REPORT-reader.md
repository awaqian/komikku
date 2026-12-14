# Rust50 reader

Baseline 616163ae, checkpoint 89c7e207 berisi empat modul tanpa registrasi (cargo test prefetch:: menemukan 0 dari 67). Rencana verifikasi di salinan rust-core agar Cargo.lock tetap milik integrator. Daftarkan modul, uji batas prefetch, pembagian halaman ganjil, ukuran teks, OCR dan warna dengan proptest, lalu cargo test, cargo clippy dan benchmark release. Pertahankan Kotlin aktif sampai ada bukti perangkat.
