# BATCH — backup codec, digest, dan perceptual hash

Sektor backup gelombang BATCH dari master `5987d746`, branch `batch-backup`.
Semua commit lokal, tidak ada push. Kotlin dibuktikan lewat kompilasi binding
UniFFI + bench JVM di host; build Android penuh tetap urusan CI.

## Baseline

Rust50 meninggalkan codec lengkap di Rust (`backup.rs`: gzip deterministik,
BLAKE3, envelope `KMBK` v2 Argon2id+AES-256-GCM; `phash.rs`: dHash/aHash,
Hamming, kelompok duplikat) dengan ekspor UniFFI per item, tetapi nol pemanggil
produksi: `BackupCreator` menulis gzip Okio, `BackupDecoder` membaca gzip
Okio, `BackupFileValidator` hanya men-decode ulang, dan deteksi duplikat
library murni judul/ID. Binding Kotlin yang ter-commit bahkan belum memuat
ekspor backup sama sekali (1.890 baris, tanpa `ffiCompressBackup`).

## Batch API baru

Rust core, satu panggilan untuk seluruh daftar, urutan dipertahankan, error
per item terisolasi (satu item rusak tidak menggagalkan daftar):

| API | Semantik |
|---|---|
| `backup_pack_batch(&[Vec<u8>]) -> Vec<Result<BackupPack>>` | gzip deterministik + digest BLAKE3 tiap payload |
| `backup_unpack_batch(&[Vec<u8>]) -> Vec<Result<BackupUnpack>>` | gunzip/raw-protobuf + digest payload hasil |
| `backup_digest_batch(&[Vec<u8>]) -> Vec<String>` | digest BLAKE3 semua payload |
| `dhash_luma_batch(&[LumaImage]) -> Vec<Option<u64>>` | dHash semua gambar, `None` per gambar rusak |
| `duplicate_groups_from_luma_batch(&[LumaImage], max) -> Vec<Vec<usize>>` | hash+kelompok duplikat satu panggilan, indeks posisi asli |

Ekspor UniFFI: `ffiBackupPackBatch`, `ffiBackupUnpackBatch`,
`ffiBackupDigestBatch`, `ffiDhashLumaBatch`,
`ffiDuplicateGroupsFromLumaBatch` (record `BackupPackResult`,
`BackupUnpackResult`, `LumaImageInput`). Binding Kotlin digenerate ulang dari
cdylib debug (metadata UniFFI ter-strip di release) dan diformat ktlint 1.8.0;
sekarang memuat seluruh ekspor backup/phash Rust50 + batch.

Facade `RustCoreBridge` menambah `backupPackBatch`, `backupUnpackBatch`,
`backupDigestBatch`, `dhashLumaBatch`, semuanya mengembalikan null bila
library native absen atau ada item gagal, pola fallback yang sama dengan
fungsi bridge lain.

## Yang di-wire ke produksi

- **Restore (`BackupDecoder`)**: berkas dibaca sekali, tanda JSON lama tetap
  ditolak dengan pesan yang sama, lalu `backupUnpackBatch` men-decode
  gzip/raw-protobuf dalam satu panggilan native. Kegagalan native apa pun
  jatuh ke jalur Okio lama persis seperti sebelumnya.
- **Validasi (`BackupFileValidator`)**: parameter opsional
  `expectedDigestHex`; bila ada, berkas yang baru ditulis dibaca ulang dan
  diverifikasi lewat `backupUnpackBatch` — digest hasil harus sama persis,
  kalau tidak validasi gagal keras. Ini gerbang integritas baru: sebelumnya
  berkas korup sesudah tulis hanya ketahuan bila protobuf-nya ikut rusak.
- **Buat backup (`BackupCreator`)**: digest BLAKE3 payload dihitung lewat
  `backupDigestBatch` dan diteruskan ke validator. Gzip **tetap Okio**
  (alasan di bench). Tanpa library native digest null dan perilaku identik
  dengan baseline.

## Bench

Host x86_64 VM bersama (load tinggi dari agen paralel, angka absolut
berisik; median 9 sampel sesudah 1 pemanasan). Data sintetis pola berulang
64 byte. Bench JVM: binding UniFFI asli lewat JNA (overhead jembatan
termasuk) vs jalur Kotlin lama `java.util.zip` GZIP + SHA-256 (Deflater yang
sama dengan yang dibungkus Okio; digest lama tidak ada, SHA-256 dipakai
sebagai pembanding biaya digest).

JVM, ms per daftar penuh:

| Operasi | Batch Rust (UniFFI) | UniFFI per item | Kotlin lama |
|---|---:|---:|---:|
| pack 100×10 KiB | 9,928 | 20,588 | 9,953 |
| unpack 100×10 KiB | 3,699 | — | 7,996 |
| pack 10×1 MiB | 115,794 | 107,334 | 80,766 |
| unpack 10×1 MiB | 33,401 | — | 34,564 |
| pack 1×1 MiB | 10,895 | 10,717 | 7,854 |
| unpack 1×1 MiB | 1,703 | — | 3,019 |

Rust murni (`bench_backup_batch`, tanpa jembatan): pack 100×10 KiB batch
11,416 ms vs per-item 14,960 ms (1,31×); dHash 100 gambar 384×512 batch
13,000 ms vs per-item 18,881 ms (1,45×); dHash 1000 gambar batch 395,916 ms
vs per-item 383,829 ms (0,97×, jenuh CPU bersama). Unpack Rust murni
bervariasi 0,37–1,07× antar ukuran di bawah load yang sama, jadi angka JVM
yang menentukan keputusan wire.

Kesimpulan bench:

- **Unpack batch menang** dari Kotlin lama di semua ukuran (2,16× pada
  100 berkas kecil, 1,77× pada 1 berkas 1 MiB) → di-wire.
- **Pack batch kalah** dari gzip JVM pada payload besar (115,8 vs 80,8 ms
  untuk 10×1 MiB; flate2/miniz lebih lambat dari zlib) dan hanya seri pada
  berkas kecil → **tidak di-wire** ke `BackupCreator`, sesuai aturan
  gelombang. API-nya tetap ada untuk sapuan banyak berkas kecil, tempat ia
  2,07× lebih cepat dari panggilan UniFFI per item.
- Digest BLAKE3 1 MiB ±0,24 ms (bench Rust50), jauh di bawah biaya gzip,
  jadi gerbang integritas praktis gratis.

## Property test

Baru, semua hijau: `pack_batch_equals_per_item` dan
`unpack_batch_equals_per_item` (128 kasus, daftar 0–12 payload acak:
batch == per-item byte-per-byte termasuk kode error, round-trip batch
memulihkan semua payload, digest terverifikasi), `batch_isolates_bad_items`
(item kosong/JSON gagal sendiri-sendiri), `dhash_batch_equals_per_item`
(128 kasus: batch == per-item dan kelompok dari gambar == kelompok dari
hash), `batch_isolates_bad_images_and_keeps_indices` (gambar rusak `None`,
indeks kelompok menunjuk posisi asli).

Verifikasi akhir: `cargo test --locked -q` → 229 lulus, 0 gagal;
`cargo clippy --locked -q --all-targets -- -D warnings` → exit 0. Bench JVM terkompilasi dan jalan
(`BENCH_EXIT=0`), yang membuktikan binding + nama fungsi yang dipakai
`RustCoreBridge` cocok dengan cdylib.

## Yang tidak di-wire + alasan

- **Pack gzip ke `BackupCreator`** — kalah bench dari Okio/zlib pada ukuran
  backup nyata (lihat atas). Mengganti level kompresi flate2 ke `fast`
  menukar ukuran berkas demi kecepatan; itu keputusan produk, bukan diam-diam.
- **Envelope terenkripsi `KMBK` v2** — tidak ada UI password backup di
  aplikasi; meng-wire tanpa UI berarti format yang tidak bisa dibuka
  pengguna. Ekspor per item Rust50 tetap ada untuk gelombang berikutnya.
- **dHash/kelompok duplikat ke UI library** — bridge `dhashLumaBatch` siap,
  tetapi belum ada pemanggil produksi: deteksi duplikat visual butuh
  keputusan produk (sampul dari mana, ambang, tampilan kandidat) dan
  presisi pada koleksi nyata belum terukur (risiko Rust50). Kandidat untuk
  ditinjau manual, bukan penghapusan otomatis.
- **Seal/open batch** — KDF Argon2id per berkas memang harus mahal;
  mem-batch-nya tidak menghemat apa pun selain overhead jembatan yang sudah
  tenggelam di biaya KDF (±30–47 ms per berkas).

## Risiko

- `BackupDecoder` sekarang membaca seluruh berkas ke memori sebelum decode
  (sebelumnya streaming Okio). Backup nyata berukuran MB, dan jalur native
  memang butuh buffer penuh; batas hasil Rust 512 MiB tetap berlaku, dan
  kegagalan native jatuh ke Okio atas buffer yang sama. Berkas raksasa
  musuh tetap dibatasi cap itu di sisi Rust, tetapi salinan Kotlin-nya
  tidak — sama seperti `readByteArray()` lama sesudah gunzip.
- Gerbang digest hanya aktif bila native termuat saat membuat backup;
  backup dari perangkat tanpa `.so` terverifikasi seperti baseline.
- Angka bench host x86_64 di bawah load bersama; rasio pack/unpack perlu
  dikonfirmasi di arm64 perangkat sebelum keputusan pack ditinjau ulang.
- Binding hasil generate ulang menambah ±1.400 baris (seluruh ekspor
  backup/phash Rust50 ikut masuk). Integrator perlu sadar sektor lain yang
  men-generate binding dari cdylib yang sama akan menghasilkan file yang
  sama persis kecuali ekspor batch mereka sendiri.
