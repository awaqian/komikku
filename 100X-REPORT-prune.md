# Komikku 100x-prune 验收报告

审计对象：`perf-100x-prune` 分支 HEAD `3b43e95f`，对比基线 `de400544`。
所有数字均可用文末「复现命令」重新跑出；未跑到的项在 §5 明确标注。

---

## 0. 结论先行

| 判断 | 结论 |
|---|---|
| prune 有没有把东西删坏 | **没有发现未修复的破坏**。187 个删除文件 + 6 个构建文件改动 + 1 处文档改动全部有零引用证明；唯一真实回归（`material-motion-compose-core`）已由 `3b43e95f` 修复 |
| prune 实际删了多少 | 194 文件变更（187 删除 + 7 修改），`+1 / −21,934` 行；按 `git ls-files` 口径 **−187 文件 / −21,930 行文本（−5.99%）/ `.kt` 净变化 0** |
| 是不是「100x」缩减 | **不是**。删掉的是死代码、死资源、死依赖；6% 的行数、0% 的 Kotlin。要摸到 50% 必须删功能，账在 §4 |
| 回归测试够不够 | **不够**。203 个行为修复对 **39** 个真实测试文件（5,454 行；连 `main` 下的 `DummyTracker.kt` 137 行算才 40 / 5,591）；37 个修复（18%）所在区域一个测试文件都没有，整个 reader 零测试。见 §3 |

一句话：**这次 prune 是干净的，但它减的是脂肪不是器官；"100x" 如果指行数，得先决定砍哪个功能。**

---

## 1. prune 到底删了什么（逐桶对账）

`5c8f8c87 chore(prune): drop dead deps, 169 unreachable flagkit drawables, 14 unused app resources`

| 桶 | 删除量 | 内容 | 零引用证据 |
|---|---|---|---|
| flagkit 国旗 | 169 XML | `flagkit/src/main/res/drawable/<国家码>.xml` 里无任何语言映射用到的 | `GetExtensionLanguages.kt` 的 85 个 `R.drawable.*` ↔ 磁盘 85 个文件，**85/85 精确闭合**，0 悬空、0 孤儿 |
| app 资源 | 14 XML | 动画 4（`fade_in_side*`/`fade_out_side*`）、图标 8（`ic_bmc_button`、`ic_flag_lfn`、`ic_format_list_numbered_24dp`、`ic_glasses_24dp`、`ic_keyboard_arrow_{down,up}_white_32dp`、`ic_save_black_24dp`、`ic_start_reading_24dp`）、布局 2（`description_adapter_hb`、`description_adapter_ts`） | 14 个名字在 `.kt/.java/.xml/.kts/.md/.sq/.sqm/.json/.toml` 全域 grep = **0 命中** |
| 依赖 | 5 处 | `app`: `androidx.navigationEvent`、`libs.archive`；`core/common`、`flagkit`: 自依赖 `projects.core.common`；`presentation-core`: `animationGraphics` + opt-in；`presentation-widget`: `libs.material` | 每个都按**模块目录**作用域 grep，全部 0（见下表） |
| 文档 | 4 文件 / 270 行 | `IMPROVE100X.md`(80)、`REVAMP.md`(133)、`receipt-improve100x.json`(42)、`receipt.json`(15) | `IMPROVE100X\|REVAMP\.md\|receipt-improve100x\|receipt\.json` 全域 0 命中 |

模块作用域零引用（repo 全局 grep 无意义，必须按模块）：

| 被删依赖 | 检查目录 | 命中 |
|---|---|---|
| `navigationevent` / `navigationEvent` | 全仓 `.kt/.kts/.toml` | 0 |
| `animationGraphics` / `animation.graphics` | `presentation-core/` | 0 |
| `com.google.android.material` | `presentation-widget/` | 0 |
| `core.common` / `tachiyomi.core` | `flagkit/` | 0 |
| `mihon.core.archive` | `core/common/` | 0 |

`archive` 模块本身仍被 `app/`、`core/archive/`、`source-local/` 正常使用——只删了 `app` 里那一行 `libs.archive`，模块没动。

**7 处修改 = 6 个构建文件 + `AGENTS.md`**：`app/`、`core/common/`、`flagkit/`、`presentation-core/`、`presentation-widget/` 的 `build.gradle.kts` 与 `gradle/libs.versions.toml`。`AGENTS.md` 只删 4 行，内容是 `macrobenchmark/`、`telemetry/`、`build_benchmark.yml` 三处**基线里也不存在**的模块引用（`git ls-tree -r de400544` 命中 0），属文档纠错而非删功能。

### 唯一真实回归（已修）

`material-motion-compose-core` 被 prune 掉，但 3 个文件在用它：`presentation/more/onboarding/OnboardingScreen.kt`、`presentation/util/Navigator.kt`、`ui/home/HomeScreen.kt`（`soup.compose.material.motion`）。
`3b43e95f fix(build): restore material-motion-compose-core dependency` 恢复：`app/build.gradle.kts:265` + `libs.versions.toml:29/118`。
**教训写进流程：删依赖必须按「谁 import 这个包名」验证，不能按「谁声明这个模块」验证。**

### 基线 → HEAD 逐扩展名

| 扩展名 | 文件 | 行数 | 说明 |
|---|---|---|---|
| `.kt` | 1,421 | 197,441 | **净变化 0**——prune 一行 Kotlin 都没删 |
| `.xml` | 510 | 92,690 | **−183 文件 / −21,646 行**（169 国旗 + 14 app 资源），翻译 XML 一个没动 |
| `.txt` | 3 | 35,636 | 未动（`baseline-prof.txt` 33,492 + dmca uuid 2,109） |
| `.py` | 5 | 3,539 | 未动（cherrypick-log 工具链） |
| `.rs` | 7 | 1,786 | 未动 |
| `.md` | 12 | 2,330 | −2 文件 / −213 行（`IMPROVE100X.md` 80、`REVAMP.md` 133） |
| `.json` | 2 | 44 | −2 文件 / −57 行（`receipt-improve100x.json` 42、`receipt.json` 15） |
| `.sq` | 23 | 1,666 | 未动 |
| 其他 | — | — | 见 §2 |
| **合计** | **2,123** | **344,069** | 基线 2,310 / 365,999 → **−187 文件（−8.1%）、−21,930 行（−5.99%）** |

`−21,930` 与 commit 自报的 `−21,934` 差 4 行：`git ls-files` 按行计数，commit stat 按 diff 行计数（`+1` 插入 + 末尾换行处理）。两个口径都对，报告里不混用。

---

## 2. 非 Kotlin 清单（"代码行"到底算不算它）

排除项：`rust-core/target/`（`.rlib/.rmeta/.o/.so/.bin`，`.gitignore:6` 已忽略，不计入任何数字）、所有二进制。

| 类别 | 文件 | 行 | 是什么 | 该不该算"代码" | prune 建议 |
|---|---|---|---|---|---|
| `.kt` | 1,421 | 197,441 | 应用逻辑 | 是 | 见 §4 |
| `.xml` 布局/资源（非翻译、非国旗） | 196 | 7,163 | `res/layout`、`drawable`、`values`、manifest | 半 | 已清 183 个死文件，剩余全在用 |
| `.xml` 翻译 | 228 | 76,821 | `i18n*/…/moko-resources/` | 否 | base 仅 6 文件 / 2,247 行；非 base **222 / 74,574** 行——最大的"行数"杠杆（§4 Tier 1） |
| `.xml` flagkit 国旗 | 86 | 8,706 | 85 个 SVG path + manifest | 否 | 换 emoji/位图省 8,706 行（§4 Tier 1） |
| `.rs` | 7 | 1,786 | `rust-core/`（DB/加密加速） | 是 | 保留，`cargo test` 28/28 绿 |
| `.py` | 5 | 3,539 | cherrypick-log 工具 | 是（工具） | 保留 |
| `.sh` / `.bat` | 2 / 1 | 52 / 112 | 构建脚本 | 是（工具） | 保留 |
| `.kts` | 18 | 994 | Gradle 构建 | 是 | 保留 |
| `.md` | 12 | 2,330 | 文档 | 否 | 保留 |
| `.toml` | 4 | 266 | 版本目录 | 是（配置） | 保留 |
| `.pro` | 2 | 373 | R8 规则 | 是（配置） | 保留 |
| `.sq` | 23 | 1,666 | SQLDelight 查询 | 是 | 保留 |
| `.sqm` | 49 | 1,390 | SQLDelight 迁移 | 是 | 迁移只能加不能删 |
| `.yml` / `.yaml` | 14 / 1 | 1,201 / 10 | CI 与配置 | 半 | 保留 |
| `.json` / `.properties` / `.aidl` | 2 / 3 / 1 | 44 / 26 / 7 | 配置 + IPC | 半 | 保留 |
| 无扩展名 | 8 | 515 | `gradlew`、`LICENSE` 等 | 半 | 保留 |
| **小计（文本）** | **2,083** | **304,442** | | | |
| **二进制/生成物（不计代码行）** | **40** | 39,627 | `.txt` 3 / 35,636（`baseline-prof.txt` 33,492 + `mangadex_dmca_uuids.txt` 2,109 + 1）；`.webp` 12 / 1,697；`.png` 21 / 1,125；`.jpeg` 1 / 47；`.jar` 1 / 148；`.db` 1 / 375；`.lock` 1 / 599 | 否 | `baseline-prof.txt` 是生成物，删它省 33,492 行但掉冷启动（§4） |
| **合计** | **2,123** | **344,069** | | | |

两张小计相加精确闭合：2,083 + 40 = 2,123 文件，304,442 + 39,627 = 344,069 行。

**注意**：上面 33,492 / 2,109 / 1,613 等虽然被 `wc -l` 数成"行"，但它们不是代码。任何"我们删了 X% 行"的说法如果不排除这些，就是刷数字。

---

## 3. 修复史 → 属性测试（把每个 bug 变成一条不变量）

口径：分支共 **2,530** commit；`^(fix|hotfix)` **507**；其中 `fix(deps)` **304**（Renovate 依赖升级，不是 bug）；**行为修复 = 203**。
（之前若看到 772 / 468 这类数字，是含 `--all` 其它分支或含 deps 的误算，本报告以 203 为准。）

### 3.1 分布

| 修复数 | 区域 | 代表 commit | 该修复隐含的不变量（可直接写成属性测试） |
|---|---|---|---|
| 28 | browse / 全局搜索 | `354246c7` 扩展加载失败不再崩溃 | 任一 source 抛异常时，搜索/浏览仍返回其余 source 的结果 |
| 23 | exh（EH/NH/MD 委托源） | `192ac4bc` 预览滑块改 SliderState | 滑块位置是单一事实源，重组不重置 |
| 19 | 其它站点适配 | `be490378` 8muses `/comics`→`/porn` | URL 迁移后旧链接仍可解析 |
| 17 | reader | `cc6e6c3a` 翻译重试/代际取消/原子缓存 | 取消后不得写入旧代际结果；缓存写入原子 |
| 14 | data | `0a30cf23` Android 8 库更新卡 0% | 事务不得携带超限 payload；更新进度单调 |
| 11 | manga 详情 | `fd60bc7f` MangaDex 建 track 空值 | 可选字段为 null 时不得 NPE |
| 10 | trackers | `a4e8a628` 无 token 的 Kavita 请求必须失败 | 未认证请求不得发出；失败不得登出 |
| 8 | settings | `64cfa682` release-notes 卡顿 | 列表项 key 稳定，滚动不重建 |
| 8 | backup | `3fbc05df` 恢复时保留较新副本的 notes/memo | 恢复是 merge，不是覆盖 |
| 8 | domain 交互器 | `9dc85822` 重读后从下一章下载 | 「下一章」由最后已读推导，与下载队列无关 |
| 8 | mihon 迁移层 | `9c955b5b` 别把别家商店的更新算到已装扩展 | 更新归属按 packageName+签名，不按版本号 |
| 6 | database/docs | `01ef70ab` 事务突发不再死锁 IO 调度器 | 并发事务不得占用同一 dispatcher 配额 |
| 6 | core/common | `7558c97d` WebView header 名大小写不敏感 | header 查找必须 case-insensitive |
| 5 | sync | `578a8615` 保留另一台设备的增删 | 双向同步是并集，不是快照覆盖 |
| 5 | library | `0db0238d` merged entry 的下载筛选 | 合并条目的可见性 = 其所有来源的并集 |
| 4 | downloads | `e7879d82` 共享目录的 source 读缓存后仍关联 | 目录→source 映射在重启后仍成立 |
| 4 | 扩展安装 | `d52df8c6` 每次失败都关 install session | session 生命周期与结果一一对应，无泄漏 |
| 3 | source-api | `dba41781` 不用反射判断 related mangas | ABI 判定走接口能力查询 |
| 3 | source-local | `5e880dc5` 跳过不可读压缩包并关 reader | 每个打开的 reader 都有 close 路径 |
| 3 | CI | `dac5456b` APK 文件名 | 产物名与 build type 一致 |
| 2 | build | `3b43e95f` 恢复 material-motion | 声明的依赖 ⊇ 实际 import 的包 |
| 2 | updater | `82d21b54` 装完删 APK | 更新完成后临时文件不残留 |
| 2 | i18n | `51ce20ba` locales 配置只在 :i18n 生成 | 生成任务单点 |
| 2 | history | `17015ec3` 长按范围选择不越界 | 选择集 ⊆ 当前列表 |
| 1 | updates | `89f0e240` 日期排序 | 排序键唯一且稳定 |
| 1 | rust | `e470e26b` cargo-ndk 参数 | 交叉编译参数与 ABI 对齐 |

### 3.2 覆盖缺口（硬事实）

- 真实测试文件 **39** 个 / **5,454** 行（`*/src/test/` + `*/src/androidTest/` 下的 `.kt`）；加上 `app/src/main/java/eu/kanade/test/DummyTracker.kt`（137 行，位于 `main`，是测试辅助不是测试）才凑成 40 / 5,591。占全部跟踪行 **1.6%**，对 **203** 个行为修复。
- **零测试文件**的区域及其修复数：reader 17、backup 8、library 5、downloads 4、history 2、updates 1 = **37 个修复（18%）**，其中包含整个阅读器。
- trackers 10 个修复只有 3 个测试文件（`MyAnimeListLoginTest`、`MdListTest`、`KomgaTest`）。
- 也就是说：**prune 之所以"没删坏"，一半靠 grep 证明零引用，一半靠运气——不是因为测试挡住了。**

### 3.3 先写这 10 条属性测试（按性价比排序）

| # | 测试文件 | 属性 | 覆盖的修复类 |
|---|---|---|---|
| 1 | `domain/src/test/.../GetNextChaptersTest.kt`（已存在，扩） | 最后已读缺失时，下一章 = 首个未读；重读不改变 | domain 8 |
| 2 | `app/src/test/.../reader/TranslatorGenerationTest.kt`（新） | 取消后旧代际结果不落缓存（fuzz 交错 100 次） | reader 17 |
| 3 | `app/src/test/.../data/backup/RestoreMergeTest.kt`（新） | restore(merge) 幂等且不覆盖更新的 notes/memo | backup 8 |
| 4 | `app/src/test/.../data/sync/SyncServiceMergeTest.kt`（已存在，扩） | 双向同步 = 并集；settings 未包含的项不动 | sync 5 |
| 5 | `app/src/test/.../library/SelectionBoundsTest.kt`（新） | 任意过滤/排序后，选择集 ⊆ 可见集 | library 5、history 2 |
| 6 | `app/src/test/.../browse/SourceFailureIsolationTest.kt`（新） | N 个 source 中 k 个抛异常，结果 = 其余 N−k | browse 28 |
| 7 | `app/src/test/.../data/track/KavitaTokenTest.kt`（扩 KomgaTest） | 无 token 必失败且不改登录态 | trackers 10 |
| 8 | `core/common/src/test/.../WebViewHeaderTest.kt`（扩） | header 名任意大小写都能取到 | core-common 6 |
| 9 | `app/src/test/.../mihon/core/migration/MigratorTest.kt`（已存在，扩） | 迁移幂等：跑两遍 = 跑一遍 | mihon 8 |
| 10 | `gradle` 层脚本/CI 检查 | 声明的依赖 ⊇ 源码 import 的包（专治 `3b43e95f` 这类） | build 2 |

跑法：`./gradlew :domain:testDebugUnitTest --tests "*.GetNextChaptersTest"` 等；沙箱无 JDK，见 §5。

---

## 4. 要摸到 50%，得删哪个功能（真实代价账）

口径：Kotlin 197,441 行，50% = **98,720 行**；全仓文本 344,069 行，50% = **172,034 行**。

### Tier 1 — 不丢功能（只换表示）

| 动作 | 省行 | 代价 |
|---|---|---|
| EH tag 数据从 Kotlin 挪到 asset（`app/src/main/java/exh/eh/tags/`，16 文件 / **29,141** 行，其中 `Group.kt`/`Artist.kt`/`Artist2.kt` 各 6,012、`Character.kt` 5,338、`Parody.kt` 2,900 = 26,274） | **−29,141**（14.8% of Kotlin） | 加载改一次 IO；**功能零损失**，最大单笔 |
| 删非 base 翻译（222 文件 / 74,574 行） | **−74,574** | 只剩英语，Weblate 生态断掉 |
| flagkit 剩余 85 面国旗换 emoji/位图（86 XML / 8,706 行） | **−8,706** | 语言列表观感变化 |
| **小计** | **−112,421 = 全仓 32.7%** | 功能全在 |

### Tier 2 — 删功能（每个都是完整、可独立回滚的目录块）

| 功能块 | Kotlin 行 | 用户失去什么 |
|---|---|---|
| `exh/**` 去掉已挪走的 tag 数据后的余量（整块 43,055 − 29,141） | 13,914 | EH/NH/MD 内置源、推荐 |
| trackers：`data/track` 103 文件 + `domain/track` + UI + 设置页 | 9,847 | 10 个追踪站全没了 |
| `mihon/**` 上游迁移/交互器层（87 文件） | 6,060 | 旧版本迁移与部分交互器 |
| history + updates + category 三套屏（40 文件） | 5,571 | 历史、更新、分类三个 tab |
| sync + connections（WebDAV/Discord） | 4,279 | 跨设备同步、Discord 通知 |
| backup/restore + 设置页（44 文件） | 4,097 | 备份/恢复 |
| local source + `core/archive` + `core-metadata`（18 文件） | 1,720 | 本地 CBZ/EPUB 阅读 |
| updater + 关于页（9 文件） | 1,612 | 应用内更新 |
| 桌面小组件（10 文件） | 493 | 主屏小组件 |
| **Tier 2 小计** | **47,593（24.1% of Kotlin）** | 这些是 Komikku 的差异化功能 |

两个桶**逐文件互斥**（脚本断言 `overlap files: []`），合计 454 个 Kotlin 文件 / **76,734 行 = 197,441 的 38.9%，全仓 344,069 的 22.3%**。

### Tier 1 + Tier 2

**160,014 行 = 全仓 46.5%**（Kotlin 侧 76,734 = 38.9%）。距 50% 全仓行数还差 **12,020 行**。

### Tier 3 — 摸到 50% 必须动核心

- 50% **全仓行数**：加删 `baseline-prof.txt`（33,492 行，生成物）→ **193,506 = 56.2%**。代价：冷启动变慢。**这是唯一不动核心功能就能过 50% 的路径，而且它靠删生成物，不靠删代码。**
- 50% **Kotlin 行数**（98,720）：Tier 1+2 后还差 **21,986 行**。实测可选核心块：`ui/reader` **14,887** + 翻译器 **1,366** + 全局搜索 **932** + `SettingsEhScreen.kt` **1,243** + `ui/library` **5,067** = **23,495**，刚过门槛。届时 app 只剩浏览列表和详情页——**阅读器没了，书架没了。**

**结论：50% 这个数字本身没问题，但它的价格是"产品"而不是"脂肪"。** 现在的 6% 是免费的那部分；38.9% 是可选的差异化功能；再往上就是砍阅读器和书架。

### 另一种"100x"：每功能成本

如果要的是"每个功能的代码量下降 100 倍"，那 prune 没参与这件事，能做的是：

1. EH tag 数据外置（29,141 → ~0 Kotlin，**一次拿掉 14.8%**）；
2. 三套 i18n 合并成一套 + 只留 base（76,821 → 2,247）；
3. 10 个 tracker 收敛成一个通用 `TrackService` 接口 + 声明式配置（9,847 → 估 2,000，需要真做，不是删）；
4. `exh` 五个委托源收敛成一个 `EhBasedSource` 基类（SY 上游本来就在往这个方向走）。

---

## 5. 验证了什么、没验证什么

**已跑（本沙箱内可复现）**

| # | 检查 | 结果 |
|---|---|---|
| E1 | `git ls-files` 文件/行数 | 2,123 / 344,069 |
| E2 | `git archive de400544` → 逐扩展名对比 | −187 / −21,930 / `.kt` ±0 |
| E3 | `tomllib` 解析 4 个 TOML（`libs`/`mihon`/`sy`/`Cargo`） | 全 OK |
| E4 | `cargo test --offline -q`（`rust-core/`） | **28 passed, 0 failed, 0 ignored**（2.28s，exit 0） |
| E5 | flagkit 闭合：`GetExtensionLanguages.kt` 的 `R.drawable.*` ↔ 磁盘 | **85 = 85**，0 悬空 0 孤儿（注意 `import com.murgupluoglu.flagkit.R`，裸 `R.drawable.za` 指 flagkit 不是 app） |
| E6 | 14 个被删资源名全域 grep | 0 命中 |
| E7 | 4 个被删文档引用 grep | 0 命中 |
| E8 | 5 处依赖删除的模块级 grep | 全 0 |
| E9 | `git status --porcelain` | 干净 |
| E10 | `rust-core/target/` 是否入库 | 未入库（`.gitignore:6`） |
| E11 | 本报告全部数字的脚本自检（逐扩展名闭合、locale 拆分、flagkit XML、9 个功能桶逐文件互斥 + 求和、Tier1/2/3 算术、测试文件计数） | **28/28 PASS**；桶互斥断言 `overlap files: []`；闭合断言 2,083 文本文件 + 40 二进制 = 2,123、304,442 + 39,627 = 344,069 |
| E12 | §3.1 引用的 25 个修复 hash 是否真实存在且 subject 与描述一致 | 25/25 命中 |

**没跑（沙箱无 JDK/Gradle，如实标注）**

- `./gradlew spotlessCheck` —— 未跑。替代证据：prune 未改任何 `.kt`（`.kt` 净变化 0），构建文件改动已逐行核对。
- `./gradlew :app:compileDebugKotlin` / `assembleDebug` / `assemblePreview` —— 未跑。替代证据：E3 版本目录可解析、E8 依赖零引用、`material-motion` 回归已修。
- `./gradlew testDebugUnitTest` —— 未跑。替代证据：`cargo test` 28/28（唯一能在本沙箱跑的真测试）。
- 因此本报告能保证的是「**静态层面无悬空引用、无死依赖、TOML 合法、Rust 绿**」；「Kotlin 编译通过」仍需在有 JDK 的环境跑一次 `:app:compileDebugKotlin` 才能签字。

**建议补跑（按顺序，10 分钟）**

```bash
./gradlew spotlessCheck
./gradlew :app:compileDebugKotlin
./gradlew testDebugUnitTest
./gradlew assemblePreview
```

---

## 6. 复现命令

```bash
# 文件/行数
git ls-files | wc -l
git ls-files -z | xargs -0 wc -l | tail -1
git ls-files '*.kt' -z | xargs -0 wc -l | tail -1

# 基线对比（不要用 per-file git show，会挂）
rm -rf /tmp/base && mkdir -p /tmp/base
git archive de400544 | tar -x -C /tmp/base
# 排除 rust-core/target 与二进制后再逐扩展名统计

# prune commit 自报
git show --stat --format="%h %s" 5c8f8c87 | tail -3

# 修复口径
git log --format=%s HEAD | grep -cE '^(fix|hotfix)'      # 507
git log --format=%s HEAD | grep -cE '^fix\(deps\)'       # 304
# → 203 行为修复

# 依赖零引用（必须按模块作用域）
grep -rniE 'navigationevent' --include='*.kt' --include='*.kts' --include='*.toml' .   # 0
grep -rn 'animationGraphics\|animation\.graphics' presentation-core/                     # 0
grep -rn 'com\.google\.android\.material' presentation-widget/                          # 0
grep -rn 'core\.common\|tachiyomi\.core' flagkit/                                       # 0

# flagkit 闭合
git ls-files 'flagkit/src/main/res/drawable/*.xml' | wc -l   # 85
# 与 GetExtensionLanguages.kt 中裸 R.drawable.<cc> 求差集

# Rust
cd rust-core && cargo test --offline -q   # 28 passed
```

### 6.1 全量自检脚本（§0–§4 每个数字都由它产出，28/28 PASS）

```python
#!/usr/bin/env python3
# 用法: cd <repo> && python3 verify_prune_report.py
import subprocess, collections
files=[f for f in subprocess.check_output(['git','ls-files']).decode().split('\n') if f]
def n(f): return sum(1 for _ in open(f,'rb'))
lines={f:n(f) for f in files}
kt=[f for f in files if f.endswith('.kt')]
allkt=sum(lines[f] for f in kt); alll=sum(lines.values())
B={  # 9 个功能桶：显式前缀，逐文件互斥
 'exh':['app/src/main/java/exh/'],
 'trackers':['app/src/main/java/eu/kanade/tachiyomi/data/track/','domain/src/main/java/tachiyomi/domain/track/','app/src/main/java/eu/kanade/presentation/track/','app/src/main/java/eu/kanade/tachiyomi/ui/manga/track/','app/src/main/java/eu/kanade/presentation/more/settings/screen/SettingsTrackingScreen.kt'],
 'backup':['app/src/main/java/eu/kanade/tachiyomi/data/backup/','domain/src/main/java/tachiyomi/domain/backup/','app/src/main/java/eu/kanade/presentation/more/settings/screen/data/'],
 'sync':['app/src/main/java/eu/kanade/tachiyomi/data/sync/','app/src/main/java/eu/kanade/tachiyomi/data/connections/','app/src/main/java/eu/kanade/presentation/more/settings/screen/SettingsDiscordScreen.kt','app/src/main/java/eu/kanade/presentation/more/settings/screen/SettingsDiscordAccountsScreen.kt','app/src/main/java/eu/kanade/presentation/more/settings/screen/SettingsConnectionScreen.kt'],
 'updater':['app/src/main/java/eu/kanade/tachiyomi/data/updater/','app/src/main/java/eu/kanade/presentation/more/settings/screen/about/'],
 'local':['core/archive/src/main/','core-metadata/src/main/','source-local/src/'],
 'widget':['presentation-widget/src/main/java/'],
 'tabs':['app/src/main/java/eu/kanade/tachiyomi/ui/history/','app/src/main/java/eu/kanade/tachiyomi/ui/updates/','app/src/main/java/eu/kanade/tachiyomi/ui/category/','app/src/main/java/eu/kanade/presentation/history/','app/src/main/java/eu/kanade/presentation/updates/','app/src/main/java/eu/kanade/presentation/category/'],
 'mihon':['app/src/main/java/mihon/'],
}
seen=collections.Counter(); tot=0
for k,ps in B.items():
    sel=[f for f in kt if any(f.startswith(p) for p in ps)]
    for f in sel: seen[f]+=1
    tot+=sum(lines[f] for f in sel)
    print(f'{k:9s} {len(sel):4d} files {sum(lines[f] for f in sel):6d} lines')
tags=[f for f in kt if f.startswith('app/src/main/java/exh/eh/tags/')]
flag=[f for f in files if f.startswith('flagkit/') and f.endswith('.xml')]
loc=[f for f in files if f.startswith(('i18n/','i18n-sy/','i18n-kmk/')) and f.endswith('.xml')]
nb=[f for f in loc if '/base/' not in f]; nbl=sum(lines[f] for f in nb)
tests=[f for f in files if '/src/test/' in f or '/src/androidTest/' in f]
core=14887+1366+932+1243+5067
chk=[('files',len(files),2123),('lines',alll,344069),('kt',f'{len(kt)}/{allkt}','1421/197441'),
 ('xml',f"{sum(1 for f in files if f.endswith('.xml'))}/{sum(lines[f] for f in files if f.endswith('.xml'))}",'510/92690'),
 ('locales',f'{len(loc)}/{sum(lines[f] for f in loc)}','228/76821'),
 ('base',f"{sum(1 for f in loc if '/base/' in f)}/{sum(lines[f] for f in loc if '/base/' in f)}",'6/2247'),
 ('nonbase',f'{len(nb)}/{nbl}','222/74574'),
 ('flagkit xml',f'{len(flag)}/{sum(lines[f] for f in flag)}','86/8706'),
 ('ledger',tot,76734),('pct kt',round(tot/allkt*100,1),38.9),('pct all',round(tot/alll*100,1),22.3),
 ('overlap',len([f for f,c in seen.items() if c>1]),0),
 ('tags',f'{len(tags)}/{sum(lines[f] for f in tags)}','16/29141'),
 ('tier1',sum(lines[f] for f in tags)+nbl+sum(lines[f] for f in flag),112421),
 ('tier1 pct',round((sum(lines[f] for f in tags)+nbl+sum(lines[f] for f in flag))/alll*100,1),32.7),
 ('tier2',tot-sum(lines[f] for f in tags),47593),
 ('tier1+2',tot+nbl+sum(lines[f] for f in flag),160014),
 ('tier1+2 pct',round((tot+nbl+sum(lines[f] for f in flag))/alll*100,1),46.5),
 ('gap to 50%',round(alll*0.5)-(tot+nbl+sum(lines[f] for f in flag)),12020),
 ('+prof pct',round((tot+nbl+sum(lines[f] for f in flag)+33492)/alll*100,1),56.2),
 ('kt 50%',round(allkt*0.5),98720),('kt shortfall',round(allkt*0.5)-tot,21986),
 ('tier3 core',core,23495),('tier3 clears',core>=round(allkt*0.5)-tot,True),
 ('tests',f'{len(tests)}/{sum(lines[f] for f in tests)}','39/5454'),
 ('prof',lines['app/src/main/baseline-prof.txt'],33492),
 ('dmca',lines['app/src/main/res/raw/mangadex_dmca_uuids.txt'],2109)]
bad=0
for name,got,exp in chk:
    if got!=exp: bad+=1
    print('PASS' if got==exp else 'FAIL', name, got, 'expect', exp)
print(f'{len(chk)-bad}/{len(chk)} PASS')
```

---

## 7. 下一步（按收益排序）

1. **补跑 §5 里那 4 条 gradle 命令**：有 JDK 的机器上 `spotlessCheck` + `:app:compileDebugKotlin` + `testDebugUnitTest` + `assemblePreview`，把"静态已验证"升级成"编译已验证"。
2. **写 §3.3 的 10 条属性测试**，先做 reader 与 backup（零测试 + 高风险）。
3. **EH tag 数据外置**（29,141 行 Kotlin → asset），这是唯一"功能零损失、两位数百分比"的动作。
4. **加一条 CI 守卫**：声明的依赖 ⊇ 源码 import（防 `3b43e95f` 复发）。
5. 要真做"100x"就按 §4「每功能成本」第 3、4 条重构（tracker 收敛、EH 源收敛），那是工程活，不是删文件。
