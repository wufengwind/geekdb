# GeekDB v1 规格矩阵（R01–R16：真实入口 / 证据 / 缺口 / 验收状态）

- 编写基线：任务分支 `task/f7069fc5ddd9`，HEAD `71c83b8`（恢复子任务 2，只新增本文件）。
  恢复子任务 7（HEAD `d482681`）统一了本文与 README/quickstart/api-examples/
  format-and-migration/isolation-and-limits/backup-recovery/perf-baseline 的链接与状态口径：
  子任务 3–6 已修订各文档并补建 `backup-recovery.md`，旧「WIP/断链」描述据此更新。
  `src/`、`tests/`、`spec/`、`Cargo.toml` 与 `a502bad` 逐字节一致
  （`git diff a502bad HEAD -- src/ tests/ spec/ Cargo.toml Cargo.lock` 为空）。
- 冻结依据（本文件不改动、不删减、不改号、不降阈值）：
  - [spec/PRODUCT_REQUIREMENTS_V1.md](../../spec/PRODUCT_REQUIREMENTS_V1.md)：R01–R16 产品要求与验收情景（下文逐字引用）。
  - [spec/v1/acceptance-map.md](../../spec/v1/acceptance-map.md)：唯一验收名单——冻结测试入口、定向命令、判定阈值；**状态列全部「未验证」**。
  - [spec/v1/independent-acceptance.md](../../spec/v1/independent-acceptance.md)：独立验收设计（种子登记、数据规模、测量口径）。
- **状态口径（先读）**：本文件是证据与缺口登记，**不是验收标记**。
  「已有证据」只表示列出的命令在标注的基线上真实跑过并有退出码记录；
  **开发自测 ≠ 独立 QA ≠ 验收通过**。R01–R16 的验收标记只能由集成控制器/编排器
  依据冻结名单、真实命令、退出码与提交 SHA 更新（`DEVELOPMENT_PLAN.md` 交付规则 8、
  M4 门禁）。因此下文 16 项的验收状态一律为 **「未验证」（与冻结表一致）**，
  本文不自行认定任何等价入口或任何「通过」。
- 证据来源（均为已提交记录，本文未新增测试运行）：
  - **E1** [README.md](../../README.md) 第 2、6 节：恢复子任务 1 在 `a502bad` 上的逐条实跑
    （与本矩阵基线代码一致）；环境 Linux x86_64（kernel 6.14.0-37-generic）、
    rustc/cargo 1.100.1、28 逻辑 CPU；`[profile.dev]`/`[profile.test]` `opt-level = 2`
    （`793d292` 引入，保留 debug-assertions/overflow-checks），release 为 cargo 默认。
  - **E2** [perf-baseline.md](perf-baseline.md)：R15 release 实测与 R01/R02/R03 硬门槛。
    第 1–6 节为子任务 6 在 HEAD `9b383a7` 按冻结字面命令的本轮重测；
    历史值（`cbde6d8`、`f295040`、`1dc529f`）逐条标注于第 7 节。
  - **E3** [final-validation.md](../final-validation.md) 第 10–13 节：两条冻结存储/恢复命令
    在 `task/e347b53e61a2`、`task/7066222ec095`、`task/dd5db7555fb5` 上的多轮重跑与
    900 s 超时根因定位。
  - **E4** [quickstart.md](quickstart.md) 第 7 节（子任务 3 修订）与
    [backup-recovery.md](backup-recovery.md)（子任务 5 补建并实测）的备份/恢复实跑转录；
    子任务 7 复核可复现（E7）。
  - **E5** [progress.md](../progress.md) 第 1.6/1.7 节：隔离证据边界与 R01 入口偏差登记
    （第一部分头部基线 `56dc809` 为历史记录，QA 套件合入前的缺口描述以 E1 为准）。
  - **E6** 测试源码本身（阈值、种子、步数常量可在 `tests/` 内定位，下文给出文件:行号）。
  - **E7** [progress.md](../progress.md) 第 1.11 节：恢复子任务 7 在 HEAD `d482681` 的最终
    文档验收——派单三条命令、CLI/格式/备份关键命令逐条复现、QA 目标实跑与退出码、
    冻结完整性核对（代码与 `a502bad` 一致）。

## 0. 总表（16 项，无遗漏、无改号）

「冻结入口」列指 `spec/v1/acceptance-map.md` 点名的目标是否存在于当前仓库；
「实际 QA 入口」列是真实存在的测试文件（命名偏差见第 18 节，待控制器裁决）。

| 编号 | 产品要求（原阈值要点） | 冻结定向命令 | 冻结入口 | 实际 QA 入口（真实存在） | 验收状态 |
|---|---|---|---|---|---|
| R01 | ≥256 MiB 用户载荷；8 MiB 池；独立进程峰值 RSS ≤128 MiB；分页扫描校验全部行 | `cargo test --release --test v1_storage_acceptance` | 部分（`src/bin/v1_load.rs` 不存在） | `tests/v1_storage_acceptance.rs`、`tests/v1_resource_acceptance.rs`、`tests/v1_perf.rs`（复断言） | 未验证 |
| R02 | ≥10 万行；主键查找页读 < 全表扫描 5%；分裂/删除重用/范围/重启一致 | `cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance` | 存在 | `tests/v1_btree.rs`、`tests/v1_storage_acceptance.rs`、`tests/v1_resource_acceptance.rs`、`tests/v1_perf.rs`（复断言） | 未验证 |
| R03 | 100 MiB 基线更新一行新增 WAL <1 MiB；反复检查点回收旧段、重启不丢已提交数据；禁止全 Catalog 序列化 | `cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance` | 存在 | `tests/v1_wal.rs`、`tests/v1_checkpoint.rs`、`tests/v1_storage_acceptance.rs`、`tests/v1_resource_acceptance.rs`、`tests/v1_perf.rs`（复断言） | 未验证 |
| R04 | 6 个中断边界 × 每边界 ≥20 固定种子；已确认提交持久、未提交不可见；损坏明确失败；进程中断 ≠ 真实掉电 | `cargo test --test v1_recovery --features failpoints` | 存在 | `tests/v1_recovery.rs`（也被 `v1_storage_acceptance` 以 `#[path]` 引入） | 未验证 |
| R05 | 单进程 ≥8 会话真实多线程；serializable（串行写者）；无脏读/丢失更新；活动读者不因另一会话 BEGIN 被整体拒绝 | `cargo test --test v1_isolation --test v1_concurrency` | **不存在（exit 101）** | `tests/v1_concurrency_acceptance.rs`（`r05_*` 5 例） | 未验证 |
| R06 | 锁等待有界错误、不死锁；Drop/关闭回滚；第二进程 open 拒绝；错误不破坏后续事务 | `cargo test --test v1_session --test v1_concurrency` | **不存在（exit 101）** | `tests/v1_concurrency_acceptance.rs`（`r06_*` 8 例）、`tests/v1_storage_acceptance.rs`（`r06_*`） | 未验证 |
| R07 | 四类型/单列 PK/UNIQUE/NOT NULL/CHECK/FK；CREATE/DROP TABLE、CREATE/DROP INDEX；多行语句违反约束原子回滚 | `cargo test --test v1_catalog --test v1_constraints` | 存在（实现岗交付） | `tests/v1_catalog.rs`、`tests/v1_constraints.rs`；独立预期在 `tests/v1_sql_acceptance.rs`（`r07_*`） | 未验证 |
| R08 | INNER/LEFT JOIN、别名、ON/WHERE、重复列消歧、NULL 外连接语义；≥3 表联结独立预期 | `cargo test --test v1_join` | **不存在（exit 101）** | `tests/v1_sql_acceptance.rs`（`r08_*`） | 未验证 |
| R09 | 五聚合/GROUP BY/HAVING/DISTINCT/多列 ORDER BY ASC DESC/LIMIT OFFSET；空集、NULL、溢出、返回类型明确 | `cargo test --test v1_aggregate` | **不存在（exit 101）** | `tests/v1_sql_acceptance.rs`（`r09_*`） | 未验证 |
| R10 | 标量/IN/EXISTS 非相关子查询、三值布尔、整数算术与错误、参数化表达式；相关子查询明确拒绝 | `cargo test --test v1_subquery --test v1_binder` | 存在（实现岗交付） | `tests/v1_subquery.rs`、`tests/v1_binder.rs`；独立预期在 `tests/v1_sql_acceptance.rs`（`r10_*`） | 未验证 |
| R11 | EXPLAIN 展示扫描/索引扫描/过滤/连接/排序/聚合；谓词/投影下推、索引选择；ExecStats 页数/行数并证明减少扫描 | `cargo test --test v1_explain` | **不存在（exit 101）** | `tests/v1_sql_acceptance.rs`（`r11_*`） | 未验证 |
| R12 | 公开 Rust API 多会话/prepare/bind/execute/query/流式/错误分类；样例真实完成订单库存事务、索引查询、跨重启恢复；不得调用私有函数 | `cargo test --test v1_api && cargo run --example orders_inventory` | `v1_api` **不存在（exit 101）**；样例存在 | `examples/orders_inventory.rs`、`tests/v1_application.rs`（13 例，只走公开 API）、`tests/v1_sql_acceptance.rs`（`r12_*`） | 未验证 |
| R13 | ≥1000 条固定种子受支持 SQL 与 Python sqlite3 差分；规避清单保留；失败保存最小可复现种子 | `cargo test --test v1_diff_sql`(需 python3) | **不存在（exit 101）** | `tests/v1_sql_acceptance.rs`（`r13_*`，1284 条，D1–D10） | 未验证 |
| R14 | ≥10000 步状态机对照模型；并发历史检验承诺的隔离语义；固定种子可重放 | `cargo test --test v1_state_machine --test v1_isolation_history` | **不存在（exit 101）** | `tests/v1_concurrency_acceptance.rs`（`r14_*` 2 例） | 未验证 |
| R15 | release；固定 10 万行；五类负载各 ≥3 轮；记录机器/提交/数据量/p50/p95/吞吐/RSS/DB/WAL 大小；R01/R02/R03 硬门槛复断言 | `cargo test --release --test v1_perf -- --ignored --nocapture` | 存在（`#[ignore]`，显式运行） | `tests/v1_perf.rs`、`tests/v1_resource_acceptance.rs`、`tests/common/mod.rs` | 未验证 |
| R16 | 空目录构建、样例与数据重开实际执行；迁移/隔离/崩溃边界/格式版本/备份恢复明确；v0.1 显式拒绝或迁移；无未实现生产路径 | `cargo test --test v1_release --test v1_cli` | **不存在（exit 101）** | 无冻结 QA 入口；CLI 实现 `src/cli/`，冒烟记录 E1 第 1 节、备份恢复实测 E4（backup-recovery.md）、子任务 7 复核 E7 | 未验证 |

## 1. R01 有界内存页式存储和缓冲池

**产品要求（冻结原文）**：插入不少于 256 MiB 的实际用户载荷，8 MiB 缓冲池配置，独立进程峰值 RSS 不超过 128 MiB；分页扫描校验全部行；不允许把完整数据集常驻内存。测试数据生成和测试驱动不计入被测进程 RSS。

**冻结入口/命令**：`tests/v1_storage_acceptance.rs` + `src/bin/v1_load.rs`；`cargo test --release --test v1_storage_acceptance`。

**冻结阈值（acceptance-map 原文）**：父进程预生成 ≥256 MiB 用户载荷 SQL;子进程 8 MiB 池分批插入;父进程轮询 /proc/<pid>/status VmHWM ≤128 MiB;随后分页扫描逐行校验全部行;子进程不得整库常驻内存

**真实测试入口**：
- `tests/v1_storage_acceptance.rs`：`r01_larger_than_memory_bounded_buffer_pool`（:1402）+ 子进程入口 `acc_bulk_child`（:1397，主体 `acc_bulk_child_body` :1271）；父进程 `spawn_child`（:990，`current_exe()` 自重执行）、`read_vm_hwm_kib`（:1004）。
- `tests/v1_resource_acceptance.rs`：`r01_bounded_memory_256mib_peak_rss_under_128mib` + `r01_resource_child`（驱动在 `tests/common/mod.rs`）。
- `tests/v1_perf.rs`：`r15_reassert_r01` + `r15_r01_child`（release 同轮复断言，不引用历史结果）。

**已有证据**（记录，非验收标记）：
- E1 第 6.2 节：`cargo test --release --test v1_storage_acceptance` → **exit 0，10 passed / 0 failed / 0 ignored**（344.39 s，`a502bad`）。
- E1 第 2 节 R01 行：`v1_perf` 复断言 `EVIDENCE R01`：载荷 270,000,000 B、8 MiB 池、子进程峰值 RSS **29,996 KiB** < 131,072 KiB。
- E2 第 5 节（`cbde6d8` release）：180000 行 × 1500 B = 270,000,000 B（257.49 MiB）；加载子进程峰值 RSS 45520 KiB（资源验收）/ 30024 KiB（R15 复断言），恢复扫描峰值 65940 KiB；`data.gdb` 741,937,152 B ≫ 池容量。
- E3 第 10.4/11.4 节：R01 `VmHWM` 独立样本 45056 / 45816 / 45796 KiB 与 45772 / 44476 / 45788 KiB（均 < 131072 KiB，采样 2873–3050 次），全部取自测试自打印 `EVIDENCE R01` 行。

**缺口**：
1. 冻结名单要求的负载驱动 **`src/bin/v1_load.rs` 不存在**（仓库无 `src/bin/`，`Cargo.toml` 无 `[[bin]]`）；实际子进程载体是测试二进制自重执行（`acc_bulk_child` / `r01_resource_child` / `r15_r01_child`）。偏差登记：[v1-storage.md](../v1-storage.md) 第 11 节、E5 第 1.7 节；子进程额外含 libtest 开销，RSS 口径更严而非放宽，但**是否认可等价入口由控制器裁决**。
2. 验收标记未做（冻结表「未验证」）。

**验收状态**：**未验证**（有 release 实测证据；标记待控制器/编排器）。

## 2. R02 持久化 B+Tree 主键与二级索引

**产品要求（冻结原文）**：建索引、唯一索引、插入分裂、删除/重用、范围扫描、重启后索引一致；至少 10 万行主键查找的页读取次数少于全表扫描的 5%，以执行统计验证。

**冻结入口/命令**：`tests/v1_btree.rs`、`tests/v1_storage_acceptance.rs`；`cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance`。

**冻结阈值（acceptance-map 原文）**：建索引/唯一索引/分裂/删除重用/范围/重启一致;10 万行主键查找 ExecStats.pages_read < 全表扫描 pages_read 的 5%(同一口径,sql.md 第 7 节)

**真实测试入口**：
- `tests/v1_btree.rs`（13 例，组件级：分裂/换根/删除/页重用/范围/游标）。
- `tests/v1_storage_acceptance.rs`：`r02_persistent_btree_indexes_and_reuse`（:2053，10 万行、独立页格式解析、freelist 重用、重启一致）、`r02_sql_quote_single_quotes_roundtrip_and_restart`（:2743，`5920e6d` 新增）。
- `tests/v1_resource_acceptance.rs`：`r02_primary_key_pages_below_five_percent_of_full_scan`；`tests/v1_perf.rs`：`r15_reassert_r02`。
- 开发侧佐证：`tests/v1_planner.rs`（`secondary_index_is_the_executed_path_and_reduces_real_io_and_rows`）、`tests/v1_catalog.rs`（二级索引增删改跟踪）。

**已有证据**：
- E1 第 6.2 节：`cargo test --test v1_btree` → exit 0，13 passed；release 存储验收 10 passed（同 R01）。
- E2 第 5 节（`cbde6d8` release）：1000 次点查 min 3 / max 4 / avg 3.05 页；全表扫描 5074 页；`4 × 20 = 80 < 5074`，比值 **0.079% < 5%**；索引、唯一值、重启后点查同用例复核。
- E2 第 4 节：R15 每轮全表扫描 6668 页、1000 次点查最坏 4 页，同口径复核。

**缺口**：无冻结入口缺口（两个目标均存在）；已知长期风险：B+Tree 无合并/再平衡（E1 第 5 节，大量删除后低占用页不回收，与 `spec/v1/btree.md` 一致），不影响当前阈值断言。验收标记未做。

**验收状态**：**未验证**（有 release 实测证据；标记待控制器/编排器）。

## 3. R03 增量 WAL、检查点与安全回收

**产品要求（冻结原文）**：固定 100 MiB 数据基线更新一行，新写 WAL 小于 1 MiB；反复检查点后回收旧段并正确重启，检查点不能丢失已提交数据。不得每次提交序列化整个 Catalog。

**冻结入口/命令**：`tests/v1_wal.rs`、`tests/v1_checkpoint.rs`、`tests/v1_storage_acceptance.rs`；`cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance`。

**冻结阈值（acceptance-map 原文）**：100 MiB 基线+检查点后更新一行,新增 WAL 字节 <1 MiB;反复检查点回收旧段、重启数据完整;提交记录只含脏页(禁止全 Catalog 序列化,代码评审+字节断言)

**真实测试入口**：
- `tests/v1_wal.rs`（69 例；failpoints 72）、`tests/v1_checkpoint.rs`（9 例；failpoints 14）。
- `tests/v1_storage_acceptance.rs`：`r03_incremental_wal_checkpoint_and_reclaim`（:2889）、`r03_auto_checkpoint_keeps_wal_bounded`（:3259）；测试侧独立 WAL 解码器断言 Commit 记录只含脏页。
- `tests/v1_resource_acceptance.rs`：`r03_one_row_update_wal_under_1mib_on_100mib_baseline`；`tests/v1_perf.rs`：`r15_reassert_r03`。

**已有证据**：
- E1 第 6.2 节：`v1_wal` 69（failpoints 72）、`v1_checkpoint` 9（failpoints 14）均 exit 0；release 存储验收 10 passed。
- E2 第 5 节（`cbde6d8` release）：70000 行 × 1500 B = 105,000,000 B（100.14 MiB）+ 65 张表；检查点后单行更新 WAL 增量 **4140 B（0.0039 MiB）< 1,048,576 B**；更新后再次检查点并重启，行数与更新值复核。
- E5 第 1.7 节（历史探针，开发侧体量观测）：段回收在门面级已接线（`src/v1/checkpoint.rs:339-342` → `src/v1/wal_v1.rs:617-641`），41 段检查点后只剩当前段、重开 80 行完整；该探针**不能**替代阈值实测，阈值实测以上面 release 记录为准。

**缺口**：无冻结入口缺口；验收标记未做。

**验收状态**：**未验证**（有 release 实测证据；标记待控制器/编排器）。

## 4. R04 崩溃和损坏恢复

**产品要求（冻结原文）**：独立进程在 WAL 写入中、同步后、脏页刷盘、检查点发布与旧日志删除边界中断；每个边界至少 20 个固定种子。已确认提交持久，未提交不可见；完整数据页/日志损坏明确失败。不得把进程中断等同真实掉电验证。

**冻结入口/命令**：`tests/v1_recovery.rs`；`cargo test --test v1_recovery --features failpoints`。

**冻结阈值（acceptance-map 原文）**：6 个边界(v1_wal_mid_write/v1_wal_after_sync/v1_pager_mid_flush/v1_checkpoint_after_flush/v1_checkpoint_after_publish/v1_checkpoint_before_delete)× 每边界 ≥20 固定种子,独立子进程 abort;重启后已确认提交全可见、未提交不可见、可续写再恢复;完整页/记录比特翻转 → PageCorrupted/WalCorrupted 明确失败;文档注明非真实掉电

**真实测试入口**：`tests/v1_recovery.rs`：`r04_crash_boundary_recovery_matrix`（:645，`#[cfg(feature = "failpoints")]`）、`r04_explicit_corruption_failures`（:885）、子进程入口 `acc_r04_child`（:419）。种子组 `0x0400_0000 + i, i ∈ [0,20)`，6 边界 × 20 = 120 次独立子进程 `SIGABRT`（文件头 :28）。同一源码被 `tests/v1_storage_acceptance.rs:3622` 以 `#[path]` 模块引入，release + failpoints 口径跑同一矩阵，无两份实现漂移。

**已有证据**：
- E1 第 6.2 节：`cargo test --test v1_recovery --features failpoints` → **exit 0，3 passed**（40.17 s；不带 feature → 2 passed）。
- E3 第 10.3/11.3/13.3 节：同命令多轮重跑均 exit 0、3 passed / 0 failed / 0 ignored（47.83 / 48.03 / 38.72 / 38.45 / 41.01 s），6 边界 × ≥20 种子全部实跑，无 `#[ignore]`、无跳过。
- E3 第 11.5/12 节：`cargo test --test v1_storage_acceptance --features failpoints`（**非冻结字面入口**，返修项证据）曾于 900 s 超时被杀；根因定位为 debug 构建慢（实测 2641 s、11 passed、exit 0），`793d292` 提升 dev/test opt-level 后 367 s（含编译）< 900 s。该记录不替代冻结命令。

**缺口**：
1. **进程中断 ≠ 真实掉电**：全部证据是 failpoint `abort()`（page cache 存活）；真实掉电需 dm-flakecow/QEMU 电源故障类注入，不在本轮证据内。该声明必须随验收记录保留（`tests/v1_recovery.rs` 文件头、E1 第 0 节第 5 条）。
2. 验收标记未做。

**验收状态**：**未验证**（有 failpoints 实测证据；标记待控制器/编排器）。

## 5. R05 真实并发会话与明确隔离

**产品要求（冻结原文）**：一个进程至少 8 个会话多线程；实现并准确声明 serializable（允许串行写者）或 snapshot isolation（必须说明 write skew）；禁止脏读、丢失更新；活动读者不因另一个会话 BEGIN 就被整体拒绝。

**冻结入口/命令**：`tests/v1_isolation.rs`、`tests/v1_concurrency.rs`；`cargo test --test v1_isolation --test v1_concurrency`。

**冻结阈值（acceptance-map 原文）**：单进程 ≥8 会话真实多线程;声明 serializable 串行写者(transactions.md 第 1 节);断言无脏读、无丢失更新;活动读者在另一会话 BEGIN(等待/超时)期间继续可读

**真实测试入口**：两个冻结目标名**不存在**（E1 第 6.4 节逐条实跑 exit 101）。实际独立 QA：`tests/v1_concurrency_acceptance.rs`（文件头声明预期从冻结规格独立推导、只用公开 API、真实子进程跨进程）：
- `r05_eight_sessions_never_observe_uncommitted_data`（:847）
- `r05_active_readers_are_not_rejected_by_a_waiting_writer`（:969）
- `r05_no_lost_update_with_eight_writer_sessions`（:1080）
- `r05_no_write_skew_between_two_deducting_sessions`（:1136）
- `r05_serializable_history_over_eight_sessions`（:1226）
- 主种子 `0x05050005`（:49，independent-acceptance.md §4 登记）。

开发侧佐证（不能替代独立 QA）：`tests/v1_transactions.rs`（10 例）、`tests/v1_public_api.rs`（33 例，含 `eight_sessions_share_one_database_without_dirty_reads_or_lost_updates`、`active_reader_is_not_rejected_by_another_session_begin`）。

**已有证据**：E1 第 6.2 节：`cargo test --test v1_concurrency_acceptance` → **exit 0，16 passed**（87.86 s；R05 5 例 + R06 8 例 + R14 2 例 + 子进程入口 `acc_conc_child`）。隔离声明口径：**serializable + 串行写者**（E1 第 3 节，与 `spec/v1/transactions.md` 第 1 节一致；全局读写闩 `src/v1/lock.rs`，无 MVCC）。

**缺口**：
1. 冻结入口名 `v1_isolation`/`v1_concurrency` 与实际 QA 文件 `v1_concurrency_acceptance` 不一致；**是否认可等价入口由控制器裁决**，本文不自行认定。
2. 验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据，入口命名偏差待裁决）。

## 6. R06 冲突与资源生命周期

**产品要求（冻结原文）**：冲突/锁等待有有界错误返回，不死锁；事务关闭/会话丢弃回滚；第二进程打开同一库拒绝；错误不能破坏后续事务。

**冻结入口/命令**：`tests/v1_session.rs`、`tests/v1_concurrency.rs`；`cargo test --test v1_session --test v1_concurrency`。

**冻结阈值（acceptance-map 原文）**：锁等待 ≤lock_timeout 报 LockTimeout 不死锁;会话 Drop/事务关闭回滚;第二进程 open → DatabaseBusy;约束/资源错误后同会话后续事务正常

**真实测试入口**：两个冻结目标名**不存在**（exit 101）。实际：
- `tests/v1_concurrency_acceptance.rs` `r06_*` 8 例（:1412–:2207）：有界锁等待（200 ms 超时实测区间）、零超时立即失败、真实第二进程 `DatabaseBusy`、Drop/回滚/弃游标释放闩、15 类错误后同会话可用、1 MiB 池 `ResourceLimit` 整事务回滚不污染、≥1000 op 8 会话无死锁压力；主种子 `0x06060006`。
- `tests/v1_storage_acceptance.rs`：`r06_lock_timeout_session_lifecycle_and_busy`（:3388）+ `acc_r06_child`（:3328），在冻结 release 命令内执行。

**已有证据**：E1 第 6.2 节：`v1_concurrency_acceptance` 16 passed / exit 0（含 R06 8 例）；release 存储验收 10 passed（含 `r06_*`）。`e013a8a` 修复了 R06 `ResourceLimit` 契约断言（按 api.md §2 / transactions.md §3 断言整事务回滚）与写者优先可证伪性。

**缺口**：
1. 冻结入口名 `v1_session`/`v1_concurrency` 缺失，命名偏差待控制器裁决（同 R05）。
2. **`DatabaseFaulted` 故障态仍无门面级 Io 注入用例**（E1 第 2 节 R06 行：grep 仅命中分类辅助函数 `tests/v1_concurrency_acceptance.rs:187`；E5 第 1.6 节同一口径；实现点 `src/v1/session.rs:114/136/375`）。
3. 验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；故障态注入分支与命名偏差待补/待裁决）。

## 7. R07 表结构和约束

**产品要求（冻结原文）**：BIGINT/BOOLEAN/TEXT/NULL，单列主键，UNIQUE、NOT NULL、CHECK、外键；CREATE/DROP TABLE、CREATE/DROP INDEX；违反约束时多行语句原子回滚。

**冻结入口/命令**：`tests/v1_catalog.rs`、`tests/v1_constraints.rs`；`cargo test --test v1_catalog --test v1_constraints`。

**冻结阈值（acceptance-map 原文）**：四类型/单列 PK/UNIQUE/NOT NULL/CHECK/FK;CREATE/DROP TABLE、CREATE/DROP INDEX;多行语句违反约束整条原子回滚(前后状态逐行相等)

**真实测试入口**：
- 冻结目标存在：`tests/v1_catalog.rs`（17 例）、`tests/v1_constraints.rs`（10 例）——**实现岗交付**（E5 第 1.1 节：用例出自实现岗，独立 QA 未按 independent-acceptance.md 重做预期，不能单独当作独立验收）。
- 独立 QA 预期：`tests/v1_sql_acceptance.rs`：`r07_schema_constraints_and_atomic_rollback`（:74）。
- 应用级佐证：`tests/v1_application.rs`：`constraint_violations_are_typed_and_leave_data_intact`、`rollback_and_failed_statements_leave_no_partial_order`。

**已有证据**：E1 第 6.2 节：`v1_catalog` 17 passed、`v1_constraints` 10 passed、`v1_sql_acceptance` **7 passed / exit 0**（R07–R13 套件）均真实运行。

**缺口**：冻结目标的用例出自实现岗；独立预期集中在非冻结名 `v1_sql_acceptance`，命名/归属偏差待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有实现岗自测 + 独立 QA 实测证据；标记待控制器/编排器）。

## 8. R08 关系查询

**产品要求（冻结原文）**：多表 INNER/LEFT JOIN、别名、ON/WHERE、重复列名消歧；NULL 和外连接语义；至少三表联结的独立预期。

**冻结入口/命令**：`tests/v1_join.rs`；`cargo test --test v1_join`。

**冻结阈值（acceptance-map 原文）**：INNER/LEFT、别名、ON/WHERE、重复列名消歧、NULL 外连接语义;≥3 个三表联结独立手写预期

**真实测试入口**：冻结目标名**不存在**（exit 101）。实际独立 QA：`tests/v1_sql_acceptance.rs`：`r08_join_semantics_and_three_table_expected_rows`（:192，≥3 表联结手写预期）。开发侧佐证：`tests/v1_executor.rs`：`inner_left_and_three_table_joins_preserve_outer_null_semantics`。

**已有证据**：E1 第 6.2 节：`v1_sql_acceptance` 7 passed / exit 0（含 r08）；`v1_executor` 10 passed / exit 0。

**缺口**：冻结入口名 `v1_join` 缺失，命名偏差待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；入口命名偏差待裁决）。

## 9. R09 分组与结果整理

**产品要求（冻结原文）**：COUNT/SUM/AVG/MIN/MAX、GROUP BY/HAVING、DISTINCT、ORDER BY 多列/ASC/DESC、LIMIT/OFFSET；空集、NULL、溢出及返回类型明确。

**冻结入口/命令**：`tests/v1_aggregate.rs`；`cargo test --test v1_aggregate`。

**冻结阈值（acceptance-map 原文）**：五聚合/GROUP BY/HAVING/DISTINCT/多列 ORDER BY ASC DESC/LIMIT OFFSET;空集、NULL、SUM 溢出、AVG 取整返回类型按 sql.md 第 4.3 节独立预期

**真实测试入口**：冻结目标名**不存在**（exit 101）。实际独立 QA：`tests/v1_sql_acceptance.rs`：`r09_grouping_aggregates_distinct_ordering_and_limits`（:328）。开发侧佐证：`tests/v1_grouping.rs`（8 例，含 1 MiB 池有界工作区用例 `blocking_result_operators_have_a_bounded_recoverable_workspace`）。

**已有证据**：E1 第 6.2 节：`v1_sql_acceptance` 7 passed / exit 0（含 r09）；`v1_grouping` 8 passed / exit 0。

**缺口**：冻结入口名 `v1_aggregate` 缺失，命名偏差待控制器裁决。已知限制（非阈值缺口）：阻塞算子工作区预算 = `buffer_pool_bytes` 且不落盘，超限报 `ResourceLimit`（E1 第 5 节）。验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；入口命名偏差待裁决）。

## 10. R10 子查询与表达式

**产品要求（冻结原文）**：标量非相关子查询、IN/EXISTS 非相关子查询；比较、三值布尔、整数算术及错误；参数化表达式。明确拒绝尚未支持的相关子查询。

**冻结入口/命令**：`tests/v1_subquery.rs`、`tests/v1_binder.rs`；`cargo test --test v1_subquery --test v1_binder`。

**冻结阈值（acceptance-map 原文）**：标量/IN/EXISTS 非相关子查询、三值布尔、整数算术与错误、? 参数表达式;相关子查询 → Unsupported

**真实测试入口**：
- 冻结目标存在：`tests/v1_subquery.rs`（9 例）、`tests/v1_binder.rs`（46 例，含 `correlated_and_values_subqueries_are_rejected_without_changing_data`）——实现岗交付（同 R07 口径）。
- 独立 QA 预期：`tests/v1_sql_acceptance.rs`：`r10_subqueries_expressions_parameters_and_errors`（:510）。

**已有证据**：E1 第 6.2 节：`v1_subquery` 9 passed、`v1_binder` 46 passed、`v1_sql_acceptance` 7 passed（含 r10）均 exit 0。相关子查询与 `VALUES (SELECT …)` → `Unsupported` 由 binder 用例固定（E1 第 5 节）。

**缺口**：冻结目标用例出自实现岗；独立预期在非冻结名 `v1_sql_acceptance`，待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有实现岗自测 + 独立 QA 实测证据；标记待控制器/编排器）。

## 11. R11 可观察优化器

**产品要求（冻结原文）**：EXPLAIN 展示扫描/索引扫描/过滤/连接/排序/聚合；谓词和投影下推、可用索引选择；执行统计给出访问页数和实际行数，并用索引场景证明减少扫描。

**冻结入口/命令**：`tests/v1_explain.rs`；`cargo test --test v1_explain`。

**冻结阈值（acceptance-map 原文）**：EXPLAIN 文本含 Scan/IndexScan/Filter/Join/Sort/Aggregate 与所选索引;谓词/投影下推可观察;索引场景 ExecStats.pages_read 显著小于全扫描(断言比值)

**真实测试入口**：冻结目标名**不存在**（exit 101）。实际独立 QA：`tests/v1_sql_acceptance.rs`：`r11_explain_access_paths_stats_and_pushdown`（:644；比值断言 `indexed.stats.pages_read * 5 < full.stats.pages_read`，:703）。开发侧佐证：`tests/v1_planner.rs`（3 例，含 `join_explain_exposes_safe_pushdown_without_changing_left_join_semantics`、索引路径真实 IO 比值断言）。

**已有证据**：E1 第 6.2 节：`v1_sql_acceptance` 7 passed / exit 0（含 r11）；`v1_planner` 3 passed / exit 0。R02 的 release 页读比值证据（E2 第 5 节）同口径佐证索引减少扫描。

**缺口**：冻结入口名 `v1_explain` 缺失，命名偏差待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；入口命名偏差待裁决）。

## 12. R12 可用嵌入式 API

**产品要求（冻结原文）**：Rust 多会话、prepare/bind/execute/query、流式结果、稳定错误分类；样例真实使用公开 API 完成订单库存事务、索引查询与跨重启恢复；不得依赖调用私有函数。

**冻结入口/命令**：`tests/v1_api.rs`、`examples/orders_inventory.rs`；`cargo test --test v1_api && cargo run --example orders_inventory`。

**冻结阈值（acceptance-map 原文）**：公开 API 多会话/prepare/bind/execute/query 流式/错误分类;样例完成订单库存事务、索引查询、跨重启恢复;测试与样例不得调用私有函数(评审检查)

**真实测试入口**：
- `tests/v1_api.rs` **不存在**（exit 101）。
- `examples/orders_inventory.rs` **存在**（`examples/order_inventory.rs` 为同一代码的 `include!` 别名入口）。
- 独立应用级 QA：`tests/v1_application.rs`（13 例，文件头声明只走 `geekdb::v1` 公开面、无 crate 内部模块/私有 helper）：订单库存场景（`seeded_shop_answers_reporting_queries_exactly`、`checkout_transaction_is_atomic_and_visible_after_commit`、`rollback_and_failed_statements_leave_no_partial_order`、`constraint_violations_are_typed_and_leave_data_intact`、`secondary_indexes_track_writes_and_match_full_scans`、`read_only_transaction_rejects_writes_without_touching_data`、`prepared_statements_reuse_plans_and_validate_parameters`、`concurrent_transfers_conserve_the_total_balance`、`committed_data_survives_restart_and_checkpoint`、`wal_tail_damage_is_recovered_or_refused_never_silently_wrong`、`damaged_page_is_reported_instead_of_returning_wrong_rows`、`memory_limits_are_bounded_and_recoverable`、`batched_bulk_load_is_complete_and_queryable`）。
- `tests/v1_sql_acceptance.rs`：`r12_public_api_prepare_streaming_errors_and_restart`（:729）。
- 开发侧契约套件（非验收入口）：`tests/v1_public_api.rs`（33 例，只 `use geekdb::v1::*` 与 `geekdb::{DbError,Value,DataType}`）。

**已有证据**：E1 第 6.2 节：`cargo run --example orders_inventory` → **exit 0**（真实事务/索引/跨重启恢复）；`cargo test --test v1_application` → **exit 0，13 passed**；`v1_sql_acceptance` 7 passed（含 r12）；`v1_public_api` 33 passed。

**缺口**：
1. 冻结名 `v1_api` 缺失；`v1_application` + 样例是否等价于冻结入口**待控制器裁决**。
2. 「不得调用私有函数」的评审检查需绑定确切提交由评审岗执行（`v1_application`/`v1_public_api` 文件头已声明只用公开 API）。
3. 验收标记未做。

**验收状态**：**未验证**（有样例实跑 + 独立应用级 QA 证据；入口等价性待裁决）。

## 13. R13 独立 SQL 差分

**产品要求（冻结原文）**：至少 1000 条固定种子生成的受支持 SQL，与 Python sqlite3 对比结果/错误类别，显式规避方言差异并保留清单；失败保存最小可复现种子，不允许忽略不一致。

**冻结入口/命令**：`tests/v1_diff_sql.rs`；`cargo test --test v1_diff_sql`(需 python3)。

**冻结阈值（acceptance-map 原文）**：固定主种子生成 ≥1000 条受支持 SQL,与 Python sqlite3 对比结果/错误类别;规避清单 D1–D10(sql.md 第 8 节)随测试保存;失败输出最小可复现种子并判失败,不允许忽略不一致

**真实测试入口**：冻结目标名**不存在**（exit 101）。实际独立 QA：`tests/v1_sql_acceptance.rs`：`r13_fixed_seed_differential_against_python_sqlite3`（:1270）：
- `generate_cases()`（:1025）生成 1280 条查询 + 4 条错误用例 = **1284 条**，断言 `cases.len() >= 1000`（:1274）；主种子 `MASTER_SEED = 0x5EED_1234_ABCD_0001`（:983）。
- 方言规避清单 `DIALECT_MANIFEST` D1–D10（:985–996）随测试保存；Python 侧只用标准库 `sqlite3`（`PYTHON_DIFF`，:1221 起），sqlite 仅作对照 oracle，不进产品构建。
- 失败输出主种子 + 用例序号 + 子种子 + 最小 SQL（:1322）并判失败。

**已有证据**：E1 第 6.2 节：`cargo test --test v1_sql_acceptance` → **exit 0，7 passed**（含 r13；本机 python3 3.12.3，E1 第 2 节 R13 行）。

**缺口**：冻结入口名 `v1_diff_sql` 缺失，命名偏差待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；入口命名偏差待裁决）。

## 14. R14 状态机与并发验证

**产品要求（冻结原文）**：至少 10000 步事务/更新/回滚/重启状态机对照模型；并发历史检验承诺的隔离语义，不仅检查进程不崩溃。固定种子可重放。

**冻结入口/命令**：`tests/v1_state_machine.rs`、`tests/v1_isolation_history.rs`；`cargo test --test v1_state_machine --test v1_isolation_history`。

**冻结阈值（acceptance-map 原文）**：≥10000 步事务/更新/回滚/重启对照内存模型,固定种子可重放;并发历史记录并按承诺隔离语义检验(串行等价/无脏读/无丢失更新),不仅查不崩溃

**真实测试入口**：两个冻结目标名**不存在**（exit 101）。实际独立 QA：`tests/v1_concurrency_acceptance.rs`（文件头 :24 已声明该入口偏差）：
- `r14_long_deterministic_state_machine_with_restarts`（:3252）：`R14_STEPS = 10_000`（:62），对照测试侧内存模型（committed + working + in_transaction），强制 ≥2000 写 / ≥1000 读 / ≥500 回滚 / ≥20 重启（:63），每 100 步快照对照；固定种子重放断言轨迹哈希一致（`e013a8a` 补 `a.trace == b.trace`）；主种子 `0x140E000E`。
- `r14_fixed_seeds_revalidate_three_concurrency_histories`（:3395）：3 个固定种子 8 会话历史按 serializable（串行写者）校验；主种子 `0x140E1001` 起。

**已有证据**：E1 第 6.2 节：`v1_concurrency_acceptance` **16 passed / exit 0**（含 R14 2 例）；`124349b` 提交说明登记了步数/种子/下限与「无 `#[ignore]`、无 skip」。

**缺口**：冻结入口名 `v1_state_machine`/`v1_isolation_history` 缺失，命名偏差待控制器裁决。验收标记未做。

**验收状态**：**未验证**（有独立 QA 实测证据；入口命名偏差待裁决）。

## 15. R15 性能与资源基线

**产品要求（冻结原文）**：release 构建，固定 10 万行工作负载，批量写、随机主键读、范围扫描、JOIN/聚合、并发会话各至少三轮；记录机器、提交、数据量、p50/p95、吞吐、RSS、数据库/WAL 大小。不可用写死结果替代测量。R01/R02/R03 的资源阈值属于硬门槛。

**冻结入口/命令**：`tests/v1_perf.rs`（`#[ignore]`，显式运行）；`cargo test --release --test v1_perf -- --ignored --nocapture`。

**冻结阈值（acceptance-map 原文）**：release;10 万行固定负载;批量写/随机主键读/范围扫描/JOIN 聚合/8 并发会话各 ≥3 轮;记录机器、提交 SHA、数据量、p50/p95、吞吐、RSS、DB/WAL 大小到 docs/v1/perf-baseline.md;实测,不得写死;R01/R02/R03 阈值在 release 下复断言

**真实测试入口**：冻结目标**存在**：`tests/v1_perf.rs`（`r15_performance_baseline` + `r15_reassert_r01/r02/r03`，均 `#[ignore]`，由冻结命令显式运行；子进程入口 `perf_child`/`r15_r01_child`）。补充套件 `tests/v1_resource_acceptance.rs`（6 例，无 ignore；与 `v1_perf` 共享 `tests/common/mod.rs` 驱动）。

**已有证据**：
- E1 第 6.2 节（`a502bad` 复跑冻结字面命令）：`cargo test --release --test v1_perf -- --ignored --nocapture` → **exit 0，4 passed / 0 failed / 0 ignored**（152.99 s）。
- E2 第 1–6 节（子任务 6 本轮重测，HEAD `9b383a7`，代码与 `cbde6d8` 一致）：机器/构建/SHA、10 万行固定负载（种子 `0x0F0F000F`）、五类负载 × 3 轮 p50/p95/吞吐表、`v1_perf` 峰值 RSS **33524 KiB** / `v1_resource_acceptance` **31988 KiB**、DB 27,545,600 B / WAL 15,275,740 B；R01/R02/R03 硬门槛同轮复断言（第 5 节：R01 加载子进程 RSS 29976/30008 KiB、R02 点查 max 4 页对全扫 5074、R03 单行更新 WAL 增量 4140 B）。两条冻结字面命令均 exit 0（`v1_perf` 151.59 s / `v1_resource_acceptance` 151.14 s）。
- E2 第 7 节（历史，逐条标注提交 `cbde6d8`/`f295040`/`1dc529f`）：峰值 RSS 32132/33640 KiB 等历史值仅作对照，不冒充本轮实测。

**缺口**：无冻结入口缺口；**测量记录 ≠ 验收标记**，R15 及 R01/R02/R03 硬门槛的验收标记待控制器/编排器。性能数字是单机固定负载回归基线，不等同生产规模长期验证（E2 第 7 节）。

**验收状态**：**未验证**（有 release 实测记录；标记待控制器/编排器）。

## 16. R16 发布与使用文档

**产品要求（冻结原文）**：从空目录构建、样例和数据重开实际执行；迁移政策、隔离限制、崩溃边界、数据库格式版本、备份恢复流程明确；v0.1 格式必须显式拒绝或提供迁移，不得静默误读。没有未实现的生产路径。

**冻结入口/命令**：`tests/v1_release.rs`、`tests/v1_cli.rs`、`docs/`；`cargo test --test v1_release --test v1_cli`。

**冻结阈值（acceptance-map 原文）**：空目录全新构建;样例与数据重开实际执行;v0.1 目录 → LegacyFormat 拒绝;migrate 工具往返一致;备份恢复流程实测;文档含迁移政策/隔离限制/崩溃边界/格式版本/备份流程;生产路径无 todo!()(评审+grep 检查)

**真实测试入口**：两个冻结目标名**不存在**（E1 第 6.4 节字面复跑 exit 101）。**当前没有覆盖 v1 子命令/migrate 的自动化 QA 用例**（`tests/cli.rs` 仅 v0.1，grep `v1` 0 命中）。已实现的产品路径与真实记录：
- CLI 实现：`src/cli/{legacy,v1,tools}.rs`（`geekdb v1` / `geekdb migrate` / `geekdb checkpoint`）；E1 第 1 节冒烟（release 二进制、临时目录，各条 exit 0）、第 1.3 节迁移往返一致（`migrated 1 table(s), 1 row(s)`，重开读到更新后的值）。
- v0.1 拒绝：`LegacyFormat` 副作用分两级（E1 第 4.3 节：门面级留 0 字节 `geekdb.lock`，组件级一个文件不建）；入库用例 `v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`、`v1_transactions::open_rejects_legacy_without_touching_source`、`v1_public_api::legacy_v01_directory_is_refused_without_modification`。
- 样例与数据重开：`cargo run --example orders_inventory` exit 0（E1）；`v1_application::committed_data_survives_restart_and_checkpoint` 等 13 例（E1）。
- 备份恢复：[backup-recovery.md](backup-recovery.md)（子任务 5 补建并实测，E4）与 [quickstart.md](quickstart.md) 第 7 节实跑转录：检查点后整目录拷贝可重开续写；**只拷 `data.gdb` 会丢最后一次检查点之后的提交**（实测 `(0 rows)`）；子任务 7 复核可复现（E7）。
- 文档：格式/迁移 [format-and-migration.md](format-and-migration.md)（子任务 4）、隔离/限制 [isolation-and-limits.md](isolation-and-limits.md)（子任务 5）、API 示例 [api-examples.md](api-examples.md)（子任务 3）、快速上手 [quickstart.md](quickstart.md)（子任务 3）、备份恢复 [backup-recovery.md](backup-recovery.md)（子任务 5）、性能 [perf-baseline.md](perf-baseline.md)（子任务 6）均已修订并交付；本文件（子任务 2）补齐 `spec-matrix.md`，子任务 7 统一各文档链接/命令/证据/状态口径。
- 生产路径无占位：E1 第 6.1 节 / E7 `grep -rn 'todo!\|unimplemented!\|TODO\|FIXME' src/` → 0 命中（exit 1）。

**缺口**：
1. **无 `v1_cli`/`v1_release` QA 入口**，v1 子命令/migrate/checkpoint 无自动化测试；空目录全新构建的 QA 记录也未入库（E1 第 1.1 节是增量构建冒烟）。
2. **v0.1 引擎反向不拒绝 v1 目录**（E1 第 4.4 节，子任务 7 复测仍在，未修）：legacy 入口可在 v1 目录另建 `geekdb.wal` 各写各的，违反 R16「不得静默误读」；当前唯一安全做法是一个数据目录只属于一个引擎版本。
3. 文档断链已闭合（子任务 2–6）：`spec-matrix.md`、`backup-recovery.md` 已补建，`examples/alias_relations.rs`/`sql_cli_demo.rs` 失效引用已从 api-examples 删除（`examples/` 实际只有 `orders_inventory.rs` 与薄壳别名 `order_inventory.rs`）。**剩余缺口是冻结 QA 入口（第 1 条）与跨版本缺陷（第 2 条），不是文档断链。**
4. 验收标记未做。

**验收状态**：**未验证**（有 CLI/迁移/备份实测转录且子任务 7 复核可复现；冻结 QA 入口缺失、跨版本缺陷未闭合）。

## 17. v0.1 历史回归与 M4 门禁（不得破坏）

- v0.1 是已完成的教学原型 / 历史回归基线，不是本产品（`DEVELOPMENT_PLAN.md`）。
  E1 第 6.3 节实跑：默认 **180 passed**、带 `--features failpoints` **191 passed**，
  逐目标计数与 E3 第 2.1 节一致，无退化。
- M4 产品验收门禁（acceptance-map「分阶段门禁」）：R01–R16 全部定向集合 + `v1_perf` +
  既有 v0.1 全量回归 + `cargo build --release`；控制器核对名单、退出码、SHA 后才标记通过。
  **完整矩阵仅在 M4 运行**（交付规则 5）；本矩阵不声称已运行完整矩阵。
- 重负载提示（E3 第 11.5/12 节）：`cargo test --test v1_storage_acceptance --features failpoints`
  （非冻结入口）在 opt-level 2 下约 367 s；未优化构建曾实测 2641 s，复验超时上限需按实测设置。

## 18. 入口偏差登记（待控制器裁决，本文不自行认定等价）

1. **13 个冻结目标名不存在**（E1 第 6.4 节逐条实跑，均 exit 101 `no test target named …`）：
   `v1_isolation`、`v1_concurrency`、`v1_session`、`v1_join`、`v1_aggregate`、`v1_explain`、
   `v1_query`、`v1_api`、`v1_cli`、`v1_release`、`v1_diff_sql`、`v1_state_machine`、
   `v1_isolation_history`。
2. **实际 QA 文件与冻结名的对应关系**（命名偏差已在相应文件头或本矩阵登记）：
   | 冻结名 | 实际文件 | 覆盖编号 |
   |---|---|---|
   | `v1_isolation` / `v1_concurrency` / `v1_session` | `tests/v1_concurrency_acceptance.rs` | R05 / R06 |
   | `v1_state_machine` / `v1_isolation_history` | `tests/v1_concurrency_acceptance.rs`（`r14_*`） | R14 |
   | `v1_join` / `v1_aggregate` / `v1_explain` / `v1_diff_sql` | `tests/v1_sql_acceptance.rs`（`r08/r09/r11/r13`） | R08 / R09 / R11 / R13 |
   | `v1_api` | `tests/v1_application.rs` + `examples/orders_inventory.rs`（另有 `v1_sql_acceptance::r12`） | R12 |
   | `v1_cli` / `v1_release` | **无自动化 QA 入口**（仅冒烟记录） | R16 |
   | `v1_catalog` / `v1_constraints` / `v1_subquery` / `v1_binder`（存在但实现岗交付） | 独立预期在 `tests/v1_sql_acceptance.rs`（`r07/r10`） | R07 / R10 |
3. **R01 负载子进程载体偏差**：`src/bin/v1_load.rs` 不存在；实际为测试二进制自重执行
   （`acc_bulk_child` / `r01_resource_child` / `r15_r01_child`），RSS 口径更严（含 libtest 开销）。
   登记于 [v1-storage.md](../v1-storage.md) 第 11 节、E5 第 1.7 节。
4. 是否认可等价入口或要求补交冻结名文件，由集成控制器/编排器决定；
   `spec/v1/acceptance-map.md` 与本矩阵均不自行改状态。

## 19. 对照检查记录（本文件交付时实际执行）

```sh
# 16 项编号齐全、无改号：总表与分节各出现一次 R01–R16
grep -oE 'R[0-9]{2}' docs/v1/spec-matrix.md | sort | uniq -c
# 与冻结名单逐项对照（编号集合一致）
grep -oE '^\| R[0-9]{2}' spec/PRODUCT_REQUIREMENTS_V1.md | sort
grep -oE '^\| R[0-9]{2}' spec/v1/acceptance-map.md | sort
# 阈值原文未被改写：逐字引用 PRODUCT_REQUIREMENTS_V1.md 验收情景列
# 提交前 whitespace 检查
git diff --check
```

结果：R01–R16 共 16 个编号在本文件总表（第 0 节）与分节（第 1–16 节）一一对应，
无遗漏、无改号、无标记不适用；产品要求情景与 acceptance-map 阈值逐字保留；
`git diff --check` 无输出（exit 0）。本文件未改动 `spec/`、`src/`、`tests/` 任何文件。
## 20. R17 登记（轮内新增需求，**不在冻结名单内**，2026-12-04）

本文件标题与第 0 节总表仍是 **R01–R16**：R17「不存在的文件可以直接创建，可以弹出类似
sqlite 的交互式 shell」是本轮派单追加的需求，`spec/PRODUCT_REQUIREMENTS_V1.md` 与
`spec/v1/acceptance-map.md` **没有 R17 行**（文档任务未改动冻结件，入册权在协调者）。
本节只做入口/证据/缺口登记，不参与第 0 节的「16 项」计数，也不参与第 19 节的编号集合
对照（若重跑第 19 节的 `grep -oE 'R[0-9]{2}'`，`R17` 会因本节额外出现，16 项映射的
结论不变）。**状态列同样只能是「未验证」**。

| 项 | 登记内容 |
|---|---|
| 需求原文（派单追加） | 不存在的文件可以直接创建；可以弹出类似 sqlite 的交互式 shell |
| 实现入口 | `geekdb v1 <data_dir> [-i\|--shell]`（`src/cli/v1.rs::interactive`；stdin 是 TTY 且无输入源时自动进入）与 `geekdb shell <data_dir> [--config k=v] [--stats]`（`src/cli/shell.rs::run`） |
| 「不存在的文件可直建」的实现 | `Database::open_with_config` 建目录树（含多级父目录）并生成 `data.gdb` + `wal/` + `geekdb.lock`；CLI 不自己 `mkdir` |
| 明确拒绝（均实测 exit 1） | 已存在的普通文件（`geekdb shell` 拒覆盖且不改内容；`geekdb v1 -i` 只报 `I/O error: File exists`）、v0.1 目录（`legacy v0.1 format`）、第二进程持锁（`database busy`） |
| 现有测试入口（**实现岗自测**） | `tests/v1_shell.rs` 15 例（子进程端到端，含缺失目录/点命令/分号词法/退出码/EOF 回滚）、`src/cli/shell.rs` 5 例 + `src/cli/v1.rs` 3 例词法单测（`cargo test --bin geekdb` 8 passed）、`tests/v1_public_api.rs` 含 2 例 `table_names` |
| 独立 QA 入口 | **不存在**——`spec/v1/acceptance-map.md` 无 R17 行，`tests/` 内无「预期从冻结规格独立推导」的 R17 套件 |
| 本轮复跑 | 2026-12-04，HEAD `10f4ff9`，release 二进制 1,986,048 字节；逐条命令与退出码见 [quickstart.md](quickstart.md) 第 15.7 节，库侧 API 探针见 [api-examples.md](api-examples.md) 第 15 节，README 摘要见第 1.2 / 6.5 节（转写在仓库外 `/tmp/opencode/r17-docs-8d0bae643977/verify.log`，不进 Git） |
| 已知未验证项 | 真机终端外观（各 `TERM`、resize、Ctrl-C/SIGINT）只有 `script` 伪终端人工核对；CI 与 `tests/v1_shell.rs` 全部走管道 |
| 待控制器/协调者裁决 | (a) `spec/v1/api.md` §1/§3 的 R17 附录**未落稿**（派单口径「仅按已确认结果落文字」，而核对无批准记录，见 [progress.md](../progress.md) 第 1.15.1 节）——是否批准草案并并入正文；(b) 两个 shell 循环是否去重（`geekdb shell` 作唯一实现、`geekdb v1 -i` 委派），该改动会改变已文档化的退出码/提示符差异；(c) R17 是否入册 `PRODUCT_REQUIREMENTS_V1.md` / `acceptance-map.md` 并补独立 QA 入口 |
| 验收状态 | **未验证**（与本文其余条目同口径；文档任务不改 `src/`、`tests/`，不标记验收） |
