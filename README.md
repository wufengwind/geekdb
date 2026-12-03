# GeekDB

Rust 单机嵌入式关系型数据库，由多 Agent 团队协作开发。`Cargo.toml` 仍为
`version = "0.1.0"`，MIT 许可证见 `LICENSE`。

> **当前状态：v1 产品轮进行中，基线 main `56dc809`（= `5e15d74` + `d7363bf` 新增的
> `tests/v1_public_api.rs` 公开 API 契约套件，本任务分支已并入该 main）。产品未完成，
> 且 R01–R16 没有任何一项通过独立验收。**
>
> - v1 内核（页式存储 + 缓冲池 + 持久化 B+Tree + 增量 WAL/检查点 + 多会话事务 +
>   完整关系查询 + `geekdb::v1::Database` 门面）**代码已合入并带开发自测/组件级 QA**，
>   `src/` 内已无 `todo!()` / `unimplemented!()` / TODO / FIXME（本轮实测 grep 退出码 1）。
> - 但 `spec/v1/acceptance-map.md` 里 R01–R16 的**独立 QA 入口绝大多数不存在**：
>   本轮实跑 `cargo test --test v1_recovery / v1_storage_acceptance / v1_isolation /
>   v1_concurrency / v1_session / v1_join / v1_aggregate / v1_explain / v1_query /
>   v1_api / v1_cli / v1_release / v1_perf / v1_diff_sql / v1_state_machine /
>   v1_isolation_history` **全部 exit 101**（no test target named …，本轮在合并后的树上
>   逐条复跑，仍然全部 exit 101）。
>   按产品规格「不接受纯文档声明通过」，这些编号一律记**未验证**；本 README 不改动
>   `spec/v1/acceptance-map.md` 的状态列（只有控制器可用真实 QA 命令更新）。
>   main `d7363bf` 合入的 `tests/v1_public_api.rs`（33 例，只走 `geekdb::v1::*`）是
>   **开发侧公开 API 契约套件**：目标名不在上面那份验收矩阵名单内，也没有按
>   `spec/v1/independent-acceptance.md` 由 QA 岗重做预期，因此它补强了证据，但不把任何
>   编号改成「通过」。
> - 本文所有数字都取自基线 `56dc809` 的**已提交树**（改动前 `git status --short` 为空，
>   工作树与 HEAD 一致；本轮只改文档）。
> - **现在唯一实际可用的产品入口仍是 v0.1 CLI**（legacy 引擎：全内存、无 JOIN/索引/并发）。
>   v1 引擎只能作为 Rust 库使用（`geekdb::v1::*`）：`geekdb v1` / `geekdb migrate` /
>   `geekdb checkpoint` 子命令、`src/bin/v1_load.rs` 负载驱动与
>   `examples/orders_inventory.rs` **均未交付**（C2/C3 未开始）。
> - 完整进度与逐条实测记录见 [docs/progress.md](docs/progress.md) 第一部分；
>   v1 存储层导读见 [docs/v1-storage.md](docs/v1-storage.md)（其第 0.1–10 节是 M1 基线
>   `53760ed` 的原始记录，顶部第 0 节为时效说明）。

## 0. 先读这七条口径

1. **不是包装第三方数据库。** 内核全部自研于 `src/v1/`，依赖仅
   `serde`/`serde_json`/`crc32fast` 与 `std`（进程锁是直接 FFI 的 `flock`，未新增 crate）。
   v0.1 引擎（`src/engine.rs`、`src/wal.rs`）与新内核共存但完全独立，仅作历史回归。
2. **v0.1 的范围限制自本轮起不再约束产品**（`DEVELOPMENT_PLAN.md`），但 v0.1 的代码、
   测试与验收记录继续有效、继续运行：本轮基线 `cargo test` 内 v0.1 目标仍为
   **180 passed**、带 `--features failpoints` 仍为 **191 passed**，逐目标计数与
   [docs/final-validation.md](docs/final-validation.md) 第 2.1 节一致，无退化。
3. **已实现 ≠ 已验收。** 本文所有「已实现」都指「代码已合入 + 指定的开发自测/组件级 QA
   命令实际跑过并通过」；所有阈值类要求（R01 RSS、R02 页读取比例、R03 WAL 字节、
   R04 每边界 ≥20 种子、R13 ≥1000 差分、R14 ≥10000 步、R15 release ≥3 轮）本轮
   **一律未实测**。
4. **隔离级别是 serializable + 串行写者**（第 3 节逐字声明），不是 MVCC；实现是一把真实
   的全局读写闩（`src/v1/lock.rs`），由真实多线程用例驱动。
5. **崩溃恢复只有进程中断证据。** 6 个注入边界 × 3 个固定 seed 的独立子进程 `SIGABRT`
   已跑通（`tests/v1_storage_core.rs` 第 7 组，`--features failpoints`），但
   **进程中断不等于真实掉电**，且 R04 要求的「每边界 ≥20 种子」入口不存在。
6. **格式版本已落地并实测到字节**：`data.gdb` 页式文件（4 KiB 页，page 0 meta，
   magic `GDB1`、`format_version = 2`）+ `wal/wal-0000NN.log`（记录 magic `GWAL`、
   `version = 2`）+ `geekdb.lock`（`flock`）。v1 打开只含 v0.1 `geekdb.wal` 的目录报
   `LegacyFormat`，副作用**分两级**（第 4.4 节）：门面级 `geekdb::v1::Database::open`
   不建 `data.gdb`、不建 `wal/`、`geekdb.wal` 字节不变，但**会留下 0 字节 `geekdb.lock`**
   （`open_with_config` 的顺序是 `create_dir_all` → `ProcessLock::acquire` →
   `checkpoint::recover`，`src/v1/mod.rs:95-97`，取锁在格式判定之前）；只有组件级
   `detect_format`（`src/v1/pager.rs:228-242`，由 `Pager::open_or_create_dir`
   `src/v1/pager.rs:299-305` 第 301 行调用）才是**一个文件都不建**。
   **反向不成立**——v0.1 引擎不识别 v1 目录，会在同一目录另建 `geekdb.wal`
   各写各的（已记录为未闭合缺陷）。
7. **内存是有界的**：缓冲池按页数封顶（默认 8 MiB，下限 1 MiB 且须为 4096 倍数），
   未提交脏页 no-steal 钉住；排序/分组/DISTINCT 等阻塞算子共享一条确定性工作区预算，
   其上限**等于配置的 `buffer_pool_bytes`**（默认 8 MiB；`src/v1/executor.rs:355,386`，
   代码里没有固定的 1 MiB 工作区常量）且**不落盘**（超限报 `ResourceLimit`）。
   **上界行为已测，R01 的 256 MiB/128 MiB RSS 阈值未测。**

## 1. v1 内核：已实现且已跑过命令的范围

基线 main `56dc809`，Linux x86_64（kernel 6.14.0-37-generic），rustc/cargo 1.100.1。
下表「实测」列是本轮**逐条独立执行**的
`cargo test --test <目标>` 结果（退出码全为 0），逐条命令与退出码见
[docs/progress.md](docs/progress.md) 第 1.4 节，关键用例名见第 1.5 节。

| 模块 | 文件 | 合入提交 | 测试目标 | 实测 |
|---|---|---|---|---|
| pager（页格式/校验/分配/freelist/meta/进程锁/格式判定） | `src/v1/pager.rs` | `c7c3453`、`a159f1f` | `v1_pager` | 8 passed |
| buffer_pool（定容、pin、clock 淘汰、no-steal） | `src/v1/buffer_pool.rs` | `04c9a38`、`749baa8`、`a955732` | `v1_buffer_pool` / `v1_buffer`（同一套用例的两个目标名，勿重复计数） | 9 passed |
| keycode（保序键编码） | `src/v1/keycode.rs` | `c147166` | `v1_keycode` | 9 passed |
| btree + undo（查找/插入分裂/删除/页重用/范围游标/换根/两级前像） | `src/v1/btree.rs`、`src/v1/undo.rs` | `114d82b`、`2824409`、`f3bb8fa`、`31dad79`、`749baa8`、`c7eee65`、`b43f952`、`9eb11cb` | `v1_btree` | 13 passed |
| wal_v1（记录编码、分段、追加同步、扫描恢复原语、段回收） | `src/v1/wal_v1.rs` | `9c37dc3`、`a51ffc9`、`85a38c5`、`d42aa0c`、`f03c31b`、`123fb06` | `v1_wal` | 69 passed（带 `failpoints` → 72） |
| checkpoint（四阶段 + `recover` 编排 + 注入边界） | `src/v1/checkpoint.rs` | `a159f1f`、`c19164a`、`a955732` | `v1_checkpoint` | 9 passed（带 `failpoints` → 14） |
| M1 组件组合独立 QA（含 6 边界子进程 abort） | `tests/v1_storage_core.rs` | QA `10031d4`、修复 `123fb06` | `v1_storage_core` | 20 passed（带 `failpoints` → 22） |
| catalog_v1（表/列/PK/UNIQUE/FK 元数据、DDL、索引树、约束执行的存储侧） | `src/v1/catalog_v1.rs` | `b43f952`、`7a78943`、`dd4b66b`、`9eb11cb` | `v1_catalog` | 17 passed |
| 约束语义（组件级） | 同上 | `b43f952`、`1d9355e` | `v1_constraints` | 10 passed |
| parser v1（全语法 + `?` 参数占位） | `src/v1/parser.rs` | `d766edb` | `v1_parser` | 55 passed |
| binder（名字/列消歧/类型/分组/子查询/三值校验） | `src/v1/binder.rs` | `b8f049d`、`9eb11cb`、`8be2057` | `v1_binder` | 46 passed |
| lock + session（事务状态机、提交编排、故障态接线） | `src/v1/lock.rs`、`src/v1/session.rs` | `4b44b65`、`9eb11cb` | `v1_transactions` | 10 passed |
| executor（CRUD、JOIN、表达式、流式 `Rows`、约束执行、ExecStats） | `src/v1/executor.rs` | `9eb11cb`、`8be2057`、`f680859`、`7c3fe11` | `v1_executor` | 10 passed |
| 分组与整理（五聚合、GROUP BY/HAVING、DISTINCT、多列 ORDER BY、LIMIT/OFFSET、有界工作区） | 同上 | `8be2057` | `v1_grouping` | 8 passed |
| 子查询与表达式（标量/IN/EXISTS、算术与溢出、参数化） | 同上 | `f680859` | `v1_subquery` | 9 passed |
| planner + EXPLAIN（谓词/投影下推、索引选择、统计比值断言） | `src/v1/planner.rs` | `9eb11cb`、`7c3fe11` | `v1_planner` | 3 passed |
| facade（`Database::{open,open_with_config,session,checkpoint,config}`、`Config`） | `src/v1/mod.rs` | `4b44b65` | 由 `v1_executor`/`v1_grouping`/`v1_subquery`/`v1_planner`/`v1_transactions` 与 `v1_public_api` 从公开 API 驱动 | 见上 |
| 公开 API 契约套件（R12 门面级：文件布局/配置校验/流式/prepare/事务/错误分类矩阵/重开与检查点/第二进程 busy/8 会话并发/legacy 拒绝） | `tests/v1_public_api.rs` | main `d7363bf` | `v1_public_api`（**只 use `geekdb::v1::*` + `geekdb::{DbError,Value,DataType}`**；不是 `spec/v1/acceptance-map.md` 的 `v1_api` 入口） | 33 passed |

**本轮全量结果**：`cargo test` → **527 passed / 0 failed**（exit 0），
`cargo test --features failpoints` → **548 passed / 0 failed**（exit 0）。
其中 v1 目标 cargo 计数 347（18 个目标；`v1_buffer_pool` 与 `v1_buffer` 是同一套，
重复计 9 例 → 唯一用例 **338**；带 feature → 357），v0.1 历史回归 180 例（带 feature 191 例）。
与上一版文档的 494/515 差值 = 合并 main `56dc809` 带入的 `tests/v1_public_api.rs` 33 例。
`cargo check --all-targets --message-format short` 与
`cargo check --all-targets --features failpoints --message-format short` 均为 **0 告警**
（在 `touch src/lib.rs src/main.rs` 强制重编后计数），`cargo build --release` 通过且无告警
（产物 `target/release/geekdb` 907,016 字节）。

**v0.1 历史回归逐目标（本轮实跑，默认 / 带 `failpoints`）**：lib 单测 16 / 22、
`skeleton` 10、`sql_parser` 72、`storage` 11、`wal` 22、`public_api` 11、
`acceptance_sql` 11、`acceptance_recovery` 6 / 11、`cli` 21 —— 与
[docs/final-validation.md](docs/final-validation.md) 第 2.1 节记录的目标名与计数**完全一致**
（合计 180 / 191，无退化）。

## 2. R01–R16 对照：已实现范围 vs 验收状态

状态词只有两种：**未验证**（无独立 QA 命令 + 退出码）与**通过**（当前没有任何一项）。
「已有证据」列是用例名或本轮实跑的目标，**不构成验收**。

| 编号 | 已实现且已跑过的部分 | 已有证据（目标/用例） | 验收状态 | 还缺什么 |
|---|---|---|---|---|
| R01 有界内存页式存储 + 缓冲池 | 4 KiB 页 + 定容池 + clock 淘汰 + no-steal；`ResourceLimit` 有界报错；阻塞查询算子的确定性工作区预算 = 配置的 `buffer_pool_bytes`（默认 8 MiB）且不 spill | `v1_pager`、`v1_buffer_pool`、`v1_storage_core`（驱逐/超限/无脏写）、`v1_grouping::blocking_result_operators_have_a_bounded_recoverable_workspace` | **未验证** | `src/bin/v1_load.rs` + `tests/v1_storage_acceptance.rs`（均不存在）；256 MiB 载荷 / 8 MiB 池 / 独立进程峰值 RSS ≤ 128 MiB 的 release 实测 |
| R02 持久化 B+Tree 主键与二级索引 | 主键树 + 二级/唯一索引、分裂、删除与页重用、范围扫描、重启一致、`CREATE INDEX` 回填 | `v1_btree` 13、`v1_catalog`（索引维护/回填/持久）、`v1_planner`（索引选择真实 IO） | **未验证** | 10 万行主键查找 `ExecStats.pages_read` < 全表扫描 5% 的实测；独立 `v1_storage_acceptance` |
| R03 增量 WAL + 检查点 + 安全回收 | 页级 redo 记录（**只含脏页后像**，无全 Catalog 序列化）、分段、四阶段检查点、段回收可重入 | `v1_wal` 69–72、`v1_checkpoint` 9–14、`v1_storage_core`（多轮检查点/重启锚点） | **未验证** | 100 MiB 数据基线更新一行 → 新增 WAL < 1 MiB 的实测 |
| R04 崩溃与损坏恢复 | 6 个注入点（`v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush/after_publish/before_delete`）× 3 固定 seed 的真实子进程 `SIGABRT`；页/WAL 损坏判定矩阵 | `v1_storage_core` 的 `crash_boundaries` 组（带 `failpoints`）、`v1_pager` 损坏用例、`v1_wal` 残尾/损坏用例 | **未验证** | `tests/v1_recovery.rs`（不存在）：每边界 ≥20 固定种子；且必须保留「非真实掉电」声明 |
| R05 真实并发会话与明确隔离 | 单进程 ≥8 会话真实多线程；serializable + 串行写者 + 全局读写闩；无脏读/丢失更新/write skew（构造性）；只读事务内写语句报 `ReadOnlyTransaction` **已有门面级用例** | `v1_transactions::eight_session_writers_are_serial`、`eight_session_readers_share_the_latch`、`writer_is_exclusive_and_wait_is_bounded`、`writer_waiting_has_priority_over_new_readers`、`v1_executor::dropping_a_stream_releases_the_shared_latch_without_materializing_results`、`v1_transactions::session_allows_one_transaction_at_a_time`、`v1_public_api::read_only_transaction_rejects_writes_but_keeps_the_transaction`、`active_reader_is_not_rejected_by_another_session_begin`、`eight_sessions_share_one_database_without_dirty_reads_or_lost_updates`（main `d7363bf`） | **未验证** | 独立 QA `v1_isolation`/`v1_concurrency`（不存在，本轮 exit 101）；`v1_public_api` 是开发侧契约套件，不按 `spec/v1/independent-acceptance.md` 重做预期 |
| R06 冲突与资源生命周期 | 第二进程 open → `DatabaseBusy`；锁等待有界 → `LockTimeout`；会话 Drop 释放闩并回滚；约束/类型错误后同会话可继续 | `v1_transactions::open_holds_single_process_lock`、`dropping_a_write_session_releases_the_latch`、`v1_grouping::sum_overflow_is_an_error_and_the_session_remains_usable`、`v1_public_api::second_process_open_reports_database_busy`、`lock_timeout_is_bounded_and_leaves_the_transaction_unstarted`、`dropping_rows_or_session_releases_kernel_resources`、`config_validation_is_rejected_before_any_io`（main `d7363bf`） | **未验证** | 独立 QA `v1_session`/`v1_concurrency`（不存在）；故障态 `DatabaseFaulted`（`src/v1/session.rs:114/136/375`）**仍无门面级 Io 注入用例**（`grep -rn DatabaseFaulted tests/v1_*.rs` → 0 命中） |
| R07 表结构与约束 | 四类型 + NULL、单列 PK、UNIQUE、NOT NULL、CHECK、FK(RESTRICT/立即)、`CREATE/DROP TABLE`、`CREATE/DROP INDEX`、多行语句违反约束整条原子回滚 | `v1_catalog` 17、`v1_constraints` 10、`v1_executor::failed_statement_rolls_back_only_that_statement_and_keeps_transaction`、`foreign_keys_and_primary_key_moves_preserve_statement_atomicity`、`v1_public_api::constraint_errors_carry_identifiers_and_roll_back_the_statement`、`multi_row_insert_is_atomic_within_the_statement` | **未验证** | 独立 QA `v1_catalog`/`v1_constraints` 目标名虽与验收表一致，但用例由实现岗交付（`b43f952`/`1d9355e`），`v1_public_api`（`d7363bf`）也是开发侧套件，**独立 QA 未重做预期** |
| R08 关系查询 | INNER/LEFT JOIN、别名、ON/WHERE、重复列名消歧、外连接 NULL、≥3 表联结 | `v1_executor::inner_left_and_three_table_joins_preserve_outer_null_semantics` | **未验证** | 独立 QA `tests/v1_join.rs`（不存在） |
| R09 分组与结果整理 | COUNT/SUM/AVG/MIN/MAX、GROUP BY/HAVING、DISTINCT、多列 ORDER BY ASC/DESC、LIMIT/OFFSET、空集/NULL/SUM 溢出与返回类型 | `v1_grouping` 8 | **未验证** | 独立 QA `tests/v1_aggregate.rs`（不存在） |
| R10 子查询与表达式 | 标量/IN/NOT IN/EXISTS 非相关子查询、三值布尔、整数算术与截断、`?` 参数；相关子查询与 `VALUES` 内子查询报 `Unsupported` | `v1_subquery` 9、`v1_binder` 46（含 `correlated_and_values_subqueries_are_rejected_without_changing_data`） | **未验证** | 目标存在且通过，但用例来自实现岗 `f680859`/`b8f049d`；独立 QA 预期未交付 |
| R11 可观察优化器 | `EXPLAIN` 输出 Scan/IndexScan/Filter/Project/Join/Sort/Aggregate/Distinct/Limit 与所选索引、键区间、投影列；谓词与投影下推；`ExecStats.pages_read` 比值断言 | `v1_planner::secondary_index_is_the_executed_path_and_reduces_real_io_and_rows`（索引路径 pages < 全扫描 20%，`rows_visited` 2048→1） | **未验证** | 独立 QA `tests/v1_explain.rs`（不存在） |
| R12 可用嵌入式 API | `Database::{open,open_with_config,session,checkpoint,config}`、`Session::{execute,execute_script,query,prepare,begin,begin_read,commit,rollback,in_transaction}`、`PreparedStatement::{param_count,columns,bind,execute,query}`、流式 `Rows`（`Iterator`+`columns`+`stats`）、18 个新 `DbError` 变体全部就位（v0.1 基线 `963a09b^` 共 15 个，当前 `src/error.rs` 共 33 个，逐名比对新增 18 个，均由 `963a09b` 引入） | `v1_executor`/`v1_grouping`/`v1_subquery`/`v1_planner`/`v1_transactions` 全部只经公开 `geekdb::v1::*` 驱动；`v1_public_api`（main `d7363bf`）33 例**只 use 公开类型**，充当签名回归门 | **未验证** | 独立 `tests/v1_api.rs` 与 `examples/orders_inventory.rs`（均不存在；`cargo test --test v1_api` 与 `cargo run --example orders_inventory` → exit 101） |
| R13 独立 SQL 差分 | — | 无 | **未验证** | `tests/v1_diff_sql.rs` 不存在；≥1000 固定种子 vs Python sqlite3 未跑过一条 |
| R14 状态机与并发验证 | — | 无 | **未验证** | `tests/v1_state_machine.rs`、`tests/v1_isolation_history.rs` 不存在；≥10000 步未跑 |
| R15 性能与资源基线 | `tests/v1_perf.rs`（release，10 万行五类负载各 ≥3 轮；R01/R02/R03 硬门槛同轮复断言）与 `tests/v1_resource_acceptance.rs` | `cargo test --release --test v1_perf -- --ignored --nocapture --test-threads=1` → 4 passed、exit 0；`cargo test --release --test v1_resource_acceptance -- --test-threads=1 --nocapture` → 6 passed、exit 0（测量提交 `cbde6d8`） | **未验证**（测量已记录，是否标记通过由编排器/控制器决定） | 无剩余实现缺口；见 [docs/v1/perf-baseline.md](docs/v1/perf-baseline.md) |
| R16 发布与使用文档 | v1 门面打开 v0.1 目录 → `LegacyFormat` 已实现并测：门面级 `v1_public_api::legacy_v01_directory_is_refused_without_modification`（main `d7363bf`）与 `v1_transactions::open_rejects_legacy_without_touching_source`，组件级 `v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`；**副作用口径已更正**：门面级不建 `data.gdb`、不建 `wal/`、`geekdb.wal` 字节不变，但**会创建/保留 0 字节 `geekdb.lock`**（第 4.4 节）；`src/` 无生产路径占位；本文与 progress/v1-storage 写明隔离/崩溃/格式限制 | 上述三条用例 + 本轮工作区外探针复现（第 4.4 节） | **未验证** | CLI v1 子命令、`geekdb migrate`、`geekdb checkpoint` 工具（`src/main.rs` 内**无任何 v1 入口**，grep 计数 0）；`v1_cli`/`v1_release` 不存在（exit 101）；空目录全新构建、样例重开、备份恢复实测；**v0.1 侧不拒绝 v1 目录**（第 4.4 节缺陷） |

## 3. 真实隔离语义（对外声明，须与 `spec/v1/transactions.md` 第 1 节一致）

**serializable，串行写者。** 进程内一把全局读写闩（`DbLatch`，`src/v1/lock.rs`）：

- 写事务（`BEGIN` 或自动提交写语句）从开始到 COMMIT/ROLLBACK 持**排他闩**；同一时刻
  至多一个写事务，写事务与任何读事务互斥。
- 读事务（`begin_read()` 或自动提交 SELECT / 流式 `Rows`）持**共享闩**；持闩期间已提交
  状态不可能变化，因此读事务看到 BEGIN 时刻的一致快照。
- 因此**不存在脏读**（未提交修改只在写者钉住的池帧内，读者被闩排除）、**不存在丢失更新**
  （写者串行）、**不存在 write skew**（写者互斥且与读者互斥）。**不实现 MVCC 版本链。**
- **活动读者不因另一个会话 `BEGIN` 被拒绝**：写者 `BEGIN` 等待共享闩释放，超过
  `config.lock_timeout`（默认 5000 ms）报 `DbError::LockTimeout`，读者不受影响；
  有写者等待时新共享请求排在其后（写者优先，避免饿死）。单闩、无锁升级、无嵌套获取
  → 构造上不可能死锁。
- 故障态口径（`spec/v1/transactions.md:86`）：写侧（`begin`/`commit`/自动提交写语句，
  `src/v1/session.rs:114/136/375`）在故障态报 `DatabaseFaulted`，**读侧仍可见最后已提交状态**
  ——`begin_read()`（`src/v1/session.rs:125`）不做故障检查符合该契约。
  只读事务里的写语句报 `ReadOnlyTransaction`（`src/v1/session.rs:378`），
  `CHECKPOINT` 在活动事务内报 `InvalidOperation`（`src/v1/session.rs:353-357`）；
  流式 `Session::query` / `PreparedStatement::query` 只接受 SELECT（
  `src/v1/session.rs:263-267`、`285-288`、`637-641`）。
- 跨进程：**单进程独占**，打开时对 `geekdb.lock` 做 `flock(LOCK_EX|LOCK_NB)`，
  第二进程 open 报 `DbError::DatabaseBusy`；跨进程多写者、网络服务、复制、高可用
  **不支持**（不属于本轮范围，也不得被宣传为已支持）。

**证据边界（必须一起读）**：上述行为有开发侧多线程用例支撑（第 2 节 R05/R06 行），
但 R05/R06/R14 的独立 QA 入口（`v1_isolation`、`v1_concurrency`、`v1_session`、
`v1_isolation_history`）**不存在**（本轮逐条执行，均 exit 101）。只读事务的写拒绝分支
（`DbError::ReadOnlyTransaction`，`src/v1/session.rs:378`）**已有门面级用例**
（main `d7363bf` 的 `v1_public_api::read_only_transaction_rejects_writes_but_keeps_the_transaction`；
本轮 `grep -rn ReadOnlyTransaction tests/v1_*.rs` → 4 命中，均在该文件），
`begin_read()` 本身另有 `tests/v1_transactions.rs:99/109/127/214/286/311` 开发用例
（嵌套 BEGIN 报 `TransactionAlreadyActive`、读者共享闩、写者优先、有界等待）。
`DatabaseFaulted` 故障态**仍无门面级 Io 注入用例**（本轮 `grep -rn DatabaseFaulted tests/v1_*.rs`
→ 0 命中）。闩本身的等待/公平/超时逻辑（`src/v1/lock.rs`，`wc -l` 128 行，`Condvar` +
`waiting_writers` 计数）只有 `writer_is_exclusive_and_wait_is_bounded` 与
`writer_waiting_has_priority_over_new_readers` 两条开发用例。因此隔离级别目前是
「**已实现、已自测、未独立验收**」。

## 4. 存储格式（已落地并实测到字节）

### 4.1 目录布局与版本

```
<data_dir>/
  geekdb.lock      进程独占锁（flock LOCK_EX|LOCK_NB，src/v1/pager.rs:485）；
                   `Database::open` 取锁在格式判定之前（src/v1/mod.rs:95-97），
                   因此即使是 `LegacyFormat` 失败路径也会留下该文件（第 4.4 节）
  data.gdb         页式数据文件：4 KiB 定长页，page 0 = meta；偏移 = page_id * 4096
  wal/
    wal-000001.log WAL 段，6 位十进制序号，从 1 开始，超过 wal_segment_bytes 轮转
```

布局本身由入库用例固定：`v1_public_api::open_creates_the_documented_v1_file_layout`
（断言 `data.gdb` 长度为 4096 整数倍、`geekdb.lock` 存在、首段名为
`wal/wal-000001.log` 且序号为 6 位十进制 ≥ 1，并断言 v1 内核不写 `geekdb.wal`/
`geekdb.dat`）。本轮另用一个工作区外探针（两次自动提交：建表 + 单行 INSERT）实测
`data.gdb` 12,288 字节（3 页）/ `geekdb.lock` 0 字节 / `wal/wal-000001.log` 16,480 字节。

- 页公共头 16 字节：`page_type u8 / flags u8 / reserved u16 / page_lsn u64 / checksum u32`；
  页类型 1=Meta 2=Free 3=BTreeInternal 4=BTreeLeaf 5=Overflow；checksum = crc32fast，
  覆盖除自身外的整页，读页强制校验 → 失败 `PageCorrupted`。
- Meta 页：magic `GDB1`(0x3142_4447)、`format_version = 2`、`page_size = 4096`、
  `catalog_root`、freelist 头/计数、`next_table_id`、`last_checkpoint_lsn`、`total_pages`。
- 行 blob = `serde_json` 编码的 `Vec<Value>`；> `MAX_INLINE_ROW = 2048` 字节走 Overflow 链；
  索引键 = 保序 keycode（`MAX_KEY_LEN = 1024`）。这两项（加上行值的 `u32::MAX` 字节上限，
  `src/v1/btree.rs:414-415`）是存储层**仅有**的尺寸限制；代码与规格里都没有值长度 65535、
  页内 cell 数 256、每表行数 100 万这类硬上限常量（`grep -rn 'MAX_VALUE_LEN\|MAX_PAGE_CELLS\|MAX_ROWS_PER_TABLE' src/ spec/` → 0 命中），
  页内 cell 数由 4 KiB 可用区自然决定。
- WAL 记录（小端）：`record_len u32 / magic "GWAL" u32 / version u16=2 / record_type u8
  (1=Commit,2=Checkpoint) / reserved / txn_id u64 / lsn u64 / payload_len u32 / payload /
  checksum u32`；Commit payload = `page_count u32 + N × (page_id u32 + 4 KiB 整页后像)`，
  **只有本事务脏页**（R03 禁止全 Catalog 序列化）。
- 段回收在**门面级已接线**：检查点第 4 阶段调用 `WalV1::delete_segments_below`
  （`src/v1/checkpoint.rs:339-342` → `src/v1/wal_v1.rs:617-641`），只删“非当前段且段内
  记录 `lsn ≤ checkpoint_lsn`”，并保留含边界 Checkpoint 记录的段。本轮探针
  （`wal_segment_bytes = 4096`）实测：40 次插入后 41 个段，`db.checkpoint()` 后只剩新
  当前段；再来 40 次插入 + 检查点后只剩 `wal-000083.log`，重启后 80 行仍全在。
  默认 16 MiB 阈值下小工作集不会轮转，因此看不到段被删（并非回收未实现）。
  这仍**不等于** R03 的「100 MiB 基线更新一行 → 新增 WAL < 1 MiB」实测。
- 仅支持 Unix（`flock` 直接 FFI，未新增依赖）。

### 4.2 本轮实测的一手字节证据

上一文档轮用一次性探针（源码在工作区外的 `/tmp/gdbprobe`、`/tmp/gdbprobe2`，**不入库**；
**只调用 `geekdb::v1::Database` 公开 API**）得到以下实测值，与
`spec/v1/storage-format.md`、`spec/v1/wal-checkpoint.md` 的冻结定义逐项吻合。
本基线 `src/`、`Cargo.toml`、`spec/` 与该轮完全一致
（`git diff --name-only 5e15d74 HEAD` 只多出 `tests/v1_public_api.rs` 与文档），因此这些
字节观测沿用；本轮重新实测的是目录布局与 v0.1 交叉行为（上方与第 4.4 节）。

复现步骤（两个独立进程，全部退出码 0）：

```sh
# 工作区外新建 cargo 包：[dependencies] geekdb = { path = "<本仓库>" }
# 进程 A：PROBE_DIR=/tmp/gdbdoc/db ./probe v1
Database::open(dir)?; let mut s = db.session()?;
s.execute("CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL, qty BIGINT CHECK (qty >= 0))")?;
s.execute("INSERT INTO probe VALUES (1, 'a', 1), (2, 'b', 2), (3, 'b', 3)")?;
s.execute("CREATE INDEX probe_tag ON probe(tag)")?;
s.execute("SELECT id, tag FROM probe WHERE tag = 'b' ORDER BY id")?;   // rows=[[2,'b'],[3,'b']] stats={3,2,2}
s.execute("EXPLAIN SELECT id FROM probe WHERE tag = 'b'")?;            // Project | Filter | IndexScan probe_tag
db.checkpoint()?;                                                      // 写入 type=2 记录
s.execute("INSERT INTO probe VALUES (9, 'z', -1)")?;                   // -> CHECK violation on probe: qty>=0
# 进程 B：./probe v1read → 重新 open、全表 SELECT、插重复主键
# 字节观测：stat -c %s data.gdb wal/*.log + python3 构造小端解析（页头 16B / 记录头 32B）
```

实测结果：

```
data.gdb            16,384 字节 = 4 页
page 0 (meta)       page_type=1  flags=0  reserved=0  page_lsn=3  checksum=0x76be7d2f
                    magic="GDB1" format_version=2 reserved=0 page_size=4096
                    catalog_root=2  freelist_head=0  freelist_count=0
                    next_table_id=2  last_checkpoint_lsn=3  total_pages=4
wal/wal-000001.log  32,960 字节，4 条记录：
  @0      len=12340 magic=GWAL ver=2 type=1(Commit)     txn=1 lsn=1 payload=12304 → 3 个脏页
  @12340  len= 4140 magic=GWAL ver=2 type=1(Commit)     txn=2 lsn=2 payload= 4104 → 1 个脏页
  @16480  len=12340 magic=GWAL ver=2 type=1(Commit)     txn=3 lsn=3 payload=12304 → 3 个脏页
  @28820  len= 4140 magic=GWAL ver=2 type=2(Checkpoint) txn=0 lsn=3 payload= 4104 → meta 后像
geekdb.lock          0 字节（仅 flock，进程退出即释放）
```

行为观测（同一探针，基线 `5e15d74` 逐条实跑；本基线 `src/` 未变，结论沿用）：

- 一个自动提交写事务 = **一条 Commit 记录 + 只含脏页后像**（建表 3 页、多行 INSERT 1 页、
  建索引 3 页），不是全库快照（R03 方向正确）。
- 违反 CHECK 的 INSERT 与重复主键 INSERT 均**不产生任何 WAL 记录**（报错后 WAL 仍为
  32,960 字节 / 4 条，`data.gdb` 仍为 16,384 字节）→ 回滚不落盘。
- 同一目录由**另一个进程**重新 `Database::open`：全表 `SELECT id, tag, qty FROM probe
  ORDER BY id` 返回全部 3 行（`ExecStats{pages_read:1, rows_visited:3, rows_returned:3}`），
  二级索引仍可用（`EXPLAIN` 仍出 `IndexScan table=probe index=probe_tag
  start=Included(0x046200) end=Excluded(0x046201)`）。
- 另一个探针跨**三次进程重启 + 两次 `checkpoint()`**（建表写入 → 检查点 → 重启 →
  再写一行 → 再检查点 → 再重启）：数据依次可见 2/2/3 行，无 `WalCorrupted`、无丢行。

以上只是**行为与格式观测**：可复现，但**不等于 R01/R02/R03/R04 的阈值已实测**，
也不是 `spec/v1/acceptance-map.md` 要求的独立验收入口。

### 4.3 默认配置（`Config`，`src/v1/mod.rs`）

| 项 | 默认值 | 约束 |
|---|---|---|
| `buffer_pool_bytes` | 8 MiB | ≥ 1 MiB 且为 4096 倍数，否则 `InvalidConfig` |
| `lock_timeout` | 5000 ms | 0 = 不等待直接 `LockTimeout` |
| `wal_segment_bytes` | 16 MiB | ≥ 4096 |
| `wal_checkpoint_threshold_bytes` | 64 MiB | 0 = 关闭自动检查点 |

单事务未提交脏页工作集受池容量约束，**大批量写入必须分批提交**（超出报 `ResourceLimit`
并回滚该事务，不是崩溃）。

同一个 `buffer_pool_bytes` 也是阻塞查询算子（排序/分组/DISTINCT/物化子查询）的确定性
工作区预算（`src/v1/executor.rs:355,386` 直接取 `config.buffer_pool_bytes`）：调小池容量会
同时收紧排序/分组的上限，反过来大池会允许更大的不落盘中间集。

### 4.4 v0.1 兼容与已知缺陷（未闭合）

- v1 → v0.1 方向**已实现并测**，但**副作用必须分两级说，不能写成“不创建/不改动任何文件”**：
  1. **门面级** `geekdb::v1::Database::open`（目录里只有 `geekdb.wal`、无 `data.gdb`）：
     报 `LegacyFormat`，**不创建 `data.gdb`、不创建 `wal/`、`geekdb.wal` 字节不变**，
     但目录里会**新增一个 0 字节的 `geekdb.lock`**。原因是 `open_with_config` 的固定顺序
     `create_dir_all` → `ProcessLock::acquire` → `checkpoint::recover`
     （`src/v1/mod.rs:95-97`）：取锁在格式判定之前，而 `ProcessLock::acquire` 用
     `OpenOptions::create(true)`（`src/v1/pager.rs:485-490`），所以锁文件必定落盘；
     格式判定在 `checkpoint::recover` → `Pager::open_or_create_dir`
     （`src/v1/checkpoint.rs:176` → `src/v1/pager.rs:299-305` → `detect_format`
     `src/v1/pager.rs:228-242`）里才报错，`wal/` 要到
     `src/v1/checkpoint.rs:177` 才创建，因此失败路径确实不会有 `wal/`。
     已入库证据（**均不断言锁文件**）：`v1_transactions::open_rejects_legacy_without_touching_source`
     断言源字节不变 + 无 `data.gdb` + 无 `wal/`（`tests/v1_transactions.rs:61-82`）；
     `v1_public_api::legacy_v01_directory_is_refused_without_modification` 只断言
     `LegacyFormat` + 无 `data.gdb` + `geekdb.wal` 仍存在（`tests/v1_public_api.rs:1162-1172`）。
  2. **组件级** `detect_format` / `Pager::open_or_create_dir`：报同样的 `LegacyFormat`，
     且**不建任何文件**（本轮探针实测：目录只剩 `geekdb.wal`，连 `geekdb.lock` 也没有）。
     入库用例 `v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`
     走的就是这条路径，断言无 `data.gdb`、无 `wal/`、源字节不变
     （`tests/v1_pager.rs:353-371`）。
  3. 本轮复现（工作区外 cargo 探针 `/tmp/gdblegacy`，仅调用公开 API，不入库）：目录内只有
     一个 8 字节、mtime 固定在 2020-01-01 的 `geekdb.wal` 时，`Database::open` 返回
     `LegacyFormat("…geekdb.wal exists but …data.gdb is missing; v0.1 data is not read as v1")`，
     列目录得 `geekdb.lock`(0 字节) + `geekdb.wal`(8 字节，内容与 mtime 均未变)，
     无 `data.gdb`、无 `wal/`。
     与冻结契约一致：`spec/v1/api.md:58` 写的是「独占锁 → 格式判定」（锁在判定之前），
     `spec/v1/api.md:75` 对 `LegacyFormat` 的状态影响写「open 失败,不改动」，指不改动已有
     v0.1 数据，**不是**“不建锁文件”。
- **反向未实现**：v0.1 引擎与 CLI 不做任何 v1 格式判定。本轮实测触发方式与结果：
  1. 触发：对已有 v1 库目录（含 `data.gdb`）执行 legacy 入口
     （`geekdb --data-dir <v1 目录> --execute "..."`，或 `geekdb::Database::open`）。
     v0.1 不持 `geekdb.lock`，因此与 v1 进程可同时打开同一目录。
  2. 实际：legacy open **成功**，看不到 v1 表（`unknown table: probe`），随后
     `CREATE TABLE` / `INSERT` 在同一目录另建 `geekdb.wal`（本轮复跑仍为 390 字节）并正常提交；
     之后 v1 再打开该目录时因 `data.gdb` 存在而**静默忽略** `geekdb.wal`，两套数据互不可见。
  3. 期望：按 R16「不得静默误读」与 `spec/v1/api.md` 第 5/6 节，任一侧都应拒绝或明确告警，
     迁移只能通过显式 `geekdb migrate <v0_dir> <v1_dir>` 完成。
  4. 状态：**缺陷保留、未修**（本轮只改文档）。`geekdb migrate` / CLI v1 子命令不存在
     （`src/main.rs` 内无 v1 字样），因此 R16 无法闭合。当前唯一安全做法：**一个数据目录
     只属于一个引擎版本，绝不混用**。

## 5. 现在能用什么（v0.1 legacy CLI，实际可执行）

```sh
cargo build
BIN=./target/debug/geekdb

$BIN --data-dir ./demo-db --execute "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
$BIN --data-dir ./demo-db --execute "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
$BIN --data-dir ./demo-db --execute "SELECT * FROM users"
$BIN --data-dir ./demo-db --execute "BEGIN" \
    --execute "UPDATE users SET name = 'alice!' WHERE id = 1" \
    --execute "COMMIT"
$BIN --data-dir ./demo-db --file load.sql          # 执行 ';' 分隔的脚本
printf 'DELETE FROM users WHERE id = 1;\n' | $BIN --data-dir ./demo-db   # 或从 stdin 读脚本
```

`--data-dir` 省略时用默认目录 `./geekdb-data`，日志固定 `<data-dir>/geekdb.wal`；
`--execute` / `--file` 可重复并按顺序在同一会话内执行。退出码：`0` 成功、
`1` SQL/IO/打开恢复失败、`2` 用法错误。完整逐条实测会话见
[docs/quickstart.md](docs/quickstart.md)（该文档只描述 v0.1 legacy 引擎）。

本轮用 `target/release/geekdb` 在新目录 `/tmp/v01doc` 重新跑通该会话（四条命令均 exit 0，
重启后数据可见），目录内**只生成 `geekdb.wal`（实测 722 字节）**，无 `data.gdb` /
`wal/` / `geekdb.lock` —— 即 v0.1 仍是唯一可实际使用的 CLI 入口。

v0.1 legacy 引擎的范围与限制（数据全驻内存、每次提交写全量 Catalog 快照、
无 JOIN/聚合/子查询/索引/并发/ORDER BY/LIMIT）见
[docs/release-v0.1.md](docs/release-v0.1.md) 与本文第 7 节；这些限制**不适用于**
`src/v1/` 内核，但 v1 内核目前也**没有**任何一项通过独立验收。

## 6. v1 库 API 当前形状（未验收，勿用于生产）

以下入口已实现、编译，并由**只使用公开 API** 的用例真实调用（用法可在
`tests/v1_public_api.rs`、`tests/v1_executor.rs`、`tests/v1_transactions.rs` 中复现）：

```rust
use geekdb::v1::{Config, Database};

let db = Database::open("/tmp/geekdb-v1-demo")?;          // 独占 flock + recover
let mut s = db.session()?;                                 // 每线程一个 Session
s.execute("CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL)")?;
s.execute("INSERT INTO probe VALUES (1,'a'),(2,'b')")?;    // 自动提交
s.execute("CREATE INDEX probe_tag ON probe(tag)")?;
let out = s.execute("SELECT id, tag FROM probe WHERE tag = 'b' ORDER BY id")?;
// out.rows / out.affected / out.stats(pages_read, rows_visited, rows_returned)
// out.explain：EXPLAIN 语句的计划文本
db.checkpoint()?;                                          // 显式四阶段检查点
```

实现细节与边界：

- `ProcessLock` 由内核态 `Shared` 持有（`src/v1/session.rs:33/53`），随最后一个
  `Arc<Shared>` 析构释放；`Database` 本身**没有** `Drop` 实现，`Session` 是 `Send`
  但**故意非 `Sync`**（`PhantomData<Cell<()>>`，每线程一个会话句柄）。
- 自动提交写语句 = 隐式事务，走同一提交协议；`wal_checkpoint_threshold_bytes` 超阈值时
  检查点在**提交返回前、同一排他闩内**执行（`src/v1/session.rs:492-504`）；
  `ResourceLimit` / `Io` 错误会回滚整个事务，其余错误只回滚该语句
  （`src/v1/session.rs:455-461`）。
- 没有的东西：**CLI、迁移工具、样例、独立 API 验收**；`spec/v1/api.md` 第 3/4 节的
  CLI 与样例契约尚未落地（`src/main.rs` 内 `v1` 出现次数为 0，实测 grep 退出码 1）。

## 7. v0.1 legacy 限制速览（仅适用于 legacy 引擎，历史保留）

- **内存**：数据全驻内存，同时常驻 `committed` 与 `working` 两份全量 Catalog；
  提交瞬间约 3–4 倍 + 一份 JSON 缓冲；`SELECT` 全量物化；恢复用 `fs::read` 读入整个 WAL，
  峰值内存跟日志总字节挂钩。无内存上限、无 OOM 保护、无跨进程加锁。
- **日志增长**：每次提交写全量 Catalog 快照，无 checkpoint/压缩/增量；实测同一份 1000 行：
  1000 条自动提交 INSERT → `27,159,009` 字节；一个事务装 1000 行 → `54,459` 字节
  （约 500 倍）。减少提交次数是 legacy 引擎唯一可控的日志瘦身手段。
- **提交结果未知**：`COMMIT` 报错、进程被杀或回执缺失都**不等于**未提交；
  `wal_sync_error` 注入的 sync 失败也已把整帧写入文件，重开后该事务可见。
  客户端必须按「结果未知」处理（重开核对业务主键/幂等标记）。
- 单进程单会话；对同一数据目录同时跑两个 legacy `geekdb` 无锁协议，行为未定义且未测试
  （且如第 4.4 节所述，legacy 也不会拒绝 v1 目录）。
- 详细实测数字与四个中断点矩阵见 [docs/release-v0.1.md](docs/release-v0.1.md) 第 4–6 节、
  [docs/recovery-acceptance.md](docs/recovery-acceptance.md)。

## 8. 构建与定向验证（本轮在合并 main `56dc809` 后的树上实跑）

```sh
cargo build --release                        # exit 0，无告警（target/release/geekdb 907,016 字节）
cargo check --all-targets                    # exit 0，0 告警（touch src/lib.rs src/main.rs 后重编计数）
cargo check --all-targets --features failpoints   # exit 0，0 告警
cargo test                                   # exit 0，527 passed / 0 failed
cargo test --features failpoints             # exit 0，548 passed / 0 failed

# v1 组件层（M1 相关，中断/崩溃组必须带 --features failpoints）
cargo test --test v1_pager                   # exit 0，8 passed
cargo test --test v1_buffer_pool             # exit 0，9 passed（与 v1_buffer 同一套用例）
cargo test --test v1_keycode                 # exit 0，9 passed
cargo test --test v1_btree                   # exit 0，13 passed
cargo test --test v1_wal                     # exit 0，69 passed；--features failpoints → 72
cargo test --test v1_checkpoint              # exit 0，9 passed；--features failpoints → 14
cargo test --test v1_storage_core            # exit 0，20 passed；--features failpoints → 22

# v1 SQL / 事务层
cargo test --test v1_parser                  # exit 0，55 passed
cargo test --test v1_binder                  # exit 0，46 passed
cargo test --test v1_catalog                 # exit 0，17 passed
cargo test --test v1_constraints             # exit 0，10 passed
cargo test --test v1_transactions            # exit 0，10 passed
cargo test --test v1_executor                # exit 0，10 passed
cargo test --test v1_grouping                # exit 0，8 passed
cargo test --test v1_subquery                # exit 0，9 passed
cargo test --test v1_planner                 # exit 0，3 passed
cargo test --test v1_public_api              # exit 0，33 passed（main d7363bf 的公开 API 契约套件；非验收矩阵入口）

# v0.1 历史回归（不得破坏）
cargo test --test acceptance_sql             # exit 0，11 passed
cargo test --test acceptance_recovery --features failpoints   # exit 0，11 passed（不带 → 6）
cargo test --test public_api                 # exit 0，11 passed
cargo test --test cli                        # exit 0，21 passed

# 验收矩阵缺口（本轮逐条单独执行并失败，不是跳过；下列循环等价）
cargo test --test v1_recovery                # exit 101：no test target named `v1_recovery`
cargo test --release --test v1_storage_acceptance   # exit 101：目标不存在
for t in v1_isolation v1_concurrency v1_session v1_join v1_aggregate v1_explain v1_query \
         v1_api v1_cli v1_release v1_perf v1_diff_sql v1_state_machine v1_isolation_history; do
  cargo test --test "$t"                     # 每一条均 exit 101：no test target named …
done
cargo run --example orders_inventory         # exit 101：no example target named `orders_inventory`
```

`src/bin/`（含 A1 派单要求的 `v1_load.rs` 负载驱动）与 `examples/` 目录在本基线**不存在**；
`tests/v1_perf.rs` 与 `docs/v1/perf-baseline.md` 已在本任务分支交付（测试提交 `cbde6d8`、记录提交 `5b0d4e2`），不再属于缺失项。

## 8.1 剩余验收（按依赖顺序，全部未完成）

1. **M1 收口**：`src/bin/v1_load.rs`、`tests/v1_recovery.rs`（每边界 ≥20 固定种子）、
   `tests/v1_storage_acceptance.rs`（R01 RSS / R02 页读取比例 / R03 WAL 字节阈值，release）。
   在此之前 M1 只能记「未验收」。
2. **M2 独立 QA**：`v1_session`/`v1_isolation`/`v1_concurrency`（R05/R06）、
   `v1_join`（R08）、`v1_aggregate`（R09）、`v1_explain`（R11）、
   以及从产品规格重做预期的 R07/R10 独立用例；`v1_diff_sql`（R13 ≥1000 条）、
   `v1_state_machine`/`v1_isolation_history`（R14 ≥10000 步）。
3. **M3 产品接入**：`v1_api` + `examples/orders_inventory.rs`（R12）、
   `geekdb v1` / `geekdb migrate` / `geekdb checkpoint` 子命令与 `v1_cli`/`v1_release`（R16），
   并修掉第 4.4 节的 legacy 反向不拒绝缺陷。
4. **D1/D2/D3**：release 性能基线（R15，≥3 轮实测，记录机器/SHA/p50/p95/RSS/体积）、
   发布验收、M4 完整矩阵 + 名单/SHA 核对。**产品验收标记由编排器/控制器执行**，
   开发 Agent 不操作 main、不推送。

## 9. 文档索引

| 文件 | 内容 | 时效 |
|---|---|---|
| [DEVELOPMENT_PLAN.md](DEVELOPMENT_PLAN.md) | v1 轮任务分解、岗位、定向验证、交付规则 | 现行 |
| [spec/PRODUCT_REQUIREMENTS_V1.md](spec/PRODUCT_REQUIREMENTS_V1.md) | R01–R16 产品要求（冻结） | 现行 |
| [spec/v1/](spec/v1/) | 冻结架构契约：存储格式、B+Tree、WAL/检查点、事务/隔离、SQL、API、验收映射 | 现行 |
| [docs/progress.md](docs/progress.md) | **进度与逐条实测记录**（第一部分 v1 轮，第二部分 v0.1 历史） | 本文基线 main `56dc809` |
| [docs/v1-storage.md](docs/v1-storage.md) | v1 存储层设计与使用导读（基线 `53760ed` 的历史记录 + 顶部时效说明） | 历史 + 时效说明 |
| [docs/v1-storage-core-qa.md](docs/v1-storage-core-qa.md) | M1 组件组合独立 QA 记录（含 F-1 缺陷证据） | 历史 + 时效说明 |
| [docs/quickstart.md](docs/quickstart.md) | v0.1 legacy CLI 快速上手（逐条实跑） | v0.1 |
| [docs/release-v0.1.md](docs/release-v0.1.md) | v0.1 版本说明与限制实测 | v0.1 |
| [docs/acceptance.md](docs/acceptance.md) | QA-SQL（v0.1）验收记录 | v0.1 |
| [docs/recovery-acceptance.md](docs/recovery-acceptance.md) | QA-RECOVERY（v0.1）验收记录 | v0.1 |
| [docs/final-validation.md](docs/final-validation.md) | v0.1 最终规定验证记录 | v0.1 |
| [docs/history/v0.1-plan.md](docs/history/v0.1-plan.md) | 已归档的 v0.1 计划 | 历史 |

采用 MIT 许可证（见 `LICENSE`）。团队监控控制台由独立私有仓库管理。
