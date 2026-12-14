# Rust50 — backup dan duplikat

Baseline 616163ae, checkpoint d4d61f2b (tree awal bersih). `BackupCreator.kt` menulis protobuf gzip Okio. `BackupDecoder.kt` memeriksa dua byte, menolak tiga tanda JSON, membaca gzip atau protobuf mentah, kemudian memanggil Kotlinx. Tanpa enkripsi atau digest terpisah di jalur ini. `GetDuplicateLibraryManga.kt` memakai ID dan judul lowercase. Konflik URL dan source pada restore di ISSUES.md adalah masalah DB terpisah.

Rencana verifikasi: perbaiki proptest checkpoint, uji gzip ketat dan batas sumber daya, autentikasi envelope dan stabilitas hash, uji binding UniFFI serta ukur release. Pertahankan Kotlin sampai ada pembanding Android.
