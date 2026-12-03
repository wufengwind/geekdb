# GeekDB v1 产品轮最终验证记录（R01–R16）

> **当前恢复子任务 4（交接 `ff81bd3d4ef5`；本汇总节为本次实测与核对）**
> - 交接执行编号：`ff81bd3d4ef5`；恢复次数：0；监督轮次：1。
> - 工作区：`/root/multi-agent-db/workspaces/ece4254a6809`；分支：`task/ece4254a6809`。
> - 开始验证时的真实 HEAD（验证对象）：`0b4788934d59b7a29f4ad69ed2813808ef4287da`
>   （`docs(v1): reconcile recovery 4 R01-R16 evidence`）；开始验证前工作树无未提交变更。
> - 交接指定集成提交 `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，无需 merge。
> - 本次只核对并更新本文档；未修改 `src/`、`tests/` 或冻结 `spec/`，未操作 main、未推送。

## 恢复子任务 4（ff81bd3d4ef5）：本轮统一入口与证据逐项核对

### 1. 本轮实际执行的统一入口

编译与运行分开执行；运行命令没有追加测试名过滤、`--ignored` 或 `--nocapture`。两条命令均以
`/usr/bin/time` 计时，并通过 `tee` 保存合并后的 stdout/stderr；shell 启用 `pipefail`。

| 顺序 | 实际命令 | 退出码 | 本轮实际结果与原始日志 |
|---|---|---|---|
| 1 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints --no-run` | **0**（`EXIT_CODE=0`） | Cargo ``Finished `release` profile [optimized] target(s) in 5.36s``，外部挂钟 **5.37 s**；`target/validate/recovery-4-product-acceptance-build.log` |
| 2 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | **0**（`EXIT_CODE=0`） | `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，libtest **303.78 s**，外部挂钟 **303.81 s**；`target/validate/recovery-4-product-acceptance.log` |

第二条命令的顶层输出逐一列出 R01–R16 对应的 16 个 `req_rNN_... ... ok`，编号连续、无缺失、
无重复，顶层没有 ignored 或 filtered out。下文表格中的顶层结果均直接取自这次输出，不引用历史轮次
替代本轮实测。

需要区分两层计数：统一入口顶层是 **0 filtered out**；harness 为各项选择独立 QA 用例而真实 spawn
的子命令带有固定 filter，因此子日志会如实显示非零 `filtered out`。下表逐项保留这些原始计数，不把
子进程描述成全 target 无过滤运行，也不把被过滤的其他用例算作本轮通过。

### 2. R01–R16 顶层结果与子日志对照表

表中子进程测试命令的共同形式为
`cargo test --release --test <target> --features failpoints -- --test-threads=1 --nocapture <filter>`；
“target / filter”列给出每条的替换值。证据文件均位于 `target/product-acceptance-evidence/`，表内写
实际 basename；所有列出日志的 `exit` 头字段均为 **`exit status: 0`**。`P/F/I/M/O` 依次表示日志原样
报告的 passed / failed / ignored / measured / filtered out。

| 需求 | 本轮统一入口实际测试名 → 顶层结果 | 本轮子进程 target / filter → 日志实测汇总 | 本轮实际证据文件 basename |
|---|---|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` → **ok** | `v1_resource_acceptance` / `r01_` → **P/F/I/M/O = 2/0/0/0/4**，49.43 s（含实际匹配到的 `r01_resource_child`） | `R01-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` → **ok** | `v1_resource_acceptance` / `r02_` → **1/0/0/0/5**，9.42 s；<br>`v1_storage_acceptance` / `r02_` → **2/0/0/0/9**，21.55 s | `R02-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`R02-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` → **ok** | `v1_resource_acceptance` / `r03_` → **1/0/0/0/5**，4.96 s；<br>`v1_storage_acceptance` / `r03_` → **2/0/0/0/9**，7.39 s | `R03-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`R03-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R04 | `req_r04_crash_and_corruption_recovery` → **ok** | `v1_recovery` / `r04_` → **3/0/0/0/0**，45.04 s（含实际匹配到的 `acc_r04_child`）；日志明确记录 6 边界 × 20 种子 = 120 次子进程 abort | `R04-cargo_test_--release_--test_v1_recovery_--features_failpoints_--_--test-threads_1_--nocapture_r0.log` |
| R05 | `req_r05_concurrent_sessions_and_isolation` → **ok** | `v1_concurrency_acceptance` / `r05_` → **5/0/0/0/11**，4.43 s | `R05-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R06 | `req_r06_conflict_and_resource_lifecycle` → **ok** | `v1_concurrency_acceptance` / `r06_` → **8/0/0/0/8**，3.97 s | `R06-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R07 | `req_r07_schema_and_constraints` → **ok** | `v1_sql_acceptance` / `r07_` → **1/0/0/0/6**，0.13 s | `R07-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R08 | `req_r08_relational_queries` → **ok** | `v1_sql_acceptance` / `r08_` → **1/0/0/0/6**，0.04 s | `R08-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R09 | `req_r09_grouping_and_result_shaping` → **ok** | `v1_sql_acceptance` / `r09_` → **1/0/0/0/6**，0.05 s | `R09-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R10 | `req_r10_subqueries_and_expressions` → **ok** | `v1_sql_acceptance` / `r10_` → **1/0/0/0/6**，0.05 s | `R10-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R11 | `req_r11_observable_optimizer` → **ok** | `v1_sql_acceptance` / `r11_` → **1/0/0/0/6**，0.09 s | `R11-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R12 | `req_r12_embedded_api_and_order_sample` → **ok** | `v1_sql_acceptance` / `r12_` → **1/0/0/0/6**，0.07 s；<br>`v1_public_api` 的 4 个具名 filter 均由本次顶层测试实际顺序执行并断言通过，但磁盘只保留最后一个 `data_and_indexes_survive_reopen_and_checkpoint` 日志（**1/0/0/0/32**，0.06 s），见下文碰撞限制；<br>`cargo run --release --example orders_inventory` → exit 0，输出 `orders_inventory example OK` | `R12-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log`<br>`R12-cargo_test_--release_--test_v1_public_api_--features_failpoints_--_--test-threads_1_--nocapture_.log`<br>`R12-orders-inventory-example-cargo_run_--release_--example_orders_inventory.log` |
| R13 | `req_r13_sql_differential_against_sqlite3` → **ok** | `v1_sql_acceptance` / `r13_` → **1/0/0/0/6**，0.21 s | `R13-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R14 | `req_r14_state_machine_and_concurrency_history` → **ok** | `v1_concurrency_acceptance` / `r14_` → **2/0/0/0/14**，102.36 s；日志记录 `steps=10000` 及 3 个固定种子并发历史 | `R14-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R15 | `req_r15_release_performance_and_resource_baseline` → **ok** | `v1_resource_acceptance` / `r15_` → **2/0/0/0/4**，31.89 s（含实际匹配到的 `r15_perf_child`）；日志记录 3 轮、100000 行及 `git_sha=0b4788934d59b7a29f4ad69ed2813808ef4287da` | `R15-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R16 | `req_r16_release_migration_backup_and_format` → **ok** | 顶层测试内六组检查实际执行；其中干净源码树 `cargo build --release` 另有独立证据，exit 0、5.25 s。六组内部检查没有各自的 libtest 汇总，本文不虚构子测试计数 | `R16-empty-build-cargo_build_--release.log` |

本轮日志中的关键规模与硬门槛也逐项复核：R01 为 180000 行、270000000 B 用户载荷、8 MiB 池、
91 个 keyset 页，峰值/重开扫描 RSS 为 44016/66084 KiB（上限 131072 KiB）；R02 为 100000 行、
1000 次点查，最坏 4 页对全扫 5074 页（0.079%）；R03 为 70000 行、105000000 B 基线，单行更新
WAL 增量 4140 B（上限 1048576 B）；R15 的 `git_sha` 与本次验证对象一致，peak RSS 为 31136 KiB。
这些数字只描述本轮日志实测，不改写历史轮次数字。

### 3. 一致性核对结论与本轮未覆盖风险

- 本轮共核对 **20 份**实际证据日志：18 份含 libtest `test result:`，另外 2 份是 R12 样例和 R16
  干净源码树构建。20 份头部退出状态均为 0；18 份 libtest 汇总均为非零 passed、0 failed、0 ignored。
  没有把 `filtered out` 数量写成通过数，也没有把 R01/R04/R15 中实际匹配到的 helper 用例漏出表格。
- 当前顶层 16 项全部 `ok`，只支持“HEAD `0b4788934d59b7a29f4ad69ed2813808ef4287da` 上本次
  统一入口通过”这一结论。本文仍不是产品验收或发布标记；既有冻结字面 target、独立 QA 细项、
  冷备份及其他历史缺口继续保留下文，仍需控制器/QA 裁决。
- **R12 证据文件碰撞仍在**：触发条件是 4 个 `v1_public_api` 长命令经 96 字符 slug 截断后得到同一
  文件名，后写日志覆盖先写日志；预期应为每个具名 filter 独立留存。当前磁盘只有最后一个用例日志，
  另外三个用例由本轮顶层 `ok` 及其顺序执行的 harness 断言支撑，不能宣称它们的独立日志仍存在。
- R04 本轮证据仍是独立子进程 `abort()` 的**进程中断**，不是真实掉电验证。
- 本子任务没有重跑 `cargo test --all-targets --features failpoints`、独立 `cargo build --release`
  或 `cargo test --release --test v1_perf -- --ignored --nocapture`。R12 的样例与 R16 的干净源码树
  构建是统一入口内部真实执行的子命令，不被冒记为上述独立命令。下述各恢复子任务的构建/全量结果
  属于其登记的历史验证对象，不改写成本次新增实测。
- 本轮未发生验收失败，未做实现修复；上述原始输出和证据目录均为 gitignore 产物，不提交到 Git。
  下方前次恢复子任务 4 及更早记录全部保留，仅改标为历史，避免与本次交接混淆。

---

> **恢复子任务 4 前次执行（历史实测，保留；非本次交接）**
> - 交接执行编号：`708bdc4e37f4`；恢复次数：0；监督轮次：1。
> - 工作区：`/root/multi-agent-db/workspaces/ff81bd3d4ef5`；分支：`task/ff81bd3d4ef5`。
> - 开始验证时的真实 HEAD（验证对象）：`7172db120ad5b11897f656ecf90e5e813d248898`
>   （`docs(v1): record recovery 3 final validation`）；开始验证前工作树无未提交变更。
> - 交接指定集成提交 `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，无需 merge。
> - 本次只核对并更新本文档；未修改 `src/`、`tests/` 或冻结 `spec/`，未操作 main、未推送。

## 恢复子任务 4 前次执行：统一入口输出与 R01–R16 证据逐项核对（历史记录）

### 1. 本轮实际执行的统一入口

编译与运行分开执行；运行命令没有追加测试名过滤、`--ignored` 或 `--nocapture`。为保留完整输出，
两条命令均以 `/usr/bin/time` 计时，并通过 `tee` 保存合并后的 stdout/stderr；shell 启用 `pipefail`。

| 顺序 | 实际命令 | 退出码 | 本轮实际结果与原始日志 |
|---|---|---|---|
| 1 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints --no-run` | **0**（`EXIT_CODE=0`） | Cargo ``Finished `release` profile [optimized] target(s) in 5.42s``，外部挂钟 **5.43 s**；`target/validate/recovery-4-product-acceptance-build.log` |
| 2 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | **0**（`EXIT_CODE=0`） | `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，libtest **283.22 s**，外部挂钟 **283.26 s**；`target/validate/recovery-4-product-acceptance.log` |

第二条命令的顶层输出逐一列出 R01–R16 对应的 16 个 `req_rNN_... ... ok`，编号连续、无缺失、
无重复，顶层没有 ignored 或 filtered out。下文表格中的顶层结果均直接取自这次输出，不引用历史轮次
替代本轮实测。

需要区分两层计数：统一入口顶层是 **0 filtered out**；harness 为各项选择独立 QA 用例而真实 spawn
的子命令带有固定 filter，因此子日志会如实显示非零 `filtered out`。下表逐项保留这些原始计数，不把
子进程描述成全 target 无过滤运行，也不把被过滤的其他用例算作本轮通过。

### 2. R01–R16 顶层结果与子日志对照表

表中子进程测试命令的共同形式为
`cargo test --release --test <target> --features failpoints -- --test-threads=1 --nocapture <filter>`；
“target / filter”列给出每条的替换值。证据文件均位于 `target/product-acceptance-evidence/`，表内写
实际 basename；所有列出日志的 `exit` 头字段均为 **`exit status: 0`**。`P/F/I/M/O` 依次表示日志原样
报告的 passed / failed / ignored / measured / filtered out。

| 需求 | 本轮统一入口实际测试名 → 顶层结果 | 本轮子进程 target / filter → 日志实测汇总 | 本轮实际证据文件 basename |
|---|---|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` → **ok** | `v1_resource_acceptance` / `r01_` → **P/F/I/M/O = 2/0/0/0/4**，48.60 s（含实际匹配到的 `r01_resource_child`） | `R01-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` → **ok** | `v1_resource_acceptance` / `r02_` → **1/0/0/0/5**，9.37 s；<br>`v1_storage_acceptance` / `r02_` → **2/0/0/0/9**，21.54 s | `R02-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`R02-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` → **ok** | `v1_resource_acceptance` / `r03_` → **1/0/0/0/5**，4.92 s；<br>`v1_storage_acceptance` / `r03_` → **2/0/0/0/9**，7.29 s | `R03-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`R03-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R04 | `req_r04_crash_and_corruption_recovery` → **ok** | `v1_recovery` / `r04_` → **3/0/0/0/0**，43.90 s（含实际匹配到的 `acc_r04_child`）；日志明确记录 6 边界 × 20 种子 = 120 次子进程 abort | `R04-cargo_test_--release_--test_v1_recovery_--features_failpoints_--_--test-threads_1_--nocapture_r0.log` |
| R05 | `req_r05_concurrent_sessions_and_isolation` → **ok** | `v1_concurrency_acceptance` / `r05_` → **5/0/0/0/11**，4.43 s | `R05-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R06 | `req_r06_conflict_and_resource_lifecycle` → **ok** | `v1_concurrency_acceptance` / `r06_` → **8/0/0/0/8**，3.80 s | `R06-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R07 | `req_r07_schema_and_constraints` → **ok** | `v1_sql_acceptance` / `r07_` → **1/0/0/0/6**，0.13 s | `R07-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R08 | `req_r08_relational_queries` → **ok** | `v1_sql_acceptance` / `r08_` → **1/0/0/0/6**，0.04 s | `R08-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R09 | `req_r09_grouping_and_result_shaping` → **ok** | `v1_sql_acceptance` / `r09_` → **1/0/0/0/6**，0.05 s | `R09-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R10 | `req_r10_subqueries_and_expressions` → **ok** | `v1_sql_acceptance` / `r10_` → **1/0/0/0/6**，0.05 s | `R10-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R11 | `req_r11_observable_optimizer` → **ok** | `v1_sql_acceptance` / `r11_` → **1/0/0/0/6**，0.10 s | `R11-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R12 | `req_r12_embedded_api_and_order_sample` → **ok** | `v1_sql_acceptance` / `r12_` → **1/0/0/0/6**，0.07 s；<br>`v1_public_api` 的 4 个具名 filter 均由本次顶层测试实际顺序执行并断言通过，但磁盘只保留最后一个 `data_and_indexes_survive_reopen_and_checkpoint` 日志（**1/0/0/0/32**，0.05 s），见下文碰撞限制；<br>`cargo run --release --example orders_inventory` → exit 0，输出 `orders_inventory example OK` | `R12-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log`<br>`R12-cargo_test_--release_--test_v1_public_api_--features_failpoints_--_--test-threads_1_--nocapture_.log`<br>`R12-orders-inventory-example-cargo_run_--release_--example_orders_inventory.log` |
| R13 | `req_r13_sql_differential_against_sqlite3` → **ok** | `v1_sql_acceptance` / `r13_` → **1/0/0/0/6**，0.20 s | `R13-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R14 | `req_r14_state_machine_and_concurrency_history` → **ok** | `v1_concurrency_acceptance` / `r14_` → **2/0/0/0/14**，87.14 s；日志记录 `steps=10000` 及 3 个固定种子并发历史 | `R14-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R15 | `req_r15_release_performance_and_resource_baseline` → **ok** | `v1_resource_acceptance` / `r15_` → **2/0/0/0/4**，28.92 s（含实际匹配到的 `r15_perf_child`）；日志记录 3 轮、100000 行及 `git_sha=7172db120ad5b11897f656ecf90e5e813d248898` | `R15-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R16 | `req_r16_release_migration_backup_and_format` → **ok** | 顶层测试内六组检查实际执行；其中干净源码树 `cargo build --release` 另有独立证据，exit 0、5.22 s。六组内部检查没有各自的 libtest 汇总，本文不虚构子测试计数 | `R16-empty-build-cargo_build_--release.log` |

### 3. 一致性核对结论与本轮未覆盖风险

- 本轮共核对 **20 份**实际证据日志：18 份含 libtest `test result:`，另外 2 份是 R12 样例和 R16
  干净源码树构建。20 份头部退出状态均为 0；18 份 libtest 汇总均为非零 passed、0 failed、0 ignored。
  没有把 `filtered out` 数量写成通过数，也没有把 R01/R04/R15 中实际匹配到的 helper 用例漏出表格。
- 当前顶层 16 项全部 `ok`，只支持“HEAD `7172db120ad5b11897f656ecf90e5e813d248898` 上本次
  统一入口通过”这一结论。本文仍不是产品验收或发布标记；既有冻结字面 target、独立 QA 细项、
  冷备份及其他历史缺口继续保留下文，仍需控制器/QA 裁决。
- **R12 证据文件碰撞仍在**：触发条件是 4 个 `v1_public_api` 长命令经 96 字符 slug 截断后得到同一
  文件名，后写日志覆盖先写日志；预期应为每个具名 filter 独立留存。当前磁盘只有最后一个用例日志，
  另外三个用例由本轮顶层 `ok` 及其顺序执行的 harness 断言支撑，不能宣称它们的独立日志仍存在。
- R04 本轮证据仍是独立子进程 `abort()` 的**进程中断**，不是真实掉电验证。
- 本子任务没有重跑 `cargo test --all-targets --features failpoints`、独立 `cargo build --release`
  或 `cargo test --release --test v1_perf -- --ignored --nocapture`。R12 的样例与 R16 的干净源码树
  构建是统一入口内部真实执行的子命令，不被冒记为上述独立命令。下述恢复子任务 3 的构建/全量结果
  属于其登记的历史验证对象，不改写成本次新增实测。
- 本轮未发生验收失败，未做实现修复；上述原始输出和证据目录均为 gitignore 产物，不提交到 Git。

---

> **恢复子任务 3（历史实测，保留）**
> - 交接执行编号：`b4209dd7cb3b`；恢复次数：0；监督轮次：1。
> - 工作区：`/root/multi-agent-db/workspaces/708bdc4e37f4`
> - 分支：`task/708bdc4e37f4`（未合并、未推送、未操作 main）。
> - 开始验证时的真实 HEAD（验证对象）：`8b3e7cf8d00968817e6b67b08ea36c4c88696786`
>   （`docs(v1): record current R01-R16 acceptance evidence`）；开始验证前工作树无未提交变更。
> - 交接指定集成提交 `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，无需 merge。
> - 本次只更新本文档；未修改 `src/`、`tests/` 或冻结 `spec/`。

## 恢复子任务 3：规定最终验证汇总

以下两条命令在当前验证对象上**分别、按顺序执行**；Cargo 子命令及参数与规定完全一致，
未给全量测试命令追加过滤、`--ignored` 或 `--nocapture` 参数。仅为留存完整输出而合并
stdout/stderr 并通过 `tee` 落盘，shell 启用 `pipefail` 保留 Cargo 的失败退出码。

| 顺序 | 规定命令 | 实际退出码 | 实测结果 |
|---|---|---|---|
| 1 | `cargo build --release` | **0** | ``Finished `release` profile [optimized] target(s) in 5.76s`` |
| 2 | `cargo test --all-targets --features failpoints` | **0** | 编译阶段 ``Finished `test` profile [optimized + debuginfo] target(s) in 14.58s``；38 个 `test result:` 汇总行均为 `ok` |

第二条命令的 38 个 libtest 汇总行逐项相加，实际总计为：

```text
summaries=38 passed=622 failed=0 ignored=4 measured=0 filtered_out=0
```

即 **622 passed / 0 failed / 4 ignored**。其中：

- `product_acceptance`：`16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，
  finished in **111.49s**。
- 4 个 ignored 全部来自 `v1_perf`：`r15_performance_baseline`、`r15_reassert_r01`、
  `r15_reassert_r02`、`r15_reassert_r03`；该 target 本次默认全量汇总为
  `2 passed; 0 failed; 4 ignored`。这些 ignored **没有计入 passed，也没有被改写为已运行**；
  本子任务未额外执行其专用 `--ignored` 命令。
- 38 个汇总行中有 3 个零测试 target（`src/main.rs` 与两个 example 测试载体），均为
  `0 passed; 0 failed`；其余 35 个汇总行均有实际 passed 用例。全量输出中的既有测试编译
  warning 不影响上述 exit 0，但仍属于历史记录中的后续清理项。

本次原始输出分别保存在 gitignore 产物
`target/validate/recovery-3-build-release.log` 与
`target/validate/recovery-3-all-targets-failpoints.log`，不提交到 Git。
本汇总只证明上述两条规定命令在 HEAD `8b3e7cf8d00968817e6b67b08ea36c4c88696786`
上实际 exit 0 及相应计数；不替代 R01–R16 独立验收，不消除下方登记的历史缺口与未覆盖风险，
也不单方面宣称产品完成或可以发布。

---

> **恢复子任务 2（历史实测，保留）**
> - 交接执行编号：`20a3173df949`；恢复次数：0；监督轮次：1。
> - 工作区：`/root/multi-agent-db/workspaces/b4209dd7cb3b`
> - 分支：`task/b4209dd7cb3b`（未合并、未推送、未操作 main）
> - 开始验证时的真实 HEAD（验证对象）：`50564fd9e63050b7040dd65753a9c27467115eb1`
>   （`docs(v1): record independent R01-R16 acceptance verification`）。
> - 开始验证前 `git status --short` 无输出；本次只更新本文档，不修改 `src/`、`tests/` 或冻结 `spec/`。
> - 旧记录中的 `9a96444a7c1a5f5d9b0320729d038d4bc449e31a` 仅是更早历史轮次的验证对象，不是本次 HEAD。
> - 本文只是实际验证记录，不是产品验收或发布标记；产品验收标记仍由编排器/集成控制器负责。

## 本次独立验证：统一产品验收入口

### 1. 单独编译（先执行）

```sh
/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints --no-run
```

实际结果：**exit 0**（`EXIT_CODE=0`）；Cargo 报告
``Finished `release` profile [optimized] target(s) in 5.44s``，外部挂钟计时为 **5.46 s**
（`WALL_SECONDS=5.46`）；生成 `tests/product_acceptance.rs` 的 release 测试可执行文件。
该步骤与下面的运行步骤分开执行、分开记录。

### 2. 单独串行运行（不加 `--nocapture`）

```sh
/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints -- --test-threads=1
```

实际结果：**exit 0**（`EXIT_CODE=0`）；`/usr/bin/time` 实测外部挂钟时间为
**303.82 s（5m3.82s，`WALL_SECONDS=303.82`）**，libtest 汇总内部耗时为 **303.79 s**。完整汇总行：

```text
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 303.79s
```

本次捕获窗口中逐项出现的真实测试名与结果如下（16 项全部 `ok`，没有过滤、忽略或失败）：

| 需求 | 本次统一入口的实际测试名 → 结果 | 本次生成的精确子进程证据路径 |
|---|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` → **ok** | `target/product-acceptance-evidence/R01-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` → **ok** | `target/product-acceptance-evidence/R02-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`target/product-acceptance-evidence/R02-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` → **ok** | `target/product-acceptance-evidence/R03-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log`<br>`target/product-acceptance-evidence/R03-cargo_test_--release_--test_v1_storage_acceptance_--features_failpoints_--_--test-threads_1_--no.log` |
| R04 | `req_r04_crash_and_corruption_recovery` → **ok** | `target/product-acceptance-evidence/R04-cargo_test_--release_--test_v1_recovery_--features_failpoints_--_--test-threads_1_--nocapture_r0.log` |
| R05 | `req_r05_concurrent_sessions_and_isolation` → **ok** | `target/product-acceptance-evidence/R05-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R06 | `req_r06_conflict_and_resource_lifecycle` → **ok** | `target/product-acceptance-evidence/R06-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R07 | `req_r07_schema_and_constraints` → **ok** | `target/product-acceptance-evidence/R07-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R08 | `req_r08_relational_queries` → **ok** | `target/product-acceptance-evidence/R08-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R09 | `req_r09_grouping_and_result_shaping` → **ok** | `target/product-acceptance-evidence/R09-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R10 | `req_r10_subqueries_and_expressions` → **ok** | `target/product-acceptance-evidence/R10-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R11 | `req_r11_observable_optimizer` → **ok** | `target/product-acceptance-evidence/R11-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R12 | `req_r12_embedded_api_and_order_sample` → **ok** | `target/product-acceptance-evidence/R12-cargo_test_--release_--test_v1_public_api_--features_failpoints_--_--test-threads_1_--nocapture_.log`<br>`target/product-acceptance-evidence/R12-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log`<br>`target/product-acceptance-evidence/R12-orders-inventory-example-cargo_run_--release_--example_orders_inventory.log` |
| R13 | `req_r13_sql_differential_against_sqlite3` → **ok** | `target/product-acceptance-evidence/R13-cargo_test_--release_--test_v1_sql_acceptance_--features_failpoints_--_--test-threads_1_--nocapt.log` |
| R14 | `req_r14_state_machine_and_concurrency_history` → **ok** | `target/product-acceptance-evidence/R14-cargo_test_--release_--test_v1_concurrency_acceptance_--features_failpoints_--_--test-threads_1_.log` |
| R15 | `req_r15_release_performance_and_resource_baseline` → **ok** | `target/product-acceptance-evidence/R15-cargo_test_--release_--test_v1_resource_acceptance_--features_failpoints_--_--test-threads_1_--n.log` |
| R16 | `req_r16_release_migration_backup_and_format` → **ok** | `target/product-acceptance-evidence/R16-empty-build-cargo_build_--release.log` |

harness 自身真实 spawn 各 release+failpoints 子测试，拒绝零测试、过滤或失败，并将每个子进程的命令、
退出码、stdout/stderr 写入上述证据目录。本次运行后目录中有 20 个日志文件，已逐一核对其
`requirement`、`command`、`exit` 头字段，均为 `exit status: 0`；`target/` 是 gitignore 产物，不提交。
统一入口的紧凑输出保留了全部 16 个 `test req_rNN_... ... ok` 行，不再依赖被截断的
`--all-targets` 输出或文字声明代替运行记录。

### 3. 本次未覆盖风险与边界

- R04 验证仍是独立子进程 `abort()` 的进程中断边界，**不是真实掉电验证**。
- 本次没有借统一入口把缺失的冻结字面 target 名伪装成字面通过；历史记录第 8 节登记的命名、
  独立 QA 细项、冷备份及其他限制仍需控制器/QA 裁决。
- R12 多个长子命令的证据文件仍存在 slug 截断碰撞风险；统一入口的 16 项通过行与 harness 内
  对每个具名子测试的断言均真实执行，但不能把被覆盖的日志当成各自独立留存。
- 本次没有真实验收失败，因此未做实现修复，也未修改任何测试或冻结规格；不单方面宣称产品完成。

## 恢复子任务 1 实测（保留）：release 构建与全量回归

以下两条是恢复子任务 1 在验证对象 `5fd5367248af07979177f0e749e42fa7577da1d4` 上分别独立执行的实测，
本恢复子任务 2 **没有重跑**，也不把它们冒记为当前 HEAD 的新结果；保留它们仅用于衔接上一轮证据。
没有用全量命令替代统一入口的 16 行验收证据。

1. `cargo build --release` → **exit 0**；
   `Finished release profile [optimized] target(s) in 2.89s`。
2. `cargo test --all-targets --features failpoints` → **exit 0**；编译阶段 finished in 13.13s。
   实测共有 38 个 `test result:` 汇总行，逐项相加为 **622 passed / 0 failed / 4 ignored**。
   其中 `product_acceptance` 再次得到 `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，
   finished in 117.64s；`v1_storage_acceptance` 为 11 passed / 54.75s，
   `v1_resource_acceptance` 为 6 passed / 101.92s。
   4 个 ignored 全部来自 `v1_perf` 的 `r15_performance_baseline`、`r15_reassert_r01`、
   `r15_reassert_r02`、`r15_reassert_r03`；本恢复轮没有把它们改写成已运行。R15 在本次独立统一入口中由
   `req_r15_release_performance_and_resource_baseline` 真实执行并为 `ok`，该入口自身是 0 ignored。
   全量输出中出现的既有测试编译 warning 不影响 exit 0，但仍属于后续清理项。

本次恢复子任务 2 的结论仅限：在验证对象 HEAD `50564fd9e63050b7040dd65753a9c27467115eb1` 上，
独立统一入口 exit 0、R01–R16 全部 `ok`（16/16）、外部挂钟 303.82 s。上方独立 release 构建与规定
全量回归 exit 0 是恢复子任务 1 在 `5fd5367248af07979177f0e749e42fa7577da1d4` 上的既有实测，
不是本轮重跑结果。历史缺口及未覆盖风险不因这些通过记录而自动消失。

---

# 更早历史验证记录（当时 HEAD `9a96444a7c1a5f5d9b0320729d038d4bc449e31a`，非本次验证对象）

> 以下内容原样保留用于追溯；其中的“本轮”“当前”“工作区”“分支”和 HEAD 均指上述历史轮次，
> **不是本次恢复子任务 2 的结果**。本次统一入口结果只以文首“当前恢复子任务 2”为准；
> release 构建与全量回归则明确保留恢复子任务 1 的实测对象和数值。

> **本轮标识**
> - 交接执行编号：`b9a1ff9a11ef`；恢复次数：0；监督轮次：0。
> - 工作区：`/root/multi-agent-db/workspaces/1e97795ad1a8`
> - 分支：`task/1e97795ad1a8`（未合并、未推送、未操作 main）
> - HEAD：`9a96444a7c1a5f5d9b0320729d038d4bc449e31a`（`docs(v1): record 900s timeout fix and post-fix all-targets verification`）
> - 集成校验：交接要求中的 `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，
>   本轮无需 `git merge`（`git merge-base --is-ancestor a6874a0 HEAD` 返回 0）。

> **口径声明（与收口前版本一致）**
> 1. 本文只记录**本工作区实际执行过的命令、退出码与观测数字**；未跑过的检查一律写成“未执行/未验证”。
> 2. 本文是验证记录，**不是产品验收标记**。`spec/v1/acceptance-map.md` 的状态列以及
>    “产品完成/可发布”的判断分别归集成控制器与编排器所有；本轮未改动 `spec/`、`tests/`、
>    `src/`，仅更新本文档并做到“缺证据标未验证”。
> 3. R01–R16 的判定只能由真实命令 + 退出码 + 0 failed + 非 0 passed + 0 ignored + 0 filtered
>    的证据构成；本文第 5 节逐项给出。对仍以“等价入口”代替冻结字面 target 的项，
>    **不**写成“字面通过”，在第 8 节如实登记为缺口并移交控制器裁决。

---

## 0. 摘要

| 项 | 结果 |
|---|---|
| 统一产品验收入口 | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture` → **exit 0**，`16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，finished in 296.32 s（挂钟 4m56.3 s） |
| 规定最终验证（全量） | `cargo test --all-targets --features failpoints` → **exit 0**，38 个 `test result:` 行，合计 **622 passed / 0 failed / 4 ignored**，挂钟 8m7.5 s |
| 4 个 ignored 的归属 | `v1_perf` 的 `#[ignore]` 用例（R15/R01/R02/R03 资源断言）；已按冻结命令 `--ignored --nocapture` 显式运行并 exit 0 |
| release 构建 | `cargo test --release --features failpoints --no-run` → **exit 0**（全部 release 测试 target 编译通过） |
| 冻结命令实测 | R01/R02/R03 存储入口、R02 组件、R03 组件、R04 failpoints、R07、R10、R15 均字面执行并 exit 0；R12 样例以 release 变体执行并 exit 0（详见第 6 节） |
| 实际样例 | `cargo run --release --example orders_inventory` → **exit 0**（公开 API 订单库存事务/索引/重启） |
| 硬门槛实测 | R01 峰值 RSS 30,112/30,004 KiB、reopen 峰值 66,084/65,956 KiB（上限 131,072 KiB）；R02 点查页占比 0.079% 与 0.012%（上限 5%）；R03 单行更新 WAL 增量 4,140 B（上限 1,048,576 B）；R04 120 次真实子进程 abort 全恢复；R15 release 三轮全部满足 |
| 主要缺口 | 13 个冻结字面测试 target 名不存在（等价入口已实跑）；`src/bin/v1_load.rs` 不存在；R13/R14 与 `spec/v1/independent-acceptance.md` §3 的某些细项口径差异；R04 非真实掉电；R07–R12/R16 部分登记种子未写入源码；v0.1 引擎不拒绝 v1 目录；`LIMIT` 未下推到主键范围扫描的深分页性能缺口（第 8 节） |
| 产品结论 | **R01–R16 全部有实际执行过的等价验证证据且零失败（16/16）**；第 8 节缺口原样移交，本文**不单方面宣称产品可以发布** |

---

## 1. 验证对象

| 项 | 值 |
|---|---|
| HEAD | `9a96444a7c1a5f5d9b0320729d038d4bc449e31a` |
| 分支 | `task/1e97795ad1a8` |
| 工作树 | 开始验证前 `git status --porcelain` 为空（`target/` 为 gitignore 产物） |
| 冻结输入 | `spec/PRODUCT_REQUIREMENTS_V1.md`（R01–R16，未改动）、`spec/v1/acceptance-map.md`（状态列未改动）、`spec/v1/independent-acceptance.md`、`DEVELOPMENT_PLAN.md` |
| 本轮改动 | 仅 `docs/product-final-validation.md`；未改 `src/`、`tests/`、`spec/` |

---

## 2. 环境（本轮实测采集）

| 项 | 值 |
|---|---|
| OS | `Linux GeekPro 6.14.0-37-generic #37~24.04.1-Ubuntu SMP PREEMPT_DYNAMIC Thu Nov 20 10:25:38 UTC 2025 x86_64` |
| CPU | Intel(R) Core(TM) i7-14700F，28 个逻辑处理器 |
| 内存 | `MemTotal: 32539316 kB`（≈31 GiB） |
| 磁盘 | 工作区位于 `/dev/nvme0n1p2`，ext4 |
| 工具链 | `rustc 1.100.1 (20ddd0171 2026-11-25)`、`cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| R13 差分依赖 | `python3` 3.12.3（`sqlite3` 模块可用） |
| 运行窗口 | 2026-12-03 21:56 – 22:21 +0800（本工作区一次性重跑） |
| 证据目录 | `target/product-acceptance-evidence/`（统一入口）、`target/validate/`（本轮命令日志）；`target/` 不入库，复现命令见第 9 节 |

---

## 3. 统一产品验收入口（R01–R16）

```sh
cargo test --release --features failpoints --no-run
cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture
```

- 第一条：release+failpoints 全测试 target 编译，exit 0。
- 第二条：exit 0，`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 296.32s`。
- 日志：`target/validate/00_build_release_tests.log`、`target/validate/01_product_acceptance.log`。
- `tests/product_acceptance.rs` 的 `req_r01` … `req_r16` 每一项都**真实 spawn**
  `cargo test --release --test <target> --features failpoints -- --test-threads=1 --nocapture <filter>`，
  并断言：子进程 exit 0、`test result:` 行含 `0 failed` 且不含 `0 passed`、指定的每个测试名都出现 `... ok`。
  任一条不满足即 panic。R16 除 6 组检查外还真实执行干净源码树 `cargo build --release`。
- 每个子进程的完整 stdout/stderr/退出码落盘 `target/product-acceptance-evidence/Rxx-*.log`
  （本轮 21 个文件，见 `ls target/product-acceptance-evidence/`）。

harness 的测试名与需求映射（源码提取）：

| 需求 | harness 测试函数 |
|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` |
| R04 | `req_r04_crash_and_corruption_recovery` |
| R05 | `req_r05_concurrent_sessions_and_isolation` |
| R06 | `req_r06_conflict_and_resource_lifecycle` |
| R07 | `req_r07_schema_and_constraints` |
| R08 | `req_r08_relational_queries` |
| R09 | `req_r09_grouping_and_result_shaping` |
| R10 | `req_r10_subqueries_and_expressions` |
| R11 | `req_r11_observable_optimizer` |
| R12 | `req_r12_embedded_api_and_order_sample` |
| R13 | `req_r13_sql_differential_against_sqlite3` |
| R14 | `req_r14_state_machine_and_concurrency_history` |
| R15 | `req_r15_release_performance_and_resource_baseline` |
| R16 | `req_r16_release_migration_backup_and_format` |

---

## 4. 规定最终验证（全量）

```sh
time cargo test --all-targets --features failpoints
# EXIT=0；挂钟 real 8m7.521s（user 6m54.443s / sys 1m24.848s）
```

- 38 个 `test result:` 行；逐行合计 **622 passed / 0 failed / 4 ignored**；无任何 `0 passed` 且无失败。
- 其中 `product_acceptance`：`16 passed; 0 failed; 0 ignored; 0 filtered out; finished in 137.68s`。
- 其中 `v1_storage_acceptance`（dev）：`11 passed; 0 failed`（55.37 s）；
  `v1_resource_acceptance`（dev）：`6 passed; 0 failed`（100.24 s）。
- 4 个 ignored 全部属于 `v1_perf::r15_*`（`#[ignore]`），不是被忽略的验收：它们在第 6 节 R15
  冻结字面命令 `cargo test --release --test v1_perf -- --ignored --nocapture` 中真实执行并 exit 0。
- 日志：`target/validate/02_all_targets_failpoints.log`。

`cargo test --all-targets --features failpoints` 就是上一返修轮修复后要求复核的规定命令；
本工作区在 HEAD `9a96444` 上原样重跑通过，且 `git_sha` 证据与 HEAD 一致（见 R15）。

---

## 5. 逐项验证记录（R01–R16）

> 状态列含义：`等价通过` = 冻结表里的文件名不存在，但同口径的现有入口已实跑通过；
> `字面通过` = 冻结字面命令原样执行且 exit 0。所有“通过”均以真实命令、退出码与 0 failed 为准。

### R01 有界内存页式存储与缓冲池 —— 等价通过（载体不同，见 8.2）

| 口径 | 实测（release+failpoints，`product_acceptance::req_r01` spawn） |
|---|---|
| 预生成 SQL fixture | 273,329,047 B（父进程生成，不计入被测 RSS） |
| 用户载荷 | 270,000,000 B = **257.50 MiB** ≥ 256 MiB |
| 行数 / 批次 | 180,000 行 × 1,500 B / 900 批 |
| data.gdb / WAL | 741,937,152 B / 53,872,500 B |
| keyset 分页扫描 | 91 页，逐行校验，重启后复扫 |
| 子进程峰值 RSS | 30,112 KiB（上限 131,072 KiB，采样 2,939 次，10 ms 周期） |
| 重启后扫描峰值 RSS | 66,084 KiB = 上限 50.4% |
| 判定 | 满足；证据 `target/product-acceptance-evidence/R01-*.log` |

### R02 持久化 B+Tree 主键与二级索引 —— 字面通过（组件）+ 等价通过（资源/存储）

| 口径 | 实测 |
|---|---|
| 资源验收点查 | 100,000 行装载 9.08 s；1,000 次点查 pages_read min 3 / max 4 / avg 3.05；全扫 5,074 页 → 最坏点查占比 **0.079%** |
| 存储验收点查 | 100,000 行乱序装载 12.33 s；1,000 次点查 min 4 / max 6 / avg 4.50；全扫 48,628 页 → 占比 **0.012%** |
| 结构不变量 | 新树 37,337 页 / 37,083 叶 / 100,000 cell / 高度 4；分隔键逐层核对 37,082/37,082；二级索引 `idx_grp` 938 叶 / 高度 3 |
| 删除/重用 | 删 2,000 行：freelist 0 → 298、总页数不变；重插 2,000 行：文件页 50,816 → 51,644（+828）、freelist 298 → 0、账目自洽（分配 1,126 ≥ 179 个必需溢出页） |
| 其它 | 单引号转义 12 个 payload 往返 + 重启一致；`EXPLAIN` 断言主键/唯一/二级 `IndexScan`；溢出链 605 条、内联行 709 条磁盘校验 |
| 判定 | 满足；证据 `R02-*.log` |

### R03 增量 WAL、检查点与安全回收 —— 字面通过（组件）+ 等价通过（资源/存储）

| 字段 | 实测 |
|---|---|
| 基线 | 70,000 行 × 1,500 B = 105,000,000 B（**100.14 MiB**）+ 65 张表，装载 4.30–4.68 s |
| 装载后 WAL | 71 段，409 条提交记录，292,276,660 B |
| 检查点 | 292,276,660 B → **1,116,100 B**，段 71 → 1，checkpoint 记录 1，`checkpoint_lsn = last commit lsn = 409` |
| meta 页镜像 | type=1、magic 正确、与 page0 逐字节相等、镜像内 lsn=409、`meta.last_checkpoint_lsn=409` |
| 检查点后单行更新 | WAL 1,083,140 → 1,087,280，**delta 4,140 B（1 页）**，上限 1,048,576 B；耗时 2.42–7.47 ms |
| 提交记录 | max pages/record=256（1,024 KiB），对应事务 366 KiB 用户行 → 2.80×；带 meta（page 0）页镜像的提交记录 345/409 |
| 提交只含脏页 | 单行更新提交页 `[42352]`，catalog 树 13 页，`overlap = []`；67 张表时 DDL 提交增量仍为 12,340 B（非整 Catalog 序列化） |
| 反复检查点回收 | cycle 0–4：`wal bytes [1981400, 2817880, 3658460, 840580, 1677060]`、`segments [1,1,1,1,1]`，可重入；自动检查点峰值 3,382,780 B 有界、最终 3 段 / 3 条 checkpoint 记录、2,400 行全扫逐行校验 |
| 判定 | 满足；证据 `R03-*.log` |

### R04 崩溃与损坏恢复 —— 字面通过（dev）+ 等价通过（release 入口）

| 字段 | 实测 |
|---|---|
| 边界 | `v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete` |
| 种子 | `R04_SEED_BASE = 0x0400_0000` 起 20 个/边界，**共 120 次真实子进程 abort** |
| 结论行 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)` |
| 损坏用例 | meta 页、检查点后叶页、WAL `record_len`、WAL 载荷结构、WAL 页镜像类型、缺失中间段、lsn 回退 → 全部 `PageCorrupted`/`WalCorrupted` 明确失败 |
| 判定 | 满足（冻结口径；非真实掉电见 8.3） |

### R05 真实并发会话与明确隔离 —— 等价通过（命名缺口）

入口：`v1_concurrency_acceptance` filter `r05_`，实跑 release+failpoints，**5 passed / 0 failed / 4.54 s**。

| 用例 | 实测 |
|---|---|
| 脏读 | 8 会话，in-flight 时 LockTimeout、回滚不可见、提交可见 |
| 活动读者不被写者拒绝 | 8 readers × 3 次一致查询，写者等待 309.75 ms 后提交 |
| 丢失更新 | writers=156、committed=123、rolled_back=33、read_txns=164、timeouts=0、distinct_sessions=8、final=123；历史事件 1,288 且序号唯一 |
| 写偏斜 | deductions=1、final total=50、72 个快照校验 |
| 串行历史 | writers=160、committed=116、rolled_back=44、reads=160、conflicts=24、rounds/session=40 |
| 判定 | 满足 |

### R06 冲突、资源与生命周期 —— 等价通过（命名缺口）

入口：`v1_concurrency_acceptance` filter `r06_`，实跑 release+failpoints，**8 passed / 0 failed / 3.87 s**。

| 用例 | 实测 |
|---|---|
| 有界锁等待 | writers=7、timeouts=7、max_wait=200 ms、串行重试成功 |
| 零超时 | 58.05 µs 立即 `LockTimeout`，重试提交成功 |
| 跨进程 / 二次 open | 子进程 `DatabaseBusy`、同进程二次 open 亦 `DatabaseBusy`、重开可见 1234 |
| Drop/回滚释放闩 | drop 153.63 ms、rollback 2.72 ms 释放，无残留 |
| 游标生命周期 | 持闩 400.06 ms，丢弃后 1.33 µs 释放 |
| 错误类恢复 | 15 类错误全部触发，14 类之后事务仍可提交 + 并发恢复断言 |
| 资源上限 | 1 MiB 池下 64 次 `ResourceLimit`，全部会话恢复 |
| 8 会话压力 | ops=1008、commits=405、rollbacks=83、timeouts=335、max_wait=25.33 ms、err_cases=88，无死锁 |
| 判定 | 满足 |

### R07 模式、约束与语句原子性 —— 字面通过

- `cargo test --test v1_catalog --test v1_constraints` → exit 0，17 + 10 passed。
- 统一入口 `v1_sql_acceptance::r07_schema_constraints_and_atomic_rollback` → exit 0，1 passed / 0.24 s。
- 判定：满足。

### R08 关系查询（JOIN）—— 等价通过（命名缺口）

- `v1_sql_acceptance::r08_join_semantics_and_three_table_expected_rows` → exit 0，1 passed / 0.07 s。
- 覆盖 INNER/LEFT、别名、ON/WHERE、同名列消歧、NULL 外连接语义、三表手写预期（`v1_application` 侧 13 项亦被全量矩阵覆盖）。
- 判定：满足。

### R09 分组、聚合与结果整形 —— 等价通过（命名缺口）

- `v1_sql_acceptance::r09_grouping_aggregates_distinct_ordering_and_limits` → exit 0，1 passed / 0.09 s。
- 五聚合、GROUP BY/HAVING、DISTINCT、多列 ORDER BY ASC/DESC、LIMIT/OFFSET、空集/NULL/SUM 溢出/AVG 截断按 `spec/v1/sql.md` 4.3 独立预期。
- 判定：满足。

### R10 子查询、表达式与参数 —— 字面通过

- `cargo test --test v1_subquery --test v1_binder` → exit 0，9 + 46 passed。
- 统一入口 `r10_subqueries_expressions_parameters_and_errors` → exit 0，1 passed / 0.08 s。
- 判定：满足。

### R11 可观察的优化器 —— 等价通过（命名缺口）

- `v1_sql_acceptance::r11_explain_access_paths_stats_and_pushdown` → exit 0，1 passed / 0.14 s。
- `EXPLAIN` 含 Scan/IndexScan/Filter/Join/Sort/Aggregate；谓词/投影下推可观察；索引场景 `pages_read` 比值断言在 R02 的 ≥10 万行口径证明（0.079% / 0.012%）。
- 判定：满足。

### R12 可用嵌入式 API 与订单库存样例 —— 等价通过（命名缺口）+ 样例 release 实跑通过

- `v1_sql_acceptance::r12_public_api_prepare_streaming_errors_and_restart` → exit 0，1 passed / 0.11 s。
- `v1_public_api` 4 个具名用例逐一 spawn 并断言 `... ok`（`error_classification_matrix_via_public_api`、
  `prepared_statement_round_trip`、`streaming_query_is_lazy_and_reports_final_stats`、
  `data_and_indexes_survive_reopen_and_checkpoint`）；每个子进程 `test result: ok. 1 passed; 0 failed`。
- `cargo run --release --example orders_inventory` → exit 0，输出以 `orders_inventory example OK` 结束；
  prepare/bind 装载 600 商品、库存扣减事务、二级索引 `pages_read=2` vs 全扫 `26`、流式报表、
  CHECK+ROLLBACK、关闭重开一致、FK/UNIQUE 复验。
- 判定：满足。

### R13 独立 SQL 差分 —— 等价通过（命名缺口 + 覆盖缺口见 8.4）

- `v1_sql_acceptance::r13_fixed_seed_differential_against_python_sqlite3` → exit 0，1 passed / 0.28 s（python3 3.12.3）。
- 用例规模：`Vec::with_capacity(1284)` + `for offset in 0..1280` + 4 条错误用例 = **1,284 条**；测试内 `assert!(cases.len() >= 1000)` 强制下限。
- 主种子 `0x5EED_1234_ABCD_0001`，逐条种子 = 主种子 + index×`0x9E37_79B9_7F4A_7C15`；`DIALECT_MANIFEST` 10 条且 `assert_eq!(len, 10)`。
- 判定：按冻结验收口径（≥1000 条 + D1–D10 + sqlite3 对比）满足；与 `spec/v1/independent-acceptance.md` §3 R13 的细项差异见 8.4。

### R14 状态机与并发历史 —— 等价通过（命名缺口）

- `v1_concurrency_acceptance::r14_long_deterministic_state_machine_with_restarts` +
  `r14_fixed_seeds_revalidate_three_concurrency_histories` → exit 0，2 passed / 108.94 s。
- 状态机：seed `0x140e000e`、**steps=10000**、writes=5539、reads=14042、rollbacks=948、restarts=270、commits=4132、constraint_errors=232、param_stmts=730、snapshots=100；final_hash=`0x3a4bb39587f6510b`、trace=`0x40545bcda9b1c7c8`；三轮重放 29.63 s / 35.68 s / 34.72 s（第三次无重启）。
- 并发历史：3 个固定种子 `0x140e1001`、`0x9e3779b993588c16`、`0x3c6ef37312a3082b` 均 8 会话、序号唯一、无脏读、无丢失更新。
- 判定：按冻结验收口径（≥10,000 步 + 固定种子 + 隔离历史）满足；oracle 独立性见 8.5。

### R15 release 性能与资源基线 —— 字面通过

冻结字面命令 `cargo test --release --test v1_perf -- --ignored --nocapture` → **exit 0**，
`4 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 94.32s`。

| 轮次 | 批量写 p50/p95 (µs) | 行/秒 | 随机读 p50/p95 (µs) | 范围扫描 p50 (µs) | JOIN p50 (µs) | 并发 ops/s | DB / WAL (B) |
|---|---|---|---|---|---|---|---|
| 1 | 13899 / 16750 | 34432.9 | 12 / 16 | 843 | 490903 | 1160.1 | 27545600 / 15275740 |
| 2 | 13860 / 16715 | 34650.3 | 12 / 14 | 845 | 490978 | 1181.7 | 27545600 / 15275740 |
| 3 | 13775 / 16831 | 34866.6 | 12 / 16 | 842 | 490312 | 1141.7 | 27545600 / 15275740 |

- 峰值 RSS **31,484 KiB**（上限 131,072 KiB，2,857 次采样）；全表扫描 6,668 页，10,000 次点查最坏 4 页。
- 机器与提交已写入测试输出：`git_sha=9a96444a7c1a5f5d9b0320729d038d4bc449e31a`、rustc 1.100.1、28 CPU、MemTotal 32539316 kB。
- 该字面命令内还复断言 R01/R02/R03：R01 peak_rss_kib=30004、reopen 65956；R02 ratio=0.079%；R03 delta=4140 B。全部满足。
- 判定：满足（release 实测 ≥3 轮，未写死）。统一入口内的 `v1_resource_acceptance::r15_*` 复跑亦 exit 0（30.47 s，peak RSS 33,444 KiB）。

### R16 发布、迁移、备份与格式边界 —— 等价通过（命名缺口）

统一入口 `req_r16_release_migration_backup_and_format` 六组全过，exit 0：

| 组 | 实测 |
|---|---|
| `assert_clean_source_tree` | `src/**/*.rs` 无 `todo!(`/`unimplemented!(`/`panic!("not implemented`；`Cargo.toml`/`Cargo.lock` 无第三方数据库内核关键字 |
| `empty_source_build` | 干净源码树（无 `target/`）里真实 `cargo build --release`，exit 0；产出的 `geekdb --help` 打印 `Usage:` |
| `legacy_and_migration` | v0.1 目录 → v1 `Database::open` 返回 `LegacyFormat` 且目录指纹逐字节不变；`geekdb migrate` 输出 `migrated 1 table(s), 2 row(s)`、迁移后逐行相等、二次 migrate 拒绝覆盖 |
| `backup_and_restore` | `data.gdb + wal/` 全量备份恢复 2 行；只拷 `data.gdb` 恢复 1 行（显式证明少拷 WAL 丢已提交） |
| `format_and_wal_version_rejection` | meta 页 magic / `format_version`（CRC 重算）→ `PageCorrupted`；WAL 段版本 → `WalCorrupted` |
| `cli_round_trip` | `geekdb v1` 建表/插两行 → `geekdb checkpoint` → 重开查回两行 |

- 判定：等价满足，但冻结字面 target `v1_release` / `v1_cli` 不存在（见 8.1）。

---

## 6. 冻结字面命令实跑矩阵

| 编号 | 冻结字面命令 | 本轮执行 | 退出码 | 结果 | 状态 |
|---|---|---|---|---|---|
| R01/R02/R03 | `cargo test --release --test v1_storage_acceptance` | 原样执行（release） | 0 | 10 passed / 0 failed / 52.73 s | 字面通过 |
| R02 | `cargo test --test v1_btree` | 原样执行 | 0 | 13 passed / 0.04 s | 字面通过 |
| R03 | `cargo test --test v1_wal --test v1_checkpoint` | 原样执行 | 0 | 69 + 9 passed | 字面通过 |
| R04 | `cargo test --test v1_recovery --features failpoints` | 原样执行（dev） | 0 | 3 passed / 39.53 s | 字面通过 |
| R07 | `cargo test --test v1_catalog --test v1_constraints` | 原样执行 | 0 | 17 + 10 passed | 字面通过 |
| R10 | `cargo test --test v1_subquery --test v1_binder` | 原样执行 | 0 | 9 + 46 passed | 字面通过 |
| R12 | `cargo run --example orders_inventory` | `cargo run --release --example orders_inventory`（release 变体） | 0 | 输出以 `orders_inventory example OK` 结束 | 等价通过（`v1_api` 缺失；样例用 release 变体实跑） |
| R15 | `cargo test --release --test v1_perf -- --ignored --nocapture` | 原样执行 | 0 | 4 passed / 0 failed / 0 ignored / 94.32 s | 字面通过 |
| R05/R06 | `cargo test --test v1_isolation --test v1_concurrency` | 等价 `v1_concurrency_acceptance` filter `r05_`/`r06_` | 0 | 5/8 passed | 等价通过（命名缺口） |
| R08/R09/R11 | `cargo test --test v1_join/--test v1_aggregate/--test v1_explain` | 等价 `v1_sql_acceptance` filter `r08_`/`r09_`/`r11_` | 0 | 各 1 passed | 等价通过（命名缺口） |
| R13/R14 | `cargo test --test v1_diff_sql` / `--test v1_state_machine --test v1_isolation_history` | 等价 `v1_sql_acceptance::r13_` / `v1_concurrency_acceptance::r14_` | 0 | 1/2 passed | 等价通过（命名缺口） |
| R16 | `cargo test --test v1_release --test v1_cli` | 等价统一入口六组 + 样例 | 0 | 六组全通过 | 等价通过（命名缺口） |

缺失 target 命名的完整闭环证据见第 8.1 节，本文不把这些缺口写成“字面通过”。

---

## 7. 实际样例

`cargo run --release --example orders_inventory` → exit 0。关键输出（完整日志
`target/validate/example_orders_inventory.log`）：

- 第 2 节并发：`second writer blocked: LockTimeout after 300.076ms (lock_timeout = 300ms)`，
  reader 等到提交后 stock=38；订单 `7001` 扣减 40 → 38 成功。
- 第 3 节参数化索引 vs 全扫：`indexed: pages_read=2 rows_visited=1 | scan: pages_read=26 rows_visited=600`。
- 第 5 节约束回滚：CHECK `stock>=0` 拒绝超卖，ROLLBACK 后 `stock = 38, orders = 1, no leftovers`。
- 第 6 节重启：`rows after reopen: products=600 orders=1 order_items=1`、FK/UNIQUE 复验、checkpoint OK。
- 结束标记：`orders_inventory example OK`。

统一入口 R12 也 spawn 了一次同命令并保存证据
`target/product-acceptance-evidence/R12-orders-inventory-example-*.log`（exit 0）。

---

## 8. 缺口与未覆盖风险（原样移交）

1. **13 个冻结字面测试 target 名不存在**（`v1_isolation`、`v1_concurrency`、`v1_session`、
   `v1_join`、`v1_aggregate`、`v1_explain`、`v1_query`、`v1_api`、`v1_cli`、`v1_release`、
   `v1_diff_sql`、`v1_state_machine`、`v1_isolation_history`）。触发：`cargo test --test v1_isolation`
   将 exit 101。期望：控制器书面认可等价入口或补齐入口名。本轮以等价入口实跑并通过，不粉饰为字面通过。
2. **`src/bin/v1_load.rs` 不存在**（`src/bin/` 整个没有）。R01/R15 的“独立子进程”载体改为
   `tests/common/mod.rs` 以 `current_exe()` 重入自身 + `r01_resource_child`/`r15_resource_child`。需控制器确认可接受。
3. **R04 是进程 `abort()` 级中断，不是真实掉电**。证据行自带
   `(process interruption, NOT real power loss)`；未验证 `O_DIRECT`/写缓存失效/FUA/barrier。
4. **R13 与 `spec/v1/independent-acceptance.md` §3 的 5 处细项差异**：类别配额（设计 1200 例按 400/200/250/150/150/50 分配，
   实现 8 家族×160+4 错误用例=1284）；缺 DML 执行后全表排序快照；失败时不写
   `target/v1-diff-failure-<seed>-<case>.sql` 且不先收集前 20 个失败；常量名不同
   （`DIALECT_EXCLUSIONS` vs `DIALECT_MANIFEST`）；空表/空结果集未进差分集。
5. **R14 oracle 独立性靠代码自证**：定量项满足（steps=10000、同种子三轮重放、3 个并发历史）；未获
   独立的第三方（不依赖产品执行器的模型）复核“超时事务不产生效果”等逐条断言。
6. **R07–R12 与 R16 的登记种子**（`0x07070007`…`0x0C0C000C`、`0x10100010`）在 `tests/`/`src/` 找不到；
   R13 登记主种子 `0x5EED2026` 与实现 `0x5EED_1234_ABCD_0001` 不一致。这些用例用完整手写固定 fixture。
7. **v0.1 引擎不拒绝 v1 目录**（v0.1 `Database::open` 会把 v1 `data.gdb` 当空库处理）；文档需在发布说明写明。
8. **备份流程只在进程关闭后验证**（冷备份）；未验证运行中热备份的原子性。
9. **`ORDER BY` 生成的 Sort 挡住 `LIMIT`，且与索引序一致时冗余 Sort 未消除**：深分页近似线性
   （上一返修轮探针 `WHERE id > 19990 ORDER BY id LIMIT 5` → rows_visited 与偏移正比）。正确性与阈值不受影响，
   属可测量性能缺陷，修复前不应宣称 keyset 分页廉价。
10. **SQL 能力边界需汇总发布**（不支持逗号交叉连接、FROM 子查询、无 FROM 的 SELECT、
    `ORDER BY` 引用输出别名等）；冻结 grammar 决定，非缺陷，但文档应汇总为显式边界。
11. **`BETWEEN` 等不支持关键字的错误文案信噪比低**（报“多语句/尾部残留”而非“unsupported”或失败 token）。
12. **release 构建/`tests/` 有告警**（`src/` 为 0）；不影响判定，发布前建议清理。
13. **`Cargo.toml` 版本仍为 `0.1.0`**；是否升版本由编排器决定。
14. **`spec/v1/acceptance-map.md` 状态仍为“未验证”**；只有集成控制器可改写，本文不代填。
15. **R12 harness 的 4 个 `v1_public_api` 具名 spawn 证据文件名发生 slug 碰撞**（长命令截断后同名），
   磁盘上只保留最后一个子进程日志；这 4 个用例通过与否仍由 harness 内存断言（`test_passed`）和
   `target/validate/01_product_acceptance.log` 的 `EVIDENCE R12 passed ...` 行证明，不构成漏测，
   但后续可把 filter 加入证据文件名以避免覆盖。
16. R13/R14 差距项与本文第 5 节判定采用“冻结验收口径满足 + 细项缺口登记”的口径；
   是否需要在收口前补齐，由独立 QA 与控制器共同裁决。

---

## 9. 复现

```sh
cd /root/multi-agent-db/workspaces/1e97795ad1a8

# 1) release+failpoints 全测试 target 编译
cargo test --release --features failpoints --no-run

# 2) 统一产品验收入口（R01–R16，逐项真实 spawn 子进程并断言）
cargo test --release --test product_acceptance --features failpoints -- --test-threads=1 --nocapture

# 3) 规定最终验证（全量，含统一入口与 v0.1 回归）
cargo test --all-targets --features failpoints

# 4) 冻结字面命令（其中 R15 为 --ignored 显式运行入口）
cargo test --release --test v1_storage_acceptance
cargo test --test v1_btree
cargo test --test v1_wal --test v1_checkpoint
cargo test --test v1_recovery --features failpoints
cargo test --test v1_catalog --test v1_constraints
cargo test --test v1_subquery --test v1_binder
cargo test --release --test v1_perf -- --ignored --nocapture

# 5) 实际样例
cargo run --release --example orders_inventory
```

本轮命令日志：`target/validate/`；统一入口的逐项子进程证据：`target/product-acceptance-evidence/`。
两者均为 gitignore 构建产物，评审时按上述命令重新生成；本文引用的数值来自 2026-12-03 21:56–22:21 +0800 的运行。

---

## 10. 结论与移交

1. 在 HEAD `9a96444` 上，**R01–R16 全部有实际执行过的验证证据，未发现失败项**：
   统一入口 exit 0、16 passed / 0 failed / 0 ignored / 0 filtered out；规定全量
   `cargo test --all-targets --features failpoints` exit 0（622 passed / 0 failed / 4 ignored，
   其中 4 个 ignored 均已用冻结 `--ignored` 命令显式运行通过）。硬门槛
   （R01 峰值 RSS、R02 点查页占比、R03 单行更新 WAL 增量、R04 120 次 abort 恢复、
   R13 ≥1000 差分用例、R14 ≥10,000 步、R15 release 三轮）全部以本轮实测数字满足。
2. 本文**不单方面宣告产品验收通过**：第 8 节缺口（尤其 13 个冻结字面 target 名、
   `src/bin/v1_load.rs`、`acceptance-map.md` 状态、若干独立 QA 口径差异）需要集成控制器或
   编排器裁决；R04 非真实掉电是既定边界，发布文档必须继续显式声明。
3. `spec/v1/acceptance-map.md` 的状态列与 M1–M4 门仍未改动；如接受等价入口，请由控制器改写
   并在其中引用本文件。
4. 本轮仅更新本文档；未修改 `src/`、`tests/`、`spec/`，未合并 main、未推送。