# 100X 报告 — 区域 `data/library/browse`

分支 `perf-100x-data`，基线 `master` @ `de40054`。
本区域 = `data/src/main/java/tachiyomi/data/**`、`data/src/main/sqldelight/**`、
`domain/src/main/java/tachiyomi/domain/{library,manga,chapter}/**`（`browse` 包不存在，浏览侧代码在 `data/source/`）。
共 **193 文件 / 9,804 行**（Kotlin 120 文件 / 6,514 行；SQLDelight 73 文件 / 3,290 行）。

## 0. 结论先说

| 目标 | 实际结果 |
| --- | --- |
| 快 100x | **没有**。本区域最大真实收益是 `libraryView` 在含 merged manga 时 **3.48x**（326.3 → 93.8 ms），纯收藏库 **1.77x**；`readMangaNonLibrary` **1.75x**。100x 需要「增量聚合表 + 触发器维护」，见 §4.4，不在本分支范围。 |
| 删掉一半代码 | **没有**，也不该有。静态可证死代码只找到 **14 条 SQLDelight 查询**（`70d80717`：8 文件 +13/−61，含 `ISSUES.md` 的 9 行新增）加 9 个缺末尾换行的 `.sq`；Kotlin 侧零可证死声明（§6.3）。剩下 51 条候选无法在无编译器环境下证明，见 §6.2 —— 硬删等于赌博。 |
| 把修过的 bug 变成 property test | 新增 **28 个** property/不变量测试（flag 编码 21 + 未读计数 7），并把 1 个真实 bug 变成回归断言；另发现 2 个反例（§5 第 3、4 条）。本区域共 56 个修复提交、只有 9 个带测试；逐条给出「需要什么测试宿主」的矩阵见 §3.5 —— 56 个里 43 个是 SQL/迁移形态，脱离真 SQLite 就测不出东西。 |
| 找隐式不变量并证明/反驳 | 目录 12 条：**5 条已证**、**3 条反例**、**4 条超出本区域或无测试宿主**（逐条给原因）。 |

---

## 1. 方法

1. 只读全区域 + 上游调用点，先用 `EXPLAIN QUERY PLAN` 判断成本结构，再上时钟；任何一次"变快"都要求前后行集完全一致。
2. 基准库全部是 `/tmp` 下用真实 DDL 重建的合成库（种子固定），与本仓库无耦合：
   - `lib.db` 25.2 MB：3000 manga / 180k chapter / 32,339 history / 1500 收藏 / 20 个 merge 组。
   - `i.db` 5000 manga：用于 `insertNetworkManga` 语句级分解。
3. 计时一律 **min of N 交错运行**（N=7~20），因为 VM 噪声单向偏大。
4. 本机 **无 JDK / Android SDK**（`java`、`gradle`、`kotlinc` 均不存在）⇒ Kotlin 侧正确性交给 CI；本地只能测 SQL 与做静态证明。凡是"未在本地验证"的地方，下文都显式标注。

---

## 2. 基线

- 仓库：1421 `.kt` / 197,441 行，7 `.rs` / 1,786 行，2310 个跟踪文件。
- 本区域：193 文件 / 9,804 行。
- 最大文件：`MangaMapper.kt` 222、`MangaRepositoryImpl.kt` 219、`ChapterRepositoryImpl.kt` 198、`ChapterRepositoryImpl`/`MangaMergeRepositoryImpl.kt` 131、`HistoryRepositoryImpl.kt` 120、`SourcePagingSource.kt` 117。
- 测试现状：`domain/src/test/` 与 `app/src/test/` 有 JUnit5 + Kotest + MockK；**`data/src/` 只有 `main/`，没有 test source set**，`data/build.gradle.kts` 也没有任何 `testImplementation`。⇒ 数据库层 property test 需要新建 source set + 新增 `app.cash.sqldelight:sqlite-driver` 依赖，本地无法验证 Gradle 装配，故不提交（理由详见 §6.2 同类问题）。

---

## 3. 已交付改动

### 3.1 `298d74df` perf(data): scope library views to favorites and drive aggregates from mangas

**改了什么**：`data/src/main/sqldelight/tachiyomi/view/libraryView.sq` 重写。原来两个聚合分支（`mangas` 臂、`merged` 臂）都是「先全表聚合 `chapters`，再 JOIN 回 `mangas`」，等于给整库 18 万章做聚合；改为**从各自的驱动表出发 CROSS JOIN `chapters`**，聚合只发生在收藏行上。非收藏库查询从 `libraryView` 里拆成独立 `nonLibraryView`。新增 `migrations/50.sqm`（205 行）重建两个 view。

| 查询 | 改前 | 改后 | 比值 |
| --- | --- | --- | --- |
| `libraryView`（1500 收藏 / 180k 章） | 149.2 ms | 84.4 ms | **1.77x** |
| `readMangaNonLibrary` | 145.2 ms | 82.7 ms | **1.75x** |
| `libraryView` + 20 个 merged manga | 326.3 ms | 93.8 ms | **3.48x** |

- 行集完全一致：1500 / 1286；含 merged 行时 1504 / 1290（迁移前后都验过）。
- 查询名与生成类名未变 ⇒ **Kotlin 调用点零改动**。
- diff：2 文件，+330/−17。

### 3.2 `baab7487` test(domain): property-test library flag encoding and unread-count arithmetic

5 文件 +435/−7，**28 个新测试**：

- `LibraryFlagInvariantsTest`（220 行，21 测试）：type 掩码 `0b00111100` 与 direction 掩码 `0b01000000` **不相交**；`valueOf(flag)` 对全部 11 种 type × 2 方向**全域可解**；改排序保留无关位（`hidden` 位）；`+` 幂等；`null` → 默认；2000 次随机 `Long` 扫描（种子 `0x100_DA7A`）；2000 次随机字符串 `deserialize` 扫描（种子 `0x5EED`）。
- `LibraryUnreadCountInvariantsTest`（164 行，7 测试）：三种显示模式下 `0 ≤ unreadCount ≤ total`；抽出纯函数 `domain/.../library/model/UnreadCount.kt`（32 行）以便无 Android 依赖地测试。
- 反例固定成回归断言：**全零 flag 解出 `Descending` 而不是默认的 `Ascending`**（`LibraryFlagInvariantsTest.kt:121` 附近，测试名 `an all-zero flag decodes to alphabetical descending, not to the default`）。
- `LibraryManga` 新增 `bookmarkReadCount` / `chapterFlags` / `id` 三个字段；唯一构造点是 `MangaMapper.kt:112`（命名参数）⇒ 无位置参数破坏风险。

### 3.3 `70d80717` chore(data): drop 14 unreferenced SQLDelight queries

`git show --stat 70d80717` = **8 文件，+13/−61**（其中 `ISSUES.md` +9；`.sq` 侧净 −58）。

**删掉 14 条静态可证零引用的查询**（每条都用 `\b<name>\s*\(` 扫过全部 `.kt`/`.sq`/`.sqm`，且名字在所有 `.sq` 中唯一；删除后重跑全量扫描，零引用集合为空）：

| 文件 | 删除的查询 |
| --- | --- |
| `data/merged.sq` | `selectChaptersByMergedId`、`deleteByMergeUrl`、`selectMergedMangasByUrl`、`selectByMergeUrl` |
| `data/saved_search.sq` | `selectByIds`、`deleteBySource` |
| `data/feed_saved_search.sq` | `selectAllFeedHasSavedSearch`、`selectAllGlobalNonSavedSearch` |
| `data/updatesView.sq` | `getRecentUpdates` |
| `data/search_tags.sq` | `insertItem`、`deleteAll` |
| `data/search_metadata.sq` | `selectByIndexedExtra` |
| `data/search_titles.sq` | `insertItem`、`deleteAll` |

保留并验证过前缀安全：`selectByMergeId`、`getRecentUpdatesWithFilters`、`getUpdatesByReadStatus`、`search_tagsQueries.selectByMangaId/deleteByManga/insert`、`search_titlesQueries.*`（各 1~2 处活调用）。

**顺带消除 1 个上游真 bug（不是修，是删）**：`data/search_tags.sq` 的 `deleteAll` 原本是 `DELETE FROM search_titles;` —— 删的是**另一张表**。它零调用，所以按死代码整条删除，错误的 DELETE 随之消失；`search_titles.sq` 自己的 `deleteAll` 也零调用，同样删除。溯源：`git log -L` 显示整个文件由上游 `9eb99fb1`（arkon，2023-12-14，"Clean up manga restoring logic"）一次性创建 ⇒ 上游复制粘贴缺陷，非 Komikku 引入。纯查询改动，**无需迁移**。

**`ISSUES.md` 新增 1 条**：`mangas` 缺 `UNIQUE (source, url)`，而所有读它的查询都假设一对一行（§5 第 4 条）。

### 3.4 `461f36af` chore(data): end .sq files with a newline

3 文件，+3/−3。Spotless 不管 `.sq`，这三份是树里仅剩的缺末尾换行的文件（连同前两个提交顺手补的 6 份，本次共 9 份）。纯卫生，SQL 语义不变。

---

### 3.5 修过的 bug → 测试覆盖矩阵（`git log --grep=fix -i`，限本区域路径）

扫描口径：`git log --no-merges --grep=fix -i -- data/src/main/java/tachiyomi/data data/src/main/sqldelight domain/src/main/java/tachiyomi/domain/{library,manga,chapter}`，取最近 60 条。命中 **56 条**，其中**只有 9 条**在同一提交里带了测试文件（16%）。

| 提交 | 修的 bug | 现在有回归测试吗 |
| --- | --- | --- |
| `73dcdd23` | 章节号在无用 tag 之后时解析错误 | **有**：`ChapterRecognitionTest`（同提交新增） |
| `032a40e7` | 封面并发读网络流崩溃 | **有**：`MangaCoverMetadataTest` |
| `578a8615` | 跨设备同步后库增删被覆盖 | **有**：`SyncServiceMergeTest` |
| `354246c7` | 扩展加载失败导致整个 App 崩溃 | 同提交带 13 个测试文件（含 source 层），**本区域路径无新增断言** |
| `3f594fe4` | 带 metadata 的 manga 映射/过滤错误 | **无**。修的是 `SourcePagingSource`，要测需 `data` 测试源集（§2） |
| `5d6ea9fb` | merged manga 章节未按 source order 排序 | **无**。修法是 `.sq` 里加 `ORDER BY C.manga_id, C.source_order`，要测需真 SQLite |
| `25f94e45` | merged manga 的 scanlator 过滤错 | **无**。过滤写在 SQL `GROUP BY` 里，同上 |
| `d29c5440` | 事务外读 `last_insert_rowid` 拿到错的 id | **无**。需要 SQLDelight driver 级测试 |
| `c9b72c8e` | 外键开启后残留孤儿行 | **无**。需要 FK 打开的 DB 测试 |
| `bd490b86` | `memo` 默认值迁移错 | **无**（迁移测试宿主在 `app/src/test/.../MigratorTest.kt`，改它属于 app 区域） |
| `6e7540e7` | MangaUpdates 分数负值 | **无**（同上，`30.sqm` 一行 SQL） |
| `01ef70ab` | 事务突发导致 `Dispatchers.IO` 死锁 | **无**。需要可控调度器的并发测试 |
| `bc33a75b` / `303a2667` / `feabf6ef` | 更新错误排序、批量选择态、Ungrouped UI | **无**。都是 UI 层纯逻辑，宿主在 `app/src/test`（非本区域） |

**为什么这条线只推进了一步**：本区域 56 个修复里，绝大多数是「SQL 语句 + 迁移」形态，不是纯函数。把它们变成 property test 需要 `data` 模块的 SQLite 测试源集（§2 已说明本地无法验证 Gradle 装配）。本次能落地的是能脱离 Android/DB 的那部分：`LibrarySort`/`Flag` 编码（21 测试）与未读计数算术（7 测试），并把 1 个反例固定成断言。剩下的按上表逐条标注「需要什么宿主」，而不是假装测过。

## 4. 热路径审计

### 4.1 成本结构（`lib.db`，`SELECT * FROM libraryView` 86.55 ms）

| 组成 | 成本 | 说明 |
| --- | --- | --- |
| `chapters` 聚合扫描 | 37.6 ms | 已用 `idx_chapters_manga_source_order` seek |
| `excluded_scanlators` 反连接 | ~10 ms | 即使表里 **0 行**，9 万次索引探测照付 |
| `LEFT JOIN history` | 23.2 ms | 单独拆出去反而更贵（41.95 ms） |
| `mangas_categories` group_concat + 外层 JOIN + UNION B 树 | ~15 ms | `MATERIALIZE` 后被 `AUTOMATIC COVERING INDEX` 重 seek |

⇒ 85 ms 已被完全解释，没有"神秘开销"可捡。

### 4.2 采纳的改动

只有 §3.1 一个（1.75x ~ 3.48x）。

### 4.3 被否决的假设（附比值，避免后人重做）

| 假设 | 实测 | 结论 |
| --- | --- | --- |
| 把 `updatesView` 的 `ORDER BY datefetch DESC` 下推/删除 | 9.59 → 10.09 ms（**0.95x**） | 否决。当前形态生成 CO-ROUTINE + `MERGE (UNION)`，遇 `LIMIT 60` 提前停 |
| 给 `chapters` 加覆盖索引 `(manga_id, read, bookmark, date_upload, date_fetch, scanlator)` | 85.43 → 76.26 ms（**1.12x**）但库 +5.5 MB / +21.8% | 否决：写放大不划算 |
| 窄覆盖索引 `(manga_id, read, bookmark)` | 99.01 ms（**0.86x**） | 否决：更慢 |
| 把 `lastRead` 拆成独立查询（从 `history` 驱动） | 41.95 ms vs 现 23 ms | 否决：更贵 |
| 去掉 `excluded_scanlators` 反连接 | 37.61 vs 47.58 ms | 不能去：这是功能（排除 scanlator），不是冗余 |
| `MangaMapper` 28 参数转发 | 纯转发、无分配 | 不是热点，不动 |
| `ChapterRepositoryImpl.addAll` 每行 `selectLastInsertedRowId()` | 单事务内 N 次，页面级 N≤ 几百 | 暂不动：改成 `RETURNING` 在 minSdk 26 不可用（见 §4.3.1） |

#### 4.3.1 新测量：`insertNetworkManga`（浏览页落库，本区域最热的写路径）

`data/source/SourcePagingSource` 每加载一页就调 `NetworkToLocalManga` → `MangaRepositoryImpl.insertNetworkManga`，
后者对**每个** manga 执行 **3 条语句**（`INSERT … WHERE NOT EXISTS` / `UPDATE …` / `SELECT … LIMIT 1`），全在一个事务里。
5000 行 `mangas`、200 条一页、min of 7：

| 场景 | 总耗时 | 每项 | 分解 |
| --- | --- | --- | --- |
| 全部已存在（重复浏览，最常见） | **11.19 ms** | 56 µs | `INSERT…WHERE NOT EXISTS` 1.22 + **`UPDATE` 8.32** + `SELECT` 1.93 |
| 全部新增 | **25.69 ms** | 128 µs | 真实插入的索引维护更贵 |

⇒ 重复浏览路径上 **`UPDATE` 占 74%**，而它在数据没变时也照写（3 个索引全部要维护）。
**能不能砍成 1 条语句？不能**，minSdk 26 的 SQLite 是 3.18/3.19：

- `INSERT … ON CONFLICT(…) DO UPDATE` 需要 SQLite **3.24**（Android 10 / API 29+）⇒ 老设备直接语法错误崩溃。
- `RETURNING` 需要 **3.35**（API 33+）⇒ 同上。
- `INSERT OR REPLACE` 虽然 3.0 就有，但它是 **DELETE + INSERT**：`_id` 会变，`chapters` 的 `ON DELETE CASCADE` 会把整部漫画的章节删掉 ⇒ 数据损坏，不可用。

所以 3 条语句是**被平台版本锁死的**。剩下的安全收益是「先 `SELECT` 再比较、无变化就跳过 `UPDATE`」：理论上限 ~8 ms/页（≈3.5x），但需要 Kotlin 侧逐字段比较，**本机无 JVM 无法验证**，故只作为候选写进 §7。

### 4.4 真 100x 需要什么（不在本分支）

要 100x 只能把 `libraryView` 从「每次查询全量聚合」改成「增量聚合表」：新建 `library_aggregate(manga_id PRIMARY KEY, total, read, bookmark, bookmark_read, latest_upload, fetched_at, last_read, categories)`，
由 `chapters`（INSERT/UPDATE/DELETE）、`history`、`mangas_categories`、`merged` 上的触发器增量维护，`libraryView` 退化为一次主键 JOIN。
量级：单行读取代替 180k 行聚合 ⇒ 85 ms → 亚毫秒，是唯一的 100x 路线。
代价：4 组触发器 + 一次回填迁移 + 全库写入放大，必须单独一个分支做，且要有真机基准。

---

## 5. 隐式不变量清单

| # | 不变量 | 位置 | 状态 |
| --- | --- | --- | --- |
| 1 | `LibrarySort` 编码：type 掩码与 direction 掩码不相交；`valueOf` 全域可解；改排序不动无关位；`+` 幂等；`null`→默认 | `domain/.../library/model/LibrarySort.kt`、`Flag.kt` | **已证**（21 测试，含 2000 次随机 `Long` 扫描） |
| 2 | 三种显示模式下 `0 ≤ unreadCount ≤ total`（聚合一致时） | `domain/.../library/model/UnreadCount.kt` | **已证**（7 测试） |
| 3 | 全零 flag 应等于默认排序 | 同上 | **反例**：全零解出 `Descending`，默认是 `Ascending`。修它要改语义/迁移，已记入 `ISSUES.md`，不静默修 |
| 4 | `mangas(source, url)` 唯一 | `data/mangas.sq` | **反例**：无 `UNIQUE`、无复合索引；`MangaRestorer.findExistingManga` + `insertManga` 之间存在 TOCTOU，实测能造出 3 行同 `(source,url)`。已记入 `ISSUES.md`（含 `51.sqm` 修复草案） |
| 5 | `chapters(manga_id, url)` 唯一 | `data/chapters.sq` | **反例（构造性）**：无 `UNIQUE`；`ChapterRepositoryImpl.addAll` 无条件 INSERT，去重完全靠上游。未修：加约束需要合并迁移，且 `addAll` 语义要一起改 |
| 6 | 迁移后 schema == 全新安装 schema（两个 view） | `migrations/50.sqm` vs `view/libraryView.sq` | **已证**：两侧 `CREATE VIEW` 文本去空白后**逐字节相同**（`libraryView` 2941 字符、`nonLibraryView` 2874 字符） |
| 7 | `insertNetworkManga` 返回列表长度 == 输入长度（`BaseSourcePagingSource` 里 `zip` 的长度恒等） | `MangaRepositoryImpl.kt:122`、`SourcePagingSource.kt` | **已证（代码级）**：`INSERT…WHERE NOT EXISTS` + `SELECT…LIMIT 1` 同事务 ⇒ 每项恰好一行；`map{}` 保序保长。只有 mapper 抛异常才会截断，而那时整个事务回滚 |
| 8 | `BaseSourcePagingSource` 页级 URL 去重 | `data/source/SourcePagingSource.kt` | **代码级成立**，但有语义缺口：`seenManga` 永不清空；整页都被去重时仍返回空 `LoadResult.Page` 且 `nextKey` 前进 ⇒「空页 ≠ 到底」。要写测试需 `data` 测试源集（不存在） |
| 9 | `SearchEngine.queryCache` 有界且可失效 | `app/src/main/java/exh/search/SearchEngine.kt` | **被违反**：无上限、按原始查询串做 key、从不失效 ⇒ 内存单调增长。**超出本区域**，仅记录 |
| 10 | 查询解析与系统区域无关 | 同上（`parseQuery` 用 `Locale.getDefault()` 小写化） | **潜在反例**：土耳其语环境下 `I`→`ı` 会让 tag 匹配错。超区域，仅记录 |
| 11 | `search_tags.sq` 的 `deleteAll` 删自己的表 | `data/search_tags.sq` | **已消除**：该查询零调用，按死代码整条删除（原为 `DELETE FROM search_titles`，删错表）；`search_titles.sq` 的同名查询同样零调用、同样删除 |
| 12 | `insertNetworkManga` 的 `UPDATE` 只影响一行 | `data/mangas.sq` | **被违反**：没有 `LIMIT`，`(source,url)` 有重复时会更新全部非收藏重复行 ⇒ 与第 4 条同源 |

---

## 6. 死代码：方法与边界

### 6.1 有效方法（Tier B：按名字）

1. 用 `^([a-zA-Z_][A-Za-z0-9_]*):\s*$` 提取每个 `.sq` 的顶层查询名；
2. 对每个名字跑 `\b<name>\s*\(`，扫全部跟踪的 `.kt`/`.sq`/`.sqm`（排除定义文件本身）；
3. **只对跨文件唯一的名字**下结论 —— 重名（`deleteAll`、`insert`、`selectAll`）一律不算证据。

结果：清理前 150 条查询里 **14 条**零引用（12 个不同名字，`insertItem`/`deleteAll` 各在两张表重复），全部删除；清理后对全部 `.sq` 复扫，零引用集合为空。

### 6.2 无效方法（Tier A：按 accessor 类名）——**必须记住的教训**

我先按 `\b<lowerCamel>Queries\b` 扫 Kotlin，得到「10 个 accessor 完全未用、涉 51 条查询」的清单。
**这份清单是错的，已作废**：SQLDelight 的 accessor 在 `handler.await { … }` 里是**不带接收者的裸调用**，而 lambda 的 receiver 就是生成的 `Database`，所以 accessor 标识符本来就不会出现在 `.kt` 源码里。两个反证：

- `data/.../manga/MangaMetadataRepositoryImpl.kt` 明确写了 `search_metadataQueries.selectByMangaId(...)`、`search_tagsQueries.selectByMangaId(...)`、`search_titlesQueries.insert(...)` —— 三个 accessor 都是活的；
- `extensionStoreQueries`、`mangaSyncQueries` 对应的是显然在用的功能。

结论：**在本仓库，按 accessor 名判断死代码不成立**；只有唯一名字 + 零引用才能静态证明。要判定 accessor 级死代码，需要 `:data:generateSqlDelightInterface` 之后靠编译器/IDE 的 unused 检查，即必须有 JDK。

### 6.3 Kotlin 声明级扫描：可证死代码 = 0

对区域三个 Kotlin 根（`data/src/main/java/tachiyomi/data`、`domain/.../{library,manga,chapter}`、`presentation/{library,browse,manga}`）做 `class|object|interface` 声明提取 + 全仓 `.kt` 引用计数，命中 12 个候选；逐个复核**全部是假阳性**，因为引用就写在声明所在的同一个文件里：

| 候选 | 同文件引用次数 | 判定 |
| --- | --- | --- |
| `TransactionElement`（`data/TransactionContext.kt`） | 10 | 活（同文件 `TransactionContext` 内部使用） |
| `SyncFavoritesProgressProperties`（`presentation/library/components/`） | 7 | 活（同文件 Composable 参数） |
| `Mask`（`domain/library/model/Flag.kt`）、`GroupMode`（`LibrarySettingsDialog.kt`）、`DisplayTag`（`NamespaceTags.kt`）、`MarkdownBlock` + 4 个 `SimpleMarkdown*`（`MarkdownRender.kt`） | 2~5 | 活（sealed 子类型 / 同文件实现或渲染） |
| `EHentaiPagingSource`（`data/source/EHentaiPagingSource.kt`） | 4 | 活（同文件工厂函数返回它） |
| `GitHubAsset`（`data/release/GithubRelease.kt`） | 2 | 活（`@Serializable` DTO，由序列化反射构造） |

结论：**本区域没有可静态证明的 Kotlin 死声明**。可删的量级只存在于 SQL 层（14 条查询），Kotlin 侧要再往前一步必须靠编译器 unused 报告。另做两项补充扫描，同样为零：

- `domain/**/repository/*.kt` 里每个 `fun` 的全仓调用点计数 → 0 条零调用方法；
- `DeleteLibraryMangaDialog`/`ResetInfoMangaDialog` 等 UI 入口全部有 `ui/**` 侧调用方。

### 6.4 差点误删

`search_tags.sq` / `search_titles.sq` 的**表**是活的：`exh/search/SearchEngine.kt` 用裸 SQL 直接 `SELECT … FROM search_tags WHERE namespace … LIKE ?`、`FROM search_titles WHERE title LIKE ?`，备份链路（`BackupFlatMetadata`、`LibraryScreenModel`）也读写它们。⇒ DDL 必须保留，只能删未用的查询块。

---

## 7. 留给 YG 决定的候选（本次**未执行**）

| 候选 | 预期收益 | 风险 / 为什么没做 |
| --- | --- | --- |
| `insertNetworkManga` 改为「先 SELECT 再比较，无变化跳过 UPDATE」 | ~8 ms/页（重复浏览路径 ≈3.5x） | 需要 Kotlin 侧逐字段比较 + 语义等价证明；本机无 JVM，无法验证 |
| 修第 3 条反例（全零 flag → 默认） | 正确性 | 需要迁移把现存 `flags = 0` 的类别改写为显式 `Ascending`；改语义 |
| `51.sqm`：合并重复 `(source, url)` + `CREATE UNIQUE INDEX` | 正确性 + 解锁「API 30+ 上 1 条 upsert 替代 3 条语句」 | 迁移要重指 `chapters.manga_id`、`mangas_categories`、`merged`、`manga_sync`、`libraryUpdateError`、`search_metadata`；草案在 `ISSUES.md` |
| `chapters(manga_id, url)` 加 `UNIQUE` | 正确性 | 需要先合并重复章节；`addAll` 语义要同步改 |
| 给 `chapters` 加 `(manga_id, date_fetch)` 索引 | `updatesView` 两臂都按 `date_fetch > date_added` 过滤 | 只是候选，未测出收益；要连 `chapters.sq` 和迁移一起改 |
| 删 Tier A 那 51 条查询 / 10 个 accessor | 估计 500~800 行 | **证据不足，见 §6.2**。要删必须先有 JDK 侧 unused 检查 |

---

## 8. 风险

1. **本地零编译验证**：本机没有 JDK/Android SDK，`spotlessCheck`、`compileDebugKotlin`、`testDebugUnitTest` 全部未跑。CI 必须先过这三关才算数。
2. `50.sqm` 编号：`master` 最高是 `49.sqm`。若其他并行 agent 也占用 `51.sqm` 会冲突 —— 我的迁移是 `50`，后续新增请用 `51`。
3. `.sq` 删除是编译期可查的（SQLDelight 重新生成后任何漏改调用点都会让 `compileDebugKotlin` 失败），这是本次删除的安全网。
4. `search_tags.sq` 的 `deleteAll` 是**删除**而不是修好留用：它零调用，所以不存在「行为变化」的调用者；同时删掉的 `search_titles.sq: deleteAll` 也零调用。若将来要清空 `search_tags`，需要重新写一条（DDL 未动，`SearchEngine.kt` 的裸 SQL 不受影响）。
5. **不要在任何地方写「100x」**：本区域实测最好 3.48x，且只对含 merged manga 的收藏库查询成立。
6. Spotless 只覆盖 `*.kt` / `*.kts` / `src/**/*.xml`，**不含 `.sq`**；本次给 9 个原本缺末尾换行的 `.sq` 补了换行（`461f36af` 3 个 + 前两个提交 6 个；纯卫生，不影响构建）。

---

## 9. 复现附录

```bash
# 迁移后 schema 与全新 schema 的 view 定义必须逐字节相同
python3 - <<'PY'
import re, pathlib
def views(p):
    t = pathlib.Path(p).read_text()
    starts = [(m.start(), m.group(1)) for m in re.finditer(r"^CREATE VIEW (\w+) AS", t, re.M)]
    ends = [m.start() for m in re.finditer(r"^(?:CREATE VIEW |[a-z][A-Za-z0-9_]*:\s*$)", t, re.M)]
    out = {}
    for s, name in starts:
        e = next((x for x in ends if x > s), len(t))
        out[name] = re.sub(r"\s+", " ", t[s:e].rstrip())
    return out
a = views("data/src/main/sqldelight/tachiyomi/view/libraryView.sq")
b = views("data/src/main/sqldelight/tachiyomi/migrations/50.sqm")
assert a == b, (sorted(a), sorted(b))
print("identical:", {k: len(v) for k, v in a.items()})
PY

# 死查询复扫（Tier B）：应输出 0 行
for f in data/src/main/sqldelight/tachiyomi/{data,view}/*.sq; do
  grep -oP '^[a-zA-Z_][A-Za-z0-9_]*(?=:$)' "$f" | while read -r q; do
    n=$(grep -rlw "$q" --include=*.kt --include=*.sq --include=*.sqm . | grep -v "^./$f$" | wc -l)
    [ "$n" -eq 0 ] && echo "ZERO-REF: $f $q"
  done
done | sort | uniq -c

# 真实 schema 校验（CI）
./gradlew spotlessApply spotlessCheck :app:compileDebugKotlin :domain:testDebugUnitTest
```

### 9.1 运行时行集等价（不是文本等价，是 SQLite 实跑）

`50.sqm` 与 `.sq` 的定义逐字节相同只说明迁移不会写坏 schema，不说明改动前后**查询结果**相同。为此在 `/tmp/vw/` 建了两个库：`old.db` 用 `git show master:…/libraryView.sq` 的旧定义，`new.db` 用新定义，灌同一份 `data.sql`（含边界行：无章节的收藏、无子项的合并父项、重复 `merged(6,5)` 行、未收藏但有未读章节的漫画），再比对两个消费者查询的行集。

```bash
cd /tmp/vw
sqlite3 old.db "SELECT * FROM libraryView WHERE favorite=1"            | md5sum
sqlite3 new.db "SELECT * FROM libraryView"                             | md5sum
sqlite3 old.db "SELECT * FROM libraryView WHERE favorite=0 AND readCount != 0" | md5sum
sqlite3 new.db "SELECT * FROM nonLibraryView"                          | md5sum
```

实跑输出（本次复核时重跑，与首次测量一致）：

```
7fa724c0a8e1c12fc7528fb456c27cdd  -     # 旧 library   4 行
7fa724c0a8e1c12fc7528fb456c27cdd  -     # 新 library   4 行  ← 相同
c82fe8de2f246efdd66bba770dc7761a  -     # 旧 nonLibrary 4 行
c82fe8de2f246efdd66bba770dc7761a  -     # 新 nonLibrary 4 行  ← 相同
```

`pragma_table_info` 对三张表都报 14 列，列名与顺序一致 ⇒ 视图对消费者是 schema 兼容的替换，不是签名变更。

### 9.2 两个新测试类的断言，用生产语义暴力复核

新测试不能在本机跑（无 JDK），所以把 `Flag.kt` 的 `plus`/`contains` 编码、`LibrarySort.valueOf`/`deserialize` 的分支、`computeUnreadCount` 的三分支分别照抄成 Python，穷举合法值 + 随机扫，确认**断言本身成立**，不是写了一条 CI 一跑就红的测试：

- 合法枚举：11 个 `Type` × 2 个 `Direction` = 22 组，round-trip / 掩码外零位 / 无关位保留 / 后者覆盖前者 / 幂等，全 0 失败。
- 任意 flag：20 万个随机 64 位整数，解码不抛、结果落在枚举内、掩码外零位、再解码幂等，0 失败。
- 未读计数：5000 组随机章节集（0–59 章，`read` 3/4 概率、`bookmarked` 1/20 概率），三种分支各与直接计数比对，外加 `0 ≤ unread ≤ total`、`unread + read == total`，0 失败。
- 钉住的反例：`computeUnreadCount(10,10,10,bookmarkReadCount=10,true,false) == 0`、`…bookmarkReadCount=0… == -10`，与测试里 `shouldBe -10L` 一致。
- 已知不对称：`LibrarySort.valueOf(0L)` 解出 `Descending` 而 `default` 是 `Ascending`，与 `ISSUES.md` 新增条目一致，测试里显式钉住而不是"修好"。

三个子代理 reviewer（gpt-6.1-sol）本轮全部在给出结论前中断，所以**没有独立复核结论**；上面 9.1/9.2 的每一项都是我自己跑出来的输出，可重跑。

---

## 10. 本次没有做的事（明确边界）

- 没动 `app/src/main/java/eu/kanade/tachiyomi/ui/library/`（`applyGrouping`、`LibrarySort.comparator`、搜索标签过滤都在那）——不属于本区域，稳定排序 / 分组不丢项 / 过滤幂等这三条不变量因此只登记未验证。
- 没动 `rust-core/`（属于其他 agent）。
- 没有 `git push`。
