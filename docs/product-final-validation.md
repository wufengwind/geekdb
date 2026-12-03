# GeekDB v1 产品轮最终规定验证记录（R01–R16）

> **返修增量（交接执行编号 `1a2d9c982a3a`，恢复次数 0，监督轮次 0）**
> `cargo test --all-targets --features failpoints` 此前 900 s 超时。本提交定位并修复根因：
> `src/v1/executor.rs` 的 UPDATE/DELETE 无论谓词如何都对主行树做全表扫描；R02 的 6,000 次
> 按主键 DELETE 被放大为约 2.4 亿行访问，release 下单条存储验收耗时约 333 s。
> 修复：`src/v1/planner.rs` 新增 `dml_row_scan_bounds`，仅当能从谓词推出主键范围时收窄
> UPDATE/DELETE 的行树扫描；残余谓词仍在收窄后的行上完整求值，不可收窄时退回全表扫描，
> 保持原语义。修复后该命令 **exit 0 / 挂钟 396.8 s（6m36s，其中 product_acceptance libtest 102.38 s）**，
> 38 个 `test result: ok`、0 failed；R02 存储验收 release 由约 333 s 降至 24.35 s。详见第 13 节。

> **口径声明（对 `324ab7a` 原始记录与本次返修同样适用）**
> 1. 本文只记录**实际执行过的命令、退出码与观测数字**；没有跑过的检查一律不写成“已通过”。
> 2. 本文是验证记录，**不是产品验收标记**。`spec/v1/acceptance-map.md` 的状态列、
>    “产品完成/可发布”的判断分别归集成控制器与编排器所有；本返修轮未改动任何冻结规格文件、
>    `tests/`；修复只改 `src/v1/planner.rs` 与 `src/v1/executor.rs`。
> 3. 产品结论：**R01–R16 的等价实现验证全部通过（16/16，零失败）**，但仍存在
>    **17 项缺口/未覆盖风险**（第 10 节，其中 6 项需控制器/编排器决策）。因此本文
>    **不声明产品可以发布**，并把上述缺口原样移交系统诊断/控制。

---

## 0. 摘要

| 项 | 结果 |
|---|---|
| 统一产品验收入口 | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture` → **exit 0，16 passed / 0 failed**，libtest 648.64 s（挂钟 17:58:28 → 18:09:16 +0800） |
| 冻结 release 命令（修复前） | `v1_storage_acceptance` exit 0（10 passed / 333.56 s）；`v1_perf -- --ignored` exit 0（4 passed / 151.21 s）；`v1_resource_acceptance` exit 0（6 passed / 151.13 s）；`cargo build --release` exit 0 |
| 冻结 dev 组件命令 | `v1_btree`、`v1_wal --test v1_checkpoint`、`v1_recovery --features failpoints`、`v1_catalog --test v1_constraints`、`v1_subquery --test v1_binder` 全部 exit 0 |
| 组件/QA 全矩阵 | dev 与 release(+failpoints) 两轮均 exit 0；release 侧 17 target / 337 passed、5 target / 72 passed、`cargo check --all-targets` 两种特性组合 exit 0 |
| v0.1 回归 | 默认 174 passed、`--features failpoints` 191 passed、release 191 passed，全部 exit 0 |
| 全量默认 `cargo test` | exit 0，36 个测试二进制，**599 passed / 0 failed / 4 ignored**（18:44:21 → 19:00:33 +0800） |
| 实际产品示例 | `cargo run --release --example orders_inventory` / `order_inventory` 均 exit 0；两轮 CLI 实测（40/41/42 号日志）覆盖 DDL/约束/JOIN/聚合/子查询/EXPLAIN/统计/事务/检查点/迁移/备份/损坏/真第二进程 |
| 硬门槛实测 | R01 峰值 RSS 最坏 44,068 KiB（上限 131,072 KiB）；R02 点查页占比 0.079% 与 0.012%（上限 5%）；R03 单行更新新增 WAL 4,140 B（上限 1,048,576 B）；R04 120 次真实子进程 abort 全恢复；R15 release 三轮均通过 |
| 主要缺口 | 13 个冻结字面测试 target 名不存在（等价入口已实跑）；`src/bin/v1_load.rs` 不存在；R13 与独立 QA 设计在主种子/类别配额/DML 快照/失败产物上有差异（10.4 / 10.17）；R07–R12/R16 部分登记种子未写入源码；R04 非真实掉电；v0.1 引擎不拒绝 v1 目录；`LIMIT` 未下推到主键范围扫描（深分页近似线性） |
| 返修轮规定命令 | `cargo test --all-targets --features failpoints` → **exit 0 / 挂钟 396.8 s（6m36s）**，38 个测试二进制全部 ok、0 failed / 4 ignored（修复前该命令 900 s 超时） |
| 返修轮统一验收入口 | `product_acceptance` 16 passed / 0 failed，libtest 102.38 s；R01–R16 的逐项 release+failpoints 子进程全部 exit 0（证据 `target/product-acceptance-evidence/Rxx-*.log`，`git_sha=60c7bc2`） |

---

## 1. 验证对象

| 项 | 值 |
|---|---|
| 工作区 | `/root/multi-agent-db/workspaces/b9a1ff9a11ef`（返修轮。`324ab7a` 为该分支的返修起点提交） |
| 分支 | `task/b9a1ff9a11ef`（未合并、未推送） |
| 返修起点 HEAD | `324ab7ac42ef336adf84fb691fc6b4e3bcdae917`（`docs(v1): record final R01-R16 product validation run`） |
| 返修提交 | `60c7bc21577b6ebd6a697c92e62fca15287aab93`（`fix(v1): narrow UPDATE/DELETE row scans by primary-key predicates`）；本文件随后续文档提交一并更新 |
| 工作树状态 | 返修提交后 `git status --porcelain` 为空（`target/` 为 gitignore 产物） |
| 代码规模 | `src/` 共 16,122 行；`tests/` 34 个测试 target（8 个 v0.1 + 26 个 v1，含 `product_acceptance`） |
| 冻结输入 | `spec/PRODUCT_REQUIREMENTS_V1.md`（R01–R16，未改动）、`spec/v1/acceptance-map.md`（状态列未改动）、`spec/v1/independent-acceptance.md`、`DEVELOPMENT_PLAN.md` |
| 本轮改动 | `src/v1/planner.rs` +24、`src/v1/executor.rs`（UPDATE/DELETE 主键定位）；本文档；未改 `tests/`、`spec/`、既有 `docs/` |

与既有验证文档的分工（避免误读与重复）：

- [`v1/spec-matrix.md`](v1/spec-matrix.md)：R01–R16 的入口/证据/缺口登记表，状态按冻结口径保持「未验证」；
- [`final-validation.md`](final-validation.md) 第 10–13 节：早期任务分支（含 `task/e347b53e61a2`、
  `task/7066222ec095`、`task/dd5db7555fb5`）的重跑记录与 900 s 超时项定位；
- [`v1/perf-baseline.md`](v1/perf-baseline.md)：`9b383a7` 基线上的 R15 与 R01/R02/R03 硬门槛实测；
- 本文件：在产品轮 HEAD `a6874a0`（含统一 harness `abebf27`）上的一次性全量重跑，
  并将统一入口、冻结字面命令、组件/QA 矩阵、CLI/示例实测与缺口归集到一处。

---

## 2. 环境（实测采集）

| 项 | 值 |
|---|---|
| OS | `Linux GeekPro 6.14.0-37-generic #37~24.04.1-Ubuntu SMP PREEMPT_DYNAMIC Thu Nov 20 10:25:38 UTC 2025 x86_64` |
| CPU | Intel(R) Core(TM) i7-14700F，28 个逻辑处理器 |
| 内存 | `MemTotal: 32539316 kB`（≈31 GiB） |
| 磁盘 | 工作区与 `/tmp` 同盘：`/dev/nvme0n1p2`，ext4，挂载 `/`（可用 441,330,512 KiB） |
| 工具链 | `rustc 1.100.1 (20ddd0171 2026-11-25)`、`cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| R13 差分依赖 | `python3` 3.12.3（`sqlite3` 模块可用；harness 缺失 `python3` 时判失败） |
| 运行窗口 | 2026-12-03 17:58 – 19:00 +0800（批次 A 构建 17:58:11 起，批次 E 全量 `cargo test` 19:00:33 结束） |
| 发布产物 | `target/release/geekdb`：无特性构建 1,934,928 B；`--features failpoints` 构建 1,940,216 B |

> 时间口径：下文“用时”优先取 libtest 自己打印的 `finished in …`（二进制内部墙钟），
> “挂钟”取批次驱动脚本的 `BEGIN/END` 时间戳。批次之间会争抢 cargo 构建锁，
> 因此挂钟普遍大于 libtest 时间（例如 harness 内部 648.64 s，挂钟 10 min 48 s）。

---

## 3. 统一产品验收入口（R01–R16）

```sh
cargo build --release --all-targets --features failpoints          # exit 0，9.83 s
cargo test --release --test product_acceptance --features failpoints \
    -- --test-threads=1 --nocapture                                 # exit 0，16 passed / 0 failed，648.64 s
```

- 日志：`target/validate/00_build_release_all.log`、`target/validate/01_product_acceptance.log`
- `product_acceptance` 的 R01–R15 每一项都由 `run_frozen_suite()` **真实 spawn**
  `cargo test --release --test <target> --features failpoints -- --test-threads=1 --nocapture <filter>`，
  断言：子进程退出码为 0、`test result:` 行含 `0 failed` 且非 `0 passed`、指定的每个测试名都出现 `... ok`。
  任一条件不满足即 panic（`tests/product_acceptance.rs:94-161`）。
- 每次 spawn 的完整 stdout/stderr/退出码落盘到
  `target/product-acceptance-evidence/<编号>-<命令>.log`（本轮 21 个文件）。
  **注意**：该目录每次 harness 运行会重建，数值随运行变化；本轮快照保存在
  `target/snapshot-run1/evidence/` 与 `target/snapshot-run1/validate/`（`target/` 不入库）。
- harness 内部映射（由源码提取，与第 4 节命令矩阵一致）：

| 编号 | harness 实际 spawn 的入口 | 断言的测试名 |
|---|---|---|
| R01 | `v1_resource_acceptance` / filter `r01_` | `r01_bounded_memory_256mib_peak_rss_under_128mib` |
| R02 | `v1_resource_acceptance` / `r02_` + `v1_storage_acceptance` / `r02_` | `r02_primary_key_pages_below_five_percent_of_full_scan`、`r02_persistent_btree_indexes_and_reuse`、`r02_sql_quote_single_quotes_roundtrip_and_restart` |
| R03 | `v1_resource_acceptance` / `r03_` + `v1_storage_acceptance` / `r03_` | `r03_one_row_update_wal_under_1mib_on_100mib_baseline`、`r03_incremental_wal_checkpoint_and_reclaim`、`r03_auto_checkpoint_keeps_wal_bounded` |
| R04 | `v1_recovery` / `r04_` | `r04_crash_boundary_recovery_matrix`、`r04_explicit_corruption_failures` |
| R05 | `v1_concurrency_acceptance` / `r05_` | 5 个 `r05_*`（脏读/活动读者/丢失更新/写偏斜/串行历史） |
| R06 | `v1_concurrency_acceptance` / `r06_` | 8 个 `r06_*`（有界锁等待/零超时/第二进程/释放闩/游标/错误类/资源上限/8 会话压力） |
| R07–R11 | `v1_sql_acceptance` / `r07_ … r11_` | `r07_schema_constraints_and_atomic_rollback`、`r08_join_semantics_and_three_table_expected_rows`、`r09_grouping_aggregates_distinct_ordering_and_limits`、`r10_subqueries_expressions_parameters_and_errors`、`r11_explain_access_paths_stats_and_pushdown` |
| R12 | `v1_sql_acceptance` / `r12_` + `v1_public_api`（4 个具名）+ `cargo run --release --example orders_inventory` | `error_classification_matrix_via_public_api`、`prepared_statement_round_trip`、`streaming_query_is_lazy_and_reports_final_stats`、`data_and_indexes_survive_reopen_and_checkpoint` |
| R13 | `v1_sql_acceptance` / `r13_` | `r13_fixed_seed_differential_against_python_sqlite3` |
| R14 | `v1_concurrency_acceptance` / `r14_` | `r14_long_deterministic_state_machine_with_restarts`、`r14_fixed_seeds_revalidate_three_concurrency_histories` |
| R15 | `v1_resource_acceptance` / `r15_` | `r15_release_100k_three_round_workload_and_hard_thresholds` |
| R16 | 同进程 6 组检查 + `cargo build --release` 干净源码树子构建 | `assert_clean_source_tree`、`empty_source_build`、`legacy_and_migration`、`backup_and_restore`、`format_and_wal_version_rejection`、`cli_round_trip` |

---

## 4. 命令矩阵（冻结字面 vs 本轮实跑）

状态列含义：`等价通过` = 冻结表里的文件名不存在，但同口径的现有入口已实跑通过；
`字面通过` = 冻结字面命令原样执行且 exit 0。

| 编号 | 冻结定向命令（`spec/v1/acceptance-map.md`） | 本轮执行 | 退出码 | 结果 | 状态 |
|---|---|---|---|---|---|
| R01 | `cargo test --release --test v1_storage_acceptance`（+ `src/bin/v1_load.rs`） | 同命令（日志 02）；harness 另跑 `v1_resource_acceptance` filter `r01_` | 0 | 10 passed / 333.56 s；R01 子进程 exit 0 | 等价通过（载体不同，见 10.1） |
| R02 | `cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance` | 两条字面命令 | 0 | 13 passed（0.04 s）；10 passed（333.56 s） | 字面通过 |
| R03 | `cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance` | 两条字面命令 | 0 | 69 + 9 passed；10 passed | 字面通过 |
| R04 | `cargo test --test v1_recovery --features failpoints` | 字面命令（dev）+ release 复跑 | 0 | 3 passed / 41.87 s（dev）、3 passed / 42.73 s（release） | 字面通过 |
| R05 | `cargo test --test v1_isolation --test v1_concurrency` | 字面命令 → target 不存在；等价 `v1_concurrency_acceptance` filter `r05_` | 101 / 0 | 等价 5 passed（dev 89.69 s 全套） | 等价通过（命名缺口） |
| R06 | `cargo test --test v1_session --test v1_concurrency` | 同上；等价 filter `r06_` | 101 / 0 | 等价 8 passed | 等价通过（命名缺口） |
| R07 | `cargo test --test v1_catalog --test v1_constraints` | 字面命令 | 0 | 17 + 10 passed | 字面通过 |
| R08 | `cargo test --test v1_join` | 字面命令 → 不存在；等价 `v1_sql_acceptance::r08_*` | 101 / 0 | 等价 1 passed | 等价通过（命名缺口） |
| R09 | `cargo test --test v1_aggregate` | 字面命令 → 不存在；等价 `r09_*` | 101 / 0 | 等价 1 passed | 等价通过（命名缺口） |
| R10 | `cargo test --test v1_subquery --test v1_binder` | 字面命令 | 0 | 9 + 46 passed | 字面通过 |
| R11 | `cargo test --test v1_explain` | 字面命令 → 不存在；等价 `r11_*` + `v1_planner` + `v1_executor` | 101 / 0 | 等价 1 + 3 + 10 passed | 等价通过（命名缺口） |
| R12 | `cargo test --test v1_api && cargo run --example orders_inventory` | `v1_api` 不存在；示例按 release 字面跑（并另跑 `order_inventory`） | 101 / 0 | 等价 `v1_public_api` 33 passed；示例 exit 0 | 等价通过（命名缺口） |
| R13 | `cargo test --test v1_diff_sql`（需 python3） | 字面命令 → 不存在；等价 `v1_sql_acceptance::r13_*`（python3 3.12.3） | 101 / 0 | 等价 1 passed / 0.18 s | 等价通过（命名缺口 + 覆盖缺口，见 10.4） |
| R14 | `cargo test --test v1_state_machine --test v1_isolation_history` | 字面命令 → 不存在；等价 `v1_concurrency_acceptance` filter `r14_` | 101 / 0 | 等价 2 passed | 等价通过（命名缺口 + 覆盖缺口，见 10.5） |
| R15 | `cargo test --release --test v1_perf -- --ignored --nocapture` | 字面命令 | 0 | 4 passed / 151.21 s | 字面通过 |
| R16 | `cargo test --test v1_release --test v1_cli` | 字面命令（含组合形式）→ 不存在；等价 harness R16 六组 + `v1_cli` 回归 | 101 / 0 | 等价 6 组全通过；v0.1 `cli` 22 passed | 等价通过（命名缺口） |

缺失 target 的原始输出保留在 `target/validate/28_missing_*.log`、
`target/validate/29_missing_r16_literal.log`（均为 exit 101，
`error: no test target named ...`）。**这些缺口不做粉饰**：本文不把它们写成“字面通过”。

---

## 5. 逐项验证记录

### R01 有界内存的页式存储与缓冲池

阈值（冻结）：用户载荷 ≥256 MiB；缓冲池 8 MiB；被测子进程峰值 RSS ≤128 MiB（131,072 KiB）；
父进程轮询 `/proc/<pid>/status:VmHWM`；随后分页扫描逐行校验；不得整库常驻内存。

本轮实测（同一代码、四次独立运行：资源套件独跑、`v1_perf::r15_reassert_r01` 独跑、
harness spawn、冻结存储入口 `v1_storage_acceptance::r01_*` 单独跑）：

| 字段 | 值 |
|---|---|
| 预生成 SQL fixture | 273,329,047 B（父进程生成，不计入被测 RSS） |
| 用户载荷 | 270,000,000 B = **257.50 MiB** ≥ 256 MiB |
| 行数 / 批次数 | 180,000 行 × 1,500 B / 900 批 |
| `data.gdb` / WAL | 741,937,152 B / 53,872,500 B |
| keyset 分页扫描 | 91 页，逐行校验 payload 校验和，重启后复扫 |
| 加载子进程峰值 RSS | 29,908 KiB（`04` 号日志，资源套件独跑）/ 44,068 KiB（`03` 号日志，`v1_perf::r15_reassert_r01` 独跑）/ 43,660 KiB（`target/snapshot-run1/evidence/R01-*.log`，harness 18:44 spawn）/ 44,540 KiB（`61` 号日志，冻结存储入口单独跑） |
| 恢复扫描子进程峰值 RSS | 65,952 / 66,012 / 66,080 KiB（前三次运行；该字段由 `tests/common/mod.rs:655` 打印，冻结存储入口自己的 EVIDENCE 行（`tests/v1_storage_acceptance.rs:1508`）不打印 reopen 峰值） |
| 分页扫描页读量（冻结存储入口） | `keyset_pages=91`、`max_pages_read_per_page=179,629`、`total_pages_read=8,173,395`（≈ 181,430 页库文件的 45 倍）——内存有界、逐行校验与重启一致均满足，但分页本身并不廉价，见 10.15 |
| 采样次数 | 2,866 – 3,411（10 ms 周期 VmHWM 轮询） |
| 子进程自读 vs 父进程轮询 | 完全一致（`child_self_reported_kib` 等于父进程采样值，四次均如此） |
| 固定种子 | `0x01010001`（`tests/common/mod.rs:34`） |

判定：**满足**。四次运行中最坏观测 44,540 KiB = 上限 131,072 KiB 的 34.0%（冻结存储入口自己打印的
`ratio 0.34` 与此一致）；重启后扫描阶段最坏 66,080 KiB = 50.4%。载荷、页数、行数、`data.gdb`/WAL
字节在四次运行中完全一致（确定性写入），只有 RSS 与耗时随机器负载波动。

> 证据归属说明：17:58 那次独立 harness 运行留下的 `R01-*.log` 已被 18:44 的全量 `cargo test`
> 内部再跑 harness 时覆盖（该目录按需求名重建）；因此本文只引用当前磁盘上仍可核对的数值，
> 快照见 `target/snapshot-run1/evidence/`、`target/snapshot-run2/evidence/`。
> 注：批次 B 的 `cargo test --release --test v1_storage_acceptance`（`02` 号日志，无 `--nocapture`）
> 跑过该 R01 入口并 exit 0，但未回显 EVIDENCE 行；为拿到可核对数字，19:06 单独重跑了该测试
> （`cargo test --release --test v1_storage_acceptance r01_ -- --test-threads=1 --nocapture`，
> exit 0、1 passed / 48.78 s，`61_storage_r01_nocapture.log`）。

### R02 持久化 B+Tree 主键与二级索引

阈值：10 万行下主键点查 `pages_read` < 全表扫描的 5%；建索引/唯一索引/分裂/删除重用/范围/重启一致。

| 口径 | 实测 |
|---|---|
| 资源验收（`r02_primary_key_pages_below_five_percent_of_full_scan`） | 1000 次点查 min 3 / max 4 / avg 3.05 页；全扫 5,074 页 → 单次最坏点查占比 **0.079%**；100,000 行装载 9.09–9.18 s |
| 存储验收（`r02_persistent_btree_indexes_and_reuse`） | 1000 次点查 min 4 / max 6 / avg 4.50 页；全扫 48,628 页 → 占比 **0.012%**；断言形式为 `max_lookup × 20 < full_scan_pages`（最坏点查 < 5%，`tests/v1_storage_acceptance.rs:2147`），并逐次断言 `rows_returned == 1`、全扫 `rows_visited == 100000` |
| 结构不变量 | 新树：37,337 页 / 37,083 叶 / 100,000 cell / 高度 4；分隔键逐层核对 37,082/37,082；二级索引 `idx_grp` 938 叶、高度 3 |
| 删除与重用 | 删 2,000 行：freelist 0 → 298，总页数不变；重插 2,000 行：文件页数 50,816 → 51,644（+828），freelist 298 → 0，页账目自洽（分配 1,126 ≥ 179 个必需溢出页） |
| 其它 | 单引号转义往返 + 重启一致；`EXPLAIN` 断言主键/唯一/二级 `IndexScan`；重启后点查页数同口径复核 |
| 固定种子 | `0x02020002` |

判定：**满足**（两个口径都远好于 5% 上限）。组件层 `v1_btree` 13 passed（dev 与 release 均 exit 0）。

### R03 增量 WAL、检查点与安全回收

阈值：≥100 MiB 基线；检查点后单行更新新增 WAL <1 MiB；反复检查点回收旧段；重启数据完整；
提交记录只含脏页（禁止整 Catalog 序列化）。

| 字段 | 实测 |
|---|---|
| 基线 | 70,000 行 × 1,500 B = 105,000,000 B（100.14 MiB）+ 65 张表，装载 4.25–6.40 s |
| 装载后 WAL | 71 段，409 条提交记录，292,276,660 B |
| 检查点 | 292,276,660 B → **1,116,100 B**，段 71 → 1，checkpoint 记录 1，`checkpoint_lsn = last commit lsn = 409` |
| meta 页镜像 | type=1、magic 正确、与 page0 逐字节相等、镜像内 lsn=409、`meta.last_checkpoint_lsn=409` |
| 检查点后单行更新 | WAL 1,083,140 → 1,087,280，**delta 4,140 B（1 页）**，上限 1,048,576 B；耗时 139–151 ms |
| 再次检查点 | WAL 1,091,420 B（旧段回收可重入） |
| 写放大 | 最大单条提交记录 256 页 / 1,024 KiB，对应该事务 366 KiB 用户行 → 2.80×；带 meta 页镜像的提交记录 345/409 |
| 自动检查点 | WAL 峰值有界（样本序列 3,382,780 B 封顶），2,400 行全扫逐行校验，最终仅 1 段、3 条 checkpoint 记录 |
| 固定种子 | `0x03030003` |

判定：**满足**。组件层：`v1_wal` 69 passed、`v1_checkpoint` 9 passed（dev），release+failpoints 同套件 exit 0。
“提交只含脏页”另由代码评审与 `EVIDENCE R03 commit records: max pages/record=256` 支撑：
若整 Catalog 序列化，100 MiB 基线上单行更新不可能只产生 1 页。

### R04 崩溃与损坏恢复

阈值：6 个注入边界 × 每边界 ≥20 固定种子，独立子进程 abort；重启后已提交全可见、
未提交不可见、可续写再恢复；完整页/记录比特翻转 → `PageCorrupted`/`WalCorrupted`；文档注明非真实掉电。

| 字段 | 实测 |
|---|---|
| 边界 | `v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete` |
| 每个边界的证据行 | 60 行（= 20 种子 × 3 阶段：崩溃、重启校验、续写再恢复） |
| 种子 | `R04_SEED_BASE = 0x0400_0000` 起 20 个（67,108,864–67,108,883），**共 120 次真实子进程 abort** |
| 崩溃矩阵结论行 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)` |
| 典型单次观测 | `v1_wal_mid_write seed 67108864 rows=168 torn=Some((6, 0)) segments=[5, 6] commits=0 wal_bytes=30810 t3_visible=false`，重启后段 2 → 1、WAL 30,810 → 4,140、最终 193 行 / 54 数据页 |
| 损坏用例 | meta 页、检查点后叶页、WAL `record_len`、WAL 载荷结构（CRC 仍合法）、WAL 页镜像类型 → 全部 `PageCorrupted` / `WalCorrupted` 明确失败 |
| CLI 层实测 | 翻转 `data.gdb` 第 3 页 1 字节 → `page corrupted: page 3: checksum mismatch: stored 0x0068963B, computed 0xA4100F91`（`41_cli_stderr.log`） |
| 退出码 | dev 字面命令 0（3 passed / 41.87 s）；release+failpoints 0（3 passed / 42.73 s）；harness R04 0 |

判定：**满足（按冻结口径）**。限制见 10.3：这是 `abort()` 级进程中断，不是掉电；
未验证 `O_DIRECT`、磁盘写缓存、FUA/barrier 行为；崩溃只保证“已 fsync 的提交不丢”，
不保证“已返回成功但从未 fsync 的提交不丢”。

### R05 真实并发会话与明确隔离

阈值：单进程 ≥8 个真实线程会话；声明 serializable；无脏读、无丢失更新；
活动读者在另一会话等待写锁期间继续可读。

| 字段 | 实测（`v1_concurrency_acceptance`，dev 16 passed / 89.69 s；release+failpoints 0） |
|---|---|
| 脏读 | `8 sessions, LockTimeout while in-flight, rollback invisible, commit visible` |
| 活动读者不被写者拒绝 | 8 readers × 3 次一致查询，写者等待 **312.42 ms** 后提交 |
| 丢失更新 | writers=156，committed=123，rolled_back=33，read_txns=164，timeouts=0，distinct_sessions=8，final=123；历史日志 1,288 事件且序号唯一；conflicts=34、reads=492 |
| 串行等价历史 | writers=160，committed=116，rolled_back=44，reads=160，timeouts=0，rounds/session=40，事件 1,280，conflicts=24 |
| 写偏斜 | 2 会话扣减，deductions=1，final total=50，72 个快照校验 |
| 固定种子 | `R05_SEED = 0x0505_0005` |

判定：**满足**。R05 写偏斜口径与独立验收设计的核对结论见 10.6；R13/R14 的独立 QA 差异见 10.4 / 10.5。

### R06 冲突、资源与生命周期

阈值：锁等待 ≤`lock_timeout` 报 `LockTimeout` 不死锁；会话 Drop/事务关闭回滚；
第二进程 open → `DatabaseBusy`；约束/资源错误后同会话后续事务正常。

| 用例 | 实测 |
|---|---|
| 有界锁等待 | writers=7、timeouts=7、max_wait=200 ms、串行重试成功 |
| 零超时 | 立即 `LockTimeout`，68.975 µs，重试提交成功 |
| 跨进程 | 子进程 `DatabaseBusy`；同进程二次 open 亦 `DatabaseBusy`；重开可见 1234 |
| Drop/回滚释放闩 | drop 等待 152.66 ms，rollback 2.63 ms 释放，无残留效果 |
| 游标生命周期 | 游标持闩 400.07 ms，丢弃后 1.628 µs 释放 |
| 错误类恢复 | 15 类错误全部触发，14 类之后事务仍可提交（含并发恢复断言） |
| 资源上限 | 1 MiB 池下 64 次 `ResourceLimit`，全部会话恢复 |
| 8 会话压力 | ops=1008，commits=399，rollbacks=82，timeouts=352，max_wait=25.35 ms，err_cases=84，无死锁 |
| 固定种子 | `R06_SEED = 0x0606_0006` |
| CLI 真进程实测 | 后台进程在 4,000 行表上跑自连接 `SELECT count(*) FROM t AS a INNER JOIN t AS b ON a.j >= b.j` 期间，第二个进程执行 `geekdb v1 <dir> -c 'SELECT i FROM t LIMIT 1'` 退出码 **1**，报 `database busy: another process holds the exclusive lock`；首进程随后 exit 0 正常完成（`41_cli_samples.log` 第 334–343 行 + `41_cli_stderr.log` 第 21 行） |

判定：**满足**。

### R07 模式、约束与语句原子性

阈值：四类型 / 单列 PK / UNIQUE / NOT NULL / CHECK / FK；`CREATE`/`DROP TABLE`、
`CREATE`/`DROP INDEX`；多行语句违反约束时整条原子回滚。

- 字面命令 `cargo test --test v1_catalog --test v1_constraints` → exit 0，17 + 10 passed；
  release+failpoints 同套件 exit 0；harness R07（`v1_sql_acceptance::r07_*`）exit 0 / 0.13 s。
- CLI 实测（`target/validate/41_cli_samples.log`）逐条错误文案与状态影响：
  - 多行 `INSERT` 第 2 行违反 CHECK → `error: -c: CHECK violation on parts: price>0`，
    随后 `SELECT count(*)` 仍为 **3**（整条回滚，两行都没落盘）。
  - 主键重复 → `primary key violation on parts: duplicate key BigInt(10)`。
  - 唯一索引 → `unique violation on parts.parts_price: duplicate key BigInt(110)`。
  - NOT NULL → `NOT NULL violation: parts.price`。
  - 外键 → `foreign key violation: parts.sid references suppliers.id`。
  - 每条错误都附带 `note: the failed statement was fully rolled back; earlier statements in this session stay applied`，
    且后续语句继续成功（`UPDATE`/`DELETE`/`SELECT` 返回预期行）。
  - `DROP INDEX parts_price` 后同一重复值插入成功 → 证明该约束确由索引强制。
- 判定：**满足**。

### R08 关系查询（JOIN）

阈值：INNER/LEFT、别名、ON/WHERE、重复列名消歧、NULL 外连接语义；≥3 个三表联结独立手写预期。

- 等价入口 `v1_sql_acceptance::r08_join_semantics_and_three_table_expected_rows` → exit 0 / 0.05 s；
  `v1_application` 13 passed（orders/order_items/products/customers 四表、手写预期）。
- CLI 实测：三表 `INNER JOIN`（`suppliers AS s INNER JOIN parts AS p INNER JOIN orders AS o`）
  返回 3 行，与手工推导一致；`LEFT JOIN` 保留未匹配行并以 `NULL` 填充；
  两表同名列 `s.id` / `p.id` 同时投影并按 `alias.col` 正确消歧（输出表头两列均为 `id`，值不同）。
- 判定：**满足**。语法边界（别名必须写 `AS`、不支持逗号交叉连接、不支持 FROM 子查询）见 10.7。

### R09 分组、聚合与结果整形

阈值：五聚合 / `GROUP BY` / `HAVING` / `DISTINCT` / 多列 `ORDER BY ASC|DESC` / `LIMIT OFFSET`；
空集、NULL、SUM 溢出、AVG 取整按 `spec/v1/sql.md` 第 4.3 节独立预期。

- 等价入口 `v1_sql_acceptance::r09_grouping_aggregates_distinct_ordering_and_limits` exit 0 / 0.05 s；
  组件层 `v1_grouping` 8 passed（dev 与 release+failpoints 均 exit 0）。
- CLI 实测（`41_cli_samples.log`）：
  `SELECT sid, COUNT(*), SUM(price), AVG(price), MIN(price), MAX(price) FROM parts GROUP BY sid HAVING COUNT(*) > 1 ORDER BY sid`
  → 1 行 `1 | 3 | 325 | 108 | 105 | 110`（AVG 整数截断 325/3 = 108）；`DISTINCT sid` 同上；
  空分组 → `COUNT(*) = 0`，其余四个聚合为 `NULL`；
  `ORDER BY price DESC, id ASC` 与 `ORDER BY price ASC, id DESC LIMIT 2 OFFSET 1` 逐行核对（并列值按 id 反向）。
- 判定：**满足**。

### R10 子查询、表达式与参数

阈值：标量 / `IN` / `EXISTS` 非相关子查询、三值布尔、整数算术与错误、`?` 参数；相关子查询 → `Unsupported`。

- 字面命令 `cargo test --test v1_subquery --test v1_binder` → exit 0，9 + 46 passed；
  harness R10（`v1_sql_acceptance::r10_*`）exit 0 / 0.05 s。
- CLI 实测（`42_cli_samples_followup.log`）：标量 `(SELECT MAX(price) …)` → `top=130`；
  `IN (subquery)` → `acme, bold`；`NOT IN (subquery)` → `calm`；`IN (11, 13)` → 2 行；
  非相关 `EXISTS` → 3 行；`EXISTS`/`IN` 相关版本均
  `error: -c: unsupported: correlated subquery`（exit 1，语句级回滚）。
- 语义细节：`WHERE price > NULL` → 0 行（三值逻辑）；`IS NULL` 配 `LEFT JOIN` 找到未匹配行；
  `price / 7`、`-price / 7`、`price % 7` 截断方向与规格一致（14 / -14 / 2）；
  `id / 0` → `division by zero`；`id * 9223372036854775807` → `numeric overflow: arithmetic overflow`
  （release 亦报，因 `Cargo.toml` 的 release 未覆盖 `overflow-checks`；dev 保留）；
  `SELECT nope FROM parts` → `unknown column: nope`；`SELECT id FROM nope` → `unknown table: nope`。
- 判定：**满足**。`?` 参数由 `v1_public_api::prepared_statement_round_trip` /
  `prepared_statement_binds_schema_at_prepare_time` / `bind_type_mismatch_is_reported_per_execution` 覆盖（33 passed）。

### R11 可观察的优化器

阈值：`EXPLAIN` 文本含 Scan/IndexScan/Filter/Join/Sort/Aggregate 与所选索引；
谓词/投影下推可观察；索引场景 `pages_read` 显著小于全扫（断言比值）。

- 等价入口 `v1_sql_acceptance::r11_explain_access_paths_stats_and_pushdown` exit 0 / 0.09 s；
  `v1_planner` 3 passed、`v1_executor` 10 passed、`v1_public_api::explain_and_exec_stats_are_observable_and_index_scans_read_fewer_pages` 通过。
- CLI 实测：`--explain "SELECT id, price FROM parts WHERE sid = 1"` →
  `IndexScan table=parts index=parts_sid start=Included(0x038000000000000001) end=Excluded(0x038000000000000002) columns=[0, 1, 2]`，
  投影下推可见（`Project exprs=[s0.c0, s0.c2]`）；
  联结/聚合查询的 `EXPLAIN` 依次给出 `Sort / Project / Aggregate / Join kind=INNER / Scan(alias) / Filter`。
- `--stats`：`pages_read=4 rows_visited=3 rows_returned=3`（索引路径）对比全扫 `pages_read=1`。
  小表上索引路径反而更贵，属预期且已在 `docs/v1/quickstart.md` 第 4 节写明；
  真正的比值断言在 ≥10 万行口径（R02 的 0.079% / 0.012%）。

> 同一份 `EXPLAIN` 输出也暴露了 10.15 的冗余 `Sort`：`ORDER BY id` 与主键索引序一致时计划里仍保留 Sort，且 `Limit` 未下推。
- 判定：**满足**。

### R12 可嵌入 API 与订单库存样例

阈值：公开 API 多会话 / prepare / bind / execute / 流式 query / 错误分类；
样例完成订单库存事务、索引查询、跨重启恢复；测试与样例不得调用私有函数。

- 等价入口：`v1_public_api` **33 passed**（dev 1.21 s、release+failpoints exit 0）、
  `v1_sql_acceptance::r12_public_api_prepare_streaming_errors_and_restart` exit 0、
  `v1_application` 13 passed（2.59 s）、`v1_concurrency_acceptance` 16 passed。
- 示例实测：`cargo run --release --example orders_inventory` exit 0（harness 亦 spawn 一次，
  证据 `R12-orders-inventory-example-cargo_run_--release_--example_orders_inventory.log`）；
  `cargo run --release --example order_inventory` exit 0。
  输出含库存扣减事务、约束失败回滚、二级索引查询、4 线程并发、检查点前后重开一致。
- 私有函数检查：`tests/v1_public_api.rs`、`tests/v1_application.rs`、两个 example 只使用
  `geekdb::v1::{Config, Database, Session, PreparedStatement, Rows, ExecOutcome, DbError, Value, Row, ExecStats}`
  公开路径（评审 + `grep` 未发现 `crate::`/`pub(crate)` 内部入口）。
- 判定：**满足**。跨进程口径限制见 10.9。

### R13 与 SQLite 的差分 SQL 测试

阈值：固定主种子生成 ≥1000 条受支持 SQL，与 Python `sqlite3` 对比结果/错误类别；
规避清单 D1–D10 随测试保存；失败输出最小可复现种子并判失败，不允许忽略不一致。

| 字段 | 实测 |
|---|---|
| 入口 | `v1_sql_acceptance::r13_fixed_seed_differential_against_python_sqlite3`，harness spawn exit 0，1 passed / 0.18 s |
| 用例数 | **1280 条生成查询 + 4 条错误用例 = 1284**（`tests/v1_sql_acceptance.rs:1026-1027` 的 `Vec::with_capacity(1284)` 与 `for offset in 0..1280`，8 个家族 × 160；加 `:1207-1214` 的 4 条错误用例）。测试内 `assert!(cases.len() >= 1000, …)` 强制下限，不足即失败；条数不打印到 stdout，口径来自代码与断言 |
| 主种子 | `MASTER_SEED = 0x5EED_1234_ABCD_0001`，每条用例种子 = 主种子 + index × `0x9E37_79B9_7F4A_7C15` |
| 规避清单 | 代码内 `DIALECT_MANIFEST: [(&str,&str,&str); 10]`（D1–D10，与 `spec/v1/sql.md` 第 8 节对应），`assert_eq!(DIALECT_MANIFEST.len(), 10)` |
| 场景覆盖 | 过滤+排序+LIMIT/OFFSET、算术表达式（含一元负号、整除、取模）、NULL 三值、聚合、`GROUP BY`+`HAVING`、`DISTINCT`、两表 INNER/LEFT、三表联结、`IN`/`NOT IN`/标量/`EXISTS` 子查询、错误类别，共 10 组、每组 ≥160 例 |
| 对照 | 同一 fixture（7 条 DDL/INSERT）与同一 `cases.txt` 喂给 `python3`（3.12.3 + `sqlite3`，`:memory:`）；`assert_eq!(sqlite_cases.len(), cases.len())` 证明两侧跑了相同条数；逐条比较：两侧都成功 → 归一化行序列相等，两侧都失败 → 错误类别相等，单侧成功即判失败并打印种子 |
| D8 无序口径 | `ordered = rng.below(4) != 0`（约 1/4 用例故意不写 `ORDER BY`），两侧排序后比较；测试断言存在非 ordered 用例 |

判定：**按冻结验收口径（≥1000 条 + D1–D10 + sqlite3 对照）满足**；
但 `spec/v1/independent-acceptance.md` 第 3 节 R13 的额外要求（1200 例类别配额、DML 执行后快照、
最小复现文件、`DIALECT_EXCLUSIONS` 常量名）与第 4 节登记的主种子不完全一致，见 10.4 与 10.17。

### R14 状态机与并发历史回归

阈值：≥10,000 步事务/更新/回滚/重启对照内存模型，固定种子可重放；
并发历史记录并按承诺隔离语义检验（串行等价、无脏读、无丢失更新），不仅查不崩溃。

| 字段 | 实测 |
|---|---|
| 入口 | `v1_concurrency_acceptance::r14_long_deterministic_state_machine_with_restarts` + `r14_fixed_seeds_revalidate_three_concurrency_histories`，harness exit 0（dev 89.69 s 全套） |
| 状态机 | seed `0x140e000e`，**steps=10000**、writes=5539、reads=14042、rollbacks=948、commits=4132、restarts=270、constraint_errors=232、参数语句=730、快照校验=100 |
| 终态 | `final_hash=0x3a4bb39587f6510b`，`trace=0x40545bcda9b1c7c8`，data 12,288 B、WAL 1 段 11,096,680 B |
| 可重放性 | 同种子三次运行（A 29.64 s / B 28.37 s / C 关闭重启 22.76 s），最终态与操作轨迹逐字节相等（测试内断言） |
| 并发历史 | 3 个固定种子：`0x140e1001`（73 commits / 0 rollbacks / 87 读事务 / 654 事件）、`0x9e3779b993588c16`（50/23 / 71 读 / 574 事件 / conflicts=11）、`0x3c6ef37312a3082b`（42/4 / 66 读 / 468 事件 / conflicts=21），均为 8 会话、序号唯一、串行等价、无脏读、无丢失更新 |
| 内存模型 | 状态机的 oracle 是测试内独立实现的 `HashMap` 模型 + 历史检查器，不是数据库自身返回值 |

判定：**按冻结验收口径（≥10,000 步 + 固定种子 + 隔离历史）满足**；
第 3 节 R14 对 oracle 独立性与“超时事务不产生效果”等逐条断言尚未获得第三方复核，见 10.5。

### R15 release 性能与资源基线

阈值：release；10 万行固定负载；批量写/随机主键读/范围扫描/JOIN 聚合/并发会话各 ≥3 轮；
记录机器、提交 SHA、数据量、p50/p95、吞吐、RSS、DB/WAL 大小；R01/R02/R03 阈值在 release 下复断言。

字面命令 `cargo test --release --test v1_perf -- --ignored --nocapture` → **exit 0，4 passed / 151.21 s**。

| 轮次 | 批量写 p50/p95 (µs) | 行/秒 | 随机读 p50/p95 (µs) | 范围扫描 p50 (µs) | JOIN p50 (µs) | 并发 ops/s | DB / WAL (B) |
|---|---|---|---|---|---|---|---|
| 1 | 13802 / 16774 | 34565.8 | 12 / 14 | 852 | 491496 | 75.5 | 27545600 / 15275740 |
| 2 | 13844 / 16720 | 34805.9 | 12 / 14 | 870 | 493858 | 74.5 | 27545600 / 15275740 |
| 3 | 13856 / 16767 | 34868.2 | 12 / 14 | 875 | 494028 | 75.2 | 27545600 / 15275740 |

- 峰值 RSS：**33,104 KiB**（上限 131,072 KiB，8,801 次采样，10 ms 周期）。
- 机器与提交：`git_sha=a6874a033f7cda7b8334f8831680f1fa3bf74458`、`rustc 1.100.1`、28 CPU、`MemTotal 32539316 kB` 已写入测试输出。
- 页数口径：每轮全表扫描 6,668 页，10,000 次点查最坏 4 页（`4 × 20 = 80 < 6668`）。
- 独立运行的 `v1_resource_acceptance` R15 用例（同样三轮、200 批 × 500 行、6.4 MB 载荷，
  `04` 号日志）：峰值 RSS **33,152 KiB** / 8,754 采样，行/秒 33,167.3 / 35,091.2 / 34,748.1，
  `join_p50` 492,970–495,374 µs。
- harness 内部 spawn 的同名用例（18:44，与其他套件争抢 CPU）：峰值 RSS **31,040 KiB** / 9,254 采样，
  行/秒 26,552.4 / 28,360.7 / 29,334.5 —— 说明并发争抢下仍满足全部门槛。
- 对照 `spec/PRODUCT_REQUIREMENTS_V1.md` R15 参考门槛：随机主键点查 p50 12 µs ≪ 3 ms；
  10 万行范围扫描 p50 0.85 ms ≪ 10 s；10 万行批量写 ≈ 2.87 s ≪ 60 s；
  JOIN+聚合 p50 ≈ 0.49 s ≪ 15 s。
- 与 `docs/v1/perf-baseline.md` 第 4 节（基线提交 `9b383a7`）对比：`v1_perf` 口径行/秒
  历史 34,578.1–34,817.9 vs 本轮 34,565.8–34,868.2，峰值 RSS 历史 33,524 KiB vs 本轮 33,104 KiB；
  资源验收口径历史 33,682.7–34,637.0 / 31,988 KiB vs 本轮 33,167.3–35,091.2 / 33,152 KiB
  ——同一量级，无回退（DB/WAL 字节与全表页数 6,668 两边完全一致）。
- 判定：**满足**。

### R16 发布、迁移、备份与格式边界

阈值：空目录全新构建；样例与数据重开实际执行；v0.1 目录 → `LegacyFormat` 拒绝；
migrate 工具往返一致；备份恢复流程实测；文档含迁移政策/隔离限制/崩溃边界/格式版本/备份流程；
生产路径无 `todo!()`。

冻结字面命令 `cargo test --test v1_release --test v1_cli` → **exit 101（target 不存在）**；
等价证据分三层：

1. harness `req_r16_release_migration_backup_and_format`（exit 0，日志内 6 组断言）：
   - `assert_clean_source_tree()`：遍历 `src/**/*.rs` 断言不含
     `todo!(` / `unimplemented!(` / `panic!("not implemented`；
     断言 `Cargo.toml`/`Cargo.lock` 不含 `sqlite`/`duckdb`/`rusqlite`/`libsql`/`sled`。
   - `empty_source_build()`：把 `git ls-files` 的 tracked 文件复制到无 `target/` 的临时树，
     在该树里 **真实执行** `cargo build --release`（证据 `R16-empty-build-…log`，exit 0），
     断言产出 `target/release/geekdb` 且 `--help` 打印 `Usage:`。
   - `legacy_and_migration()`：用 v0.1 API 造库 → v1 `Database::open` 必须返回
     `LegacyFormat`、不得创建 `data.gdb`、目录指纹逐字节不变 → `geekdb migrate` 输出
     `migrated 1 table(s), 2 row(s)`、源目录指纹仍不变、迁移后查询逐行相等 →
     二次 migrate 到已有 v1 目录必须失败并含 `refusing to overwrite`。
   - `backup_and_restore()`：检查点前/后各插一行，`data.gdb + wal/` 全量备份恢复出 2 行；
     只拷 `data.gdb` 的备份恢复出 **1 行**（并显式断言这一点，用来证明“少拷 WAL 会丢已提交事务”）。
   - `format_and_wal_version_rejection()`：meta 页 magic、`format_version`（重算 CRC 后仍拒绝）
     → `PageCorrupted`；WAL 段版本字段 → `WalCorrupted`。
   - `cli_round_trip()`：`geekdb v1 … -c CREATE/INSERT` → `geekdb checkpoint` →
     重开查询两行齐全。
2. CLI 层实测（`41_cli_samples.log` / `42_cli_samples_followup.log`）：
   `geekdb v1 <空目录>` 建立 `data.gdb` + `geekdb.lock` + `wal/wal-000001.log`；
   `checkpoint` 打印 `checkpoint complete / data.gdb: 28672 bytes / wal: 181080 bytes in 1 segment(s)`；
   v1 打开 v0.1 目录报 `legacy v0.1 format: … v0.1 data is not read as v1`；
   `migrate` 覆盖已有 v1 目标被拒；`--config buffer_pool_bytes=1024` 报
   `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096` 且**不创建目录**；
   `format_version=9`（页 CRC 重算合法）→ `page corrupted: unsupported format version 9, expected 2`；
   meta magic=0xDEADBEEF → `page corrupted: bad meta magic 0xDEADBEEF, expected 0x31424447`。
3. 文档与静态检查（第 9 节）：格式/迁移政策、隔离与限制、崩溃边界、备份流程、
   API 示例、性能基线、规格矩阵全部存在且实测；168 条相对链接（含本文件，共 30 个 md）零死链。

判定：**等价满足，但字面入口缺失**（见 10.1/10.2）。

---

## 6. 全量测试矩阵

| 组 | 命令 | profile / 特性 | 退出码 | target | 通过 | 日志 |
|---|---|---|---|---|---|---|
| A | `cargo build --release --all-targets --features failpoints` | release+failpoints | 0 | — | 构建成功（9.83 s） | `00_build_release_all.log` |
| A | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture` | release+failpoints | 0 | 1 | 16 / 0 失败（648.64 s） | `01_product_acceptance.log` |
| B | `cargo test --release --test v1_storage_acceptance` | release | 0 | 1 | 10 / 0 失败（333.56 s） | `02_r01_release_storage_acceptance.log` |
| B | `cargo test --release --test v1_perf -- --ignored --nocapture` | release | 0 | 1 | 4 / 0 失败（151.21 s） | `03_r15_release_perf.log` |
| B | `cargo test --release --test v1_resource_acceptance -- --test-threads=1 --nocapture` | release | 0 | 1 | 6 / 0 失败（151.13 s） | `04_release_resource_acceptance.log` |
| B | `cargo build --release` | release | 0 | — | 成功（0.10 s，增量） | `05_build_release.log` |
| C | 冻结 dev 组件命令（10/11/12/13/14 号日志） | dev | 0 | 8 | `v1_btree` 13、`v1_wal` 69、`v1_checkpoint` 9、`v1_recovery` 3、`v1_catalog` 17、`v1_constraints` 10、`v1_binder` 46、`v1_subquery` 9 | `10_*` … `14_*` |
| C | 其余 v1 组件套件（15–23 号日志） | dev | 0 | 10 | `v1_pager` 8、`v1_buffer` 9、`v1_buffer_pool` 9、`v1_keycode` 9、`v1_storage_core` 20、`v1_parser` 55、`v1_transactions` 10、`v1_executor` 10、`v1_grouping` 8、`v1_planner` 3 | `15_*` … `23_*` |
| C | v1 QA 四套件（24–27 号日志） | dev | 0 | 4 | `v1_concurrency_acceptance` 16（89.69 s）、`v1_sql_acceptance` 7、`v1_application` 13、`v1_public_api` 33 | `24_*` … `27_*` |
| D | `cargo test --release --features failpoints --lib --test v1_pager … --test v1_planner`（17 target） | release+failpoints | 0 | 17 | 337 / 0 失败 | `50_release_matrix_components.log` |
| D | `cargo test --release --features failpoints --test v1_recovery --test v1_concurrency_acceptance --test v1_sql_acceptance --test v1_application --test v1_public_api` | release+failpoints | 0 | 5 | 72 / 0 失败 | `51_release_matrix_qa.log` |
| D | `cargo test --release --features failpoints --lib --test acceptance_sql … --test wal`（v0.1 九 target） | release+failpoints | 0 | 9 | 191 / 0 失败 | `52_release_v01_regression.log` |
| D | `cargo test --release --doc` | release | 0 | — | 0 个 doc test（无失败） | `53_doc_tests.log` |
| D | `cargo check --all-targets` | dev | 0 | — | 22 行告警，全部位于 `tests/`，`src/` 为 0 | `54_check_all_targets.log` |
| D | `cargo check --all-targets --features failpoints` | dev+failpoints | 0 | — | 18 行告警，全部位于 `tests/`，`src/` 为 0 | `55_check_failpoints.log` |
| B | `cargo test --release --test v1_storage_acceptance r01_ -- --test-threads=1 --nocapture`（19:06 补跑，目的是拿到可核对的 EVIDENCE 行；批次 B 的 `02` 号日志未带 `--nocapture`） | release | 0 | 1 | 1 passed / 48.78 s，峰值 RSS 44,540 KiB | `61_storage_r01_nocapture.log` |
| E | `cargo test`（全默认 dev 套件：34 个 `tests/` target + lib/bin 单测 + doc-tests） | dev | 0 | 36 二进制 + doc-tests | 599 / 0 失败（见 6.1） | `60_full_default_dev.log` |

> release+failpoints 组合会暴露 `v1_buffer` 的 dead-code 告警（dev 与 dev+failpoints 为 0 行），
> 属告警、不影响判定；未把该组合的任何失败隐藏或降级。

### 6.1 全量默认 `cargo test`

批次 E 包含 `product_acceptance`（其内部再 spawn release 子运行），因此耗时最长：
18:44:21 启动、19:00:33 结束（挂钟 16 min 12 s），**exit 0**：

| 字段 | 值 |
|---|---|
| 命令 | `cargo test`（默认 profile，无 `--release`，含 `--no-fail-fast`） |
| 测试二进制 | 36 个 `Running`（34 个 `tests/*.rs` + `unittests src/lib.rs` + `unittests src/main.rs`），加上 doc-tests 共 37 行 `test result: ok` |
| 汇总 | **599 passed / 0 failed / 4 ignored** |
| 4 个 ignored | `v1_perf` 的 `r15_performance_baseline`、`r15_reassert_r01/r02/r03`（`#[ignore]`，已在批次 B 用 `--ignored` 单独跑过，见 R15） |
| 其中 `product_acceptance` | 16 passed / 0 failed / 354.58 s（内部再 spawn release 子运行） |
| 其中 `v1_storage_acceptance` | 10 passed / 0 failed / 354.76 s |
| 其中 `v1_resource_acceptance` | 6 passed / 0 failed / 166.83 s |
| 其中 `v1_perf` | 2 passed / 0 failed / 4 ignored（忽略项已在批次 B 用 `--ignored` 跑） |
| 日志 | `target/validate/60_full_default_dev.log`、`target/validate/60_launcher.log`（含 BEGIN/END 与退出码） |

判定：**全量默认套件通过，无失败项**。

---

## 7. v0.1 历史回归

| 命令 | 退出码 | 结果 | 日志 |
|---|---|---|---|
| `cargo test --lib --test acceptance_sql --test cli --test public_api --test skeleton --test sql_parser --test storage --test wal` | 0 | 8 target，**174 passed / 0 failed** | `30_v01_regression_default.log` |
| 同上 `--features failpoints` | 0 | 9 target，**191 passed / 0 failed** | `31_v01_regression_failpoints.log` |
| `cargo test --test acceptance_recovery` | 0 | 6 passed / 0.05 s | `34_v01_acceptance_recovery_default.log` |
| `cargo test --release --features failpoints --lib --test acceptance_sql --test acceptance_recovery --test cli --test public_api --test skeleton --test sql_parser --test storage --test wal` | 0 | 9 target，191 passed | `52_release_v01_regression.log` |

v0.1 测试集与 HEAD 基线一致，本轮未修改、未删除、未降低断言。

---

## 8. 实际产品示例

### 8.1 Rust 示例

| 命令 | 退出码 | 观测 |
|---|---|---|
| `cargo run --release --example orders_inventory` | 0 | 库存扣减事务成功；`INSUFFICIENT_STOCK` 触发回滚且库存不变；二级索引查询；4 线程并发（100 件商品，卖出 ≤ 到货）；`CHECKPOINT` 前后重开聚合一致 |
| `cargo run --release --example order_inventory` | 0 | 同上（历史命名变体，本轮一并跑） |

### 8.2 CLI 两轮实测

驱动脚本：`target/validate/run_samples2.sh`、`run_samples3.sh`；
日志：`41_cli_samples.log`（stdout）、`41_cli_stderr.log`（stderr）、`42_cli_samples_followup.log`。
第一轮 `run_samples.sh` / `40_cli_samples.log` 中出现的“别名 JOIN 失败”已定位为
**脚本写法越界，不是引擎缺陷**（见 10.8），第二轮用符合 `spec/v1/sql.md` 的写法重跑并全部符合预期。
两轮脚本自身退出码均为 0（每条命令的退出码都打印在日志里，含预期失败的错误用例）。
覆盖：`geekdb v1` 建库与版本守卫、四类约束、多行原子回滚、`DROP INDEX`/`DROP TABLE`、
INNER/LEFT JOIN、三表、别名与同名列、聚合/GROUP BY/HAVING/DISTINCT/多列 ORDER BY/LIMIT OFFSET、
非相关子查询、`EXPLAIN`、`--stats`、`-f` 脚本事务 BEGIN/COMMIT/ROLLBACK/SAVEPOINT、
CHECKPOINT 与重放、`checkpoint` 子命令、`migrate`（含拒绝覆盖）、
备份（`data.gdb + wal/`）与只拷 `data.gdb` 的差异、页损坏、`format_version` 篡改、
真第二进程锁探测、非法 `--config` 在 IO 前拒绝。

---

## 9. 静态与文档检查

| 检查 | 命令 | 结果 |
|---|---|---|
| 生产路径占位符 | `grep -rn 'todo!\|unimplemented!\|TODO\|FIXME\|panic!("not implemented' src/` | **0** 命中（`src/` 无 `bin/` 目录） |
| 第三方内核依赖 | `grep -Ei 'sqlite\|duckdb\|rusqlite\|libsql\|sled\|postgres\|mysql' Cargo.toml Cargo.lock` | **0** 命中 |
| 运行时依赖 | `Cargo.toml` `[dependencies]` | 仅 `serde`、`serde_json`、`crc32fast` |
| 包元数据 | `name/version/edition/license` | `geekdb` / `0.1.0` / `2024` / `MIT`（版本未随 v1 轮调整，见 10.10） |
| 敏感/运行产物入库 | `git ls-files '*.csv' '*.env' '*.log' 'target/'` 等 | **0** 命中；示例统一用 `std::env::temp_dir()` 前缀 `geekdb-docs-` / `geekdb-v1-example` |
| Markdown 相对链接 | 自写脚本扫描 `README.md` + `docs/**/*.md` + `spec/**/*.md`（共 30 个文件，含本文件） | 检查 **168** 条，**0** 条死链 |
| 文档-实现一致性 | `format.md` 的 `record_len`（载荷长度不含 32 B 头）/`checkpoint_lsn` 单调/`wal-000001.log` 段命名；`sql.md` D1–D10 与 R13 manifest 条目；`config.md` 与 `Config::validate()`；`cli.md` 的 `--limit/--stats/--explain/-f/--config` 与 `src/main.rs`、`src/cli/v1.rs` | 逐条对照一致（实测输出见第 5、8 节） |

---

### 9.1 固定种子登记对照（`spec/v1/independent-acceptance.md` §4 :585-606）

| 登记项 | 冻结值 | 源码实际 | 结论 |
|---|---|---|---|
| R01 数据 | `0x01010001` | `tests/common/mod.rs:34 R01_SEED`、`tests/v1_storage_acceptance.rs:76` | 一致 |
| R02 数据/抽样 | `0x02020002` | `tests/common/mod.rs:39`、`tests/v1_storage_acceptance.rs:84`、`tests/v1_btree.rs` | 一致 |
| R03 数据 | `0x03030003` | `tests/common/mod.rs:46`、`tests/v1_storage_acceptance.rs:100` | 一致 |
| R04 故障 | `0x04000000 + i, i∈[0,20)` | `tests/v1_recovery.rs R04_SEED_BASE` + `R04_SEEDS_PER_BOUNDARY = 20` | 一致 |
| R05 并发 | `0x05050005` | `tests/v1_concurrency_acceptance.rs:49` | 一致 |
| R06 压力 | `0x06060006` | `tests/v1_concurrency_acceptance.rs:51`、`tests/v1_storage_acceptance.rs:118` | 一致 |
| R07–R10 | `0x07070007`…`0x0A0A000A` | 无（`v1_sql_acceptance.rs` 的 r07–r10 用手写固定 fixture） | 未写入源码，见 10.17 |
| R11 计划/统计 | `0x0B0B000B` | 无 | 同上 |
| R12 API/样例 | `0x0C0C000C` | 无（`v1_public_api` / `v1_application` 用固定脚本） | 同上 |
| R13 差分 | `0x5EED2026`（1200 例） | `MASTER_SEED = 0x5EED_1234_ABCD_0001`（1,284 例） | **不一致**，见 10.4 / 10.17 |
| R14 状态机 | `0x140E000E` | `tests/v1_concurrency_acceptance.rs:53` | 一致 |
| R14 并发历史 | `0x140E1001` 起，≥ 3 个 | `:55` + `:3397` 以黄金比例步长确定性派生 3 个 | 一致（符合“主种子 + 序号确定性派生”） |
| R15 性能 | `0x0F0F000F` | `tests/common/mod.rs:50 PERF_SEED` | 一致 |
| R16 发布 | `0x10100010` | 无（harness R16 用确定性构造的迁移/备份数据集） | 未写入源码，见 10.17 |

---

## 10. 缺口与未覆盖风险（原样移交）

每项给出现象（可复现触发）与期望（冻结口径），不降级为“已通过”。

| # | 缺口 | 触发/复现 | 期望行为 | 归属 |
|---|---|---|---|---|
| 10.1 | 13 个冻结字面测试 target 名不存在：`v1_isolation`、`v1_concurrency`、`v1_session`、`v1_join`、`v1_aggregate`、`v1_explain`、`v1_query`、`v1_api`、`v1_cli`、`v1_release`、`v1_diff_sql`、`v1_state_machine`、`v1_isolation_history` | `cargo test --test v1_isolation` → exit 101 `error: no test target named …`（`28_missing_*.log`、`29_missing_r16_literal.log`） | 冻结表若指定入口名，验收应能原样执行；否则需控制器书面认可等价入口 | 控制器（是否接受等价入口 / 是否要求补齐入口名） |
| 10.2 | `src/bin/v1_load.rs` 不存在（`src/bin/` 整个目录都没有） | `ls src/bin` → `No such file or directory` | 冻结表把 R01/R15 的“独立子进程”载体写成该文件；实现改为 `tests/common/mod.rs` 里以 `current_exe()` 重入自身 + `r01_resource_child`/`r15_resource_child`。需确认可接受 | 控制器 + 内核开发（如坚持字面载体） |
| 10.3 | R04 是进程 `abort()` 级崩溃，不是真实掉电/断电；未验证 `O_DIRECT`、磁盘写缓存失效、FUA/barrier | harness 证据行自带 `(process interruption, NOT real power loss)` | 文档与验收陈述必须继续显式声明该边界；掉电语义需硬件/断电夹具或 fsync 语义仿真另行验证 | 系统诊断（后续轮） |
| 10.4 | R13 与 `spec/v1/independent-acceptance.md` §3 R13（:454-490）仍有 5 处差异：（a）类别配额不同——冻结设计要 1200 例并按 400/200/250/150/150/50 分配，实现是 8 家族 × 160 + 4 错误用例 = 1284，无类别配额断言；（b）“DML 用例额外比较执行后全表排序快照”未实现（1,280 条生成用例全是 SELECT，4 条错误用例中 2 条 INSERT 都预期失败）；（c）失败时不写 `target/v1-diff-failure-<seed>-<case>.sql` 最小复现文件，也不“先收集前 20 个失败”（实现为首个不一致即 panic，但上下文包含主种子/用例号/种子/规则/SQL/两侧类别，:1322 起）；（d）常量名不同：设计要求 `DIALECT_EXCLUSIONS = ["D1",…,"D10"]` 并断言无未知新增，实现用 `DIALECT_MANIFEST: [(&str,&str,&str); 10]` + `assert_eq!(len, 10)`；（e）空表/空结果集未进入差分集（空表场景在 `v1_sql_acceptance.rs:338-352` 的其他用例里覆盖） | 阅读 `tests/v1_sql_acceptance.rs:983`（主种子）、`:985-995`（manifest）、`:1025-1205`（生成器）、`:1207-1214`（4 条错误用例）、`:1290-1345`（差分与失败路径） | 按 §3 R13 原文补齐配额、DML 执行后快照、最小复现文件与 20 个失败收集；或由控制器书面认可现有口径（总量 1,284 ≥ 1,000、D1–D10 保留、无忽略不一致） | 独立 QA + 控制器裁决 |
| 10.5 | R14 与 §3 R14（:491-517）的主要差异在入口名（见 10.1）与 oracle 独立性靠代码自证：定量项均已满足（steps=10000、writes 5539 ≥ 2000、reads 14042 ≥ 1000、rollbacks 948 ≥ 500、restarts 270 ≥ 20、每 100 步快照 100 次、同种子三次重放、≥3 个并发历史且从 `0x140E1001` 确定性派生、只读事务内写入报 `ReadOnlyTransaction`，:3071-3081）；未独立复核的是“历史检查器逐条断言超时事务不产生效果、最终状态等于逐事务串行应用模型” | 阅读 `tests/v1_concurrency_acceptance.rs:3397`（历史种子派生）、状态机与历史检查器实现 | 由独立 QA 以不依赖产品执行器的模型重算一遍，或给出逐条断言映射表 | 独立 QA（非阻塞，定量阈值已达） |
| 10.6 | R05 写偏斜口径经核对**不存在规格冲突**（本文初稿曾误述为冲突，已按 spec 原文更正）：§3 R05 场景 4（:265-267）的通过条件就是“仅一笔扣款生效、最终总额 ≥ 0”，实测 `deductions=1`、`final total=50` 与之完全一致；真正需要写清的是边界：单写者闩使 write skew 结构性不可能（:250 “不存在 MVCC/write skew；不实现共享到排他升级”），所以该用例是已声明模型的符合性检查，不是 SSI/MVCC 下的独立证据 | `r05_no_write_skew_between_two_deducting_sessions`（initial (1,100)/(2,100)） | 发布/隔离文档必须继续写明“serializable（允许串行写者）”口径（R05 原文括号内的例外）与未来引入 MVCC 时需重做本用例 | 文档（`docs/v1/isolation-and-limits.md`）/控制器确认 |
| 10.7 | SQL 能力边界（冻结 grammar 决定，非缺陷，但必须写清）：不支持逗号交叉连接、不支持 FROM 子查询（派生表）、不支持无 FROM 的 `SELECT`、不支持 `ORDER BY` 引用输出别名、单条 `-c` 只接受一条语句、相关子查询报 `Unsupported`、不支持 `INSERT OR IGNORE/REPLACE`、`NULLS FIRST/LAST`、表达式索引、`DROP COLUMN`、窗口/CTE/UNION | `geekdb v1 $D -c "SELECT a, b FROM t1, t2"` → `syntax error: expected exactly one statement`；`-c "SELECT 1"` → `syntax error: expected keyword FROM`；`-c "SELECT SUM(price) AS total FROM parts ORDER BY total DESC"` → `unknown column: total` | 文档需把这些汇总成显式边界清单：`docs/v1/quickstart.md` 第 4 节只写了小表索引代价，`docs/v1/isolation-and-limits.md` 只覆盖隔离/并发限制，均未汇总 v1 CLI/SQL 语法边界 | 产品/文档（可选增强由控制器排期） |
| 10.8 | 第一轮 CLI 样本因写法越界产生过 2 条“假失败”（`ORDER BY` 用输出别名、逗号 FROM） | `40_cli_samples.log` 可见 | 已在第二轮以合法写法复测通过；记录以避免后续误读为引擎缺陷 | 已闭环（本文记录） |
| 10.9 | 并发/会话能力只在**单进程多线程**下验证（8 会话 = 8 OS 线程），跨进程只验证 `DatabaseBusy` 排他锁 | `r05_*`、`r06_eight_session_stress_*` 使用 `std::thread`；CLI 第二进程报 busy | 需求 R05/R06 字面为“多会话/第二进程”，当前实现符合“单进程内多会话 + 跨进程排他”；若要求多进程共享读写，属产品级变更 | 控制器（确认 v1 是单写者进程内并发模型） |
| 10.10 | `Cargo.toml` 版本仍为 `0.1.0`，未标记 v1 轮 | `grep version Cargo.toml` | 发布前由编排器决定是否升版本 | 编排器 |
| 10.11 | v0.1 引擎不拒绝 v1 目录（`Database::open` 会把 v1 的 `data.gdb` 当空库覆盖） | 代码路径 `src/storage.rs` 的 v0.1 open 无 `format_version` 守卫 | 文档已写明“单向共存、勿用 v0.1 打开 v1 目录”；若需硬拒绝应作为后续增强 | 控制器（发布说明必须包含该限制） |
| 10.12 | 备份流程中“`data.gdb + wal/` 一起拷贝可恢复全部已提交事务”只在 WAL **空闲**（进程已关闭）时验证 | `backup_and_restore()` 在数据库关闭后拷贝 | 未验证运行中热备份的原子性 | 独立 QA（如需热备份能力，另立需求） |
| 10.13 | release 构建告警：`v1_buffer` 存在 dead-code 告警；`tests/` 存在 18–22 行告警（如 never-read fields） | `cargo check --all-targets --features failpoints`（`55_check_failpoints.log`） | 不影响判定；发布前建议清理，`src/` 已为 0 告警 | 内核开发/QA（非阻塞） |
| 10.14 | 验收状态未回写：`spec/v1/acceptance-map.md` 的 R01–R16 与 §11 全部仍为“未验证”，M1–M4 为 `pending` | 读该文件 | 只有集成控制器可改写；本文不代填 | 控制器 / 编排器 |
| 10.15 | **`ORDER BY` 生成的 Sort 节点挡住 `LIMIT`，且与索引序一致时的冗余 Sort 未被消除**：`WHERE pk > ? ORDER BY pk LIMIT n` 会读完边界之后的全部行才截断（索引 seek 本身正确），整轮 keyset 分页代价近似二次——这解释了 R01 冻结存储入口的 `total_pages_read=8,173,395`（库文件只有 181,430 页） | 实测日志 `target/validate/62_limit_pushdown_probe.log`（脚本 `target/validate/run_limit_probe.sh`，19:20:31–19:21:38，20,000 行表）：`WHERE id > 100 ORDER BY id LIMIT 5` → `pages_read=481 rows_visited=19900 rows_returned=5`；`WHERE id > 19000 ORDER BY id LIMIT 5` → `rows_visited=1000`；`WHERE id > 19990 LIMIT 5`（无 ORDER BY）→ `rows_visited=5`；`SELECT id FROM t ORDER BY id LIMIT 5`（无 WHERE）→ `rows_visited=20000`；`EXPLAIN` 显示 `Limit → Sort keys=[s0.c0 ASC] → Project → Filter → IndexScan index=PRIMARY_KEY start=Excluded(0x0380000000000005dc)` | R01/R02/R08/R11/R15 的冻结阈值均不禁止该行为（本轮全部 exit 0，未降低任何断言），但属可测量的性能缺陷：期望在 `ORDER BY` 与索引序一致时消除 Sort，或把 Limit 下推到 IndexScan；修复前文档不应宣称 keyset 分页廉价（注：无 `ORDER BY` 时按主键序返回只是本轮观察，冻结规格未承诺该顺序，不能当产品保证） | 内核开发（优化器/性能）；非阻塞，建议列入后续 |
| 10.16 | 不支持关键字的错误文案易误读：`BETWEEN` 不在冻结 v1 grammar（`spec/v1/sql.md:38-41` 的 `expr/or_expr/and_expr/not_expr` 无 BETWEEN），但 CLI 报的是“多语句/尾部残留”，而不是“不支持该语法”或指出失败 token | 实测日志 `target/validate/62_limit_pushdown_probe.log`（200 行小表）：`-c "SELECT id FROM u WHERE id BETWEEN 50 AND 60"` → `error: -c: syntax error: expected exactly one statement: found trailing input or additional statements`；`BETWEEN … AND … LIMIT 3` 同错；可行写法 `WHERE id >= 50 AND id <= 60` → 正常返回 11 行 | 期望报出失败 token 或 `unsupported: BETWEEN`；文档应给出 `>=/AND/<=` 替代写法。属错误信噪比/文档问题，不改变判定 | 内核开发/CLI + 文档（非阻塞） |
| 10.17 | 固定种子登记表（`spec/v1/independent-acceptance.md` §4 :585-606）与源码不完全一致：R13 登记主种子 `0x5EED2026`，实现用 `0x5EED_1234_ABCD_0001`（`tests/v1_sql_acceptance.rs:983`），而登记要求“任何变更需在本文与测试中同步记录”（现有文档只记了实现值，未标为偏差）；R07–R12 登记种子 `0x07070007`…`0x0C0C000C` 与 R16 `0x10100010` 在 `tests/`、`src/` 里完全找不到（这些用例改用完整手写的固定 fixture，无 RNG） | `grep -rn '5EED2026\|0707.0007\|0B0B.000B\|1010.0010' tests/ src/` → 0 命中；而 R01/R02/R03/R04/R05/R06/R14/R15 的登记种子逐个命中（`tests/common/mod.rs:34,39,46,50`、`tests/v1_recovery.rs:R04_SEED_BASE`、`tests/v1_concurrency_acceptance.rs:49,51,53,55`、`tests/v1_storage_acceptance.rs:76,84,100,118`） | 要么把实现种子回写到验收登记（需控制器改冻结文件），要么由控制器判定“固定 fixture 等价于种子化生成”；本文不自行认定 | 控制器 / 独立 QA |

---

## 11. 证据索引与复现

| 内容 | 路径 |
|---|---|
| 统一验收入口日志（含 16 项） | `target/validate/01_product_acceptance.log` |
| 每项 spawn 的完整命令/退出码/输出 | `target/product-acceptance-evidence/R01…R16-*.log`（20 个文件） |
| 本轮快照（防止后续运行覆盖） | `target/snapshot-run1/validate/` + `evidence/`、`target/snapshot-run2/evidence/` + `60_full_default_dev.log`、`target/snapshot-run3/validate/`（61/62 号日志与探针脚本） |
| 冻结命令与组件/QA 日志 | `target/validate/{00,02,03,04,05,10..27,28,29,30,31,34,50..55,60,61}_*.log` |
| CLI/示例实测 | `target/validate/{40,41,42}_*.log`、`run_samples*.sh` |
| 10.15 / 10.16 专项探针（LIMIT 下推、BETWEEN 文案） | `target/validate/62_limit_pushdown_probe.log`、脚本 `target/validate/run_limit_probe.sh`（exit 0，19:20:31–19:21:38） |
| 批次驱动脚本 | `target/validate/run_batch_d.sh`（含每步 BEGIN/END 时间戳与退出码） |

复现（同一 HEAD）：

```sh
cd /root/multi-agent-db/workspaces/1a2d9c982a3a
cargo build --release --all-targets --features failpoints
cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture
cargo test --release --test v1_storage_acceptance
cargo test --release --test v1_perf -- --ignored --nocapture
cargo test --release --test v1_resource_acceptance -- --test-threads=1 --nocapture
cargo test --release --test v1_storage_acceptance r01_ -- --test-threads=1 --nocapture
cargo test --test v1_recovery --features failpoints
cargo test --test v1_btree
cargo test --test v1_wal --test v1_checkpoint
cargo test --test v1_catalog --test v1_constraints
cargo test --test v1_subquery --test v1_binder
cargo run --release --example orders_inventory
sh target/validate/run_limit_probe.sh   # 10.15 / 10.16 探针（需先 cargo build --release）
```

> `target/` 与 `target/product-acceptance-evidence/` 为构建产物（gitignore），
> 评审时请按上面的命令重新生成；本文引用的数值来自 2026-12-03 17:58–19:00 +0800 的运行。
> 已知覆盖风险：`product-acceptance-evidence/` 目录名只含需求编号，每次 harness 运行会重建，
> 所以 17:58 独立运行的逐文件证据已被 18:44 全量运行覆盖；本文引用该目录时均以
> `target/snapshot-run1/evidence/` 为准，且只写入磁盘上仍可核对的数字。

---

## 12. 结论与移交

1. 在 HEAD `a6874a0` 上，**R01–R16 全部有实际执行过的验证证据，未发现失败项**；
   硬门槛（R01 峰值 RSS、R02 页数比、R03 单行更新 WAL 增量、R04 崩溃矩阵、
   R05/R06 并发与生命周期、R13 ≥1000 差分用例、R14 ≥10,000 步、R15 release 三轮）
   均以实测数字满足。
2. 本文**不声明产品验收通过**：第 10 节的 17 项缺口中，10.1 / 10.2 / 10.9 / 10.10 / 10.14 / 10.17
   需要集成控制器或编排器决策，10.4 / 10.5 / 10.12 需要独立 QA 补齐，10.3 属既定边界，
   10.6 / 10.7 / 10.11 属文档与发布说明义务，10.13 / 10.15 / 10.16 非阻塞
   （10.15 为已实测确认的分页性能语义，需写进文档或列入后续优化）。
3. `spec/v1/acceptance-map.md` 的状态列与 M1–M4 门未由本轮改动；
   如接受等价入口，请由控制器改写并在其中引用本文件。
4. 保留成果轮（`324ab7a`）仅新增本文件；返修轮（本提交）修复 `src/v1/planner.rs`、
   `src/v1/executor.rs` 的 DML 全表扫描并更新本文件，未修改 `tests/`、`spec/`，
   未合并、未推送。

---

## 13. 返修轮：`--all-targets --features failpoints` 超时修复与复核（HEAD `60c7bc2`）

### 13.1 现象与根因

- 现象：`cargo test --all-targets --features failpoints` 在 900 s 上限内无法完成。
  单独跑 `cargo test --release --test v1_storage_acceptance --features failpoints`
  （R01/R02/R03 的冻结存储入口）约 333 s，其中 R02 用 100,000 行表反复
  DELETE 2,000 行 + 重插 2,000 行，约 6,000 次按主键单行 DELETE。
- 根因：`src/v1/executor.rs::execute_write` 的 UPDATE/DELETE 对行树调用
  `btree::range(..., Bound::Unbounded, Bound::Unbounded, ...)`，无论 `WHERE` 是否给出
  主键条件都全表扫描整棵主键树，之后才做谓词过滤。R02 的每次 `DELETE WHERE pk = ?`
  因此都要遍历约 10 万行，累计数亿行访问。
- 修复：`src/v1/planner.rs` 新增 `dml_row_scan_bounds`，复用索引选择器同源的
  `choose_index(table, 0(主键列), conjuncts, params)`：主键等值 → 单点范围；
  主键区间 → 上/下界；否则回退 `Unbounded`。`executor.rs` 把该范围传给
  `btree::range`，谓词仍作为残余条件在收窄后的每一行上完整求值。niladic 校验、
  类型回退、二级索引谓词、NULL、参数类型不匹配等不可收窄情形全部退回全表扫描，
  语义与修复前完全一致。

### 13.2 修复后规定命令与结果

```sh
cd /root/multi-agent-db/workspaces/b9a1ff9a11ef
time cargo test --all-targets --features failpoints
# EXIT_CODE=0；挂钟 real 6m36.8s（user 4m33.2s / sys 1m15.9s），< 900 s
```

- 38 个 `test result: ok`、0 failed；4 ignored（`v1_perf` 的 `--ignored` 用例）。
- `product_acceptance` target：16 passed / 0 failed，libtest 102.38 s；R01–R15 每项真实
  spawn release+failpoints 子进程，R16 六组检查 + 干净源码树 `cargo build --release`
  子构建全部 exit 0。
- 日志：`/tmp/alltargets-committed.log`（构建产物，不入库）；每项 spawn 证据
  `target/product-acceptance-evidence/Rxx-*.log`，R15 EVIDENCE 行印的
  `git_sha=60c7bc21577b6ebd6a697c92e62fca15287aab93` 与本次修复提交一致。

### 13.3 逐项复核（本返修轮）

| 编号 | 本轮实际命令 | 退出码 | 结果 | 本轮证据 |
|---|---|---|---|---|
| R01 | `product_acceptance::req_r01` → spawn `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r01_` | 0 | 2 passed / 54.27 s；peak_rss_kib=43984、reopen_peak_rss_kib=66084 < 上限 131072 KiB | `R01-*.log` |
| R02 | spawn `v1_resource_acceptance r02_` + `v1_storage_acceptance r02_` | 0 | 存储入口 2 passed / 24.35 s（修复前 333 s）；100k 装载 14.54 s；删除/重插 freelist 298→0、页账自洽 | `R02-*v1_storage_acceptance-*.log`、`R02-*v1_resource*.log` |
| R03 | spawn `v1_resource_acceptance r03_` + `v1_storage_acceptance r03_` | 0 | 存储入口 2 passed / 9.28 s；单行更新 WAL delta 4,140 B < 1 MiB；自动检查点峰值 3,382,780 B 有界 | `R03-*v1_storage*.log`、`R03-*v1_resource*.log` |
| R04 | spawn `cargo test --release --test v1_recovery --features failpoints -- --test-threads=1 --nocapture r04_` | 0 | 3 passed / 47.99 s；120 次真实子进程 abort 全恢复 | `R04-*.log` |
| R05 | spawn `v1_concurrency_acceptance r05_` | 0 | 5 passed / 5.82 s（脏读/活动读者/丢失更新/写偏斜/串行历史） | `R05-*.log` |
| R06 | spawn `v1_concurrency_acceptance r06_` | 0 | 8 passed / 5.35 s（锁超时/生命周期/资源上限/8 会话压力） | `R06-*.log` |
| R07–R11 | spawn `v1_sql_acceptance r07_ … r11_` | 0 | 各 1 passed（模式约束/JOIN/聚合整形/子查询/EXPLAIN 下推） | `R07…R11-*.log` |
| R12 | spawn `v1_sql_acceptance r12_` + `v1_public_api` 4 具名 + `cargo run --release --example orders_inventory` | 0 | sql 1 passed；public_api 逐名断言全 ok（同名截断只保留最后一条日志）；示例 OK | `R12-*.log` |
| R13 | spawn `v1_sql_acceptance r13_`（python3 3.12.3 差分） | 0 | 1 passed / 0.18 s | `R13-*.log` |
| R14 | spawn `v1_concurrency_acceptance r14_` | 0 | 2 passed；state machine steps=10000；3 个固定种子并发历史重放 | `R14-*.log` |
| R15 | spawn `v1_resource_acceptance r15_` | 0 | 2 passed / 35.23 s；release 三轮 100k 工作负载；peak_rss_kib=33056 / 上限 131072 | `R15-*.log` |
| R16 | `product_acceptance::req_r16` 六组 + 干净源码树 `cargo build --release` | 0 | 空源码构建 5.62 s；迁移/备份/格式/WAL 版本/CLI 往返全通过 | `R16-empty-build-*.log` |
| 全量回归 | `cargo test --all-targets --features failpoints` | 0 | 38 ok / 0 failed / 4 ignored，挂钟 396.8 s | `/tmp/alltargets-committed.log`（不入库） |

> 本轮证据目录由本返修运行重建（20 个文件，`target/product-acceptance-evidence/`），
> 评审时可用 13.2 的命令重新生成。`R07…R11-*.log`、`R13-*.log` 均
> `test result: ok. 1 passed` 且退出码 0。

### 13.4 未覆盖风险（与原第 10 节一致，不因本修复降级）

第 10 节的 17 项缺口逐条保持原状；本修复只关掉“900 s 全量超时”这个执行造价问题，
不改变 R01–R16 的任何阈值断言，也不改变验收状态（仍由控制器/编排器标记）。此外本
修复自身引入以下需记录（但不改变判定）的边界：

- `dml_row_scan_bounds` 只用**主键**列收窄 DML 行树扫描；二级索引上的等式
  `WHERE`（如 `DELETE FROM t WHERE idx_col = ?`）仍全表扫描，属后续优化（正确性不受影响，
  残余谓词仍逐行求值）。
- 收窄范围复用 `choose_index` 的类型编码逻辑；对 NULL 主键、参数类型不匹配等会退回
  `Unbounded` 全表扫描，语义与修复前完全一致。
- 本修复不涉及 10.15 的 `ORDER BY`+Sort 挡住 `LIMIT` 的分页性能问题，那是正交优化点。
