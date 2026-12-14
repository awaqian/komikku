# RUST50 parsing

Baseline 616163ae, checkpoint sebelumnya e0605af0 bersih. `LocalSource.kt:259–275` membaca `MangaDetails` sebelum migrasi dan penghapusan JSON. `ComikeyHandler.kt:33` memakai Jsoup untuk mengambil og:url. Kotlin tetap aktif selama kesetaraan dan keuntungan lintas UniFFI belum terukur.

Rencana verifikasi di `rust-core/parsing` — uji input rusak, batas ukuran, round-trip dan idempotensi, lalu `cargo test`, `cargo clippy --all-targets -- -D warnings` dan pengukuran release per fungsi. Crate terpisah menjaga Cargo.lock bersama dan build Android tetap utuh.
