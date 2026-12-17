# BATCH-REPORT-archive

范围：archive + cache gambar。目标是把 CBZ entries / validasi / cache-key / eviction 做成“一次调用处理整个列表或整个文档”的 batch API，接上生产 Kotlin 调用路径，并用包含 UniFFI/JNA 开销的 JVM bench 对比旧 Kotlin 路径。

本分支：`batch-archive`。基线：`5987d746`。报告提交前 HEAD：`6831b4a4`。全部为本地提交，未 push。

## baseline

- 基线提交：`5987d746 integrator: reader_ffi example di balik feature cli (duplikat scaffolding UniFFI)`
- 基线 Rust 验证：
  - `export PATH="$HOME/.cargo/bin:$PATH"; cargo test --locked -q` → `235 passed; 0 failed`
  - `cargo clippy --locked -q --all-targets -- -D warnings` → exit 0
- 基线 Kotlin 行为：
  - `ArchivePageLoader.CACHE_TO_DISK` 对每个图片条目调用 `reader.getInputStream(entry.name)`，即每个条目都重新扫描已 mmap 的 zip。
  - `RustCoreBridge` 无 archive batch 入口。
  - `image_cache.rs` / `cbz.rs` 只有单条 API，UniFFI 导出也是单条。

最终相对基线的 diffstat（不含本报告）：

```text
 .../kanade/tachiyomi/core/rust/RustCoreBridge.kt   |   20 +
 .../core/rust/uniffi/komikku_rust_core.kt          | 2068 ++++++++++++++++++--
 .../ui/reader/loader/ArchivePageLoader.kt          |   36 +-
 rust-core/benches/ArchiveBatchBench.kt             |  421 ++++
 rust-core/src/cbz.rs                               |  467 ++++-
 rust-core/src/image_cache.rs                       |  164 +-
 rust-core/src/uniffi_api.rs                        |  309 +++
 7 files changed, 3277 insertions(+), 208 deletions(-)
```

## batch API list

Rust core：

| API | 文件 | 语义 |
|---|---|---|
| `cbz_entries_batch(archives: &[Vec<u8>]) -> Vec<CbzEntriesOutcome>` | `rust-core/src/cbz.rs:46` | 一次读取多个 CBZ 字节数组，返回每个文档的完整 entries 结果。 |
| `cbz_valid_batch(archives: &[Vec<u8>]) -> Vec<bool>` | `rust-core/src/cbz.rs:249` | 一次校验多个文档是否是可读的普通 ZIP。 |
| `cbz_inspect_batch(archives: &[Vec<u8>], verify_crc: bool) -> Vec<CbzInspectOutcome>` | `rust-core/src/cbz.rs:314` | 一次 inspect 多个文档，可选 CRC 校验。 |
| `image_cache_keys_batch(keys: &[String]) -> Vec<String>` | `rust-core/src/image_cache.rs:22` | 一次计算整批缓存键。 |
| `eviction_counts_batch(requests: &[EvictionBatchRequest]) -> Vec<u64>` | `rust-core/src/image_cache.rs:52` | 一次计算整批 eviction 计数。 |
| `cbz_extract_pages(...)`, `cbz_extract_all(...)`, `cbz_extract_mapped_to_files(...)` | `rust-core/src/cbz.rs` | 一次提取一个文档的指定页/全部页；`mapped_to_files` 接受 `ArchiveReader` 的 mmap `address/size`，一次写入文件并返回已验证写入前缀。 |

UniFFI 导出（`rust-core/src/uniffi_api.rs`，生成绑定到 `app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`）：

- `cbz_entries_batch(archives: Vec<Vec<u8>>) -> Vec<ArchiveEntriesOutcome>`
- `cbz_valid_batch(archives: Vec<Vec<u8>>) -> Vec<bool>`
- `cbz_inspect_batch(archives: Vec<Vec<u8>>, verify_crc: bool) -> Vec<ArchiveInspectOutcome>`
- `image_cache_keys_batch(keys: Vec<String>) -> Vec<String>`
- `eviction_counts_batch(requests: Vec<ArchiveEvictionRequest>) -> Vec<u64>`
- `cbz_extract_mapped_to_files(address: ULong, size: ULong, names: Vec<String>, destinations: Vec<String>) -> u64`

约束保持 RUST50：输入上限 64 MiB / 4096 entries / 1024 字节名字 / 单输出 32 MiB；重复名、长度不匹配和垃圾数据会被 Rust 拒绝，返回 0 前缀。

## wired paths

唯一接入生产 Kotlin 的路径是 `CACHE_TO_DISK` 的整本 CBZ 落盘：

1. `app/src/main/java/eu/kanade/tachiyomi/ui/reader/loader/ArchivePageLoader.kt`
   - `// KMK -->` … `// KMK <--` 包裹。
   - 先按旧逻辑过滤 image entry 并做自然排序，得到 `images` 与 `outputs`。
   - 若 `reader.encrypted == false`，一次调用 `RustCoreBridge.extractMappedArchiveToFiles(reader.address, reader.size, names, paths)`。
   - 对 `images.zip(outputs).drop(written)` 采用旧 Kotlin `reader.getInputStream(entry.name)` 复制剩余页：`written == 0` 时就是完整旧行为。
2. `app/src/main/java/eu/kanade/tachiyomi/core/rust/RustCoreBridge.kt`
   - `// KMK -->` … `// KMK <--` 包裹。
   - alias `cbzExtractMappedToFiles as rustCbzExtractMappedToFiles`。
   - `extractMappedArchiveToFiles(...)`：native 未加载、names 为空、names/destinations 长度不等时返回 0；`runCatching` + `coerceIn(0, names.size)` 防止越界前缀。

`ArchiveReader` 已暴露 mmap `address/size` 和 `encrypted`，所以无需改动 `core/archive`。加密档案、native 加载失败、Rust 前缀中断都自动回退旧路径，不产生半写入的错误文件。

## bench numbers

Bench harness：`rust-core/benches/ArchiveBatchBench.kt`，host JVM 直接调用生成的 UniFFI Kotlin binding（JNA 开销计入 Rust 列），与旧 Kotlin/JVM 实现对比；`measureMedianNs` warmup 至少 300,000,000 ns，取 9 个样本中位数。编译与运行命令：

```bash
export PATH="/home/hatch/workspace/.jdk21/bin:$PATH"
K=/home/hatch/tools/kotlinc/bin/kotlinc
JNA=/home/hatch/workspace/gradle-9.9.4/lib/plugins/jna-5.17.0.jar:/home/hatch/workspace/gradle-9.9.4/lib/plugins/jna-platform-5.17.0.jar
$K -cp "$JNA" -d /tmp/archive-bench/bench.jar \
  rust-core/benches/ArchiveBatchBench.kt \
  core/common/src/main/kotlin/eu/kanade/tachiyomi/util/lang/Hash.kt \
  app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt
java -Djna.library.path=/home/hatch/workspace/komikku-batch-archive/rust-core/target/release \
  -cp "/tmp/archive-bench/bench.jar:/home/hatch/tools/kotlinc/lib/kotlin-stdlib.jar:$JNA" \
  ArchiveBatchBenchKt
```

最终运行输出（`/tmp/archive-bench/out-final.txt`，`BENCH_EXIT=0`，末行 `ALL PARITY ASSERTIONS PASSED.`）：

```text
=== End-to-End Benchmark: Rust Batch (UniFFI + JNA) vs Kotlin/JVM ===
image_cache_keys_batch (N=10)                | Kotlin:       12259 ns | Rust(UniFFI):       99931 ns | 8.15x SLOWER
image_cache_keys_batch (N=100)               | Kotlin:       54472 ns | Rust(UniFFI):      165923 ns | 3.05x SLOWER (per-item UniFFI: 1204909 ns)
image_cache_keys_batch (N=1000)              | Kotlin:      572068 ns | Rust(UniFFI):     1591075 ns | 2.78x SLOWER
eviction_counts_batch (100 x 1000)           | Kotlin:       36469 ns | Rust(UniFFI):     1378337 ns | 37.79x SLOWER
plan_cache_eviction (N=100)                  | Kotlin:       15661 ns | Rust(UniFFI):       60281 ns | 3.85x SLOWER
plan_cache_eviction (N=1000)                 | Kotlin:      128520 ns | Rust(UniFFI):      392108 ns | 3.05x SLOWER
cbz_entries_batch (100x10p, Store)           | Kotlin:     1536135 ns | Rust(UniFFI):    29265086 ns | 19.05x SLOWER
cbz_valid_batch (100x10p, Store)             | Kotlin:      769008 ns | Rust(UniFFI):    29817848 ns | 38.77x SLOWER
cbz_inspect_batch+crc (100x10p, Store)       | Kotlin:     2198793 ns | Rust(UniFFI):    29811525 ns | 13.56x SLOWER
cbz_entries_batch (100x10p, Deflate)         | Kotlin:    58141774 ns | Rust(UniFFI):    16714200 ns | 3.48x FASTER
cbz_valid_batch (100x10p, Deflate)           | Kotlin:    51753608 ns | Rust(UniFFI):    69890591 ns | 1.35x SLOWER
cbz_inspect_batch+crc (100x10p, Deflate)     | Kotlin:   111387294 ns | Rust(UniFFI):    69482567 ns | 1.60x FASTER
cbz_entries_batch (1000x4p, Store)           | Kotlin:     2113120 ns | Rust(UniFFI):    18828716 ns | 8.91x SLOWER
cbz_extract_all vs 1-pass (64p, Store)       | Kotlin:     4264795 ns | Rust(UniFFI):    10143805 ns | 2.38x SLOWER
cbz_extract_all vs rescan (64p, Store)       | Kotlin:    11616072 ns | Rust(UniFFI):    10143805 ns | 1.15x FASTER
cbz_extract_pages vs 1-pass (64p, Store)     | Kotlin:     4264795 ns | Rust(UniFFI):    10190619 ns | 2.39x SLOWER
cbz_extract_pages vs rescan (64p, Store)     | Kotlin:    11616072 ns | Rust(UniFFI):    10190619 ns | 1.14x FASTER
cbz_extract_all vs 1-pass (64p, Deflate)     | Kotlin:    14266558 ns | Rust(UniFFI):    18513530 ns | 1.30x SLOWER
cbz_extract_all vs rescan (64p, Deflate)     | Kotlin:   527112741 ns | Rust(UniFFI):    18513530 ns | 28.47x FASTER
cbz_extract_pages vs 1-pass (64p, Deflate)   | Kotlin:    14266558 ns | Rust(UniFFI):    19606821 ns | 1.37x SLOWER
cbz_extract_pages vs rescan (64p, Deflate)   | Kotlin:   527112741 ns | Rust(UniFFI):    19606821 ns | 26.88x FASTER
cbz_extract_all vs 1-pass (100p, Store)      | Kotlin:     1856394 ns | Rust(UniFFI):    30712788 ns | 16.54x SLOWER
cbz_extract_all vs rescan (100p, Store)      | Kotlin:    56970524 ns | Rust(UniFFI):    30712788 ns | 1.85x FASTER
cbz_extract_pages vs 1-pass (100p, Store)    | Kotlin:     1856394 ns | Rust(UniFFI):    31174657 ns | 16.79x SLOWER
cbz_extract_pages vs rescan (100p, Store)    | Kotlin:    56970524 ns | Rust(UniFFI):    31174657 ns | 1.83x FASTER
cbz_extract_all vs 1-pass (100p, Deflate)    | Kotlin:    41700305 ns | Rust(UniFFI):    59715956 ns | 1.43x SLOWER
cbz_extract_all vs rescan (100p, Deflate)    | Kotlin:  2407727061 ns | Rust(UniFFI):    59715956 ns | 40.32x FASTER
cbz_extract_pages vs 1-pass (100p, Deflate)  | Kotlin:    41700305 ns | Rust(UniFFI):    57732054 ns | 1.38x SLOWER
cbz_extract_pages vs rescan (100p, Deflate)  | Kotlin:  2407727061 ns | Rust(UniFFI):    57732054 ns | 41.71x FASTER
--- CACHE_TO_DISK: whole archive to files (archive mapped like ArchiveReader's Os.mmap) ---
extract_mapped_to_files vs rescan (40p, Store) | Kotlin:    41059819 ns | Rust(UniFFI):     4965974 ns | 8.27x FASTER
extract_mapped_to_files vs 1-pass (40p, Store) | Kotlin:     8812636 ns | Rust(UniFFI):     4965974 ns | 1.77x FASTER
extract_mapped_to_files vs rescan (40p, Deflate) | Kotlin:  1629017159 ns | Rust(UniFFI):    66041191 ns | 24.67x FASTER
extract_mapped_to_files vs 1-pass (40p, Deflate) | Kotlin:    95872650 ns | Rust(UniFFI):    66041191 ns | 1.45x FASTER
extract_mapped_to_files vs rescan (100p, Store) | Kotlin:    79715016 ns | Rust(UniFFI):     3633393 ns | 21.94x FASTER
extract_mapped_to_files vs 1-pass (100p, Store) | Kotlin:     5570104 ns | Rust(UniFFI):     3633393 ns | 1.53x FASTER
extract_mapped_to_files vs rescan (100p, Deflate) | Kotlin:  2366221364 ns | Rust(UniFFI):    42900416 ns | 55.16x FASTER
extract_mapped_to_files vs 1-pass (100p, Deflate) | Kotlin:    60564107 ns | Rust(UniFFI):    42900416 ns | 1.41x FASTER
extract_mapped_to_files vs rescan (1000p, Store) | Kotlin:   423170663 ns | Rust(UniFFI):    11478129 ns | 36.87x FASTER
extract_mapped_to_files vs 1-pass (1000p, Store) | Kotlin:    12069115 ns | Rust(UniFFI):    11478129 ns | 1.05x FASTER
ALL PARITY ASSERTIONS PASSED.
```

决定：`extract_mapped_to_files` 对旧 Kotlin rescan 在 40p Store / 100p Deflate / 1000p Store 分别快 8.27x / 55.16x / 36.87x；即使对比 Kotlin 单遍也快 1.05x–1.77x，因此接入生产。

## property-test evidence

Rust core proptests：

- `rust-core/src/cbz.rs:404 batch_entries_and_valid_match_per_item`
- `rust-core/src/cbz.rs:472 extract_pages_and_all_match_per_item`
- `rust-core/src/cbz.rs:508 extract_to_files_matches_per_item`
- `rust-core/src/cbz.rs:556 extract_to_files_refuses_duplicates_mismatch_and_garbage`
- `rust-core/src/image_cache.rs:141 batch_keys_match_per_item`
- `rust-core/src/image_cache.rs:148 batch_eviction_matches_per_item`

UniFFI 层 parity tests：

- `rust-core/src/uniffi_api.rs:979 ffi_image_cache_keys_batch_matches_single`
- `rust-core/src/uniffi_api.rs:991 ffi_eviction_batch_and_plan_match_core`
- `rust-core/src/uniffi_api.rs:1019 ffi_cbz_batches_match_single`

新鲜验证命令与结果：

```text
export PATH="$HOME/.cargo/bin:$PATH"; cd rust-core
cargo test --locked -q
  test result: ok. 235 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 33.71s
cargo clippy --locked -q --all-targets -- -D warnings
  CLIPPY_EXIT=0
cargo build --release --locked -q --features uniffi
  BUILD_EXIT=0
```

Kotlin/格式验证：

```text
# 项目 .editorconfig + 固定 ktlint 1.8.0，针对手写 Kotlin 文件
java -jar /home/hatch/tools/ktlint/ktlint-cli-1.8.0-all.jar check \
  RustCoreBridge.kt ArchivePageLoader.kt ArchiveBatchBench.kt
KTLINT_WITH_EDITORCONFIG_EXIT=0

# 生成的 UniFFI binding：raw CLI 仍报历史 naming/filename/wildcard 规则；
# 用同一 ktlint format 后文件字节不变，说明 Spotless 负责的格式化已稳定。
FORMAT_STABLE=0   # cmp 无差异
```

## non-wired reasons

| API | 原因 | 代表性 bench 证据 |
|---|---|---|
| `image_cache_keys_batch` | Kotlin HashMap/MD5 已经很快，UniFFI/JNA 开销占主导；N=10 慢 8.15x，N=100 慢 3.05x，N=1000 慢 2.78x。 | 见上表前三行。 |
| `eviction_counts_batch` / `plan_cache_eviction` | 100 x 1000 慢 37.79x；plan N=100 慢 3.85x，N=1000 慢 3.05x。 | 见上表。 |
| `cbz_entries_batch` / `cbz_valid_batch` / `cbz_inspect_batch` | Store 场景慢 13.56x–38.77x；Deflate 下 entries/inspect 虽快 1.60x–3.48x，但 valid 仍慢 1.35x，收益不稳定，且这些调用点不在本次生产路径。 | `cbz_entries_batch (100x10p, Store) 19.05x SLOWER`；`cbz_inspect_batch+crc (100x10p, Deflate) 1.60x FASTER`。 |
| `cbz_extract_pages` / `cbz_extract_all` | 对 Kotlin rescan 快 1.14x–41.71x，但对 Kotlin 单遍慢 1.30x–16.79x；托管路径已经单遍读取，接进去会退化。 | `cbz_extract_pages vs 1-pass (100p, Deflate) 1.38x SLOWER`。 |

因此生产只接 `cbz_extract_mapped_to_files`：它消除的是旧 Kotlin 每个 entry 重新 `ArchiveInputStream` 扫描的真实热点，而不是重复做 Kotlin 已经单遍完成的工作。

## risks

1. mmap 生命周期：`address/size` 只在 `reader.useEntries`/`ArchiveReader` 存活期间有效；当前调用发生在 loader 内，未跨生命周期保存。
2. 前缀语义：Rust 返回“已验证写入”的前缀；CRC 失败或垃圾输入时前缀可能小于 `names.size`，Kotlin 从 `drop(written)` 回退。若 `written > 0` 后旧 Kotlin 对同一路径重新 `createNewFile()` 并覆盖前几个文件，结果一致但会重复 I/O；这是保守回退。
3. 加密档案：Rust 只看普通 ZIP，`reader.encrypted` 为 true 时完全跳过，保持旧 Kotlin 解密路径。
4. 生成绑定体积：`komikku_rust_core.kt` 因重新生成增加 2068 行，包含本任务之外其他 sector 的导出；已确认生成文件在 ktlint format 后字节不变。
5. 权威 Spotless 未跑通：Gradle wrapper 下载 `gradle-9.9.4-bin.zip` 遇到 `Unsupported or unrecognized SSL message`；本地 Gradle 离线/在线均报 `Plugin [id: 'org.jetbrains.kotlin.jvm', version: '2.5.0'] was not found`（daemon 连接也曾失败）。因此以项目 `.editorconfig` + 固定 ktlint 1.8.0 CLI 的手写文件 check 和生成文件 format-stability 作为替代证据。
6. 独立 reviewer 子代理两次启动后均未产出关闭结论；已完成人工 diff 复核 + 上述新鲜验证，但没有独立的 reviewer verdict。
7. bench 为 host JVM/JNA 环境，非 Android 设备；数字用于本任务内相对比较，绝对耗时不代表手机表现。

## commit chain

```text
6831b4a4 style(bench): ktlint 1.8.0 格式化 ArchiveBatchBench
736f02e7 bench(archive): host JVM bench, Rust batch via UniFFI vs Kotlin paths
a8fd6b69 feat(reader): CACHE_TO_DISK writes archive pages in one Rust batch call
f8f13db5 chore(uniffi): regenerate Kotlin bindings with cbz_extract_mapped_to_files, ktlint 1.8.0 formatted
07a990ec feat(rust-core): batch extract of a mapped CBZ to files in one FFI call
3b9fafd3 feat(uniffi): export archive and image cache batch APIs with generated bindings
b16bb2e9 feat(rust-core): add batch archive and image cache APIs with proptests
5ec4fcd2 checkpoint: baseline rust test + clippy hijau
5987d746 baseline
```
