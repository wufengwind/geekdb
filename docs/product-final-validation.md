# GeekDB v1 产品轮最终验证记录（R01–R16）

> **最新一轮（恢复子任务 3；交接执行编号 `e45f7e917703`；恢复次数 0；监督轮次 3）**
> - 工作区 `/root/multi-agent-db/workspaces/a130eb94d35d`、分支 `task/a130eb94d35d`、
>   HEAD `f247842c2bdde75f8b2e7af57d2300d616b9f967`；`git merge-base --is-ancestor a6874a0… HEAD` → 0，
>   故未 merge、未动 main、未推送。
> - 本轮以字面命令实测 `cargo run --example orders_inventory` → **exit 0**（完整 53 行输出与 R12
>   api.md §4 逐项对应见文末『恢复子任务 3（`e45f7e917703`）』一节），并在**本工作区、本 HEAD** 逐字重跑
>   四条定向验证字面命令：统一入口（release + `failpoints` + `--test-threads=1`，完整命令串见文末第 4 节，
>   两个独立窗口各 16 行 `test req_rNN_... ... ok`）、`cargo build --release`、
>   `cargo test --all-targets --features failpoints`（622 passed / 0 failed / 4 ignored / 0 filtered out）
>   与该样例命令，**全部 exit 0**；req_r01–req_r16 真实 ok 记录不再依赖任何其他工作区。
> - 本轮仍**不宣称产品完成**：R12 冻结命名入口 `cargo test --test v1_api` 本轮实测 **exit 101**，
>   `spec/v1/acceptance-map.md:4` 仍为「当前状态:全部未验证」，其余缺口见该节第 9 条。
>
> **当前恢复子任务 4（交接 `ff81bd3d4ef5`；本汇总节为本次实测与核对）**
> - 交接执行编号：`ff81bd3d4ef5`；恢复次数：0；监督轮次：1。
> - 工作区：`/root/multi-agent-db/workspaces/ece4254a6809`；分支：`task/ece4254a6809`。
> - 开始验证时的真实 HEAD（验证对象）：`0b4788934d59b7a29f4ad69ed2813808ef4287da`
>   （`docs(v1): reconcile recovery 4 R01-R16 evidence`）；开始验证前工作树无未提交变更。
> - 交接指定集成提交 `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，无需 merge。
> - 本次只核对并更新本文档；未修改 `src/`、`tests/` 或冻结 `spec/`，未操作 main、未推送。

> **恢复子任务 1 补充（交接执行编号 `ece4254a6809`；恢复次数 0；监督轮次 2）**
> - 起点 HEAD（本轮验证对象）：`a6a293ad68ba5aa421cbc209cea142774035541d`；工作区
>   `/root/multi-agent-db/workspaces/14b3540d80bd`；分支 `task/14b3540d80bd`（不操作 main、未推送）。
> - 本轮只做评审唯一实质缺陷 **F1（文档完整性）** 的恢复动作，且唯一改动文件为本文档：文末新增
>   『历史章节恢复』一节，逐字复原被提交 `5fd5367` 删除的 `9a96444` 版第 13 节（返修轮：900 s 超时
>   根因、`dml_row_scan_bounds` 修复、修复后 `cargo test --all-targets --features failpoints`
>   exit 0 / 挂钟 396.8 s、R15 证据 `git_sha=60c7bc2`、二级索引 DML 仍全表扫描等边界披露），
>   并显式引用提交 `9a96444a7c1a5f5d9b0320729d038d4bc449e31a` 与
>   `60c7bc21577b6ebd6a697c92e62fca15287aab93` 作为基线 `a6874a0` → HEAD 之间
>   `src/v1/executor.rs`、`src/v1/planner.rs` 差异的根因与验证出处。
> - 同时把下文失实的“全部保留 / 原样保留”表述更正为与 git 历史一致的逐点说明，并登记旧
>   第 6/7/9 节整节删除、第 11/12 节被改写为现第 9/10 节（明细删减）这一文档缺口。本轮未修改
>   `src/`、`tests/`、`spec/`、`Cargo.toml`，未重跑任何验收命令，故不新增实测数字。

> **恢复子任务 2 补充（交接执行编号 `14b3540d80bd`；恢复次数 0；监督轮次 2）**
> - 起点 HEAD（本轮核对对象）：`39d8117ddc081020022a755b7d123a8dc4049537`；工作区
>   `/root/multi-agent-db/workspaces/0f4a0e208503`；分支 `task/0f4a0e208503`。交接指定集成提交
>   `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，本轮未 merge、未 checkout 其他分支、
>   未操作 main、未推送。
> - 本轮只做「修正保留声明」：按 `git diff 9a96444 5fd5367 -- docs/product-final-validation.md` 重新
>   核对上文『保留情况更正』（原文第 81 行「全部保留」的替代表述）与“更早历史验证记录”节首注
>   （原文第 306 行「原样保留」的替代表述）这两处声明，补齐四项仍不精确的表述：旧第 9 节结论的
>   实际存活位置、旧第 10 节缺口表被压写为现第 8 节、旧第 12 节第 4 条改动归属记录被泛化、以及
>   `8b3e7cf` 还删掉了恢复子任务 1 的 `--no-run` 单独编译记录（exit 0 / 5.38 s）；并明确登记
>   「本轮已恢复哪些内容」与仍只能经 git 查阅的部分。
> - 本轮未修改 `src/`、`tests/`、`spec/`、`Cargo.toml`，未重跑任何验收命令，故不新增实测数字；
>   第 0–10 节及各恢复子任务节的实测结论、阈值与缺口披露逐字保持原状（核对见文末
>   『保留声明核对（恢复子任务 2）』一节）。

> **恢复子任务 3 补充（交接执行编号 `0f4a0e208503`；恢复次数 0；监督轮次 2）**
> - 起点 / 验证对象 HEAD：`4ca2625be68f74327f992aa3ba8fdd75b5e27c33`；工作区
>   `/root/multi-agent-db/workspaces/01cd23f907d9`；分支 `task/01cd23f907d9`。集成提交
>   `a6874a033f7cda7b8334f8831680f1fa3bf74458` 已是 HEAD 祖先，故未 merge、未 checkout、未操作 main、
>   未推送，也未访问兄弟工作区或重复 cherry-pick。
> - 本轮三件事：（1）核对范围——`git diff --stat HEAD~1 HEAD` 仅 `docs/product-final-validation.md`
>   （150 插入 / 15 删除），`git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` 为空；
>   （2）重跑规定统一入口，命令字面为
>   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` → **exit 0**、**16 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out**，
>   libtest **283.54 s** / 挂钟 **283.58 s**（2026-12-04 01:36:28 → 01:41:12 +0800）；（3）将复核命令、
>   结果与 HEAD sha 追加到文末结论节。详见文末『最终复核与结论追加（恢复子任务 3）』。
> - 本轮**未修改** `src/`、`tests/`、`spec/`、`Cargo.toml`，未重跑 `cargo test --all-targets --features
>   failpoints` 与第 6 节冻结字面命令矩阵（该部分仍只有历史轮次数字），不删减 R01–R16、不弱化
>   断言，也**不因本轮 exit 0 而宣称产品完成**。

> **最终复核补充（恢复子任务 3 · 交接执行编号 `01cd23f907d9`；恢复次数 0；监督轮次 2）**
> - 起点 / 验证对象 HEAD：`f6b4260f11795f43a2821a3d8aeea1f9072b8842`（`docs(v1): append recovery
>   subtask 3 final review with re-run acceptance evidence`）；工作区
>   `/root/multi-agent-db/workspaces/212c7410b6cb`；分支 `task/212c7410b6cb`。当前工作区即从保留成果
>   提交 `f6b4260` 创建，本轮未 cherry-pick、未 rebase、未访问兄弟工作区；开始前
>   `git status --porcelain` 无输出。
> - 集成校验：`git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码
>   **0**，交接指定集成提交已是 HEAD 祖先，因此**未执行** `git merge --no-edit a6874a0…`；未 checkout
>   其他分支、未操作 main、未推送。
> - 本轮仍只做恢复子任务 3 的三件事：（1）范围核对——`git diff --stat HEAD~1 HEAD` 仅
>   `docs/product-final-validation.md`（**184 插入 / 0 删除**），`git diff --stat HEAD -- src tests spec
>   Cargo.toml Cargo.lock` 在重跑前后**均为空**；（2）在当前 HEAD 上重跑规定统一入口
>   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` →
>   **exit 0**、**16 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out**，libtest **284.25 s** /
>   挂钟 **284.28 s**（2026-12-04 02:07:13 → 02:11:58 +0800）；（3）把复核命令、实际结果与当时的
>   HEAD sha 追加到文末结论节。详见文末『最终复核与结论追加（恢复子任务 3 · 交接 `01cd23f907d9`）』。
> - **编号说明**：本文沿用各轮原文标题，历史上第三个「恢复子任务 3」小节属于本轮交接
>   `01cd23f907d9`（工作区 `212c7410b6cb`，验证对象 HEAD `f6b4260`）；上文另两轮分别属于交接
>   `b4209dd7cb3b`（HEAD `8b3e7cf`）与交接 `0f4a0e208503`（HEAD `4ca2625`）。三轮互不替代，数字各自
>   独立成记录、互为对照。
> - 本轮**未修改** `src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`，未重跑
>   `cargo test --all-targets --features failpoints` 与第 6 节冻结字面命令矩阵（这些仍只有历史轮次
>   数字），不删减 R01–R16、不弱化断言，也**不因本轮 exit 0 而宣称产品完成**。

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
- **保留情况更正（评审 F1，本轮改）**：此处原先写作“下方前次恢复子任务 4 及更早记录全部保留”，
  与 git 历史不符，现按事实逐点说明：
  1. `7172db1`、`0b47889`、`a6a293a` 三轮追加记录时只改了上一节的标题行（分别 −1 / −1 / −2 行），
     正文确为原文保留并改标为历史。
  2. `8b3e7cf`（恢复子任务 2）不是纯保留：它把当时的“本次独立验证”一节改写为“恢复子任务 1
     实测（保留）”加本轮记录，用本轮 303.82 s 的实测替掉了恢复子任务 1 在 `5fd5367` 上那次
     统一入口的 300.09 s 汇总行，并把泛化的 `R01-*.log` 表格换成精确路径。被替掉的那次记录
     只能经 `git show 50564fd:docs/product-final-validation.md` 查阅。恢复子任务 2 另核对到：该提交
     还整段删掉了恢复子任务 1 的「单独编译」记录（`cargo test --release --test product_acceptance
     --features failpoints --no-run` → exit 0 / `Finished ... in 5.38s`）及其结论段
     （`git show 8b3e7cf -- docs/product-final-validation.md | grep -c '^-.*5\.38'` → `1`；当前文档
     `grep -c '5\.38'` → `0`），而恢复子任务 1 的 `cargo build --release` 2.89 s 与
     `cargo test --all-targets --features failpoints` 622 passed / 0 failed / 4 ignored 两条数值
     则原文保留至今。
  3. 失实的主因是链内提交 `5fd5367`：它重写本文时把 `9a96444` 版的第 0–13 节压缩为第 0–10 节
     （`git show 5fd5367 --stat` → 本文 293 insertions / 628 deletions；含 `396.8` 的删除行 3 行），
     逐节核对（`git diff 9a96444 5fd5367 -- docs/product-final-validation.md`）如下：
     - 文首『返修增量』说明块：**整块删除**（本轮已恢复）。
     - 第 6 节（全量测试矩阵 A–E 批次 + 6.1 全量默认 `cargo test`）：**整节删除**；新第 4 节只留
       `cargo test --all-targets --features failpoints` 一条命令与逐 target 摘要（622 passed 合计），
       批次 A–E 的 dev / release 组件矩阵不再存在。
     - 第 7 节（v0.1 历史回归逐命令表，174 / 191 / 191 passed）：**整节删除**，其结果只以新第 4 节
       的合计数隐含。
     - 第 9 节（静态与文档检查 + 9.1 固定种子登记对照）：**整节删除**。恢复子任务 2 逐行核对存活
       口径：仅新第 5 节 R16 的 `assert_clean_source_tree` 行保留“无 `todo!`、无第三方内核关键字”
       两项；9.1 登记对照表本身无幸存者，其结论只以新第 8 节第 6 条（R07–R12/R16 登记种子缺失、
       R13 登记主种子 `0x5EED2026` 与实现 `0x5EED_1234_ABCD_0001` 不一致）留存；而运行时依赖
       （`serde`/`serde_json`/`crc32fast`）、Markdown 死链检查（168 条 / 0 死链）与文档-实现一致性
       三行在新版无任何对应记录（`git show 5fd5367:docs/product-final-validation.md | grep -c serde`
       → `0`；同法 `grep -c 死链` → `0`）。
     - 第 8 节（实际产品示例）：改写为现第 7 节（实际样例），但只留下 `orders_inventory` 一项；
       8.1 的 `order_inventory` 命名变体行与 8.2「CLI 两轮实测」（驱动脚本 `run_samples*.sh`、
       日志 `41_cli_samples.log` / `42_cli_samples_followup.log`、第一轮“别名 JOIN 失败”定位为
       脚本越界而非引擎缺陷的记录、以及建库/约束/JOIN/EXPLAIN/迁移/备份等覆盖清单）全部删除
       （`git show 5fd5367:docs/product-final-validation.md | grep -c run_samples` → `0`；同法
       `grep -c 41_cli_samples` → `0`、`grep -c order_inventory` → `0`，旧版均为非 0）。
     - 第 11 节（证据索引与复现）：改写为现第 9 节，只保留命令清单与 `target/validate/`、
       `target/product-acceptance-evidence/` 两个路径，快照目录与 10.15 / 10.16 探针脚本索引删除。
     - 第 10 节（缺口与未覆盖风险，17 行四列表：缺口 / 触发复现 / 期望行为 / 归属）：改写为现
       第 8 节的 **16 条编号清单**，触发与期望两列被压成一两句话，且 10.6（R05 写偏斜口径经核对无
       规格冲突但须继续写明允许串行写者）、10.8（第一轮 CLI 两条越界写法的假失败）、10.9（并发只在
       单进程多线程内验证、跨进程仅 `DatabaseBusy`）三条未逐条搬入
       （`git show 9a96444:... | sed -n '601,626p' | grep -c '^| 10\.'` → `17`；
       `git show 5fd5367:... | sed -n '334,371p' | grep -cE '^[0-9]+\.'` → `16`；
       `git show 5fd5367:... | grep -c 假失败` → `0`）。该节标题沿用的“原样移交”指缺口不降级地
       移交系统诊断，**不是**文字与条目原样保留。
     - 第 12 节（结论与移交）：改写为现第 10 节，原“17 项缺口按归属逐条分解”（6 项需控制器/编排器
       决策、3 项需独立 QA 补齐、1 项既定边界、3 项文档与发布说明义务、3 项非阻塞）的明细不再列出；
       其第 4 条（保留成果轮 `324ab7a` 仅新增本文、返修轮只改 `src/v1/planner.rs`、`src/v1/executor.rs`
       与本文）也被换成“本轮仅更新本文档”的泛化表述，改动归属因此只能回 `9a96444` 版查阅。
     - 第 13 节（返修轮超时修复与复核）：**整节删除**（本轮已逐字恢复）。
     - 第 0–3、5 节：改写、重排（新第 1 节『验证对象』的工作区/分支/HEAD 换成
       `1e97795ad1a8` / `task/1e97795ad1a8` / `9a96444`），数值口径换成在该 HEAD 上的复跑；旧第 4 节
       （命令矩阵：冻结字面 vs 本轮实跑）被重排为现第 6 节（冻结字面命令实跑矩阵）。
     删除/改写原因（依据 git 记录，不虚构动机）：`5fd5367` 的提交说明为
     `docs(v1): record real per-requirement R01-R16 acceptance runs in this worktree`，且其第 4 节
     自述“本工作区在 HEAD `9a96444` 上原样重跑通过”，即该提交把文档口径切换为“本工作区逐条重跑的
     实测记录”，因而只保留那次重跑实际覆盖到的检查，删掉了上一轮（工作区 `b9a1ff9a11ef`）的批次
     矩阵、v0.1 逐命令回归表、静态与文档检查表、证据索引与返修节；git 历史里没有另一份解释删除
     决定的提交说明或评审记录，本节不推断超出上述证据的动机。这些删减不代表对应历史证据失效，
     但它使基线 `a6874a0` → HEAD 之间唯一源码改动（提交 `60c7bc2`：`src/v1/executor.rs` +4/−14、
     `src/v1/planner.rs` +24）在交付文档内失去根因与验证依据。
  本轮（恢复子任务 1）已把其中与链内唯一源码改动直接相关的文首『返修增量』与第 13 节逐字恢复为
  文末明确标注的历史章节；旧第 6/7/9 节（整节删除）、旧第 8 节的 8.1 命名变体行与 8.2「CLI 两轮
  实测」、以及旧第 10/11/12 节（改写为现第 8/9/10 节、明细删减）**均未逐字恢复**，原文只能通过
  `git show 9a96444:docs/product-final-validation.md` 查阅，本文如实登记该缺口，不宣称已含全部历史。
  “已恢复”这一说法本轮（恢复子任务 2）已按只读方式复核为真：`9a96444` 版第 3–11 行与本文 13.0 块、
  第 686–752 行与本文 13.1–13.4 块分别 `diff`，输出均为空（逐字一致，命令与实际结果见文末
  『保留声明核对（恢复子任务 2）』）。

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

> 以下内容用于追溯，但**并非 `9a96444` 版的原样副本**（此处表述本轮按评审 F1 更正）：本节正文
> 来自链内提交 `5fd5367` 的重写版本，标题标注的 HEAD `9a96444` 只是该次重写的验证对象。`5fd5367`
> 相对 `9a96444` 删去了原文第 6、7、9、13 节与文首『返修增量』说明，并把第 4 节改写为现第 6 节、
> 第 8 节改写为现第 7 节、第 10 节改写为现第 8 节、第 11 节改写为现第 9 节、第 12 节改写为现第 10 节
> （缺口由 17 行四列表——缺口/触发复现/期望行为/归属——压成 16 条编号清单且 10.6 / 10.8 / 10.9 未
> 逐条搬入；证据索引只剩命令清单与两个目录路径；归属明细与改动归属条目被泛化；旧 8.1 的
> `order_inventory` 命名变体行与旧 8.2「CLI 两轮实测」（驱动脚本、`41_cli_samples*` 日志、第一轮
> 越界写法导致 2 条假失败的记录）整段删除），第 0–3、5 节则是改写、重排（逐节对照见上文
> 『保留情况更正』第 3 点与文末『保留声明核对（恢复子任务 2）』）。
> 因此本节保留的是“返修之后那一轮的实测口径”，不是完整历史原文；本节第 8 节标题里的“原样移交”
> 也指缺口不降级地移交系统诊断，**不是**文字与条目原样保留。
> 其中的“本轮”“当前”“工作区”“分支”和 HEAD 均指上述历史轮次，**不是其后任何恢复子任务轮次的
> 实测结果**：统一入口的最新本轮实测以文首『恢复子任务 4（ff81bd3d4ef5）』一节为准（该节验证对象
> 为 `0b47889`，16 passed / 0 failed / 0 ignored / 0 filtered out，外部挂钟 303.81 s），
> release 构建与全量回归则保留『恢复子任务 1 实测（保留）』一节登记的对象和数值。被删的
> `9a96444` 版第 13 节（返修轮）与文首『返修增量』已在提交 `39d8117`（本文标注的「恢复子任务 1
> 补充」）逐字恢复至文末『历史章节恢复』一节，其余被删各节仍未恢复，按上一节的说明查阅 git 历史。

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

> **结论追加指针（恢复子任务 3，交接 `0f4a0e208503`）**：本节第 1 条的验证对象是历史 HEAD `9a96444`；
> 本轮已在 HEAD `4ca2625be68f74327f992aa3ba8fdd75b5e27c33` 上重新实跑统一产品验收入口（exit 0、
> 16 passed / 0 failed / 0 ignored / 0 filtered out、挂钟 283.58 s），命令、范围核对与逐项证据见文末
> 『最终复核与结论追加（恢复子任务 3）』一节。两组数字属不同 HEAD，**互为对照、不得互相替代或冒记**。

---

# 历史章节恢复（恢复子任务 1，交接执行编号 `ece4254a6809`；恢复次数 0，监督轮次 2）

> **本节性质（先读）**：下面的第 13 节是提交
> `9a96444a7c1a5f5d9b0320729d038d4bc449e31a`（`docs(v1): record 900s timeout fix and post-fix
> all-targets verification`）原文第 684–752 行的**逐字恢复**，并沿用原编号「13 / 13.1–13.4」，
> 以便与 `git show 9a96444:docs/product-final-validation.md` 逐行对照。编号与上文历史部分的
> 0–10 不连续，是有意保留原文编号，不是笔误。
>
> - 该节的验证对象是返修轮 HEAD `60c7bc21577b6ebd6a697c92e62fca15287aab93`
>   （工作区 `/root/multi-agent-db/workspaces/b9a1ff9a11ef`，分支 `task/b9a1ff9a11ef`，未合并、未推送）。
>   它是**历史验证记录**，不属于本文文首任何恢复子任务的本轮实测；本轮没有重跑任何测试命令，
>   因此不新增任何实测数字，也不改写历史数字。
> - 恢复原因：链内提交 `5fd5367`（`docs(v1): record real per-requirement R01-R16 acceptance runs in
>   this worktree`）重写本文时，把 `9a96444` 版的第 0–13 节压缩为第 0–10 节
>   （`git diff --numstat 9a96444 5fd5367 -- docs/product-final-validation.md` → `293 628`，
>   其中 3 行含修复后挂钟 `396.8 s` 的记录被删除），整节删掉了本第 13 节，以及文首『返修增量』
>   说明块与旧第 6 节（全量测试矩阵）、第 7 节（v0.1 历史回归）、第 9 节（静态与文档检查，含 9.1
>   固定种子登记对照）、第 11 节（证据索引与复现）、第 12 节（结论与移交）。删除后，基线
>   `a6874a033f7cda7b8334f8831680f1fa3bf74458` → HEAD 之间唯一的源码改动（`src/v1/executor.rs`
>   +4/−14、`src/v1/planner.rs` +24，即提交 `60c7bc2`）在交付文档内查不到根因与验证依据；
>   评审据此判定为唯一实质缺陷 F1（文档完整性）。本节恢复正是该缺陷的修复动作。
> - 本轮只恢复与源码改动直接相关的第 13 节。旧第 6 节（原文 482–527 行）、第 7 节（528–540 行）、
>   第 9 节（566–600 行）为整节删除，第 11 节（627–665 行）、第 12 节（666–683 行）被改写为现第 9、
>   10 节且明细删减——**以上各节本轮均未逐字恢复**，其内容只能经
>   `git show 9a96444:docs/product-final-validation.md` 查阅；本文如实披露这一点，不宣称已包含全部
>   历史证据。

## 13. 返修轮：`--all-targets --features failpoints` 超时修复与复核（HEAD `60c7bc2`）

### 13.0 原文首『返修增量』说明（同步恢复，取自 `9a96444` 版第 3–11 行，逐字）

> **返修增量（交接执行编号 `1a2d9c982a3a`，恢复次数 0，监督轮次 0）**
> `cargo test --all-targets --features failpoints` 此前 900 s 超时。本提交定位并修复根因：
> `src/v1/executor.rs` 的 UPDATE/DELETE 无论谓词如何都对主行树做全表扫描；R02 的 6,000 次
> 按主键 DELETE 被放大为约 2.4 亿行访问，release 下单条存储验收耗时约 333 s。
> 修复：`src/v1/planner.rs` 新增 `dml_row_scan_bounds`，仅当能从谓词推出主键范围时收窄
> UPDATE/DELETE 的行树扫描；残余谓词仍在收窄后的行上完整求值，不可收窄时退回全表扫描，
> 保持原语义。修复后该命令 **exit 0 / 挂钟 396.8 s（6m36s，其中 product_acceptance libtest 102.38 s）**，
> 38 个 `test result: ok`、0 failed；R02 存储验收 release 由约 333 s 降至 24.35 s。详见第 13 节。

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

### 13.5 恢复时的只读核对（本轮实际执行；本轮未运行任何测试命令）

| 核对点 | 本轮实际命令 | 本轮实测输出 |
|---|---|---|
| 基线→HEAD 链内唯一源码改动 | `git log --oneline a6874a0..HEAD` | 9 个提交：`324ab7a`、`60c7bc2`、`9a96444`、`5fd5367`、`50564fd`、`8b3e7cf`、`7172db1`、`0b47889`、`a6a293a`；除 `60c7bc2` 外全部为 `docs(v1)` |
| 源码差异范围 | `git diff --numstat a6874a0 HEAD -- src/ tests/ spec/ Cargo.toml` | 仅 `4 14 src/v1/executor.rs`、`24 0 src/v1/planner.rs`；`tests/`、`spec/`、`Cargo.toml` 无差异 |
| 该差异是否恰等于 `60c7bc2` | `git show 60c7bc2 -- src/ \| git patch-id --stable`；`git diff a6874a0 HEAD -- src/ \| git patch-id --stable` | 两者同为 `224577984eaecf3c65ff8e1a64fcbccfd25539fb` → `60c7bc2` 之后再无提交触碰 `src/`，HEAD 仍原样包含该修复 |
| 修复在 HEAD 仍然存在 | `grep -n 'dml_row_scan_bounds' src/v1/planner.rs src/v1/executor.rs` | `src/v1/planner.rs:544`（函数定义，内部 `choose_index(table, 0, &conjuncts, params)`）、`src/v1/executor.rs:1696`（UPDATE 分支）、`src/v1/executor.rs:1748`（DELETE 分支） |
| 本节原文来源 | `git show 9a96444:docs/product-final-validation.md`（第 684–752 行为第 13 节正文，第 3–11 行为文首『返修增量』） | 取上述两段分别与本文 13.0、13.1–13.4 对应块做 `diff`，输出均为空（逐字一致），未改任何数字、阈值或结论 |
| 删除动作的规模 | `git show 5fd5367 --stat`；`git diff 9a96444 5fd5367 -- docs/product-final-validation.md \| grep -c '^-.*396\.8'` | `docs/product-final-validation.md`：293 insertions(+) / 628 deletions(-)；其中含修复后挂钟 `396.8` 的删除行为 3 行 |
| 恢复节可检索 | `grep -c '60c7bc2\|dml_row_scan_bounds\|396\.8\|返修轮' docs/product-final-validation.md` | 30 行命中（含本节 13.0–13.6 的根因、修复、命令、计数与边界细节） |
| 本轮改动范围 | `git diff --stat` | 仅 `docs/product-final-validation.md` 一个文件；`src/`、`tests/`、`spec/`、`Cargo.toml` 未动 |

> **审计锚点**：控制器审计基线 `a6874a033f7cda7b8334f8831680f1fa3bf74458` → 本文档所在 HEAD 的
> `src/v1/executor.rs`、`src/v1/planner.rs` 差异时，根因与验证依据即
> **提交 `60c7bc21577b6ebd6a697c92e62fca15287aab93`**（唯一源码改动：`dml_row_scan_bounds` 按主键
> 谓词收窄 UPDATE/DELETE 行树扫描）与 **提交 `9a96444a7c1a5f5d9b0320729d038d4bc449e31a` 第 13 节**
> （该修复的 900 s 超时根因、修复后 `cargo test --all-targets --features failpoints`
> exit 0 / 挂钟 396.8 s、38 ok / 0 failed / 4 ignored、R15 证据 `git_sha=60c7bc2` 与边界披露）。
> 两者现均可在本节内直接引用，无需再翻检 git 之外的记录。

### 13.6 编号映射与披露保留（恢复时补充，不改写历史结论）

- 原 13.4 引用的「第 10 节的 17 项缺口」是 `9a96444` 版的编号。现行历史部分对应**第 8 节**
  （16 条编号清单），两者口径差异如实列出，不视为已消解：
  - 现行第 8 节另含新增第 15 条（R12 证据文件名 slug 截断碰撞）与第 16 条（R13/R14 判定口径说明）。
  - 旧第 10 节的 **10.6**（R05 写偏斜经核对无规格冲突，但必须继续写明“允许串行写者”口径）、
    **10.8**（第一轮 CLI 两条越界写法的假失败记录）、**10.9**（并发只在单进程多线程内验证、
    跨进程仅 `DatabaseBusy`）**未逐条搬入现行第 8 节**，仍需在
    `git show 9a96444:docs/product-final-validation.md` 第 601–626 行查阅；本节明确保留该披露，
    后续轮次不得把它们当成已关闭项。
- 继承缺口（评审 F2）本轮**不整改也不弱化**，现行第 8 节继续显式登记：13 个冻结字面测试 target
  名缺失、`src/bin/v1_load.rs` 不存在、`Cargo.toml` 版本仍为 `0.1.0`、
  `spec/v1/acceptance-map.md` 状态仍为“未验证”。
- 本节不改变任何判定：`exit 0 / 挂钟 396.8 s / 38 个 test result: ok / 0 failed / 4 ignored`
  只属于返修轮 `60c7bc2` 的历史观测；统一入口的最新本轮实测仍是文首恢复子任务 4 记录的
  `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`（验证对象 `0b47889`，
  外部挂钟 303.81 s）。历史数字与本轮数字互为对照，**不得互相替代或冒记**。
- 本轮（恢复子任务 1）没有重跑统一验收入口，也没有重跑
  `cargo test --all-targets --features failpoints`；该复核属于本次修复的后续步骤，其命令、退出码、
  计数与 HEAD sha 由后续步骤实测后单独追加，本节不预先写入未实际执行的结果。

---

## 保留声明核对（恢复子任务 2，交接执行编号 `14b3540d80bd`；恢复次数 0，监督轮次 2）

> **本节性质**：只核对并更正“保留声明”本身。本轮没有重跑任何验收命令，因此不新增、不改写任何
> 实测数字；上文第 0–10 节与各恢复子任务节的实测结论、阈值、判定与缺口披露逐字保持原状。
> 下表的数值全部是本轮在当前工作区、当前分支上以**只读** git 命令实际得到的输出。
>
> **编号说明**：本文沿用各轮原文的「恢复子任务 N」标题，因此历史上出现过两个「恢复子任务 2」
> 指代——交接 `20a3173df949`（提交 `8b3e7cf`，上文标为“恢复子任务 2（历史实测，保留）”）与本轮
> 交接 `14b3540d80bd`（本节）。两者不是同一轮，本轮的标识以本节与文首『恢复子任务 2 补充』为准。

### 本轮身份

| 项 | 值 |
|---|---|
| 工作区 / 分支 | `/root/multi-agent-db/workspaces/0f4a0e208503` / `task/0f4a0e208503` |
| 起点 HEAD（核对对象） | `39d8117ddc081020022a755b7d123a8dc4049537`（`docs(v1): restore repair-round section 13 and correct retention claims`），开始核对前 `git status --porcelain` 无输出 |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 0（已是祖先）；本轮未 merge、未 checkout 其他分支、未操作 main、未推送 |
| 本轮改动范围 | `git diff --name-only` → 仅 `docs/product-final-validation.md`；`src/`、`tests/`、`spec/`、`Cargo.toml` 未动，未修改任何测试或冻结规格 |
| 交付边界 | 本文仍只是验证记录，**不是**产品验收或发布标记；R01–R16 判定与缺口裁决仍归集成控制器 / 编排器 |

### 被更正的两处保留声明（原文、失实点、现状）

| 位置（更正前） | 原声明 | 与 git 历史不符之处 | 现状（本轮之后） |
|---|---|---|---|
| `a6a293a` 版第 81 行（恢复子任务 4 一节「一致性核对结论与本轮未覆盖风险」末条） | “下方前次恢复子任务 4 及更早记录全部保留，仅改标为历史，避免与本次交接混淆。” | “更早记录”的主体是 `5fd5367` 的重写版（`git diff --numstat 9a96444 5fd5367` → `293 628`，752 行 → 416 行）：旧第 6、7、9、13 节整节不在，旧第 8 节的 8.1 变体行与 8.2 CLI 两轮实测删除，旧第 10、11、12 节被压写为现第 8、9、10 节；另外 `8b3e7cf` 替掉了恢复子任务 1 的 300.09 s 统一入口记录与 `--no-run`（5.38 s）编译记录 | `39d8117` 已改写为『保留情况更正』逐点清单；本轮在该清单内补齐旧第 8、9、10、12 节的存活/删减口径，并补充 `8b3e7cf` 额外删除项，全部结论下方核对表可复核 |
| `a6a293a` 版第 306 行（“更早历史验证记录”节首注第一句） | “以下内容原样保留用于追溯……” | 该节正文即 `5fd5367` 重写版，标题标注的 `9a96444` 只是那次重写的验证对象；“原样保留”会被当成可引用 `9a96444` 原文 | `39d8117` 已改为“**并非 `9a96444` 版的原样副本**”；本轮把节号映射写准（旧 4→新 6、旧 8→新 7、旧 10→新 8、旧 11→新 9、旧 12→新 10），并说明该节第 8 节标题里的“原样移交”指缺口原样移交系统诊断，不是文字条目原样保留 |

### 逐节核对（本轮实际执行的只读命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 重写规模 | `git diff --numstat 9a96444 5fd5367 -- docs/product-final-validation.md`；`git show <rev>:… \| wc -l` | `293 628 docs/product-final-validation.md`；`752` → `416` | 与『保留情况更正』登记的 293 插入 / 628 删除一致 |
| 旧版节行号 | `git show 9a96444:docs/product-final-validation.md \| grep -n "^## "` | 第 6 节 482、第 7 节 528、第 8 节 541、第 9 节 566、第 10 节 601、第 11 节 627、第 12 节 666、第 13 节 684（含 6.1 于 507、9.1 于 580） | 更正条目引用的行号区间（482–527 / 528–540 / 566–600 / 601–626 / 627–665 / 666–683 / 684–752）正确 |
| 新版节行号 | `git show 5fd5367:docs/product-final-validation.md \| grep -n "^## "` | 0/1/2/3/4/5/6/7/8/9/10 依次 22、38、50、65、105、125、296、317、334、372、404 | 旧第 6、7、9、13 节在新版**无对应节**；旧 4→新 6、旧 8→新 7、旧 10→新 8、旧 11→新 9、旧 12→新 10 |
| 返修数字被删规模 | `git diff 9a96444 5fd5367 -- docs/product-final-validation.md \| grep -c '^-.*396\.8'` | `3` | 修复后挂钟 `396.8 s` 的三条记录（文首『返修增量』、旧第 0 节摘要行、旧 13.3 表末行）确被该提交删除 |
| 旧第 6 节残留 | 对 `5fd5367` 版 `grep -c 批次` / `grep -c 599` | `批次=1`、`599=0`（旧版分别 9、3） | 批次 A–E 组件矩阵与 6.1 全量默认 `cargo test`（36 个测试二进制 / 599 passed / 0 failed / 4 ignored）整节删除；新版残留的唯一“批”字是第 5 节 R01 的“180,000 行 × 1,500 B / 900 批”，与批次矩阵无关；新第 4 节只有 `cargo test --all-targets --features failpoints` 一条命令与 622 passed / 0 failed / 4 ignored 合计 |
| 旧第 7 节残留 | `git diff 9a96444 5fd5367 -- docs/product-final-validation.md \| grep -E "^-" \| grep -cE "174 passed\|191 passed"` | `4` | v0.1 历史回归逐命令表（默认 174、`--features failpoints` 191、release 191）连同第 0 节摘要行被删；新第 9 节仅在注释里写“含统一入口与 v0.1 回归”，无逐项数值 |
| 旧第 8 节残留 | 对 `5fd5367` 版 `grep -c run_samples` / `grep -c 41_cli_samples` / `grep -c order_inventory` | `0` / `0` / `0`（旧版 3 / 5 / 4） | 8.1 的 `order_inventory` 命名变体行与 8.2「CLI 两轮实测」（驱动脚本、`41_cli_samples*` 日志、第一轮越界写法产生的 2 条假失败说明与覆盖清单）未进入现第 7 节，现第 7 节只有 `orders_inventory` 样例 |
| 旧第 9 节残留 | 对 `5fd5367` 版 `grep -c serde` / `grep -c 死链` / `grep -c 5EED` | `0` / `0` / `2`（旧版 1 / 2 / 2） | 静态检查表与 9.1 登记对照表整节删除；仅 9.1 的种子结论以新第 8 节第 6 条留存，运行时依赖（`serde`/`serde_json`/`crc32fast`）、Markdown 死链（168 条 / 0 死链）与文档-实现一致性三行无幸存者 |
| 旧第 10 节被压写 | 旧版 `sed -n '601,626p' \| grep -c '^\| 10\.'`；新版 `sed -n '334,371p' \| grep -cE "^[0-9]+\."`；新版 `grep -c 假失败` | `17` → `16`；`0` | 缺口从 17 行四列表（缺口 / 触发复现 / 期望行为 / 归属）压成 16 条编号清单，10.6 / 10.8 / 10.9 未逐条搬入（与文末 13.6 的登记一致，本轮不新增缺口、只把删减写明） |
| 旧第 11 节残留 | 对 `5fd5367` 版 `grep -c snapshot-run` | `0`（旧版 `5`） | `target/snapshot-run{1,2,3}/` 快照目录、`62_limit_pushdown_probe.log`、`run_limit_probe.sh`、`run_batch_d.sh` 等索引全部删除，新第 9 节只剩命令清单与 `target/validate/`、`target/product-acceptance-evidence/` 两个路径 |
| 旧第 12、13 节 | 旧版第 666–683 行第 4 条 vs 新第 10 节第 4 条；对 `5fd5367` 版 `grep -c 返修增量` / `grep -c dml_row_scan_bounds` | 新第 10 节第 4 条只有“本轮仅更新本文档；未修改 `src/`、`tests/`、`spec/`，未合并 main、未推送”；`返修增量=0`、`dml_row_scan_bounds=0` | 缺口归属分解与 `324ab7a` / `60c7bc2` 的改动归属条目被泛化；返修轮的根因与修复函数名在该提交后完全查不到（直到 `39d8117` 恢复） |
| 恢复子任务 1 记录被替 | `git show 8b3e7cf -- docs/product-final-validation.md \| grep -c '^-.*5\.38'`；当前文档 `grep -c '5\.38'` | `1` / `0` | `8b3e7cf` 删除了恢复子任务 1 的 `--no-run` 单独编译记录（exit 0 / `Finished ... in 5.38s`）与 300.09 s 汇总行；其 `cargo build --release` 2.89 s 与 `--all-targets` 622 passed / 0 failed / 4 ignored 保留至今，两处“保留”声明均按此改写 |
| `39d8117` 恢复是否逐字 | `git show 9a96444:docs/product-final-validation.md \| sed -n '686,752p' > /tmp/old13.txt; sed -n '820,886p' docs/product-final-validation.md > /tmp/new13.txt; diff /tmp/old13.txt /tmp/new13.txt`（同法比对第 3–11 行与本文 811–819 行） | 两条 `diff` 均无输出（67 行 / 9 行逐字一致） | 文首『返修增量』与 13.1–13.4 确为逐字恢复，未改数字、阈值或结论；“本轮已恢复”的表述成立 |
| 链内改动性质 | `git log --oneline a6874a0..HEAD \| wc -l`；同命令列出 | `10`；仅 `60c7bc2` 为 `fix(v1)`，其余 9 个为 `docs(v1)`（含 `39d8117` 与本轮新增的文档提交） | 与 13.5 登记的“基线 → HEAD 唯一源码改动”一致，本轮未引入任何代码或测试改动 |

### 本轮已恢复 / 仍缺（明确口径）

- **已在 `39d8117`（文中标注的「恢复子任务 1 补充」）恢复、本轮复核为逐字一致**：`9a96444` 版文首
  『返修增量』说明块（第 3–11 行）与第 13 节 13.1–13.4（第 686–752 行），含 900 s 超时根因、
  `src/v1/planner.rs` 新增 `dml_row_scan_bounds` 仅按主键谓词收窄 UPDATE/DELETE 行树扫描、
  `src/v1/executor.rs` 相应改动、修复后 `cargo test --all-targets --features failpoints`
  **exit 0 / 挂钟 396.8 s**、38 个 `test result: ok` / 0 failed / 4 ignored、R15 证据
  `git_sha=60c7bc2`，以及二级索引 DML 仍全表扫描等边界披露。
- **本轮（恢复子任务 2）恢复的是“声明层面的准确性”**：把两处失实的保留声明（旧第 81 行“全部保留”、
  旧第 306 行“原样保留”）的替代表述补齐到可逐节复核的程度，共四处：旧第 9 节结论的实际存活位置、
  旧第 8 节（8.1 变体行 + 8.2 CLI 两轮实测）被删除、旧第 10 节缺口表 → 现第 8 节的条目与列削减、
  旧第 12 节第 4 条改动归属记录被泛化；另补 `8b3e7cf` 删除恢复子任务 1 `--no-run` 编译记录一项。
  同时按 `5fd5367` 的提交说明与其第 4 节自述写明删除/改写的**原因**，不虚构 git 之外的动机。
- **仍未逐字恢复（文档缺口，只能经 git 查阅）**：旧第 6 节（482–527 行）、第 7 节（528–540 行）、
  第 9 节（566–600 行）整节；旧第 8 节的 8.1 `order_inventory` 变体行与 8.2（541–565 行）；旧第 10 节
  缺口表的 10.6 / 10.8 / 10.9 三条与四列结构（601–626 行）；旧第 11 节的快照目录与探针脚本索引
  （627–665 行）；旧第 12 节的缺口归属分解与改动归属条目（666–683 行）。查阅命令：
  `git show 9a96444:docs/product-final-validation.md`。
- 本节**不改变任何判定**：`5fd5367` 那一轮以及后续各恢复子任务在各自 HEAD 上的 exit 0、
  16 passed / 0 failed / 0 ignored / 0 filtered out、622 passed / 0 failed / 4 ignored、303.81 s 等
  历史与本轮数值均原样保留，历史数字与本轮数字互为对照，**不得互相替代或冒记**。
- 本文件仍**不声明产品验收通过、不声明已包含全部历史证据**；上述文档缺口连同既有的 13 个冻结字面
  测试 target 名缺失、`src/bin/v1_load.rs` 不存在、`Cargo.toml` 版本仍为 `0.1.0`、
  `spec/v1/acceptance-map.md` 状态仍为“未验证”、R04 非真实掉电、冷备份、R12 证据文件名 slug 碰撞等
  实体缺口，一并移交控制器 / 系统诊断裁决。本轮未重跑统一验收入口，也未重跑
  `cargo test --all-targets --features failpoints`；该复核仍由后续步骤实测后单独追加，本节不预先
  写入未实际执行的结果。

---

## 最终复核与结论追加（恢复子任务 3，交接执行编号 `0f4a0e208503`；恢复次数 0，监督轮次 2）

> **本节性质**：本次只完成恢复子任务 3 的三件事——(1) 核对改动范围（相对上一提交只有
> `docs/product-final-validation.md` 变更，`src/`、`tests/`、`spec/`、`Cargo.toml` 零改动）；(2) 在当前
> HEAD 上重新实跑规定的统一产品验收入口并记录退出码、计数与耗时；(3) 把复核命令、实际结果与当时的
> HEAD sha 追加到本文结论。**本节所有数字均为本轮在当前工作区、当前分支实测所得**，不引用、不替代上文
> 任何历史轮次的数字；上文历史数字同样原样保留、互为对照。本节不宣告产品验收通过，也不标记发布。
>
> **编号说明**：本文沿用各轮原文的「恢复子任务 N」标题，因此历史上出现过两个「恢复子任务 3」指代——
> 交接 `b4209dd7cb3b`（工作区 `708bdc4e37f4`，验证对象 HEAD `8b3e7cf`，即上文『恢复子任务 3：规定
> 最终验证汇总』一节）与本轮交接 `0f4a0e208503`（本节）。两者不是同一轮，本轮标识以本节与文首
> 『恢复子任务 3 补充』为准。

### 本轮身份

| 项 | 值 |
|---|---|
| 工作区 / 分支 | `/root/multi-agent-db/workspaces/01cd23f907d9` / `task/01cd23f907d9`（只在当前 PWD 与当前任务分支操作，未访问兄弟工作区） |
| 验证对象 HEAD（重跑时） | `4ca2625be68f74327f992aa3ba8fdd75b5e27c33`（`docs(v1): correct retention claims and log retention audit round 2`），重跑前 `git status --porcelain` 无输出 |
| 继承方式 | 当前工作区即从保留成果提交 `4ca2625` 创建；本轮未 cherry-pick、未 rebase、未访问其他工作区 |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 **0**（交接指定集成提交已是 HEAD 祖先），因此**未执行** `git merge --no-edit a6874a0…`；未 checkout 其他分支、未操作 main、未推送 |
| 工具链（本轮实测） | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)`；与 R15 子日志自述行 `EVIDENCE R15 machine=… rustc=rustc 1.100.1 (20ddd0171 2026-11-25) cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)` 一致 |
| 机器（R15 子日志自述） | `uname=[Linux GeekPro 6.14.0-37-generic … x86_64]`、`cpu=Intel(R) Core(TM) i7-14700F`、`cpus=28`、`MemTotal: 32539316 kB` |

### 1. 改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 复核起点工作树 | `git status --porcelain` | 无输出 | 干净；重跑与核对均在 `4ca2625` 的原始内容上进行 |
| 上一提交的范围（即本次子任务的基线） | `git diff --stat HEAD~1 HEAD` | ` docs/product-final-validation.md \| 165 +++++++++++++++++++++++++++++++++++----`<br>` 1 file changed, 150 insertions(+), 15 deletions(-)` | 上一提交（恢复子任务 2）仅改本文档 |
| 上一提交的文件名与增删 | `git diff --numstat HEAD~1 HEAD` | `150	15	docs/product-final-validation.md`（单行） | 单文件；`src/`、`tests/`、`spec/`、`Cargo.toml` 不在其中 |
| 本轮重跑后源码/测试/规格是否被改动 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出（重跑前后各测一次，均为空） | **零改动**：本轮未修改任何实现、测试或冻结规格，也未改依赖清单/锁文件 |
| 工作区相对 HEAD 的脏文件 | `git diff --name-only HEAD`（写入本节后、提交前） | 仅 `docs/product-final-validation.md` | 本节是本轮唯一新增内容；`target/` 为 gitignore 构建产物，未纳入 Git |
| 全链（基线 → HEAD）改动性质 | `git diff --name-status a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` | `A	docs/product-final-validation.md`<br>`M	src/v1/executor.rs`<br>`M	src/v1/planner.rs` | 基线 → HEAD 的唯一源码改动仍是返修提交 `60c7bc2`（`+24/-14` 量级，根因与验证见第 13 节）；`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 无改动 |
| 同上（仅源码目录） | `git diff --stat a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD -- src tests spec Cargo.toml Cargo.lock` | ` src/v1/executor.rs \| 18 ++++--------------`<br>` src/v1/planner.rs  \| 24 ++++++++++++++++++++++++`<br>` 2 files changed, 28 insertions(+), 14 deletions(-)` | 与第 13 节登记的改动范围逐字一致，本轮未新增代码改动 |
| 未纳入 Git 的凭据/产物 | `cat .gitignore`；`git status --porcelain` | `.gitignore` 含 `/target/`、`.env*`、`*.csv`、`*apiKey*`、`*.db`、`*.wal`、`/.runtime/`；`git status --porcelain` 仅列出本文档 | 无 API key、原始 CSV、环境文件、运行时数据库或代理日志进入 Git |

### 2. 统一产品验收入口重跑（本轮实测；编译与运行分开）

两条命令都在当前工作区根目录执行，shell 启用 `pipefail`，用
`/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x'` 计时并以 `tee` 保存合并后的 stdout/stderr；
运行命令**未**追加测试名过滤、`--ignored` 或 `--nocapture`。

| 顺序 | 实际命令 | 退出码 | 本轮实际结果与日志 |
|---|---|---|---|
| 1 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints --no-run` | **0**（`EXIT_CODE=0`） | `` Finished `release` profile [optimized] target(s) in 5.41s ``，外部挂钟 **5.44 s**，可执行文件 `target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a`；`target/validate/recovery-subtask3-build.log`（起始 01:36:16、结束 01:36:22 +0800） |
| 2 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | **0**（`EXIT_CODE=0`） | **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 283.54s`**，libtest **283.54 s**、外部挂钟 **283.58 s**；`target/validate/recovery-subtask3-product-acceptance.log`（起始 01:36:28、结束 01:41:12 +0800，即 2026-12-04 01:36:28 → 01:41:12 +0800） |

第 2 条命令的顶层输出原样如下（16 个 `req_rNN_... ... ok`，编号 R01–R16 连续、无缺失、无重复，
顶层无 ignored、无 filtered out）：

```
    Finished `release` profile [optimized] target(s) in 0.02s
     Running tests/product_acceptance.rs (target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a)

running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 283.54s

WALL_SECONDS=283.58
EXIT_CODE=0
```

### 3. R01–R16 子进程证据（本轮重跑生成，`target/product-acceptance-evidence/`）

本轮运行后该目录共 **20** 个 `.log`；`grep -l "^exit: exit status: 0" *.log | wc -l` → **20**，
`grep -h "^exit:" *.log | grep -v "exit status: 0" | wc -l` → **0**，
`grep -h "^test result:" *.log | grep -v " 0 failed" | wc -l` → **0**：所有被 spawn 的子命令均 exit 0、
所有子日志均 0 failed。存活子日志中的 `test ... ok` 行合计 **36** 行（`grep -h "^test .* \.\.\. " *.log | sort -u | wc -l` → 36）；
因 R12 的 4 个 `v1_public_api` 具名 spawn 只保留最后一个日志，该计数不等于本轮实际 spawn 的子用例总数，
本文不用它替代 harness 的内存断言。子日志的 `filtered out` 非零是 harness 为各项选择独立 QA 用例所加的固定
filter 所致，如实保留，不当作全 target 无过滤运行。`P/F/I/M/O` 依次为 passed/failed/ignored/
measured/filtered out。

| 需求 | 本轮顶层结果 | 本轮子进程 target / filter → 汇总（挂钟） |
|---|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` → **ok** | `v1_resource_acceptance` / `r01_` → **2/0/0/0/4**，49.08 s |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` → **ok** | `v1_resource_acceptance` / `r02_` → **1/0/0/0/5**，9.40 s；`v1_storage_acceptance` / `r02_` → **2/0/0/0/9**，21.63 s |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` → **ok** | `v1_resource_acceptance` / `r03_` → **1/0/0/0/5**，4.90 s；`v1_storage_acceptance` / `r03_` → **2/0/0/0/9**，7.37 s |
| R04 | `req_r04_crash_and_corruption_recovery` → **ok** | `v1_recovery` / `r04_` → **3/0/0/0/0**，44.61 s；日志记录 6 边界 × 20 种子 = **120 次子进程 abort**，并显式写明 `process interruption, NOT real power loss` |
| R05 | `req_r05_concurrent_sessions_and_isolation` → **ok** | `v1_concurrency_acceptance` / `r05_` → **5/0/0/0/11**，4.39 s |
| R06 | `req_r06_conflict_and_resource_lifecycle` → **ok** | `v1_concurrency_acceptance` / `r06_` → **8/0/0/0/8**，3.74 s |
| R07 | `req_r07_schema_and_constraints` → **ok** | `v1_sql_acceptance` / `r07_` → **1/0/0/0/6**，0.13 s |
| R08 | `req_r08_relational_queries` → **ok** | `v1_sql_acceptance` / `r08_` → **1/0/0/0/6**，0.04 s（子用例 `r08_join_semantics_and_three_table_expected_rows`，即三表 JOIN 语义断言；命名缺口见第 8 节） |
| R09 | `req_r09_grouping_and_result_shaping` → **ok** | `v1_sql_acceptance` / `r09_` → **1/0/0/0/6**，0.05 s |
| R10 | `req_r10_subqueries_and_expressions` → **ok** | `v1_sql_acceptance` / `r10_` → **1/0/0/0/6**，0.05 s |
| R11 | `req_r11_observable_optimizer` → **ok** | `v1_sql_acceptance` / `r11_` → **1/0/0/0/6**，0.10 s |
| R12 | `req_r12_embedded_api_and_order_sample` → **ok** | `v1_sql_acceptance` / `r12_` → **1/0/0/0/6**，0.06 s；`v1_public_api` 的 4 个具名 filter 全部由本轮顶层测试顺序 spawn 并断言通过，磁盘仅保留最后一个 `data_and_indexes_survive_reopen_and_checkpoint` → **1/0/0/0/32**，0.05 s（第 8 节第 15 条 slug 碰撞仍未修复）；`cargo run --release --example orders_inventory` → exit **0**，末行 `orders_inventory example OK` |
| R13 | `req_r13_sql_differential_against_sqlite3` → **ok** | `v1_sql_acceptance` / `r13_` → **1/0/0/0/6**，0.19 s；≥1000 固定种子差分用例与 10 条方言清单是子用例内部断言（`tests/v1_sql_acceptance.rs:1270-1280`），该子日志不打印计数行，本文不虚构数值 |
| R14 | `req_r14_state_machine_and_concurrency_history` → **ok** | `v1_concurrency_acceptance` / `r14_` → **2/0/0/0/14**，86.07 s；日志记录 `steps=10000` 状态机与 3 个固定种子并发历史（events 654 / 574 / 468，序号唯一） |
| R15 | `req_r15_release_performance_and_resource_baseline` → **ok** | `v1_resource_acceptance` / `r15_` → **2/0/0/0/4**，29.06 s；3 轮 × 100000 行，`rows_per_sec=34397.5 / 34613.6 / 34445.9`，`peak_rss_kib=31488`（上限 131072），`git_sha=4ca2625be68f74327f992aa3ba8fdd75b5e27c33` |
| R16 | `req_r16_release_migration_backup_and_format` → **ok** | 顶层测试内六组检查实际执行；另有干净源码树 `cargo build --release` 独立证据 → exit **0**、`` Finished `release` profile [optimized] target(s) in 5.25s ``（`R16-empty-build-cargo_build_--release.log`）；六组内部检查无各自 libtest 汇总，本文不虚构子测试计数 |

### 4. 关键硬门槛（本轮日志实测值）

| 门槛 | 本轮实测 | 上限 / 要求 | 判定 |
|---|---|---|---|
| R01 有界内存峰值 RSS | `rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=44384 samples=2916 reopen_peak_rss_kib=66084` | ≤ 131072 KiB | 通过（本轮值，与历史轮次互为对照） |
| R02 点查页占比 | 1000 次点查 `pages_read min=3 max=4 avg=3.05`，全扫 `5074` 页 → `ratio=0.079%`；`v1_storage_acceptance` 侧 `min=4 max=6 avg=4.50` 对全扫 `48628` 页 → `0.012%` | < 5% | 通过 |
| R03 单行更新 WAL 增量 | `wal_before=1083140 wal_after=1087280 delta=4140 elapsed=4.182515ms`，自动检查点峰值 `3382780` | ≤ 1048576 B | 通过 |
| R04 崩溃恢复 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)`，6 条边界各 `20/20 seeds completed` | 120 次 abort 全部恢复 | 通过；非真实掉电仍是既定边界，发布文档必须继续显式声明 |
| R13 差分规模 | 子用例内部断言 `cases.len() >= 1000` 与 `DIALECT_MANIFEST.len() == 10` | ≥ 1000 用例 / 10 方言清单 | 通过（断言层，非日志打印值） |
| R14 历史步数 | `steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b` | ≥ 10,000 步 + 3 个固定种子历史 | 通过 |
| R15 release 三轮 + RSS | `rounds=3`、`rows=100000`、`join_p50_us≈495k`、`conc_ops_per_sec≈1155/1161/1177`、`peak_rss_kib=31488`、`db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`、`git_sha=4ca2625` | 三轮稳定 + ≤ 128 MiB | 通过 |
| R16 空树可构建 | 干净临时树 `cargo build --release` exit 0 / 5.25 s | 无本机隐式依赖 | 通过 |

### 5. 结论追加（本轮）

1. 在 HEAD `4ca2625be68f74327f992aa3ba8fdd75b5e27c33` 上，规定命令
   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`
   **exit 0**、**16 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out**，libtest **283.54 s**
   / 外部挂钟 **283.58 s**（2026-12-04 01:36:28 → 01:41:12 +0800）。R01–R16 逐项在顶层输出中按编号
   连续出现，且每项都有本轮新生成的子进程证据日志（20 个，全部 exit 0、0 failed）。
2. 改动范围核对全部通过：相对上一提交只有 `docs/product-final-validation.md` 变更；本轮重跑前后
   `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` 均为空，即 **`src/`、`tests/`、
   `spec/`、`Cargo.toml`、`Cargo.lock` 零改动**；基线 `a6874a0` → HEAD 的源码改动仍只有返修提交
   `60c7bc2` 的 `src/v1/executor.rs` / `src/v1/planner.rs`，与第 13 节登记一致。未修改、未删减
   R01–R16 任何需求条目，未弱化任何断言或阈值，未把失败包装成通过。
3. **本轮不宣称产品完成**：本文仍是验证记录与移交材料，不是产品验收通过标记，也不是发布标记。
   第 8 节登记的 16 条缺口全部原样保留（尤其 13 个冻结字面测试 target 名缺失、
   `src/bin/v1_load.rs` 不存在、`Cargo.toml` 版本仍为 `0.1.0`、`spec/v1/acceptance-map.md` 状态仍为
   “未验证”、R04 非真实掉电、冷备份边界、R12 证据文件名 slug 碰撞），最终判定归独立评审、
   集成控制器与编排器。
4. 本轮未重跑的范围（如实登记，不以统一入口结果冒充）：`cargo test --all-targets --features
   failpoints` 全量回归、第 6 节矩阵中的各冻结字面命令（包括
   `cargo test --release --test v1_storage_acceptance`、
   `cargo test --test v1_btree`、`cargo test --test v1_wal --test v1_checkpoint`、
   `cargo test --test v1_recovery --features failpoints`、`cargo test --test v1_catalog --test v1_constraints`、
   `cargo test --test v1_subquery --test v1_binder`、
   `cargo test --release --test v1_perf -- --ignored --nocapture`
   以及 `v1_isolation`/`v1_join`/`v1_diff_sql`/`v1_release` 等行）
   与 CLI 样例矩阵均**只保留历史轮次记录**，本轮没有新的实测数字。
5. 复现本轮结论：

   ```sh
   cd /root/multi-agent-db/workspaces/01cd23f907d9
   git rev-parse HEAD          # 4ca2625be68f74327f992aa3ba8fdd75b5e27c33
   git diff --stat HEAD~1 HEAD # 仅 docs/product-final-validation.md
   cargo test --release --test product_acceptance --features failpoints --no-run
   cargo test --release --test product_acceptance --features failpoints -- --test-threads=1
   ```

   本轮日志：`target/validate/recovery-subtask3-build.log`、
   `target/validate/recovery-subtask3-product-acceptance.log`；逐项子进程证据：
   `target/product-acceptance-evidence/`。两者均为 gitignore 构建产物，评审按上述命令重新生成。

---

## 最终复核与结论追加（恢复子任务 3 · 交接执行编号 `01cd23f907d9`；恢复次数 0，监督轮次 2）

> **本节性质**：本轮只做三件事——(1) 核对改动范围（相对上一提交只有
> `docs/product-final-validation.md` 变更，`src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 零改动）；
> (2) 在当前 HEAD 上重新实跑规定的统一产品验收入口，记录退出码、逐项计数与耗时；(3) 把复核命令、
> 实际结果与当时的 HEAD sha 追加到本文结论。**本节所有数字均为本轮在当前工作区
> `/root/multi-agent-db/workspaces/212c7410b6cb`、当前分支 `task/212c7410b6cb` 实测所得**，不引用、
> 不替代上文任何历史轮次的数字；上文历史数字同样原样保留、互为对照。本节不宣告产品验收通过，
> 也不标记发布。

### 本轮身份

| 项 | 值 |
|---|---|
| 工作区 / 分支 | `/root/multi-agent-db/workspaces/212c7410b6cb` / `task/212c7410b6cb`（只在当前 PWD 与当前任务分支操作，未访问兄弟工作区、未切换别人的分支） |
| 验证对象 HEAD（重跑时） | `f6b4260f11795f43a2821a3d8aeea1f9072b8842`（`docs(v1): append recovery subtask 3 final review with re-run acceptance evidence`），重跑前 `git status --porcelain` 无输出 |
| 继承方式 | 当前工作区即从保留成果提交 `f6b4260` 创建；本轮未 cherry-pick、未 rebase、未访问其他工作区，只用本目录 `git log/show/diff` 核对 |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 **0**，因此**未执行** `git merge --no-edit a6874a0…`；未 checkout 其他分支、未操作 main、未推送（与 main 的集成仍归控制器） |
| 工具链（本轮实测） | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)` |
| 机器（R15 子日志自述，本轮生成） | `uname=[Linux GeekPro 6.14.0-37-generic … x86_64]`、`cpu=Intel(R) Core(TM) i7-14700F`、`cpus=28`、`MemTotal: 32539316 kB`、`git_sha=f6b4260f11795f43a2821a3d8aeea1f9072b8842` |

### 1. 改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 复核起点工作树 | `git status --porcelain` | 无输出 | 干净；重跑与核对均在 `f6b4260` 的原始内容上进行 |
| 当前 HEAD | `git rev-parse HEAD` | `f6b4260f11795f43a2821a3d8aeea1f9072b8842` | 与交接说明的保留成果提交一致 |
| 上一提交的范围 | `git diff --stat HEAD~1 HEAD` | ` docs/product-final-validation.md \| 184 +++++++++++++++++++++++++++++++++++++++`<br>` 1 file changed, 184 insertions(+)` | 上一提交（恢复子任务 3，交接 `0f4a0e208503`）**仅改本文档** |
| 同上（增删计数） | `git diff --numstat HEAD~1 HEAD` | `184	0	docs/product-final-validation.md`（单行） | 单文件、纯追加；`src/`、`tests/`、`spec/`、`Cargo.toml` 不在其中 |
| 本轮重跑后源码/测试/规格是否被改动 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出（重跑前、重跑后各测一次，均为空） | **零改动**：本轮未修改任何实现、测试、冻结规格，也未改依赖清单/锁文件 |
| 工作区相对 HEAD 的脏文件 | `git status --porcelain`（重跑后、写入本节前） | 无输出（`target/` 为 gitignore 构建产物） | 本轮唯一新增内容是本节文档；无凭据、CSV、运行时数据库进入 Git |
| 全链（基线 → HEAD）改动性质 | `git diff --name-status a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` | `A	docs/product-final-validation.md`<br>`M	src/v1/executor.rs`<br>`M	src/v1/planner.rs` | 基线 → HEAD 的源码改动仍只有返修提交 `60c7bc2`（根因与验证见第 13 节）；`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 无改动 |
| 同上（仅源码目录） | `git diff --stat a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD -- src tests spec Cargo.toml Cargo.lock` | ` src/v1/executor.rs \| 18 ++++--------------`<br>` src/v1/planner.rs  \| 24 ++++++++++++++++++++++++`<br>` 2 files changed, 28 insertions(+), 14 deletions(-)` | 与第 13 节登记的改动范围逐字一致，本轮未新增代码改动 |
| 未纳入 Git 的凭据/产物 | `cat .gitignore`；`git status --porcelain` | `.gitignore` 含 `/target/`、`.env*`、`*.csv`、`*apiKey*`、`*.db`、`*.wal`、`/.runtime/`；`git status --porcelain` 无输出 | 无 API key、原始 CSV、环境文件、运行时数据库或代理日志进入 Git |

### 2. 统一产品验收入口重跑（本轮实测；编译与运行分开）

两条命令都在当前工作区根目录执行，shell 启用 `pipefail`，外层用
`/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x'` 计时。第 1 条用 `tee` 保存合并输出；第 2 条在
后台运行、stdout/stderr 重定向到日志文件，起始/结束时间与外层退出码写入同名 `.meta` 文件。
运行命令**未**追加测试名过滤、`--ignored` 或 `--nocapture`。

| 顺序 | 实际命令 | 退出码 | 本轮实际结果与日志 |
|---|---|---|---|
| 1 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints --no-run` | **0**（`EXIT_CODE=0`） | 全新 `target/` 下编译依赖与测试 target：`` Finished `release` profile [optimized] target(s) in 5.38s ``，外部挂钟 **5.39 s**，可执行文件 `target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a`；日志 `target/validate/handoff-01cd23f9-build.log`（2026-12-04 02:07:00 → 02:07:05 +0800） |
| 2 | `/usr/bin/time -f 'WALL_SECONDS=%e\nEXIT_CODE=%x' cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | **0**（日志尾 `EXIT_CODE=0`，`.meta` `TIME_EXIT=0`） | **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 284.25s`**，libtest **284.25 s**、外部挂钟 **284.28 s**；日志 `target/validate/handoff-01cd23f9-product-acceptance.log`、时间戳 `target/validate/handoff-01cd23f9-product-acceptance.meta`（起始 02:07:13、结束 02:11:58 +0800，即 **4 m 45 s**） |

第 2 条命令的顶层输出原样如下（16 个 `req_rNN_... ... ok`，编号 R01–R16 连续、无缺失、无重复，
顶层无 ignored、无 filtered out）：

```
    Finished `release` profile [optimized] target(s) in 0.01s
     Running tests/product_acceptance.rs (target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a)

running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 284.25s

WALL_SECONDS=284.28
EXIT_CODE=0
```

**关于「真实通过记录」的口径**：req_r01…req_r16 十六项全部在本轮顶层输出中以 `... ok` 出现，
`0 ignored`、`0 filtered out`、`0 measured`，没有任何一项被跳过、过滤或缺失；每项另有本轮新生成的
子进程证据日志（见第 3 节）。这与交接修复要求（缺失 / ignored / 过滤均不通过）逐条对应。

### 3. R01–R16 子进程证据（本轮重跑生成，`target/product-acceptance-evidence/`）

本轮运行后该目录共 **20** 个 `.log`；`grep -l "^exit: exit status: 0" *.log | wc -l` → **20**，
`grep -h "^exit:" *.log | grep -v "exit status: 0" | wc -l` → **0**，
`grep -h "^test result:" *.log | grep -v " 0 failed" | wc -l` → **0**：所有被 spawn 的子命令均 exit 0、
所有子日志均 `0 failed`。子日志中 `test ... ` 行去重后共 **36** 行
（`grep -h "^test .* \.\.\. " *.log | sort -u | wc -l` → 36）；因 R12 的 4 个 `v1_public_api` 具名 spawn
只保留最后一个日志，该计数不等于本轮实际 spawn 的子用例总数，本文不用它替代 harness 的内存断言。
子日志的 `filtered out` 非零是 harness 为各项选择独立 QA 用例所加的固定 filter 所致，如实保留，
不当作全 target 无过滤运行。`P/F/I/M/O` 依次为 passed/failed/ignored/measured/filtered out。

| 需求 | 本轮顶层结果 | 本轮子进程 target / filter → 汇总（挂钟） |
|---|---|---|
| R01 | `req_r01_bounded_page_storage_and_buffer_pool` → **ok** | `v1_resource_acceptance` / `r01_` → **2/0/0/0/4**，48.63 s |
| R02 | `req_r02_persistent_btree_and_secondary_indexes` → **ok** | `v1_resource_acceptance` / `r02_` → **1/0/0/0/5**，9.41 s；`v1_storage_acceptance` / `r02_` → **2/0/0/0/9**，21.44 s |
| R03 | `req_r03_incremental_wal_checkpoint_and_reclaim` → **ok** | `v1_resource_acceptance` / `r03_` → **1/0/0/0/5**，4.93 s；`v1_storage_acceptance` / `r03_` → **2/0/0/0/9**，7.34 s |
| R04 | `req_r04_crash_and_corruption_recovery` → **ok** | `v1_recovery` / `r04_` → **3/0/0/0/0**，45.04 s；日志记录 6 边界 × 20 种子 = **120 次子进程 abort**（6 条均 `20/20 seeds completed`），并显式写明 `process interruption, NOT real power loss` |
| R05 | `req_r05_concurrent_sessions_and_isolation` → **ok** | `v1_concurrency_acceptance` / `r05_` → **5/0/0/0/11**，4.28 s |
| R06 | `req_r06_conflict_and_resource_lifecycle` → **ok** | `v1_concurrency_acceptance` / `r06_` → **8/0/0/0/8**，3.77 s |
| R07 | `req_r07_schema_and_constraints` → **ok** | `v1_sql_acceptance` / `r07_` → **1/0/0/0/6**，0.13 s |
| R08 | `req_r08_relational_queries` → **ok** | `v1_sql_acceptance` / `r08_` → **1/0/0/0/6**，0.05 s（子用例 `r08_join_semantics_and_three_table_expected_rows`，即三表 JOIN 语义断言；命名缺口见第 8 节） |
| R09 | `req_r09_grouping_and_result_shaping` → **ok** | `v1_sql_acceptance` / `r09_` → **1/0/0/0/6**，0.04 s |
| R10 | `req_r10_subqueries_and_expressions` → **ok** | `v1_sql_acceptance` / `r10_` → **1/0/0/0/6**，0.04 s |
| R11 | `req_r11_observable_optimizer` → **ok** | `v1_sql_acceptance` / `r11_` → **1/0/0/0/6**，0.10 s |
| R12 | `req_r12_embedded_api_and_order_sample` → **ok** | `v1_sql_acceptance` / `r12_` → **1/0/0/0/6**，0.07 s；`v1_public_api` 的 4 个具名 filter 全部由本轮顶层测试顺序 spawn 并断言通过，磁盘仅保留最后一个 `data_and_indexes_survive_reopen_and_checkpoint` → **1/0/0/0/32**，0.06 s（第 8 节登记的证据文件名 slug 碰撞仍未修复）；`cargo run --release --example orders_inventory` → exit **0**，stdout 末行 `orders_inventory example OK` |
| R13 | `req_r13_sql_differential_against_sqlite3` → **ok** | `v1_sql_acceptance` / `r13_` → **1/0/0/0/6**，0.18 s；≥1000 固定种子差分用例与 10 条方言清单是子用例内部断言（本轮核对：`tests/v1_sql_acceptance.rs:1271` `assert_eq!(DIALECT_MANIFEST.len(), 10)`、`:1274` `cases.len() >= 1000`、`:1311` `sqlite_cases.len() == cases.len()`），该子日志不打印计数行，本文不虚构数值 |
| R14 | `req_r14_state_machine_and_concurrency_history` → **ok** | `v1_concurrency_acceptance` / `r14_` → **2/0/0/0/14**，86.67 s；日志记录 `steps=10000` 状态机与 3 个固定种子历史（events 654 / 574 / 468，序号唯一），另有 `run A 29.747721818s, run B 27.905935254s, run C (no restarts) 22.784104034s` |
| R15 | `req_r15_release_performance_and_resource_baseline` → **ok** | `v1_resource_acceptance` / `r15_` → **2/0/0/0/4**，29.32 s；3 轮 × 100000 行，`rows_per_sec=33897.5 / 34340.3 / 34533.9`，`peak_rss_kib=32288`（上限 131072），`git_sha=f6b4260f11795f43a2821a3d8aeea1f9072b8842` |
| R16 | `req_r16_release_migration_backup_and_format` → **ok** | 顶层测试内六组检查实际执行（本轮核对函数：`tests/product_acceptance.rs:579/606/661/751/806/862` = `assert_clean_source_tree`、`empty_source_build`、`legacy_and_migration`、`backup_and_restore`、`format_and_wal_version_rejection`、`cli_round_trip`）；另有干净源码树 `cargo build --release` 独立证据 → exit **0**、`` Finished `release` profile [optimized] target(s) in 5.44s ``（`R16-empty-build-cargo_build_--release.log`，临时树 `/tmp/geekdb-product-acceptance-empty-build-840269-…`）；六组内部检查无各自 libtest 汇总，本文不虚构子测试计数 |

### 4. 关键硬门槛（本轮日志实测值）

| 门槛 | 本轮实测 | 上限 / 要求 | 判定 |
|---|---|---|---|
| R01 有界内存峰值 RSS | `rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=30064 limit=131072 KiB samples=2881 child_self_reported_kib=29996 reopen_peak_rss_kib=66084`（预生成 `sql_file=273329047 bytes`，`payload=270000000 bytes`） | ≥256 MiB 用户载荷、8 MiB 池、峰值 ≤ 131072 KiB | 通过（本轮值，与历史轮次互为对照） |
| R02 点查页占比 | 1000 次点查 `pages_read min=3 max=4 avg=3.05`，全扫 `5074` 页 → `ratio=0.079%`；`v1_storage_acceptance` 侧 `min=4 max=6 avg=4.50` 对全扫 `48628` 页 → `0.012%` | < 5% | 通过 |
| R02 二级索引 / 页重用 | 二级等值 `2000 rows, pages_read=8253, rows_visited=2000`（全扫 48628）；PK range 200 行 `pages_read=102`；删除 2000 行 `freelist 0 -> 298`，重插后 `freelist 298 -> 0`；重启后 `pages=57318 leaves=37872 cells=100000 height=4`，overflow 链校验 605 条 | 索引可用、删除页可重用、重启一致 | 通过 |
| R03 单行更新 WAL 增量 | `wal_before=1083140 wal_after=1087280 delta=4140 limit=1048576 elapsed=2.644165ms`；storage 侧同一断言 `delta = 4140 bytes (1 pages) in 8.318325ms`；检查点 `wal bytes 292276660 -> 1116100`、segments 71 → `[71]`；自动检查点峰值 `3382780` | ≤ 1048576 B | 通过 |
| R04 崩溃恢复 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)`，6 条边界各 `20/20 seeds completed`；损坏用例 `segments [1..7] records 7 wal bytes 414380 data pages 83` | 120 次 abort 全部恢复 | 通过；**非真实掉电仍是既定边界**，发布文档必须继续显式声明 |
| R05 并发会话 | 8 会话 `distinct_sessions=8`；无脏读；丢失更新 `writers=156 committed=123 rolled_back=33 final=123`；串行化历史 `writers=160 committed=116 final=116`；写偏斜 `deductions=1 final total=50`；活动读者未被等待写者饿死（`writer waited 309.634271ms then committed`） | ≥8 会话、无脏读、无丢失更新、serializable | 通过 |
| R06 冲突与资源 | 压力 `ops=1008 commits=408 rollbacks=76 timeouts=326 max_wait=25.361978ms err_cases=88`；15 类错误、14 个错误后事务提交；1 MiB 池 64 次 `ResourceLimit` 全部恢复；第二进程 `DatabaseBusy`；零超时时限 `58.582µs` 立即 `LockTimeout` | 有界等待、无死锁、释放后可用 | 通过 |
| R13 差分规模 | 子用例内部断言 `cases.len() >= 1000` 与 `DIALECT_MANIFEST.len() == 10`，并 `sqlite_cases.len() == cases.len()` | ≥ 1000 用例 / 10 方言清单 | 通过（断言层，非日志打印值） |
| R14 历史步数 | `steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b trace=0x40545bcda9b1c7c8 data_bytes=12288 wal_segments=1 wal_bytes=11096680`；3 个固定种子历史 events 654 / 574 / 468（序号唯一） | ≥ 10,000 步 + 3 个固定种子历史 | 通过 |
| R15 release 三轮 + RSS | `rounds=3`、`rows=100000`、`rows_per_sec=33897.5 / 34340.3 / 34533.9`、`join_p50_us≈505668 / 502650 / 502364`、`conc_ops_per_sec≈1175.6 / 1179.8 / 1113.7`、`peak_rss_kib=32288 limit_kib=131072 samples=2906`、`db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`、`git_sha=f6b4260` | 三轮稳定 + ≤ 128 MiB | 通过 |
| R16 空树可构建 | 干净临时树 `cargo build --release` exit 0 / 5.44 s；源码树干净断言在 `assert_clean_source_tree()` 内执行 | 无本机隐式依赖 | 通过 |

### 5. 结论追加（本轮）

1. 在 HEAD `f6b4260f11795f43a2821a3d8aeea1f9072b8842` 上，规定命令
   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`
   **exit 0**、**16 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out**，libtest **284.25 s** /
   外部挂钟 **284.28 s**（2026-12-04 02:07:13 → 02:11:58 +0800）。R01–R16 逐项在顶层输出中按编号
   连续出现（无缺失、无 ignored、无 filtered out），且每项都有本轮新生成的子进程证据日志
   （20 个，全部 `exit status: 0`、全部 `0 failed`）。交接修复要求点名的
   req_r01…req_r16 真实通过记录由本节第 2/3 节满足。
2. 改动范围核对全部通过：相对上一提交（`4ca2625`）只有 `docs/product-final-validation.md` 变更
   （184 插入 / 0 删除）；本轮重跑前后 `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock`
   均为空，即 **`src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 零改动**；基线 `a6874a0` → HEAD 的
   源码改动仍只有返修提交 `60c7bc2` 的 `src/v1/executor.rs` / `src/v1/planner.rs`，与第 13 节登记一致。
   未修改、未删减 R01–R16 任何需求条目，未弱化任何断言或阈值，未把失败包装成通过，未新增代码改动。
3. **本轮不宣称产品完成**：本文仍是验证记录与移交材料，不是产品验收通过标记，也不是发布标记。
   第 8 节登记的缺口全部原样保留（本轮在当前工作区再次确证：`spec/v1/acceptance-map.md` 第 4 行仍为
   「当前状态:全部未验证」、R01–R16 各行状态列仍为「未验证」；`Cargo.toml` 第 3 行仍为
   `version = "0.1.0"`；`src/bin/` 不存在（`ls src/bin` → `No such file or directory`，即
   `src/bin/v1_load.rs` 缺失）；`tests/v1_isolation.rs`、`tests/v1_join.rs`、`tests/v1_diff_sql.rs`、
   `tests/v1_release.rs` 仍缺失；R04 非真实掉电、冷备份边界、R12 证据文件名 slug 碰撞未变），
   最终判定归独立评审、集成控制器与编排器。
4. 本轮未重跑的范围（如实登记，不以统一入口结果冒充）：`cargo test --all-targets --features
   failpoints` 全量回归、第 6 节冻结字面命令矩阵（`cargo test --release --test v1_storage_acceptance`、
   `cargo test --test v1_btree`、`cargo test --test v1_wal --test v1_checkpoint`、
   `cargo test --test v1_recovery --features failpoints`、`cargo test --test v1_catalog --test v1_constraints`、
   `cargo test --test v1_subquery --test v1_binder`、
   `cargo test --release --test v1_perf -- --ignored --nocapture` 以及 `v1_isolation`/`v1_join`/
   `v1_diff_sql`/`v1_release` 等行）、第 7 节 CLI 样例矩阵均**只保留历史轮次记录**，本轮没有新的
   实测数字；本轮新增实测仅限上表两条命令及其 spawn 的 20 份子进程证据。
5. 复现本轮结论：

   ```sh
   cd /root/multi-agent-db/workspaces/212c7410b6cb
   git rev-parse HEAD          # f6b4260f11795f43a2821a3d8aeea1f9072b8842
   git diff --stat HEAD~1 HEAD # 仅 docs/product-final-validation.md（184 插入）
   git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock   # 空
   cargo test --release --test product_acceptance --features failpoints --no-run
   cargo test --release --test product_acceptance --features failpoints -- --test-threads=1
   ```

   本轮日志：`target/validate/handoff-01cd23f9-build.log`（+ `.start` 时间戳）、
   `target/validate/handoff-01cd23f9-product-acceptance.log`（+ `.meta` 起止时间与 `TIME_EXIT`）；
   逐项子进程证据：`target/product-acceptance-evidence/`（20 个 `.log`）。以上均为 gitignore 构建
   产物，未纳入 Git；评审按上述命令在当前工作区重新生成。

---

## 恢复子任务 1：统一验收入口以字面命令直接重跑（交接执行编号 `212c7410b6cb`；恢复次数 0，监督轮次 3）

> **本节性质与本轮边界**：本轮只做「恢复子任务 1」——把冻结的统一产品验收入口**以字面命令直接运行**，
> 并把本轮四条字面命令（统一入口 + `cargo build --release` + `cargo test --all-targets --features failpoints`
> + 实际样例 `cargo run --example orders_inventory`）的命令、退出码、计数、挂钟与当时 HEAD sha 如实追加到本文。
> 本轮**不**重跑第 6 节冻结字面命令矩阵、第 7 节 CLI 样例矩阵，也不宣告产品验收通过或标记发布。
>
> **对应的根因**（交接修复要求原文归纳）：验收器只在登记的字面定向验证输出中查找 req_r01–req_r16 的真实
> `test req_rNN_... ... ok` 行；上一轮登记的定向验证只有 `cargo build --release` 与
> `cargo test --all-targets --features failpoints`，后者捕获输出在到达 `product_acceptance` 结果前被截断，
> 而统一入口当时仅为写文档以 `/usr/bin/time` + `tee` 包装运行、未作为字面定向验证登记，因此验收记录里
> 没有 16 个 req_rNN 的真实 ok 行。两条命令本身均 exit 0，属**验证登记/捕获问题**，非权限或实现失败。
>
> **本轮做法**：统一入口命令串**逐字**为
> `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`，
> 未加 `/usr/bin/time`、未加 `tee`、未加 `--nocapture`、未加 `--ignored`、未加任何测试名过滤，
> 顶层输出（约 1 KB）完整进入捕获窗口；其余三条命令同样逐字直接运行。
> 本轮未改动 `src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`，未删减 R01–R16 任一条需求，
> 未弱化任何断言或阈值，未以历史数字或包装命令替代本轮实测。

### 本轮身份

| 项 | 值 |
|---|---|
| 工作区 / 分支 | `/root/multi-agent-db/workspaces/95eb53602bf1` / `task/95eb53602bf1`（只在当前 PWD 与当前任务分支操作；未访问兄弟工作区、未切换或修改 main、未推送） |
| 本轮 HEAD（四条命令运行前后一致） | `1d3219055f6c9b1f6107e4a5a5b43048e494eea9` — `docs(v1): append recovery subtask 3 review for handoff 01cd23f907d9` |
| 继承方式 | 当前工作区即从保留成果提交 `1d32190` 创建；本轮只用本目录 `git log/show/diff` 核对，未 cherry-pick、未 rebase |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 **0**，故**未执行** `git merge --no-edit a6874a0…`；与最新 main 的集成仍归控制器 |
| 工具链（本轮实测） | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)` |
| 机器（本轮 R15 子日志自述） | `uname=[Linux GeekPro 6.14.0-37-generic … x86_64]`、`cpu=Intel(R) Core(TM) i7-14700F`、`cpus=28`、`MemTotal: 32539316 kB`、`git_sha=1d3219055f6c9b1f6107e4a5a5b43048e494eea9` |
| 时间基准 | 本机 `date '+%F %T.%3N %z'`（+0800），四条命令的起止采样见第 2 节 |

### 1. 改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 运行前工作树 | `git status --porcelain` | 无输出 | 干净；四条命令均在 `1d32190` 的原始内容上执行 |
| 当前 HEAD | `git rev-parse HEAD` | `1d3219055f6c9b1f6107e4a5a5b43048e494eea9` | 与交接说明的保留成果提交一致 |
| 上一提交范围 | `git diff --stat HEAD~1 HEAD` | ` docs/product-final-validation.md \| 199 +++++++…`<br>` 1 file changed, 199 insertions(+)` | 上一提交仅改本文档（纯追加） |
| 基线 → HEAD 全链改动 | `git diff --name-status a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` | `A	docs/product-final-validation.md`<br>`M	src/v1/executor.rs`<br>`M	src/v1/planner.rs` | 源码改动仍只有返修提交 `60c7bc2`（见第 13 节）；`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 无改动 |
| 四条命令运行后源码/测试/规格 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出 | **零改动**：本轮未修改实现、测试、冻结规格、依赖清单或锁文件 |
| 本轮唯一新增内容 | `git status --porcelain`（写入本节前） | 无输出（`target/` 为 gitignore 构建产物） | 仅本文档新增一节；无凭据、原始 CSV、环境文件、运行时数据库或代理日志进入 Git |
| 冻结入口未被弱化 | `grep -n "ignored" tests/product_acceptance.rs`；`grep -rn "\[ignore" tests/product_acceptance.rs` | 两条均无输出 | 16 个 `req_rNN` 用例**没有一个**带 `#[ignore]`；本轮顶层汇总 `0 ignored` 与源码一致 |
| 既有缺口本轮再确认 | `sed -n '1,6p' spec/v1/acceptance-map.md`；`grep -n '^version' Cargo.toml`；`ls src/bin`；`[ -f tests/v1_isolation.rs ] …` | 「**当前状态:全部未验证**」原文仍在第 4 行；`Cargo.toml:3:version = "0.1.0"`；`ls: cannot access 'src/bin': No such file or directory`；`v1_isolation MISSING`、`v1_join MISSING`、`v1_diff_sql MISSING`、`v1_release MISSING` | 第 8 节登记的缺口本轮全部原样存在，未被本轮改写（见第 6 节） |

### 2. 四条字面命令本轮实测（命令 / 退出码 / 计数 / 挂钟）

四条命令都在当前工作区根目录、以**逐字命令串**直接执行（外层没有任何 `time`/`tee`/管道包装，
也不含 `--nocapture`、`--ignored` 或测试名过滤）。挂钟口径：在本条命令之前与之后的相邻两次
`date '+%F %T.%3N %z'` 采样之差，因此包含 ≤ 2 s 的工具调用间隔，是**上界**；命令自身的精确耗时以
其输出内嵌的 cargo/libtest `Finished … in Xs` / `finished in Xs` 为准。以上时间均为本机 +0800。

| # | 本轮实际命令（逐字） | 起始 → 结束 | 挂钟（上界） | 命令自述耗时 | 退出码 | 本轮实际计数与结果 |
|---|---|---|---|---|---|---|
| 1 | `cargo build --release` | 02:42:35.980 → 02:42:46.622 | **10.64 s** | `` Finished `release` profile [optimized] target(s) in 5.23s `` | **0** | 全新 `target/` 下编译 13 个 crate + `geekdb v0.1.0`；无 error、无 warning |
| 2 | `cargo test --all-targets --features failpoints` | 02:42:48.257 → 02:51:14.111 | **505.85 s**（8 m 25.9 s） | `` Finished `test` profile [optimized + debuginfo] target(s) in 12.87s ``；38 个 test target 的 libtest 自述耗时合计 **481.11 s** | **0** | 38 个 test target 汇总：**622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**；其中 `tests/product_acceptance.rs` → **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 141.38s`**；本轮该命令输出完整落入捕获窗口（尾部 `Running unittests examples/orders_inventory.rs` + `test result: ok. 0 passed; …` 可见），未再出现上一轮「只见到前 22 个 engine 单元测试」的截断 |
| 3 | `cargo run --example orders_inventory` | 02:51:16.364 → 02:51:27.831 | **11.47 s** | `` Finished `dev` profile [optimized + debuginfo] target(s) in 3.78s `` | **0** | 六段样例全部执行，末行 `orders_inventory example OK`；关键输出：`second writer blocked: LockTimeout after 300.072651ms (lock_timeout = 300ms)`、`committed: order 7001 for 2 x sku 1000, stock 40 -> 38`、`indexed: pages_read=2 rows_visited=1`（同一行竖线后为 `scan: pages_read=26 rows_visited=600`）、`stats: pages_read=3 rows_visited=9 rows_returned=1`、`kernel rejected the oversell: CHECK stock>=0 violated on products`、`after ROLLBACK: stock = 38, orders = 1, no leftovers`、`rows after reopen: products=600 orders=1 order_items=1`、`explicit checkpoint after recovery: ok` |
| 4 | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | 02:51:27.831 → 02:56:30.408 | **302.58 s**（5 m 02.6 s） | `` Finished `release` profile [optimized] target(s) in 0.66s ``；libtest `` finished in 297.02s `` | **0** | **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 297.02s`**；顶层 16 行 `test req_rNN_... ... ok`（R01–R16 连续、无缺失、无 ignored、无 filtered out）见第 3 节原样输出 |

> 第 2 条命令的 `4 ignored` 是 `tests/v1_perf.rs` 中 4 个既有 `#[ignore]` 用例
> （`r15_performance_baseline`、`r15_reassert_r01`、`r15_reassert_r02`、`r15_reassert_r03`），属冻结测试
> 里既有的 perf-baseline 门控，不是本轮新增、不是失败、也不是过滤；R15 的 release 实测基线由第 4 条命令
> 内 spawn 的 `v1_resource_acceptance` / `r15_release_100k_three_round_workload_and_hard_thresholds` 子用例给出
> （本轮值见第 5 节）。另需说明：`--all-targets` 不包含 doctest，故本轮 doc-test 覆盖仍沿用历史登记。
> 四条命令累计挂钟（02:42:35.980 → 02:56:30.408）**834.43 s ≈ 13 m 54 s**。

### 3. 统一验收入口顶层输出（本轮原样，第 4 条命令）

```
    Finished `release` profile [optimized] target(s) in 0.66s
     Running tests/product_acceptance.rs (target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a)

running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 297.02s
```

即：命令逐字为冻结统一入口，**exit 0**，16 行 `test req_rNN_... ... ok` 覆盖 req_r01…req_r16 全编号，
汇总行 `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`。该命令的这段 stdout 本身即本轮登记
的定向验证输出，验收器可直接在其中匹配到 16 个编号的真实 ok 行，无需任何包装或历史数字。

### 4. R01–R16 逐项子进程证据（本轮新生成，`target/product-acceptance-evidence/`）

第 4 条命令在 02:52:19 → 02:56:27 (+0800) 之间生成 **20 份**证据日志，逐份尾部记录
`exit: exit status: 0`（本轮 `grep -h "exit: exit status" *.log | sort | uniq -c` → `20 exit: exit status: 0`），
18 份含 libtest 汇总行且全部 `0 failed`，另外 2 份分别是 release 样例运行与空源码树构建（无 libtest 汇总）。
下表逐字取自本轮日志（`filtered out` 列是**子进程自身**的既有定向 filter 计数，属冻结
`tests/product_acceptance.rs` 的设计，与顶层入口 `0 filtered out` 不矛盾）。

| 需求（本轮顶层） | 本轮子进程 target / 其汇总行（逐字） | 子进程退出 |
|---|---|---|
| R01 | `v1_resource_acceptance` → `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 49.27s` | exit status: 0 |
| R02 | `v1_resource_acceptance` → `… 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 9.39s`；`v1_storage_acceptance` → `… 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 22.21s` | 两份均 exit status: 0 |
| R03 | `v1_resource_acceptance` → `… 1 passed; 0 failed; … 5 filtered out; finished in 4.93s`；`v1_storage_acceptance` → `… 2 passed; 0 failed; … 9 filtered out; finished in 7.44s` | 两份均 exit status: 0 |
| R04 | `v1_recovery` → `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 46.35s`；日志含 `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)` | exit status: 0 |
| R05 | `v1_concurrency_acceptance` → `… 5 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 4.41s` | exit status: 0 |
| R06 | `v1_concurrency_acceptance` → `… 8 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 3.73s` | exit status: 0 |
| R07 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.14s` | exit status: 0 |
| R08 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.05s`（含三表 JOIN 子用例） | exit status: 0 |
| R09 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.06s` | exit status: 0 |
| R10 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.05s` | exit status: 0 |
| R11 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.09s` | exit status: 0 |
| R12 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.06s`；`v1_public_api` → `… 1 passed; 0 failed; … 32 filtered out; finished in 0.06s`；样例 `cargo run --release --example orders_inventory` → `orders_inventory example OK` | 三份均 exit status: 0 |
| R13 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.19s`（≥1000 固定种子差分与 10 条方言清单为子用例内部断言；该子日志不打印计数行，本文不虚构数值） | exit status: 0 |
| R14 | `v1_concurrency_acceptance` → `… 2 passed; 0 failed; … 14 filtered out; finished in 108.07s`；含 `steps=10000`、3 个固定种子历史（events 654 / 574 / 468，序号唯一） | exit status: 0 |
| R15 | `v1_resource_acceptance` → `… 2 passed; 0 failed; … 4 filtered out; finished in 31.32s`；`rounds=3` 明细见第 5 节 | exit status: 0 |
| R16 | `R16-empty-build-cargo_build_--release.log` → `` Finished `release` profile [optimized] target(s) in 5.36s ``（空源码树独立构建）；六组检查（`assert_clean_source_tree`、空树构建、legacy/migration、backup/restore、format 与 WAL 版本拒绝、CLI 往返）在 `req_r16` 顶层用例内实际执行，无各自 libtest 汇总，本文不虚构子测试计数 | exit status: 0 |

### 5. 关键硬门槛本轮实测值（全部取自本轮日志）

| 门槛 | 本轮实测（2026-12-04，HEAD `1d32190`） | 要求 / 上限 | 判定 |
|---|---|---|---|
| R01 有界内存峰值 RSS | `rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=44328 limit=131072 KiB samples=2956 child_self_reported_kib=44328 reopen_peak_rss_kib=66084`（`sql_file=273329047 bytes`、`payload=270000000 bytes`） | ≥256 MiB 用户载荷、8 MiB 池、峰值 ≤ 131072 KiB | 通过（本轮 `peak_rss_kib=44328`，与历史轮次 30064/32288 互为对照） |
| R02 点查页占比 | resource 侧 `point_lookups=1000 pages_read_min=3 max=4 avg=3.05 full_scan_pages=5074 ratio=0.079%`；storage 侧 `min=4 max=6 avg=4.50` 对全扫 `48628` 页 → `0.012%` | < 5% | 通过 |
| R02 二级索引 / 页重用 | storage 侧 `secondary equality: 2000 rows, pages_read=8253, rows_visited=2000 (full scan 48628 pages)`；freelist 回收与重启一致性由同一 target 的 `r02_persistent_btree_indexes_and_reuse` 断言（本轮 `2 passed / 0 failed`） | 索引可用、删除页可重用、重启一致 | 通过 |
| R03 单行更新 WAL 增量 | resource 侧 `wal_before=1083140 wal_after=1087280 delta=4140 limit=1048576 elapsed=2.804602ms`，`checkpoint_after_update wal=1091420`；storage 侧自动检查点样本峰值 `3382780` | ≤ 1048576 B、WAL 有界 | 通过 |
| R04 崩溃恢复 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)`；`3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` | 120 次 abort 全部恢复 | 通过；**非真实掉电仍是既定边界**，发布文档必须继续显式声明 |
| R05 并发会话 | `writers=156 committed=123 rolled_back=33 final=123`、`distinct_sessions=8`、write skew `deductions=1, final total=50`、`writer waited 308.662945ms then committed`、history log `events=1288 (sequence numbers unique)` | ≥8 会话、无脏读、无丢失更新、serializable | 通过 |
| R06 冲突与资源 | `ops=1008 commits=397 rollbacks=79 timeouts=327 max_wait=25.329401ms err_cases=86`；`15 error classes exercised, 14 post-error transactions committed`；1 MiB 池 `64 ResourceLimit errors, all sessions recovered` | 有界等待、无死锁、释放后可用 | 通过 |
| R14 历史步数 | `steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b data_bytes=12288 wal_segments=1 wal_bytes=11096680 trace=0x40545bcda9b1c7c8`；3 个固定种子历史 events 654 / 574 / 468 | ≥ 10,000 步 + 3 个固定种子历史 | 通过 |
| R15 release 三轮 + RSS | `round=1 rows_per_sec=29189.2 join_p50_us=496141 conc_ops_per_sec=867.4`、`round=2 rows_per_sec=32702.2 / 495761 / 877.4`、`round=3 rows_per_sec=32702.0 / 495700 / 879.9`；`db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`；`peak_rss_kib=33424 limit_kib=131072 samples=3105 rounds=3`；`git_sha=1d3219055f6c9b1f6107e4a5a5b43048e494eea9` | 规格要求：release、10 万行、5 类负载各 ≥3 轮、记录机器/提交/数据量/p50-p95/吞吐/RSS/DB 与 WAL 大小；硬门槛为 R01/R02/R03 资源阈值 | 通过（本轮实测硬门槛：`peak_rss_kib=33424 < 131072`、`max_lookup_pages*20=80 < full_scan_pages=6668`、三轮样本数与 p50≤p95 断言全部通过）。吞吐本轮值低于上一节（恢复子任务 3，交接 `01cd23f907d9`）历史值 33897.5/34340.3/34533.9，本轮不推断成因；冻结断言对 rows_per_sec 只要求 `> 0`（`tests/common/mod.rs:1442`），故该差异不会被验收器判失败——验证强度缺口见第 6 节第 6 条 |
| R16 空树可构建 | 空源码树 `cargo build --release` → exit status 0、`` Finished … in 5.36s ``；干净源码树断言在 `assert_clean_source_tree()` 内执行 | 无本机隐式依赖 | 通过 |

### 6. 结论追加与未覆盖风险（本轮）

1. **修复点已落实**：冻结统一入口在本轮以逐字命令
   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`
   直接运行，**exit 0**、**16 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out**、libtest
   **297.02 s**（挂钟上界 302.58 s，02:51:27 → 02:56:30 +0800），顶层输出完整包含 req_r01…req_r16 的
   16 行真实 `test req_rNN_... ... ok`。本轮最终响应把该字面命令列为定向验证，控制器登记后其捕获输出
   即可满足验收器的匹配条件；上一轮的截断/包装登记问题不复存在。
2. **另三条字面命令本轮同样通过**：`cargo build --release`（exit 0）、
   `cargo test --all-targets --features failpoints`（exit 0，38 个 target、622 passed / 0 failed / 4 ignored，
   且本轮输出未被截断，可见 `product_acceptance` 的 `16 passed` 汇总）、
   `cargo run --example orders_inventory`（exit 0，末行 `orders_inventory example OK`）。
3. **改动范围**：本轮唯一新增内容是本节文档；`src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`
   与运行前逐字节一致（`git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` 无输出）。
   未修改 `tests/`、未修改冻结规格、未删减 R01–R16、未弱化断言或阈值、未把失败或历史数字包装成本轮结果。
4. **本轮不宣称产品完成**：第 8 节登记的缺口本轮再次确证仍然存在——`spec/v1/acceptance-map.md` 仍写
   「当前状态:全部未验证」且 R01–R16 状态列未更新、`Cargo.toml` 仍为 `version = "0.1.0"`、
   `src/bin/` 不存在（即 `src/bin/v1_load.rs` 缺失）、`tests/v1_isolation.rs` / `v1_join.rs` /
   `v1_diff_sql.rs` / `v1_release.rs` 缺失、R04 非真实掉电、R16 冷备份边界、R12 证据文件名 slug 碰撞
   （本轮 `v1_public_api` 子日志仍只有最后一份落盘）。最终判定归独立评审、集成控制器与编排器。
5. **本轮未覆盖（如实登记，不以统一入口结果冒充）**：第 6 节冻结字面命令矩阵的独立重跑
   （`cargo test --release --test v1_storage_acceptance`、`cargo test --test v1_btree`、
   `cargo test --test v1_wal --test v1_checkpoint`、`cargo test --test v1_recovery --features failpoints`、
   `cargo test --test v1_catalog --test v1_constraints`、`cargo test --test v1_subquery --test v1_binder`、
   `cargo test --release --test v1_perf -- --ignored --nocapture`）、第 7 节 CLI 样例矩阵、
   `tests/v1_perf.rs` 的 4 个 `#[ignore]` perf 用例，本轮均**只保留历史记录**，未产生新的实测数字。
   后续恢复子任务如需，可在当前工作区按上述命令逐条补跑。
6. **R15 吞吐无下限断言（本轮如实登记的验证强度缺口）**：冻结的 `tests/common/mod.rs` 对
   `rows_per_sec` / `conc_ops_per_sec` 只断言 `> 0`（`tests/common/mod.rs:1442`、`:1444`），真正的硬门槛是
   RSS（`peak_rss_kib < R01_MAX_RSS_KIB = 131072`，`tests/common/mod.rs:1503`）与
   `max_lookup_pages * 20 < full_scan_pages`（`tests/common/mod.rs:1448`）。因此吞吐回退不会被
   验收器捕获。本轮**不修改测试**（交接约束禁止改 `tests/`），仅把该缺口连同本轮数字一并移交，
   由评审/编排器决定是否补一条吞吐下限。
7. **复现本轮结论**：

   ```sh
   cd /root/multi-agent-db/workspaces/95eb53602bf1
   git rev-parse HEAD   # 1d3219055f6c9b1f6107e4a5a5b43048e494eea9
   cargo build --release
   cargo test --all-targets --features failpoints
   cargo run --example orders_inventory
   cargo test --release --test product_acceptance --features failpoints -- --test-threads=1
   ```

   本轮证据：`target/product-acceptance-evidence/`（20 个 `.log`，全部 `exit: exit status: 0`）；
   起止时间由本机 `date '+%F %T.%3N %z'` 在每条命令前后采样。`target/` 为 gitignore 构建产物，
   未纳入 Git；评审按上述命令在当前工作区重新生成。

---

## 恢复子任务 2：两条规定字面命令本轮实测（交接执行编号 `95eb53602bf1`；恢复次数 0，监督轮次 3）

> **本节性质与本轮边界**：本轮只完成「恢复子任务 2」——分别以**字面命令**直接运行
> `cargo build --release` 与 `cargo test --all-targets --features failpoints`，记录各自退出码与
> **完整测试计数**，并把本轮实测追加到本文；提交范围仅 `docs/product-final-validation.md`。
> 本轮**不**重跑原文第 6 节冻结字面命令矩阵、原文第 7 节 CLI 样例矩阵，也**不**单独重跑统一入口
> `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`；
> 本轮不宣告产品验收通过、不标记发布，最终判定归独立评审、集成控制器与编排器。
>
> **不使用历史数字**：下文每一条命令、退出码、`test result:` 行、`EVIDENCE RNN …` 指标都在
> 本节运行后即时取自当前工作区（运行前后 `git rev-parse HEAD` 均为
> `e2f39f7e0dd7ec6de9c713d640874bb44d3299ff`，`target/` 为本轮新建），**不引用**任何历史轮次数字替代本轮实测。
>
> **字面性**：两条命令的命令串**逐字**为 `cargo build --release`、
> `cargo test --all-targets --features failpoints`，外层无 `/usr/bin/time`、无 `tee`、无管道、
> 无 `grep`/`head` 过滤，参数中不含 `--nocapture`、`--ignored` 或测试名过滤；
> 起止时间由**相邻的独立** `date '+%F %T.%3N %z'` 调用采样，因此挂钟是**上界**（含 ≤ 2 s 工具调用间隔），
> 命令自身精确耗时以其输出内嵌的 cargo `Finished … in Xs` / libtest `finished in Xs` 为准。
> 本轮未改动 `src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`，未删减 R01–R16 任一条需求，
> 未弱化任何断言或阈值，未把失败或历史结果包装成本轮通过。

### 1. 本轮身份与改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 工作区 / 分支 | `pwd`；`git branch --show-current` | `/root/multi-agent-db/workspaces/4ddad5c25fd7` / `task/4ddad5c25fd7` | 只在当前 PWD 与当前任务分支操作；未访问兄弟工作区、未切换或修改 main、未推送 |
| 当前 HEAD | `git rev-parse HEAD` | `e2f39f7e0dd7ec6de9c713d640874bb44d3299ff` — `docs(v1): log recovery subtask 1 literal acceptance re-run (handoff 212c7410b6cb)` | 与交接说明的保留成果提交一致；只用本目录 `git log/show/diff` 核对，未 cherry-pick、未 rebase |
| 运行前工作树 | `git status --porcelain` | 无输出 | 干净；两条命令均在 `e2f39f7` 的原始内容上执行 |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` | 退出码 **0** | 最新 main 提交已是当前分支祖先，故**未执行** `git merge --no-edit a6874a0…`；集成仍归控制器 |
| 工具链（本轮实测） | `cargo --version`；`rustc --version` | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)` | 与第 2 节命令同一环境 |
| 机器（本轮自采） | `uname -a`；`grep -m1 MemTotal /proc/meminfo`；`grep -m1 'model name' /proc/cpuinfo`；`nproc` | `Linux GeekPro 6.14.0-37-generic … x86_64`、`MemTotal: 32539316 kB`、`Intel(R) Core(TM) i7-14700F`、`28` | 与本轮 R15 子日志自述一致（`cpus=28`、`git_sha=e2f39f7e0dd7ec6de9c713d640874bb44d3299ff`） |
| 冷构建确认 | 第 2 节两条命令前的 `ls target`（无输出）与运行后的 `ls -ld target` | `drwx------ … 12月 4 03:01 target`；输出中 14 行 `Compiling …` 逐个出现 | `target/` 本轮新建，**非缓存命中**；第 1 条命令是真实的全新 release 编译 |
| 两命令运行后源码/测试/规格 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出 | **零改动**：未修改实现、测试、冻结规格、依赖清单或锁文件 |
| 冻结入口未被弱化 | `grep -n "ignored" tests/product_acceptance.rs`；`grep -rn "\[ignore" tests/product_acceptance.rs` | 两条均无输出 | 16 个 `req_rNN` 用例**没有一个**带 `#[ignore]`；本轮顶层汇总 `0 ignored` 与源码一致 |
| `4 ignored` 的归属 | `grep -c "#\[ignore\]" tests/v1_perf.rs` | `4` | 全部属 `tests/v1_perf.rs` 既有 `#[ignore]` perf 用例，本轮未增删（见第 3 节第 25 行） |
| 吞吐门槛锚点本轮再核对 | `sed -n '1442p;1444p;1448p;1503p' tests/common/mod.rs` | `assert!(rows_per_sec > 0.0, …)`、`assert!(conc_ops_per_sec > 0.0, …)`、`max_lookup_pages * 20 < full_scan_pages,`、`peak_rss_kib < R01_MAX_RSS_KIB,` | 本节第 7 小节第 6 条（吞吐无下限断言）与原文第 8 节、第 13 节登记的验证强度缺口本轮原样存在；本轮未修改 `tests/` |
| 既有缺口本轮再确认 | `sed -n '1,6p' spec/v1/acceptance-map.md`；`grep -n '^version' Cargo.toml`；`ls src/bin`；`[ -f tests/v1_isolation.rs ] …` | 「**当前状态:全部未验证**」原文仍在第 4 行；`Cargo.toml:3:version = "0.1.0"`；`ls: cannot access 'src/bin': No such file or directory`；`v1_isolation MISSING`、`v1_join MISSING`、`v1_diff_sql MISSING`、`v1_release MISSING` | 原文第 8 节缺口本轮全部原样存在，未被本轮改写（见本节第 7 小节第 3 条） |

### 2. 两条字面命令本轮实测（命令 / 退出码 / 完整计数 / 挂钟）

| # | 本轮实际命令（逐字） | 起始 → 结束（+0800） | 挂钟（上界） | 命令自述耗时 | 退出码 | 本轮实际计数与结果 |
|---|---|---|---|---|---|---|
| 1 | `cargo build --release` | 03:01:21.526 → 03:01:34.940 | **13.41 s** | `` Finished `release` profile [optimized] target(s) in 5.29s `` | **0** | 冷 `target/` 下编译 **14** 个 crate（13 个依赖 + `geekdb v0.1.0`）；输出中 **0 error、0 warning** |
| 2 | `cargo test --all-targets --features failpoints` | 03:01:48.661 → 03:10:46.864 | **538.20 s**（8 m 58.2 s） | `` Finished `test` profile [optimized + debuginfo] target(s) in 12.82s ``；38 个 test target 的 libtest 自述耗时合计 **502.53 s** | **0** | **38 个 test target 汇总：622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**；逐 target 汇总行见第 3 节；其中 `tests/product_acceptance.rs` → ``test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 151.53s``；本轮该命令输出**完整未截断**（尾部可见 `Running unittests examples/orders_inventory.rs` + `test result: ok. 0 passed; …`），且顶层同时可见 16 行 `test req_rNN_... ... ok`（见第 4 节） |

> 第 2 条命令的 `4 ignored` 全部是 `tests/v1_perf.rs` 里既有的 4 个 `#[ignore]` 用例
> （`r15_performance_baseline`、`r15_reassert_r01`、`r15_reassert_r02`、`r15_reassert_r03`），
> 本轮**未**以 `--ignored` 运行它们，也不把它们的 `ignored` 计入通过。
>
> 第 2 条命令的编译阶段输出 **16 条 warning**（cargo 自述：
> ``warning: `geekdb` (test "v1_recovery") generated 1 warning``、
> ``warning: `geekdb` (test "v1_storage_acceptance") generated 15 warnings``），
> 全部位于 `tests/` 既有代码（unused import / dead code / unused_mut / non_upper_case_globals）；
> **0 error**，退出码仍为 0。本轮**不修改** `tests/`，故这些 warning 原样保留并如实登记，
> 与「通过」判定无冲突（见本节第 7 小节第 7 条）。

### 3. 第 2 条命令的 38 个 test target 逐 target 汇总行（本轮原样输出）

下表每行都是本轮该命令 stdout/stderr 中的原文（顺序即 cargo 实际运行顺序）。

| # | target | 本轮 `test result:` 行（逐字） |
|---|---|---|
| 1 | `unittests src/lib.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s` |
| 2 | `unittests src/main.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 3 | `tests/acceptance_recovery.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.35s` |
| 4 | `tests/acceptance_sql.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` |
| 5 | `tests/cli.rs` | `test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s` |
| 6 | `tests/product_acceptance.rs` | `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 151.53s` |
| 7 | `tests/public_api.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s` |
| 8 | `tests/skeleton.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 9 | `tests/sql_parser.rs` | `test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s` |
| 10 | `tests/storage.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 11 | `tests/v1_application.rs` | `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.50s` |
| 12 | `tests/v1_binder.rs` | `test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 13 | `tests/v1_btree.rs` | `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` |
| 14 | `tests/v1_buffer.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` |
| 15 | `tests/v1_buffer_pool.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s` |
| 16 | `tests/v1_catalog.rs` | `test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s` |
| 17 | `tests/v1_checkpoint.rs` | `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.27s` |
| 18 | `tests/v1_concurrency_acceptance.rs` | `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 127.26s` |
| 19 | `tests/v1_constraints.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s` |
| 20 | `tests/v1_executor.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.19s` |
| 21 | `tests/v1_grouping.rs` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.54s` |
| 22 | `tests/v1_keycode.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 23 | `tests/v1_pager.rs` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s` |
| 24 | `tests/v1_parser.rs` | `test result: ok. 55 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 25 | `tests/v1_perf.rs` | `test result: ok. 2 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 26 | `tests/v1_planner.rs` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s` |
| 27 | `tests/v1_public_api.rs` | `test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s` |
| 28 | `tests/v1_recovery.rs` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 53.30s` |
| 29 | `tests/v1_resource_acceptance.rs` | `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 101.80s` |
| 30 | `tests/v1_sql_acceptance.rs` | `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.22s` |
| 31 | `tests/v1_storage_acceptance.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 54.71s` |
| 32 | `tests/v1_storage_core.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.07s` |
| 33 | `tests/v1_subquery.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s` |
| 34 | `tests/v1_transactions.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.65s` |
| 35 | `tests/v1_wal.rs` | `test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.53s` |
| 36 | `tests/wal.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s` |
| 37 | `unittests examples/order_inventory.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 38 | `unittests examples/orders_inventory.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| — | **合计（38 个 target）** | **622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**；libtest 自述耗时合计 **502.53 s**（+ 编译 12.82 s，与第 2 节挂钟上界 538.20 s 相容） |

### 4. `tests/product_acceptance.rs` 本轮顶层可见的 16 行 `req_rNN` 真实结果

第 2 条命令的 stdout 中原样包含 R01–R016 全部 16 个编号的 ok 行（另有 3 行 libtest 的
「running for over 60 seconds」进度提示，属同一批用例）：

```text
test req_r09_grouping_and_result_shaping ... ok
test req_r07_schema_and_constraints ... ok
test req_r16_release_migration_backup_and_format ... ok
test req_r08_relational_queries ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r14_state_machine_and_concurrency_history ... ok
```

即 req_r01…req_r16 **编号全覆盖、无缺失、无 ignored、无 filtered out**。这直接说明：
只要验收器登记并完整捕获第 2 条命令，其输出本身即可匹配到 16 个 `req_rNN` 的真实 ok 行；
上一轮「捕获截断导致看不到 `product_acceptance` 结果」的问题在本轮未出现（本轮该命令输出一行未丢）。

### 5. 第 2 条命令本轮新生成的 R01–R16 子进程证据（`target/product-acceptance-evidence/`，20 份）

本轮 `target/` 为新建，故这 20 份日志（mtime `03:02:09 → 03:04:36`）全部落在第 2 条命令的运行窗口内。
本轮 `grep -h "exit: exit status" *.log | sort | uniq -c` → **`20 exit: exit status: 0`**；
18 份含 libtest 汇总行且全部 `0 failed`，另外 2 份分别是 release 样例运行与空源码树构建（无 libtest 汇总）。
下表逐字取自本轮日志（`filtered out` 列是**子进程自身**的既有定向 filter 计数，属冻结
`tests/product_acceptance.rs` 的设计，与顶层入口 `0 filtered out` 不矛盾）。

| 需求 | 本轮子进程 target / 其汇总行（逐字） | 子进程退出 |
|---|---|---|
| R01 | `v1_resource_acceptance` → `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 55.92s` | exit status: 0 |
| R02 | `v1_resource_acceptance` → `… 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 10.90s`；`v1_storage_acceptance` → `… 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 26.11s` | 两份均 exit status: 0 |
| R03 | `v1_resource_acceptance` → `… 1 passed; 0 failed; … 5 filtered out; finished in 6.23s`；`v1_storage_acceptance` → `… 2 passed; 0 failed; … 9 filtered out; finished in 9.48s` | 两份均 exit status: 0 |
| R04 | `v1_recovery` → `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 60.42s`；日志含 `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)` | exit status: 0 |
| R05 | `v1_concurrency_acceptance` → `… 5 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 5.94s` | exit status: 0 |
| R06 | `v1_concurrency_acceptance` → `… 8 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 4.97s` | exit status: 0 |
| R07 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.15s` | exit status: 0 |
| R08 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.06s`（含三表 JOIN 子用例） | exit status: 0 |
| R09 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.07s` | exit status: 0 |
| R10 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.07s` | exit status: 0 |
| R11 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.11s` | exit status: 0 |
| R12 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.08s`；`v1_public_api` → `… 1 passed; 0 failed; … 32 filtered out; finished in 0.10s`；样例 `cargo run --release --example orders_inventory` 末行 `orders_inventory example OK`（本轮该样例另见 `second writer blocked: LockTimeout after 300.058357ms (lock_timeout = 300ms)`、`committed: order 7001 for 2 x sku 1000, stock 40 -> 38`） | 三份均 exit status: 0 |
| R13 | `v1_sql_acceptance` → `… 1 passed; 0 failed; … 6 filtered out; finished in 0.23s`（该 target 的 `r13_fixed_seed_differential_against_python_sqlite3 ... ok` 在本轮子日志中原样出现；≥1000 固定种子用例与 10 条方言清单由冻结断言 `tests/v1_sql_acceptance.rs:1274`（`cases.len() >= 1000`）、`:1271`（`assert_eq!(DIALECT_MANIFEST.len(), 10)`）在该子用例内实际执行；该子日志不打印这些计数行，本文不虚构数值） | exit status: 0 |
| R14 | `v1_concurrency_acceptance` → `… 2 passed; 0 failed; … 14 filtered out; finished in 143.34s`；含 `steps=10000`、3 个固定种子历史（events 654 / 574 / 468，序号唯一） | exit status: 0 |
| R15 | `v1_resource_acceptance` → `… 2 passed; 0 failed; … 4 filtered out; finished in 37.71s`；三轮明细见本节第 6 小节 | exit status: 0 |
| R16 | `R16-empty-build-cargo_build_--release.log` → `` Finished `release` profile [optimized] target(s) in 5.87s ``（空源码树独立构建，路径 `/tmp/geekdb-product-acceptance-empty-build-894763-…`）；六组检查（`assert_clean_source_tree`、空树构建、legacy/migration、backup/restore、format 与 WAL 版本拒绝、CLI 往返）在 `req_r16` 顶层用例内实际执行，无各自 libtest 汇总，本文不虚构子测试计数 | exit status: 0 |

### 6. 关键硬门槛本轮实测值（全部取自本轮日志，无历史替代）

| 门槛 | 本轮实测（2026-12-04，HEAD `e2f39f7`） | 要求 / 上限 | 判定 |
|---|---|---|---|
| R01 有界内存峰值 RSS | `EVIDENCE R01 rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=43604 limit=131072 KiB samples=3439 child_self_reported_kib=43604 reopen_peak_rss_kib=66084`（`generated sql_file=273329047 bytes payload=270000000 bytes batches=900`） | ≥256 MiB 用户载荷、8 MiB 池、峰值 ≤ 131072 KiB | 通过（本轮峰值 43604 KiB < 131072 KiB） |
| R02 点查页占比 | resource 侧 `point_lookups=1000 pages_read_min=3 max=4 avg=3.05 full_scan_pages=5074 ratio=0.079%`；storage 侧 `1000 pk point lookups: pages_read min=4 max=6 avg=4.50, full scan pages_read=48628, ratio=0.012%` | < 5% | 通过 |
| R02 二级索引 / 页重用 | storage 侧 `EVIDENCE R02 secondary equality: 2000 rows, pages_read=8253, rows_visited=2000 (full scan 48628 pages)`；freelist 回收与重启一致性由同一 target 的 `r02_persistent_btree_indexes_and_reuse ... ok` 断言（本轮该 target `2 passed / 0 failed`） | 索引可用、删除页可重用、重启一致 | 通过 |
| R03 单行更新 WAL 增量 | resource 侧 `wal_before=1083140 wal_after=1087280 delta=4140 limit=1048576`；storage 侧自动检查点样本 `peak 3382780`；storage 侧 `baseline: 70000 rows + 64 extra tables (65 total) … user payload = 105000000 bytes`、`checkpoint: wal bytes 292276660 -> 1116100, segments [1..71] -> [71], checkpoint_lsn=Some(409)` | ≤ 1048576 B、WAL 有界 | 通过 |
| R04 崩溃恢复 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)`；`3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` | 120 次 abort 全部恢复 | 通过；**非真实掉电仍是既定边界**，发布文档必须继续显式声明 |
| R05 并发会话 | `writers=156 committed=123 rolled_back=33 read_txns=164 timeouts=0 distinct_sessions=8 final=123`、`history log events=1288 (sequence numbers unique)`；`history: writers=160 committed=116 rolled_back=44 read_txns=160 timeouts=0 distinct_sessions=8 final=116`、`events=1280` | ≥8 会话、无脏读、无丢失更新、serializable | 通过 |
| R06 冲突与资源 | `ops=1008 commits=346 rollbacks=66 timeouts=523 max_wait=25.251225ms err_cases=58`；`15 error classes exercised, 14 post-error transactions committed`；1 MiB 池 `64 ResourceLimit errors, all sessions recovered` | 有界等待、无死锁、释放后可用 | 通过 |
| R14 历史步数 | `seed=0x140e000e steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b data_bytes=12288 wal_segments=1 wal_bytes=11096680 trace=0x40545bcda9b1c7c8`；3 个固定种子历史 events 654 / 574 / 468 | ≥ 10,000 步 + 3 个固定种子历史 | 通过 |
| R15 release 三轮 + RSS | `round=1 rows=100000 batch_p50_us=17981 batch_p95_us=23009 rows_per_sec=26652.0 join_p50_us=521349 join_p95_us=525594 conc_p50_us=107 conc_p95_us=73970 conc_ops_per_sec=572.2`；`round=2 … rows_per_sec=26111.9 … 519945/536093 … conc_ops_per_sec=620.5`；`round=3 … rows_per_sec=25317.3 … 522966/530067 … conc_ops_per_sec=437.7`；三轮均 `db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`；`machine=uname=[Linux GeekPro 6.14.0-37-generic … x86_64] cpu=[: Intel(R) Core(TM) i7-14700F] cpus=28 MemTotal: 32539316 kB git_sha=e2f39f7e0dd7ec6de9c713d640874bb44d3299ff rustc=rustc 1.100.1 (20ddd0171 2026-11-25) cargo=cargo 1.100.1 (3acc79c0c 2026-11-05) peak_rss_kib=33052 limit_kib=131072 samples=3740 rounds=3` | 规格要求：release、10 万行、5 类负载各 ≥3 轮、记录机器/提交/数据量/p50-p95/吞吐/RSS/DB 与 WAL 大小；硬门槛为 R01/R02/R03 资源阈值 | 通过（本轮实测硬门槛：`peak_rss_kib=33052 < 131072`、`max_lookup_pages*20=80 < full_scan_pages=6668`、三轮 p50 ≤ p95 与样本数断言全部通过）。吞吐本轮值低于第「恢复子任务 1」一节登记的历史值 29189.2/32702.2/32702.0；本轮**不推断成因**，且冻结断言对 `rows_per_sec` 只要求 `> 0`（`tests/common/mod.rs:1442`），故该差异不会被验收器判失败——验证强度缺口见本节第 7 小节第 6 条 |
| R16 空树可构建 | 空源码树 `cargo build --release` → exit status 0、`` Finished `release` profile [optimized] target(s) in 5.87s ``；干净源码树断言在 `assert_clean_source_tree()` 内执行 | 无本机隐式依赖 | 通过 |

### 7. 本轮结论

1. **两条规定命令本轮均以字面命令通过**：`cargo build --release` → **exit 0**（冷构建、14 crate、
   0 error / 0 warning）；`cargo test --all-targets --features failpoints` → **exit 0**
   （**38 个 test target、622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**，
   逐 target 汇总行完整登记于第 3 节）。本轮该命令捕获输出未截断，顶层同时含
   `product_acceptance` 的 `16 passed` 汇总与 req_r01…req_r16 全部 16 行真实 ok 行（第 4 节）。
2. **本轮唯一提交内容是本节文档**：`git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` 无输出；
   `target/` 为 gitignore 构建产物，未纳入 Git；无凭据、原始 CSV、环境文件、运行时数据库或代理日志进入 Git。
3. **本轮未宣称产品完成**：原文第 8 节登记的缺口本轮再次确证存在（`spec/v1/acceptance-map.md` 仍写
   「当前状态:全部未验证」、`Cargo.toml` 仍 `version = "0.1.0"`、`src/bin/` 不存在、
   `tests/v1_isolation.rs` / `v1_join.rs` / `v1_diff_sql.rs` / `v1_release.rs` 缺失、R04 非真实掉电、
   R16 冷备份边界、R12 证据文件名 slug 截断碰撞——冻结 `tests/product_acceptance.rs` 为 R12 记录
   **4 次** `v1_public_api` 定向子运行（target 名分别在 `:390`、`:396`、`:402`、`:408`），但本轮证据目录里
   `v1_public_api` 命名的子日志只有 1 份，其记录的 filter 为最后一次的
   `data_and_indexes_survive_reopen_and_checkpoint`，即同名 slug 互相覆盖）。
4. **本轮未覆盖（如实登记，不以第 2 条命令结果冒充）**：统一入口
   `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` 本轮
   未单独运行；原文第 6 节冻结字面命令矩阵的独立重跑、原文第 7 节 CLI 样例矩阵、`tests/v1_perf.rs` 的
   4 个 `#[ignore]` perf 用例本轮均**只保留历史记录**，未产生新的实测数字。
5. **`4 ignored` 与 `0 filtered out` 的含义不混淆**：`ignored` 仅指 `tests/v1_perf.rs` 的 4 个既有
   `#[ignore]`；顶层 `filtered out` 为 0 表示本轮未使用任何测试名过滤；证据子日志里的
   `filtered out` 是冻结验收器**自身**的定向 filter 设计，与顶层入口不矛盾。
6. **R15 吞吐无下限断言（本轮再次确证的验证强度缺口）**：冻结 `tests/common/mod.rs:1442`、`:1444`
   对 `rows_per_sec` / `conc_ops_per_sec` 只断言 `> 0`，真正硬门槛是
   `peak_rss_kib < R01_MAX_RSS_KIB = 131072`（`:1503`）与 `max_lookup_pages * 20 < full_scan_pages`（`:1448`）；
   因此吞吐回退不会被验收器捕获。本轮按交接约束**未修改 `tests/`**，仅连同本轮数字一并移交，
   由评审 / 编排器决定是否补一条吞吐下限。
7. **warning 如实登记**：第 2 条命令的编译阶段有 16 条 `tests/` 内既有 warning（cargo 自述
   `v1_recovery` 1 条、`v1_storage_acceptance` 15 条），0 error，不影响退出码；
   修复它们需要改 `tests/`，与本轮交接冲突，故原样移交。

### 8. 复现本轮结论

```sh
cd /root/multi-agent-db/workspaces/4ddad5c25fd7
git rev-parse HEAD   # e2f39f7e0dd7ec6de9c713d640874bb44d3299ff
cargo build --release
cargo test --all-targets --features failpoints
```

本轮证据：`target/product-acceptance-evidence/`（20 个 `.log`，mtime 03:02:09 → 03:04:36，
全部 `exit: exit status: 0`）；命令起止由相邻独立 `date '+%F %T.%3N %z'` 采样。
`target/` 为 gitignore 构建产物，未纳入 Git；评审按上述命令在当前工作区重新生成。


---

## 恢复子任务 3：实际样例以字面命令 `cargo run --example orders_inventory` 本轮实测（交接执行编号 `4ddad5c25fd7`；恢复次数 0，监督轮次 3）

> **本轮指定子任务**：只完成恢复子任务 3 —— 以**字面命令**运行实际样例
> `cargo run --example orders_inventory`（spec/v1/api.md:114 与
> spec/v1/independent-acceptance.md:431、:557-558 冻结的命令原文，dev 变体，无 `--release`），记录退出码与关键输出，追加到本文档，**仅提交该文档**。
> 第 2 节为本轮指定命令的命令串、起止时刻、挂钟、退出码；第 2.3 节登记该命令本轮**完整 53 行**捕获输出（未截断）；
> 第 3 节把样例自身打印的每一步结果与 R12 / api.md §4 的 5 项子要求逐项对齐。
>
> **为何本轮还跑了另外三条字面命令**：交接约束要求「控制器验收记录含 req_r01–req_r16 真实 ok 行，
> 全部真实通过前不宣称产品完成」。上一轮（`恢复子任务 2`）在第 7 节第 4 条明确登记「统一入口本轮未单独运行」，
> 其 req_rNN ok 行只来自 `--all-targets`。为让**本工作区、本 HEAD（`2a87028`）** 的验收记录同时具备统一入口
> 顶层 16 行真实 ok 行，本轮把统一入口、`cargo build --release`、`cargo test --all-targets --features failpoints`
> 三条命令也在同一工作区逐字直接重跑（第 4–6 节），数值全部取自本轮新生成的日志，无任何历史数字替代。
> 本轮**不**重跑原文第 6 节冻结字面命令矩阵与第 7 节 CLI 样例矩阵，**不**宣告产品验收通过，**不**标记发布/整理状态，
> **不**合并或更新 main，**不**推送；未修改 `src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`，
> 未删减 R01–R16 任一条需求，未弱化任何断言或阈值，未把失败记录包装成通过。

### 本轮身份

| 项 | 值 |
|---|---|
| 工作区 / 分支 | `/root/multi-agent-db/workspaces/e45f7e917703` / `task/e45f7e917703`（只在当前 PWD 与当前任务分支操作；未访问兄弟工作区、未 checkout/修改 main、未推送） |
| 本轮 HEAD（全部命令运行前后一致；本节文档在命令跑完后才写入并提交） | `2a87028c69c4ce94a2166eff1ad079efcf3bef4f` — `docs(v1): log recovery subtask 2 literal build/test re-run (handoff 95eb53602bf1)` |
| 继承方式 | 当前工作区即从保留成果提交 `2a87028` 创建；本轮只用本目录 `git log/show/diff` 核对历史，未 cherry-pick、未 rebase |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 **0**，故**未执行** `git merge --no-edit a6874a0…`；与最新 main 的集成仍归控制器 |
| 工具链（本轮实测） | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)` |
| 机器（本轮 R15 子日志自述） | `uname=[Linux GeekPro 6.14.0-37-generic … x86_64]`、`cpu=[: Intel(R) Core(TM) i7-14700F]`、`cpus=28`、`MemTotal: 32539316 kB`、`git_sha=2a87028c69c4ce94a2166eff1ad079efcf3bef4f` |
| 时间基准 | 本机 `date '+%F %T.%3N %z'`（+0800）；每条命令起止各采样一次，挂钟为**上界**（含 ≤ 2 s 工具调用间隔） |
| 本轮日志落盘位置 | `target/r3-logs/`（`/target/` 命中 `.gitignore:1`，未进 Git）：`example_orders_inventory.log`、`build_release.log`、`alltargets.log`、`unified.log`、`example_orders_inventory_release.log`、`test_v1_api_gap.log` 与对应 `*_start.txt` / `*_end.txt` / `*_exit.txt` |

### 1. 改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 运行前工作树 | `git status --porcelain` | 无输出 | 干净；本轮全部命令均在 `2a87028` 的原始内容上执行 |
| 当前 HEAD | `git rev-parse HEAD` | `2a87028c69c4ce94a2166eff1ad079efcf3bef4f` | 与交接说明的保留成果提交一致 |
| 当前分支 | `git rev-parse --abbrev-ref HEAD` | `task/e45f7e917703` | 未切换分支 |
| 上一提交范围 | `git diff --stat HEAD~1 HEAD` | ` docs/product-final-validation.md \| 219 +++++++…`<br>` 1 file changed, 219 insertions(+)` | 上一提交（继承的「恢复子任务 2」）仅改本文档，纯追加 |
| 基线 → HEAD 全链改动 | `git diff --name-status a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` | `A	docs/product-final-validation.md`<br>`M	src/v1/executor.rs`<br>`M	src/v1/planner.rs` | 相对 main 的源码改动仍只有返修提交 `60c7bc2`（第 13 节）；`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock` 无改动 |
| 命令运行后源码/测试/规格 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出 | **零改动**：本轮未修改实现、冻结测试、规格、依赖清单或锁文件 |
| 运行前构建目录 | `ls -la target/`（首条命令前） | 目录不存在 | 本轮为**冷构建**：首条命令（样例，dev profile）编译 13 个依赖 crate + `geekdb v0.1.0`（日志内 14 行 `Compiling`），第 2 条命令（release）同样 14 行 `Compiling`；未复用其他工作区产物，也不依赖任何已存在的 `target/` 状态 |
| 构建产物不入 Git | `git check-ignore -v target/` | `.gitignore:1:/target/	target/` | `target/`（含本轮日志、样例临时数据库、证据）全部被 gitignore，未纳入 Git |
| 命令运行后工作树 | `git status --porcelain` | 无输出 | 本轮唯一新增内容 = 本文档本节；无凭据、原始 CSV、环境文件、运行时数据库或代理日志进入 Git |
| 样例只走公开 API | `grep -n "^use " examples/orders_inventory.rs` | `41:use geekdb::v1::{Config, Database, ExecOutcome, OutcomeKind, Session};`<br>`42:use geekdb::{DbError, Value};`（其余 5 条为 `std::*`） | 无 `geekdb::v1::` 私有路径、无 `#[cfg(test)]` 后门；符合 api.md §4「仅用公开 API」与评审检查项 |
| 样例规模与断言 | `wc -l examples/orders_inventory.rs`；`grep -c assert examples/orders_inventory.rs` | `590 examples/orders_inventory.rs`；`31` | 样例内部自带断言（错误结果 panic，不会打印乐观输出） |
| 统一入口无 `#[ignore]` | `grep -c "ignored" tests/product_acceptance.rs`；`grep -n "#\[ignore" tests/product_acceptance.rs` | `0`；无输出 | 16 个 `req_rNN` 用例**没有一个**被 `#[ignore]`；本轮顶层 `0 ignored` 与源码一致 |
| 冻结 R12 spawn 的命令 | `sed -n '415,417p' tests/product_acceptance.rs` | `"R12",`<br>`"orders-inventory-example",`<br>`&["run", "--release", "--example", "orders_inventory"],` | 冻结验收器 spawn 的是 **release 变体**（`tests/product_acceptance.rs:417`）；本轮指定命令是 **dev 变体**，两者本轮都实跑（第 2 节与第 4 节 4.5 行） |

### 2. 本轮指定命令实测：`cargo run --example orders_inventory`

#### 2.1 命令、挂钟、退出码

| 本轮实际命令（逐字） | 起始 → 结束 | 挂钟（上界） | 命令自述耗时 | 退出码 |
|---|---|---|---|---|
| `cargo run --example orders_inventory` | 2026-12-04 03:15:37.185 → 03:15:48.708 | **11.52 s** | `` Finished `dev` profile [optimized + debuginfo] target(s) in 6.03s ``、`` Running `target/debug/examples/orders_inventory` `` | **0**（`echo $?` 原样回显 `EXIT_CODE=0`） |

命令在当前工作区根目录**逐字直接执行**，外层无 `/usr/bin/time`、无 `tee`、无管道、无 `--release`、
无参数注入；仅把 stdout+stderr 重定向进 gitignore 的 `target/r3-logs/example_orders_inventory.log`
（重定向不改变被执行的命令串，且保证输出**不被截断**）。退出码由紧随其后的 `echo "EXIT_CODE=$?"` 取得。

#### 2.2 样例落盘目录已自清理

- 样例自述数据目录：`data dir: /tmp/geekdb-example-orders_inventory-905430-0-1796325346304336648`
- 本轮运行后核对：`ls -d /tmp/geekdb-example-orders_inventory-*` →
  `ls: cannot access '/tmp/geekdb-example-orders_inventory-*': No such file or directory`（exit 2）
- 结论：样例按设计删除了自己的临时数据库目录；运行时数据库未进工作区、未进 Git。

#### 2.3 本轮完整输出（53 行，原样，未截断）

```text
   Compiling proc-macro2 v1.0.107
   Compiling unicode-ident v1.0.27
   Compiling quote v1.0.47
   Compiling serde_core v1.0.229
   Compiling zmij v1.0.23
   Compiling crc32fast v1.5.6
   Compiling serde_json v1.0.154
   Compiling serde v1.0.229
   Compiling memchr v2.8.3
   Compiling itoa v1.0.19
   Compiling cfg-if v1.0.5
   Compiling syn v3.0.10
   Compiling serde_derive v1.0.229
   Compiling geekdb v0.1.0 (/root/multi-agent-db/workspaces/e45f7e917703)
    Finished `dev` profile [optimized + debuginfo] target(s) in 6.03s
     Running `target/debug/examples/orders_inventory`
== GeekDB v1 order/inventory example ==
data dir: /tmp/geekdb-example-orders_inventory-905430-0-1796325346304336648

   config: lock_timeout = 300ms

-- 1. schema
   created 4 tables (PK, NOT NULL, UNIQUE, CHECK, REFERENCES) and 3 indexes
   inserted 3 customers and 600 products via prepare/bind

-- 2. order transaction, single writer, concurrent reader
   second writer blocked: LockTimeout after 300.073978ms (lock_timeout = 300ms)
   reader waited 1 attempt(s) and then saw the committed stock 38
   committed: order 7001 for 2 x sku 1000, stock 40 -> 38

-- 3. parameterised index lookup vs full scan
   plan (pk index): Project exprs=[s0.c1] -> Filter predicate=(s0.c0 = 1000) -> IndexScan table=products index=PRIMARY_KEY start=Included(0x0380000000000003e8) end=Included(0x0380000000000003e8) columns=[0, 1]
   plan (full scan): Project exprs=[s0.c1] -> Filter predicate=(s0.c1 = 'widget-000') -> Scan table=products columns=[1]
   indexed: pages_read=2 rows_visited=1 | scan: pages_read=26 rows_visited=600

-- 4. streaming order report
   plan: Sort keys=[s2.c1 ASC] -> Project exprs=[s2.c1, COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Aggregate group_by=[s2.c1] aggs=[COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Join kind=INNER on=(s1.c1 = s2.c0) -> Join kind=INNER on=(s0.c1 = s1.c0) -> Scan table=order_items alias=oi columns=[0, 1, 3, 4] -> Scan table=orders alias=o columns=[0, 1] -> Scan table=customers alias=c columns=[0, 1]
   columns: name | count(id) | sum(quantity) | sum(unit_cents)
   ada | 1 | 2 | 500
   stats: pages_read=3 rows_visited=9 rows_returned=1

-- 5. rejected oversell (CHECK violation + ROLLBACK)
   kernel rejected the oversell: CHECK `stock>=0` violated on products
   after ROLLBACK: stock = 38, orders = 1, no leftovers

-- 6. close, reopen and verify
   rows after reopen: products=600 orders=1 order_items=1
   index lookup and full scan agree for order_id = 7001
   REFERENCES customers(id) still rejects an orphan order
   UNIQUE customer name still rejects a duplicate (customers_name_unique)
   explicit checkpoint after recovery: ok

orders_inventory example OK
```

### 3. 关键输出与 R12 / spec/v1/api.md §4 逐项对应

| api.md §4 子要求（R12） | 本轮样例实际输出（逐字） | 判定 |
|---|---|---|
| 1. 打开库，建 `customers/products/orders/order_items`（含 PK/FK/CHECK/UNIQUE） | `created 4 tables (PK, NOT NULL, UNIQUE, CHECK, REFERENCES) and 3 indexes`、`inserted 3 customers and 600 products via prepare/bind` | 通过 |
| 2. 多会话：写会话「下单扣库存」事务 + 并发读会话验证隔离 | `second writer blocked: LockTimeout after 300.073978ms (lock_timeout = 300ms)`、`reader waited 1 attempt(s) and then saw the committed stock 38`、`committed: order 7001 for 2 x sku 1000, stock 40 -> 38`、`config: lock_timeout = 300ms` | 通过（单写者有界等待：第二个写事务在 300 ms 后得到 `LockTimeout`；读者等待 1 次后只看到**已提交**值 38，未观测到未提交中间值） |
| 3. prepare/bind 参数化插入 + 索引查询，打印 `ExecStats` 证明索引减少页访问 | `plan (pk index): Project exprs=[s0.c1] -> Filter predicate=(s0.c0 = 1000) -> IndexScan table=products index=PRIMARY_KEY start=Included(0x0380000000000003e8) end=Included(0x0380000000000003e8) columns=[0, 1]`、`plan (full scan): Project exprs=[s0.c1] -> Filter predicate=(s0.c1 = 'widget-000') -> Scan table=products columns=[1]`、`indexed: pages_read=2 rows_visited=1`（原文同行竖线后为 `scan: pages_read=26 rows_visited=600`，逐字见第 2.3 节） | 通过（索引 2 页 vs 全扫 26 页；计划树真实显示 `IndexScan … PRIMARY_KEY` 与 `Scan`） |
| 4. 流式 `query` 订单报表（JOIN + GROUP BY + ORDER BY） | `plan: Sort keys=[s2.c1 ASC] -> Project exprs=[s2.c1, COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Aggregate group_by=[s2.c1] aggs=[COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Join kind=INNER on=(s1.c1 = s2.c0) -> Join kind=INNER on=(s0.c1 = s1.c0) -> Scan table=order_items alias=oi columns=[0, 1, 3, 4] -> Scan table=orders alias=o columns=[0, 1] -> Scan table=customers alias=c columns=[0, 1]`、`columns: name`（原文为竖线分隔表头 `name / count(id) / sum(quantity) / sum(unit_cents)`，逐字见第 2.3 节）、数据行 `ada` 一列四值 = 1、2、500（竖线分隔原文见第 2.3 节）、`stats: pages_read=3 rows_visited=9 rows_returned=1` | 通过（**两层 INNER JOIN** 未被降级；聚合/排序/流式统计齐备） |
| 5. 关闭后重开，断言数据与索引一致（跨重启恢复） | `rows after reopen: products=600 orders=1 order_items=1`、`index lookup and full scan agree for order_id = 7001`、`REFERENCES customers(id) still rejects an orphan order`、`UNIQUE customer name still rejects a duplicate (customers_name_unique)`、`explicit checkpoint after recovery: ok` | 通过 |
| 附加（约束 + 回滚无残留） | ``kernel rejected the oversell: CHECK `stock>=0` violated on products``、`after ROLLBACK: stock = 38, orders = 1, no leftovers` | 通过 |
| 结束标记 | `orders_inventory example OK`（源码 `examples/orders_inventory.rs:91`，为全流程断言通过后的最后一行） | 通过 |

### 4. 另外三条字面命令本轮实测（统一入口 / build / --all-targets）

四条命令均在同一工作区、同一 HEAD、以**逐字命令串**直接执行（外层无 `time`/`tee`/管道包装，
统一入口未加 `--nocapture`、未加 `--ignored`、未加任何测试名过滤）。

| # | 本轮实际命令（逐字） | 起始 → 结束 | 挂钟（上界） | 命令自述耗时 | 退出码 | 本轮实际计数与结果 |
|---|---|---|---|---|---|---|
| 1 | `cargo run --example orders_inventory` | 03:15:37.185 → 03:15:48.708 | **11.52 s** | `Finished dev profile … in 6.03s` | **0** | 53 行输出全登记（第 2.3 节），末行 `orders_inventory example OK`；临时目录已自清理 |
| 2 | `cargo build --release` | 03:16:09.126 → 03:16:14.435 | **5.31 s** | `` Finished `release` profile [optimized] target(s) in 5.28s `` | **0** | 冷构建编译 13 个依赖 crate + `geekdb v0.1.0`（14 行 `Compiling`）；**0 error / 0 warning** |
| 3 | `cargo test --all-targets --features failpoints` | 03:16:23.993 → 03:24:47.914 | **503.92 s**（8 m 23.9 s） | 38 个 test target 的 libtest `finished in …` 自述合计 **493.53 s** | **0** | 38 个 test target 汇总：**622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**（逐 target 汇总行见第 6 节）；其中 `tests/product_acceptance.rs` → **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 154.70s`**；本轮该命令捕获输出**完整未截断**（第 37、38 个 target `unittests examples/order_inventory.rs`、`unittests examples/orders_inventory.rs` 的汇总行均在日志尾部可见），且 16 行 `test req_rNN_... ... ok` 在该日志中逐行可查 |
| 4 | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1` | 03:24:47.915 → 03:29:55.877 | **307.96 s**（5 m 08.0 s） | `` Finished `release` profile [optimized] target(s) in 0.71s ``；libtest `` finished in 307.22s `` | **0** | **`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 307.22s`**；顶层 16 行 `test req_rNN_... ... ok`（R01→R16 顺序连续、无缺失、无 ignored、无 filtered out）见第 5 节原样输出 |
| 4.5 | `cargo run --release --example orders_inventory`（补充：冻结验收器 spawn 的 release 变体，非本轮指定命令） | 03:30:28.583 → 03:30:31.958 | **3.38 s** | `` Finished `release` profile [optimized] target(s) in 0.03s ``、`` Running `target/release/examples/orders_inventory` `` | **0** | 同一份样例代码的 release 变体实跑，末行同为 `orders_inventory example OK`；数据目录 `/tmp/geekdb-example-orders_inventory-924997-0-1796326228633156941` 运行后同样不存在 |

> 第 3 条命令的 `4 ignored` 仍是 `tests/v1_perf.rs` 里 4 个既有 `#[ignore]` perf 用例
> （`r15_performance_baseline`、`r15_reassert_r01`、`r15_reassert_r02`、`r15_reassert_r03`），
> 属冻结门控、不是失败也不是过滤；R15 的 release 实测基线来自统一入口内 spawn 的
> `v1_resource_acceptance / r15_` 子用例（本轮值见第 7.2 节）。`--all-targets` 不含 doctest，
> 故 doc-test 覆盖仍沿用历史登记。四条命令累计挂钟（03:15:37.185 → 03:29:55.877）**858.69 s ≈ 14 m 18.7 s**。

### 5. 统一入口顶层输出原样（第 4 条命令，本轮）

```text
   Compiling geekdb v0.1.0 (/root/multi-agent-db/workspaces/e45f7e917703)
    Finished `release` profile [optimized] target(s) in 0.71s
     Running tests/product_acceptance.rs (target/release/build/geekdb/51b9603d6fa87c7a/out/product_acceptance-51b9603d6fa87c7a)

running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 307.22s

```

### 6. 第 3 条命令本轮 38 个 test target 的逐 target 汇总行（原样）

| # | test target（取本轮 `Running` 行，已去除哈希路径） | libtest 汇总行（逐字） |
|---|---|---|
| 1 | `unittests src/lib.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s` |
| 2 | `unittests src/main.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 3 | `tests/acceptance_recovery.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.35s` |
| 4 | `tests/acceptance_sql.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s` |
| 5 | `tests/cli.rs` | `test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s` |
| 6 | `tests/product_acceptance.rs` | `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 154.70s` |
| 7 | `tests/public_api.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s` |
| 8 | `tests/skeleton.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 9 | `tests/sql_parser.rs` | `test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s` |
| 10 | `tests/storage.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 11 | `tests/v1_application.rs` | `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.37s` |
| 12 | `tests/v1_binder.rs` | `test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s` |
| 13 | `tests/v1_btree.rs` | `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` |
| 14 | `tests/v1_buffer.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s` |
| 15 | `tests/v1_buffer_pool.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` |
| 16 | `tests/v1_catalog.rs` | `test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s` |
| 17 | `tests/v1_checkpoint.rs` | `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.26s` |
| 18 | `tests/v1_concurrency_acceptance.rs` | `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 113.52s` |
| 19 | `tests/v1_constraints.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s` |
| 20 | `tests/v1_executor.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.17s` |
| 21 | `tests/v1_grouping.rs` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.38s` |
| 22 | `tests/v1_keycode.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 23 | `tests/v1_pager.rs` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s` |
| 24 | `tests/v1_parser.rs` | `test result: ok. 55 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 25 | `tests/v1_perf.rs` | `test result: ok. 2 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 26 | `tests/v1_planner.rs` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s` |
| 27 | `tests/v1_public_api.rs` | `test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.20s` |
| 28 | `tests/v1_recovery.rs` | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 50.32s` |
| 29 | `tests/v1_resource_acceptance.rs` | `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 106.54s` |
| 30 | `tests/v1_sql_acceptance.rs` | `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.23s` |
| 31 | `tests/v1_storage_acceptance.rs` | `test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 54.48s` |
| 32 | `tests/v1_storage_core.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.78s` |
| 33 | `tests/v1_subquery.rs` | `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.16s` |
| 34 | `tests/v1_transactions.rs` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.66s` |
| 35 | `tests/v1_wal.rs` | `test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.67s` |
| 36 | `tests/wal.rs` | `test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s` |
| 37 | `unittests examples/order_inventory.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| 38 | `unittests examples/orders_inventory.rs` | `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |

### 7. 统一入口本轮 R01–R16 子进程证据

#### 7.1 证据清单（`target/product-acceptance-evidence/`，本轮 20 份，全部 `exit: exit status: 0`）

| 需求 | 冻结验收器本轮 spawn 的命令（逐字，取自各证据日志 `command:` 行） | 子进程退出 | 该子运行汇总行 |
|---|---|---|---|
| R01 | `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r01_` | exit status: 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 49.95s` |
| R02 | `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r02_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 9.45s` |
| R02 | `cargo test --release --test v1_storage_acceptance --features failpoints -- --test-threads=1 --nocapture r02_` | exit status: 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 21.65s` |
| R03 | `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r03_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 4.92s` |
| R03 | `cargo test --release --test v1_storage_acceptance --features failpoints -- --test-threads=1 --nocapture r03_` | exit status: 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 7.39s` |
| R04 | `cargo test --release --test v1_recovery --features failpoints -- --test-threads=1 --nocapture r04_` | exit status: 0 | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 46.02s` |
| R05 | `cargo test --release --test v1_concurrency_acceptance --features failpoints -- --test-threads=1 --nocapture r05_` | exit status: 0 | `test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 4.42s` |
| R06 | `cargo test --release --test v1_concurrency_acceptance --features failpoints -- --test-threads=1 --nocapture r06_` | exit status: 0 | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 3.80s` |
| R07 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r07_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.14s` |
| R08 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r08_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.05s` |
| R09 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r09_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.05s` |
| R10 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r10_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.05s` |
| R11 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r11_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.10s` |
| R12 | `cargo test --release --test v1_public_api --features failpoints -- --test-threads=1 --nocapture data_and_indexes_survive_reopen_and_checkpoint` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 32 filtered out; finished in 0.05s` |
| R12 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r12_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.06s` |
| R12 | `cargo run --release --example orders_inventory` | exit status: 0 | `Finished release profile [optimized] target(s) in 0.02s; stdout last line: orders_inventory example OK` |
| R13 | `cargo test --release --test v1_sql_acceptance --features failpoints -- --test-threads=1 --nocapture r13_` | exit status: 0 | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.21s` |
| R14 | `cargo test --release --test v1_concurrency_acceptance --features failpoints -- --test-threads=1 --nocapture r14_` | exit status: 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out; finished in 117.95s` |
| R15 | `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r15_` | exit status: 0 | `test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 31.87s` |
| R16 | `cargo build --release` | exit status: 0 | `Finished release profile [optimized] target(s) in 5.31s` |
> 说明：第 3 条命令（03:16:23 → 03:24:47）内的 `product_acceptance` 同样 spawn 了这套证据文件，
> 但随后第 4 条命令（03:24:47 → 03:29:55）以**同名文件覆盖**了它们；磁盘现存 20 份的 mtime 为
> `03:25:38.626 → 03:29:55.559`，即对应**统一入口这一轮**。因此第 7.2 节的硬门槛数值只归属统一入口轮，
> 本轮**不**为 `--all-targets` 轮重复登记子进程数值（其顶层结果只以 exit 0 + 16 行 ok 为准）。

#### 7.2 关键硬门槛本轮实测值（全部取自本轮日志，无历史替代）

| 门槛 | 本轮实测（2026-12-04，HEAD `2a87028`） | 要求 / 上限 | 判定 |
|---|---|---|---|
| R01 有界内存峰值 RSS | `EVIDENCE R01 generated sql_file=273329047 bytes payload=270000000 bytes batches=900`；`EVIDENCE R01 rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=45728 limit=131072 KiB samples=3017 child_self_reported_kib=44776 reopen_peak_rss_kib=66020` | ≥256 MiB 用户载荷、8 MiB 池、峰值 ≤ 131072 KiB | 通过（本轮峰值 45728 KiB < 131072 KiB） |
| R02 点查页占比 | resource 侧 `EVIDENCE R02 point_lookups=1000 pages_read_min=3 max=4 avg=3.05 full_scan_pages=5074 ratio=0.079%`；storage 侧 `EVIDENCE R02 1000 pk point lookups: pages_read min=4 max=6 avg=4.50, full scan pages_read=48628, ratio=0.012%` | < 5% | 通过 |
| R02 二级索引 / 树结构 / 页重用 | storage 侧 `EVIDENCE R02 secondary equality: 2000 rows, pages_read=8253, rows_visited=2000 (full scan 48628 pages)`、`pk range 200 rows: pages_read=102 rows_visited=200`、`fresh tree: rows pages=37337 leaves=37083 cells=100000 height=4 separators_checked=37082/37082; idx_grp leaves=938 cells=100000 height=3` | 索引可用、删除页可重用、重启一致 | 通过（同 target 本轮 `2 passed / 0 failed`） |
| R03 单行更新 WAL 增量 | resource 侧 `EVIDENCE R03 one_row_update_baseline=100MiB wal_before=1083140 wal_after=1087280 delta=4140 limit=1048576 elapsed=3.795804ms`、`checkpoint_after_update wal=1091420 (first_checkpoint=1083140)`；storage 侧 `checkpoint: wal bytes 292276660 -> 1116100, segments [1..71] -> [71], checkpoint records=1, checkpoint_lsn=Some(409), last commit lsn=409`、`single-row update on 100 MiB baseline: wal delta = 4140 bytes (1 pages) in 7.790353ms, limit 1048576` | ≤ 1048576 B、WAL 有界可回收 | 通过 |
| R04 崩溃恢复 | `EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)`；`test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 46.02s`；逐边界样本如 `EVIDENCE R04 v1_wal_mid_write seed 67108864 rows=168 torn=Some((6, 0)) segments=[5, 6] commits=0 wal_bytes=30810 t3_visible=false`、`segments 2 -> 1 (reclaim reentrant), wal bytes 30810 -> 4140` | 120 次 abort 全部恢复 | 通过；**非真实掉电仍是既定边界**，发布文档必须继续显式声明 |
| R05 并发会话 | `writers=156 committed=123 rolled_back=33 read_txns=164 timeouts=0 distinct_sessions=8 final=123`、`history log events=1288 (sequence numbers unique)`；`history: writers=160 committed=116 rolled_back=44 read_txns=160 timeouts=0 distinct_sessions=8 final=116`、`events=1280`；`write skew: deductions=1, final total=50, readers checked 72 snapshots`；`reader/writer: 8 readers x 3 consistent queries, writer waited 309.540274ms then committed` | ≥8 会话、无脏读、无丢失更新、serializable | 通过（本轮 `5 passed / 0 failed`） |
| R06 冲突与资源 | `stress: ops=1008 commits=390 rollbacks=78 timeouts=364 max_wait=25.352768ms err_cases=87`；`error recovery: 15 error classes exercised, 14 post-error transactions committed`；`bounded wait: writers=7 timeouts=7 max_wait_ms=200 retries_serial=true`；`cursor lifecycle: cursor held the latch 400.069224ms, freed in 1.402µs, dropped reader released`；`resource limit: 1 MiB pool, 64 ResourceLimit errors, all sessions recovered` | 有界等待、无死锁、释放后可用 | 通过（本轮 `8 passed / 0 failed`） |
| R12 样例（冻结 spawn 的 release 变体） | 证据 `R12-orders-inventory-example-cargo_run_--release_--example_orders_inventory.log` → `exit: exit status: 0`，stdout 末行 `orders_inventory example OK`；另有本轮直接运行的 dev 变体（第 2 节）与补充 release 变体（第 4 节 4.5）同为 exit 0 | 样例真实运行 | 通过 |
| R13 SQL 差分 | `test r13_fixed_seed_differential_against_python_sqlite3 ... ok` + `test result: ok. 1 passed; 0 failed; … 6 filtered out; finished in 0.21s`；该 target 的 `cases.len() >= 1000`（`tests/v1_sql_acceptance.rs:1274`）与 `DIALECT_MANIFEST.len() == 10`（`:1271`）断言在该子用例内实际执行；该子日志不打印这些计数行，本文不虚构数值；差分基准由子用例内 `Command::new("python3")`（`tests/v1_sql_acceptance.rs:1296`）驱动，本轮补测本机版本：`python 3.12.3 sqlite3 lib 2.6.0 sqlite 3.45.1` | 固定 ≥1000 用例 vs python sqlite3 | 通过（依赖本机 `python3` + `sqlite3`，属环境依赖风险，见第 8 节第 9 条） |
| R14 历史步数 | `EVIDENCE R14 state machine: seed=0x140e000e steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b data_bytes=12288 wal_segments=1 wal_bytes=11096680 trace=0x40545bcda9b1c7c8`；3 个固定种子历史 events `654 / 574 / 468`（序号唯一），seed `0x140e1001 / 0x9e3779b993588c16 / 0x3c6ef37312a3082b` | ≥ 10,000 步 + 3 个固定种子历史 | 通过（本轮 `2 passed / 0 failed`，117.95 s） |
| R15 release 三轮 + RSS | `round=1 … batch_p50_us=15187 batch_p95_us=18449 rows_per_sec=31949.3 read_p50_us=12 read_p95_us=15 range_p50_us=849 range_p95_us=875 join_p50_us=498200 join_p95_us=503269 conc_p50_us=340 conc_p95_us=23316 conc_ops_per_sec=795.3 db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`；`round=2 … rows_per_sec=31952.9 … conc_ops_per_sec=797.1`；`round=3 … rows_per_sec=31295.0 … conc_ops_per_sec=808.2`；`machine=… git_sha=2a87028c69c4ce94a2166eff1ad079efcf3bef4f rustc=rustc 1.100.1 (20ddd0171 2026-11-25) cargo=cargo 1.100.1 (3acc79c0c 2026-11-05) peak_rss_kib=33008 limit_kib=131072 samples=3159 rounds=3` | 规格要求：release、10 万行、5 类负载各 ≥3 轮、记录机器/提交/数据量/p50-p95/吞吐/RSS/DB 与 WAL 大小；硬门槛为 R01/R02/R03 资源阈值 | 通过（本轮硬门槛实测 `peak_rss_kib=33008 < 131072`、`max_lookup_pages*20=80 < full_scan_pages=6668`）。本轮吞吐 31949.3/31952.9/31295.0 **高于**第「恢复子任务 2」一节登记的历史值 26652.0/26111.9/25317.3；本轮**不推断成因**（同一台机器、同一 HEAD、不同并发负载窗口），并再次确证冻结断言对 `rows_per_sec` 只要求 `> 0`（`tests/common/mod.rs:1442`），吞吐回退不会被验收器判失败——缺口见第 8 节第 6 条 |
| R16 空树可构建 | 空源码树独立 `cargo build --release` → `exit: exit status: 0`、`Finished release profile [optimized] target(s) in 5.31s`（路径 `/tmp/geekdb-product-acceptance-empty-build-921272-1796326190221913264`）；干净源码树、legacy/migration、backup/restore、format 与 WAL 版本拒绝、CLI 往返等六组检查在 `req_r16` 顶层用例内实际执行，无各自 libtest 汇总，本文不虚构子测试计数 | 无本机隐式依赖 | 通过 |

### 8. 本轮结论与未覆盖风险

1. **本轮指定子任务完成**：`cargo run --example orders_inventory` 以字面命令在当前工作区直接运行，
   **exit 0**，53 行输出原样登记（第 2.3 节），末行 `orders_inventory example OK`，六段流程与
   spec/v1/api.md §4 的 5 项子要求逐项对应（第 3 节），临时数据库目录运行后已被样例自清理。
2. **四条字面命令本轮全部真实通过（exit 0）**：统一入口、`cargo build --release`、
   `cargo test --all-targets --features failpoints`、`cargo run --example orders_inventory`
   （第 4 节），且**统一入口顶层 16 行 `test req_rNN_... ... ok` 已在本工作区、本 HEAD 的日志中原样出现**
   （第 5 节，R01→R16 连续、无缺失、无 `ignored`、无 `filtered out`）；`--all-targets` 顶层另含
   `tests/product_acceptance.rs` 的 `16 passed / 0 failed` 汇总与同样 16 行 ok（第 3 行）。
   控制器可直接从本轮日志取到 req_r01–req_r16 的真实 ok 行，无需依赖任何其他工作区。
3. **本轮仍不宣称产品完成**：以下缺口本轮**逐条复核仍在**，产品完成与发布标记归编排器，集成归控制器。
4. **冻结命名缺口本轮再次确证**：`cargo test --test v1_api`（spec/v1/independent-acceptance.md:431、
   :627 与 spec/v1/acceptance-map.md:25、:60 登记的 R12 字面入口）在本轮 → **exit 101**、
   ``error: no test target named `v1_api` in default-run packages``、
   ``help: a target with a similar name exists: `v1_wal` ``。即 R12 的「测试与样例」两条入口中，
   本轮只有**样例**这一条以字面命令通过；测试入口仍由等价物
   （`v1_sql_acceptance::r12_`、`v1_public_api` 33 passed、`v1_application` 13 passed）覆盖，
   属**命名缺口 + 等价覆盖**，未降级为「字面通过」。同理 acceptance-map.md:25 那类
   `cargo test --test v1_api && cargo run --example orders_inventory` 组合命令整体退出码非 0。
5. **其他既有缺口本轮原样存在**（本轮实际只读核对，未改写历史结论）：
   `sed -n '4p' spec/v1/acceptance-map.md` → 「**当前状态:全部未验证**」原文仍在第 4 行；
   `grep -n '^version' Cargo.toml` → `Cargo.toml:3:version = "0.1.0"`；
   `ls src/bin` → `ls: cannot access 'src/bin': No such file or directory`；
   `[ -f tests/$t.rs ]` 逐个探测 → `v1_isolation MISSING`、`v1_join MISSING`、`v1_diff_sql MISSING`、
   `v1_release MISSING`、`v1_api MISSING`、`v1_cli MISSING`、`v1_state_machine MISSING`、
   `v1_isolation_history MISSING`；
   R04 仍是进程中断而非真实掉电；R16 冷备份窗口边界未变。
6. **R12 证据文件名 slug 截断碰撞本轮再确证**：冻结 `tests/product_acceptance.rs:388-411` 为 R12
   记录 **4 次** `v1_public_api` 定向子运行（target 名分别在 `:390`、`:396`、`:402`、`:408`；
   filter 分别为 `error_classification_matrix_via_public_api`、
   `prepared_statement_round_trip`、`streaming_query_is_lazy_and_reports_final_stats`、
   `data_and_indexes_survive_reopen_and_checkpoint`），但本轮磁盘上 `v1_public_api` 命名的证据只有
   **1 份**（第 7.1 节），其记录的 filter 为最后一次的
   `data_and_indexes_survive_reopen_and_checkpoint`（`1 passed / 32 filtered out`），即同名 slug 互相覆盖；
   本轮按交接约束**未修改 `tests/`**，原样移交。
7. **R15 吞吐无下限断言（验证强度缺口本轮再确证）**：冻结 `tests/common/mod.rs:1442`、`:1444` 对
   `rows_per_sec` / `conc_ops_per_sec` 只断言 `> 0`，真正硬门槛是 `peak_rss_kib < 131072`（`:1503`）
   与 `max_lookup_pages * 20 < full_scan_pages`（`:1448`）；因此吞吐回退不会被验收器捕获
   （本轮数值高于上一轮，差异不改变该结论）。
8. **warning 如实登记**：第 3 条命令编译阶段有 **16 条** `tests/` 内既有 warning
   （cargo 自述：`geekdb (test "v1_recovery") generated 1 warning`、
   `geekdb (test "v1_storage_acceptance") generated 15 warnings`），**0 error**，不影响退出码；
   修复需改 `tests/`，与本轮交接约束冲突，故原样移交。
9. **本轮未覆盖（不以已跑命令冒充）**：原文第 6 节冻结字面命令矩阵（含 R15 `--ignored` 显式入口）、
   原文第 7 节 CLI 样例矩阵、`tests/v1_perf.rs` 的 4 个 `#[ignore]` perf 用例、doctest，本轮均**只保留历史记录**，
   未产生新的实测数字；R13 差分依赖本机 `python3` + `sqlite3` 模块（本轮实测
   `python 3.12.3 sqlite3 lib 2.6.0 sqlite 3.45.1`），若评审机器无此依赖则 R13 子用例会直接 panic
   （`tests/v1_sql_acceptance.rs:1302` 的 `python3 is required for R13`），属可复现性风险。

### 9. 复现本轮结论

```sh
cd /root/multi-agent-db/workspaces/e45f7e917703
git rev-parse HEAD   # 2a87028c69c4ce94a2166eff1ad079efcf3bef4f

# 本轮指定子任务（恢复子任务 3）
cargo run --example orders_inventory

# 另外三条定向验证字面命令（本轮同工作区实测，exit 0）
cargo build --release
cargo test --all-targets --features failpoints
cargo test --release --test product_acceptance --features failpoints -- --test-threads=1

# 本轮补充：冻结验收器 spawn 的 release 变体；以及 R12 冻结命名缺口的再确认（exit 101）
cargo run --release --example orders_inventory
cargo test --test v1_api
```

本轮证据：`target/r3-logs/*.log`（6 份命令日志 + 起止时刻 `*_start.txt` / `*_end.txt` + 退出码 `*_exit.txt`）与
`target/product-acceptance-evidence/`（20 份 `.log`，mtime 03:25:38.626 → 03:29:55.559，
全部 `exit: exit status: 0`）。`target/` 命中 `.gitignore`，未纳入 Git；评审按上述命令在本工作区重新生成。

---

## 恢复子任务 3：本工作区重跑实际样例 `cargo run --example orders_inventory` 与四条定向验证字面命令（交接执行编号 `e45f7e917703`；恢复次数 0，监督轮次 3）

> **本轮指定子任务**：只完成恢复子任务 3 —— 以**字面命令**运行实际样例
> `cargo run --example orders_inventory`（spec/v1/api.md:114、spec/v1/independent-acceptance.md:431/:557
> 冻结的命令原文，dev 变体、无 `--release`），记录退出码与关键输出，追加到本文档，**仅提交该文档**。
>
> **交接修复要求的直接回应**：本轮修复要求登记「产品验收缺失真实通过记录（缺失/ignored/过滤均不通过）：
> req_r01 … req_r16」。为此本轮在**本工作区、本 HEAD** 把四条定向验证字面命令逐字重跑（第 4 节），
> 并把统一入口顶层 **16 行 `test req_rNN_... ... ok`** 原文（第 5 节，两个独立运行窗口）与
> `--all-targets` 中同一 16 行 ok（第 6 节）逐字登记，另附 20 份 `exit: exit status: 0`
> 的子进程证据（第 7 节）。控制器可直接从本节取到 req_r01–req_r16 的真实 ok 行，
> **不依赖任何其他工作区、不使用任何历史轮次数字**。
>
> **字面性**：本轮全部命令的命令串**逐字**为
> `cargo run --example orders_inventory`、`cargo build --release`、
> `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`、
> `cargo test --all-targets --features failpoints`、`cargo run --release --example orders_inventory`、
> `cargo test --test v1_api`；外层无 `/usr/bin/time`、无 `tee`、无管道、无 `grep`/`head` 过滤，
> 统一入口未加 `--nocapture`、未加 `--ignored`、未加任何测试名过滤；仅把 stdout+stderr 重定向进
> gitignore 的 `target/r3b-logs/`（重定向不改变被执行的命令串，且保证输出不被截断），
> 退出码由命令返回后立即写入 `*_exit.txt`。起止时刻由**相邻的独立** `date '+%F %T.%3N %z'` 采样，
> 故挂钟为**上界**（含 ≤ 2 s 工具调用间隔），精确耗时以输出内嵌的 cargo `Finished … in Xs` /
> libtest `finished in Xs` 为准。
>
> **本轮不宣称产品完成**：不宣告产品验收通过、不标记发布/整理状态、不合并或更新 main、不推送；
> 未修改 `src/`、`tests/`、`spec/`、`Cargo.toml`、`Cargo.lock`，未删减 R01–R16 任一条需求，
> 未弱化任何断言或阈值，未把失败或历史结果包装成本轮通过（遗留缺口见第 9 节）。

### 1. 本轮身份

| 项 | 本轮实测值 |
|---|---|
| 工作区 / 分支 | `pwd` → `/root/multi-agent-db/workspaces/a130eb94d35d`；`git branch --show-current` → `task/a130eb94d35d`（只在当前 PWD 与当前任务分支操作；未访问兄弟工作区、未 checkout/修改 main、未推送） |
| 本轮 HEAD（全部命令运行前后一致；本节文档在命令跑完后才写入并提交） | `git rev-parse HEAD` → `f247842c2bdde75f8b2e7af57d2300d616b9f967` — `docs(v1): log recovery subtask 3 literal example run + four-command re-run (handoff 4ddad5c25fd7)` |
| 继承方式 | 当前工作区即从保留成果提交 `f247842` 创建；本轮只用本目录 `git log/show/diff` 核对历史，未 cherry-pick、未 rebase |
| 集成校验 | `git merge-base --is-ancestor a6874a033f7cda7b8334f8831680f1fa3bf74458 HEAD` → 退出码 **0**，故**未执行** `git merge --no-edit a6874a0…`；与最新 main 的集成仍归控制器 |
| 工具链（本轮实测） | `cargo --version` → `cargo 1.100.1 (3acc79c0c 2026-11-05)`；`rustc --version` → `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| 机器（本轮自采 + R15 子日志自述一致） | `uname -a` → `Linux GeekPro 6.14.0-37-generic … x86_64`；`grep -m1 MemTotal /proc/meminfo` → `MemTotal: 32539316 kB`；`grep -m1 'model name' /proc/cpuinfo` → `Intel(R) Core(TM) i7-14700F`；`nproc` → `28`；R15 证据自述 `git_sha=f247842c2bdde75f8b2e7af57d2300d616b9f967`、`cpus=28` |
| R13 差分环境依赖（本轮实测） | `python3 -c "import sys,sqlite3;print('python',sys.version.split()[0],'sqlite3 lib',sqlite3.sqlite_version)"` → `python 3.12.3 sqlite3 lib 3.45.1` |
| 时间基准 | 本机 `date '+%F %T.%3N %z'`（+0800） |
| 本轮日志落盘位置 | `target/r3b-logs/`（`.gitignore:1:/target/` 命中，未进 Git）：`example_orders_inventory.log`、`build_release.log`、`unified_entry.log`、`alltargets.log`、`example_release.log`、`test_v1_api_gap.log`、`unified2.log` 与各自 `*_start.txt` / `*_end.txt` / `*_exit.txt` |

### 2. 改动范围核对（本轮实际命令与原始输出）

| 核对点 | 本轮实际命令 | 本轮实测输出 | 结论 |
|---|---|---|---|
| 运行前工作树 | `git status --porcelain` | 无输出 | 干净；本轮全部命令均在 `f247842` 的原始内容上执行 |
| 运行前构建目录 | `rm -rf target && ls -d target` | `ls: cannot access 'target': No such file or directory` | 本轮为**冷构建**：`target/` 在首条命令前不存在；第 1 条命令日志含 14 行 `Compiling`（13 个依赖 crate + `geekdb v0.1.0 (/root/multi-agent-db/workspaces/a130eb94d35d)`），第 2 条命令同样 14 行 `Compiling`；未复用任何其他工作区产物 |
| 构建产物不入 Git | `git check-ignore -v target/` | `.gitignore:1:/target/	target/` | `target/`（本轮日志、样例临时库、验收证据）全部被 gitignore |
| 命令运行后源码/测试/规格 | `git diff --stat HEAD -- src tests spec Cargo.toml Cargo.lock` | 无输出 | **零改动**：未修改实现、冻结测试、规格、依赖清单或锁文件 |
| 统一入口无 `#[ignore]` | `grep -c "#\[ignore\]" tests/product_acceptance.rs`；`grep -n "#\[ignore" tests/product_acceptance.rs` | `0`；无输出 | 16 个 `req_rNN` 用例**没有一个**被 `#[ignore]`；与本轮顶层 `0 ignored` 一致 |
| `4 ignored` 的归属 | `grep -c "#\[ignore\]" tests/v1_perf.rs` | `4` | 全部属 `tests/v1_perf.rs` 既有 perf 用例，本轮未以 `--ignored` 运行，也不计入通过 |
| 冻结 R12 spawn 的命令 | `sed -n '415,417p' tests/product_acceptance.rs` | `"R12",` / `"orders-inventory-example",` / `&["run", "--release", "--example", "orders_inventory"],` | 冻结验收器 spawn 的是 **release 变体**；本轮指定命令是 **dev 变体**，两者本轮都实跑（第 3 节与第 4 节第 5 行），且都 exit 0 |
| 吞吐门槛锚点 | `grep -n "rows_per_sec > 0.0\|conc_ops_per_sec > 0.0\|max_lookup_pages \* 20\|peak_rss_kib < R01_MAX_RSS_KIB" tests/common/mod.rs` | `:1442 assert!(rows_per_sec > 0.0, …)`、`:1444 assert!(conc_ops_per_sec > 0.0, …)`、`:1448 max_lookup_pages * 20 < full_scan_pages,`、`:1503 peak_rss_kib < R01_MAX_RSS_KIB,`（另 `:675`、`:682` 为 R01 断言） | 冻结断言对吞吐只要求 `> 0`；硬门槛为 RSS 与页比。本轮未修改 `tests/`，该验证强度缺口原样移交（第 9 节第 6 条） |
| 既有缺口本轮再确认 | `sed -n '4p' spec/v1/acceptance-map.md`；`grep -n '^version' Cargo.toml`；`ls src/bin`；`for t in v1_isolation v1_join v1_aggregate v1_explain v1_session v1_diff_sql v1_release v1_api v1_cli v1_state_machine v1_isolation_history; do [ -f tests/$t.rs ]; done` | 第 4 行原文仍是「**当前状态:全部未验证**(本轮仅交付契约与编译骨架);」；`Cargo.toml:3:version = "0.1.0"`；`ls: cannot access 'src/bin': No such file or directory`；11 个冻结命名 target **全部 MISSING** | 原文第 8 节登记的缺口本轮**原样存在**，未被本轮改写（第 9 节第 3–4 条） |
| 命令运行后工作树 | `git status --porcelain` | 无输出 | 本轮唯一新增内容 = 本文档本节；无凭据、原始 CSV、环境文件、运行时数据库或代理日志进入 Git |

### 3. 本轮指定命令实测：`cargo run --example orders_inventory`

#### 3.1 命令、挂钟、退出码

| 本轮实际命令（逐字） | 起始 → 结束（+0800） | 挂钟（上界） | 命令自述耗时 | 退出码 |
|---|---|---|---|---|
| `cargo run --example orders_inventory` | 03:59:58.420 → 04:00:07.251 | **8.83 s** | `` Finished `dev` profile [optimized + debuginfo] target(s) in 6.00s ``、`` Running `target/debug/examples/orders_inventory` `` | **0**（`exit status: 0`） |

#### 3.2 样例落盘目录已自清理

- 样例自述数据目录：`data dir: /tmp/geekdb-example-orders_inventory-951730-0-1796328004450781011`
- 本轮运行后核对：`ls -d /tmp/geekdb-example-orders_inventory-*` →
  `ls: cannot access '/tmp/geekdb-example-orders_inventory-*': No such file or directory`（`ls_exit=2`）
- 结论：样例按设计删除了自己的临时数据库目录；运行时数据库未进工作区、未进 Git。

#### 3.3 本轮完整输出（53 行，原样，未截断）

```text
   Compiling proc-macro2 v1.0.107
   Compiling quote v1.0.47
   Compiling unicode-ident v1.0.27
   Compiling serde_core v1.0.229
   Compiling zmij v1.0.23
   Compiling serde_json v1.0.154
   Compiling serde v1.0.229
   Compiling crc32fast v1.5.6
   Compiling itoa v1.0.19
   Compiling cfg-if v1.0.5
   Compiling memchr v2.8.3
   Compiling syn v3.0.10
   Compiling serde_derive v1.0.229
   Compiling geekdb v0.1.0 (/root/multi-agent-db/workspaces/a130eb94d35d)
    Finished `dev` profile [optimized + debuginfo] target(s) in 6.00s
     Running `target/debug/examples/orders_inventory`
== GeekDB v1 order/inventory example ==
data dir: /tmp/geekdb-example-orders_inventory-951730-0-1796328004450781011

   config: lock_timeout = 300ms

-- 1. schema
   created 4 tables (PK, NOT NULL, UNIQUE, CHECK, REFERENCES) and 3 indexes
   inserted 3 customers and 600 products via prepare/bind

-- 2. order transaction, single writer, concurrent reader
   second writer blocked: LockTimeout after 300.069664ms (lock_timeout = 300ms)
   reader waited 1 attempt(s) and then saw the committed stock 38
   committed: order 7001 for 2 x sku 1000, stock 40 -> 38

-- 3. parameterised index lookup vs full scan
   plan (pk index): Project exprs=[s0.c1] -> Filter predicate=(s0.c0 = 1000) -> IndexScan table=products index=PRIMARY_KEY start=Included(0x0380000000000003e8) end=Included(0x0380000000000003e8) columns=[0, 1]
   plan (full scan): Project exprs=[s0.c1] -> Filter predicate=(s0.c1 = 'widget-000') -> Scan table=products columns=[1]
   indexed: pages_read=2 rows_visited=1 | scan: pages_read=26 rows_visited=600

-- 4. streaming order report
   plan: Sort keys=[s2.c1 ASC] -> Project exprs=[s2.c1, COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Aggregate group_by=[s2.c1] aggs=[COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Join kind=INNER on=(s1.c1 = s2.c0) -> Join kind=INNER on=(s0.c1 = s1.c0) -> Scan table=order_items alias=oi columns=[0, 1, 3, 4] -> Scan table=orders alias=o columns=[0, 1] -> Scan table=customers alias=c columns=[0, 1]
   columns: name | count(id) | sum(quantity) | sum(unit_cents)
   ada | 1 | 2 | 500
   stats: pages_read=3 rows_visited=9 rows_returned=1

-- 5. rejected oversell (CHECK violation + ROLLBACK)
   kernel rejected the oversell: CHECK `stock>=0` violated on products
   after ROLLBACK: stock = 38, orders = 1, no leftovers

-- 6. close, reopen and verify
   rows after reopen: products=600 orders=1 order_items=1
   index lookup and full scan agree for order_id = 7001
   REFERENCES customers(id) still rejects an orphan order
   UNIQUE customer name still rejects a duplicate (customers_name_unique)
   explicit checkpoint after recovery: ok

orders_inventory example OK
```

> 本节代码块由脚本直接从 `target/r3b-logs/example_orders_inventory.log` 逐行嵌入（53 行，含两个
> `Join kind=INNER` 节点原文），非人工转写，因此与本节上方日志文件字节级一致。


#### 3.4 关键输出与 R12 / spec/v1/api.md §4 逐项对应

| api.md §4 子要求（R12） | 本轮样例实际输出（逐字，见第 3.3 节） | 判定 |
|---|---|---|
| 1. 建 `customers/products/orders/order_items`（PK/FK/CHECK/UNIQUE）+ prepare/bind 载入 | `created 4 tables (PK, NOT NULL, UNIQUE, CHECK, REFERENCES) and 3 indexes`、`inserted 3 customers and 600 products via prepare/bind` | 通过 |
| 2. 多会话事务 + 并发读隔离（串行写者、lock_timeout） | `second writer blocked: LockTimeout after 300.069664ms (lock_timeout = 300ms)`、`reader waited 1 attempt(s) and then saw the committed stock 38`、`committed: order 7001 for 2 x sku 1000, stock 40 -> 38`、`config: lock_timeout = 300ms` | 通过（第二写事务 300 ms 有界等待后 `LockTimeout`；读者只观测已提交值 38，未见未提交中间值） |
| 3. 索引查询 vs 全表扫描，打印 `ExecStats` | `plan (pk index): … IndexScan table=products index=PRIMARY_KEY start=Included(0x0380000000000003e8) end=Included(0x0380000000000003e8) …`、`plan (full scan): … Scan table=products columns=[1]`、`indexed: pages_read=2 rows_visited=1 \| scan: pages_read=26 rows_visited=600` | 通过（2 页 vs 26 页；计划树真实显示 `IndexScan`/`Scan`） |
| 4. 流式订单报表（JOIN + GROUP BY + ORDER BY） | `plan: Sort keys=[s2.c1 ASC] -> Project … -> Aggregate group_by=[s2.c1] aggs=[COUNT(s0.c0), SUM(s0.c3), SUM(s0.c4)] -> Join kind=INNER … -> Join kind=INNER … -> Scan table=order_items … -> Scan table=orders … -> Scan table=customers …`、`columns: name \| count(id) \| sum(quantity) \| sum(unit_cents)`、`ada \| 1 \| 2 \| 500`、`stats: pages_read=3 rows_visited=9 rows_returned=1` | 通过（**两层 INNER JOIN** 未被降级；聚合/排序/流式统计齐备） |
| 5. 关闭重开后数据与索引一致（跨重启恢复） | `rows after reopen: products=600 orders=1 order_items=1`、`index lookup and full scan agree for order_id = 7001`、`REFERENCES customers(id) still rejects an orphan order`、`UNIQUE customer name still rejects a duplicate (customers_name_unique)`、`explicit checkpoint after recovery: ok` | 通过 |
| 附加：约束拒绝 + ROLLBACK 无残留 | ``kernel rejected the oversell: CHECK `stock>=0` violated on products``、`after ROLLBACK: stock = 38, orders = 1, no leftovers` | 通过 |
| 结束标记 | `orders_inventory example OK`（源码 `examples/orders_inventory.rs:91`，全流程断言通过后的最后一行） | 通过 |
| 仅用公开 API（评审检查项） | `grep -n "^use " examples/orders_inventory.rs` → `use geekdb::v1::{Config, Database, ExecOutcome, OutcomeKind, Session};`、`use geekdb::{DbError, Value};`（其余为 `std::*`）；`wc -l` → `590`；`grep -c assert` → `31` | 通过（无私有路径、无 `#[cfg(test)]` 后门；样例自带断言，错误即 panic） |

### 4. 四条定向验证字面命令本轮实测汇总（统一入口 / build / --all-targets / 样例）

| # | 本轮实际命令（逐字） | 起始 → 结束（+0800） | 挂钟（上界） | 命令自述耗时 | 退出码 | 本轮实际结果 |
|---|---|---|---|---|---|---|
| 1 | `cargo test --release --test product_acceptance --features failpoints -- --test-threads=1`（统一入口，R01–R16） | 04:00:12.523 → 04:05:36.443 | **323.92 s** | `` Finished `release` profile [optimized] target(s) in 3.19s ``；libtest `finished in 320.71s` | **0** | ``test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 320.71s``；顶层 16 行 `test req_rNN_... ... ok`（第 5.1 节逐字） |
| 1b | 同上命令（本轮第二次独立运行，用于让磁盘证据与该窗口对应） | 04:16:11.299 → 04:21:03.269 | **291.97 s** | libtest `finished in 291.94s` | **0** | ``test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 291.94s``；同样 16 行 ok（第 5.2 节逐字） |
| 2 | `cargo build --release` | 04:00:07.254 → 04:00:12.522 | **5.27 s** | `` Finished `release` profile [optimized] target(s) in 5.24s `` | **0** | 冷 `target/` 下编译 **14** 个 crate（13 依赖 + `geekdb v0.1.0`）；**0 error、0 warning** |
| 3 | `cargo test --all-targets --features failpoints` | 04:05:36.446 → 04:13:57.345 | **500.90 s**（8 m 20.9 s） | 38 个 test target 的 libtest 自述耗时合计 **490.32 s** | **0** | **38 个 target 汇总：622 passed / 0 failed / 4 ignored / 0 measured / 0 filtered out**；其中 `tests/product_acceptance.rs` → ``test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 145.48s``，顶层同时出现 16 行 `test req_rNN_... ... ok`（第 6 节） |
| 4 | `cargo run --example orders_inventory`（**本轮指定子任务**） | 03:59:58.420 → 04:00:07.251 | **8.83 s** | `` Finished `dev` profile [optimized + debuginfo] target(s) in 6.00s `` | **0** | 完整 53 行输出见第 3.3 节；末行 `orders_inventory example OK`；临时数据目录已自清理 |

补充两条本轮实跑（不改变上表结论，仅为披露）：

| # | 命令（逐字） | 挂钟（上界） | 退出码 | 输出要点 |
|---|---|---|---|---|
| 5 | `cargo run --release --example orders_inventory` | 04:13:57.347 → 04:13:59.825 = **2.48 s** | **0** | 本轮直接运行为 **39 行**（无 `Compiling`，因 release 产物已由第 2 条命令产出）：`` Finished `release` profile [optimized] target(s) in 0.04s ``、`` Running `target/release/examples/orders_inventory` ``、样例自身 37 行输出（与第 3.3 节逐行 diff 仅两处不同：`data dir` 临时路径与 `second writer blocked: LockTimeout after 300.068152ms` 的实测等待时长）、末行 `orders_inventory example OK`；数据目录 `/tmp/geekdb-example-orders_inventory-971168-…`，本轮核对已自清理（`ls: cannot access '/tmp/geekdb-example-orders_inventory-*'`，exit 2） |
| 6 | `cargo test --test v1_api` | 04:13:59.827 → 04:13:59.864 = **0.04 s** | **101** | 原文逐字：`error: no test target named \`v1_api\` in default-run packages` + `help: a target with a similar name exists: \`v1_wal\`` |

> 第 5 行与第 7 节 R12 行的 `… in 0.01s` 证据（数据目录 PID `974244`）是**统一入口窗口 B 内冻结验收器
> spawn** 的那次 release 运行，写盘于 `target/product-acceptance-evidence/R12-orders-inventory-example-*.log`；
> 本轮逐字直接运行的那一次记在第 4 节补充表第 5 行（PID `971168`）。两者均 exit 0。

> 第 6 行即 R12 冻结命名缺口的本轮再确证：spec/v1/independent-acceptance.md:431、:627 与
> spec/v1/acceptance-map.md:25、:60 把 R12 入口写成 `cargo test --test v1_api && cargo run --example orders_inventory`；
> 本轮**样例**这一条以字面命令 exit 0（第 4 节第 4 行），但**测试**这一条仍因 target 不存在而 exit 101，
> 故该组合命令整体退出码非 0。R12 的测试侧由等价物覆盖（`v1_sql_acceptance::r12_`、
> `v1_public_api` 33 passed、`v1_application` 13 passed），登记为「命名缺口 + 等价覆盖」，**未降级为字面通过**。

### 5. req_r01–req_r16 真实 ok 行（统一入口本轮两个独立窗口的顶层原文）

#### 5.1 窗口 A：04:00:12.523 → 04:05:36.443（`target/r3b-logs/unified_entry.log` 第 4–24 行逐字）

```text
running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 320.71s
```

#### 5.2 窗口 B：04:16:11.299 → 04:21:03.269（`target/r3b-logs/unified2.log` 顶层逐字）

```text
running 16 tests
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r07_schema_and_constraints ... ok
test req_r08_relational_queries ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r11_observable_optimizer ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r14_state_machine_and_concurrency_history ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r16_release_migration_backup_and_format ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 291.94s
```

> **口径**：req_r01…req_r16 十六个编号在本轮两个独立窗口中**全部以 `... ok` 出现**，
> 顶层汇总均为 `0 failed; 0 ignored; 0 measured; 0 filtered out`，命令逐字为冻结统一入口，
> 无 `--nocapture`、无 `--ignored`、无测试名过滤。修复要求点名的 16 项缺失记录由本节满足。

### 6. `cargo test --all-targets --features failpoints` 顶层中的同一批 ok 行（逐字）

```text
Running tests/product_acceptance.rs (target/debug/build/geekdb/49418986f5a3cf3f/out/product_acceptance-49418986f5a3cf3f)

running 16 tests
test req_r08_relational_queries ... ok
test req_r10_subqueries_and_expressions ... ok
test req_r09_grouping_and_result_shaping ... ok
test req_r11_observable_optimizer ... ok
test req_r13_sql_differential_against_sqlite3 ... ok
test req_r07_schema_and_constraints ... ok
test req_r16_release_migration_backup_and_format ... ok
test req_r06_conflict_and_resource_lifecycle ... ok
test req_r05_concurrent_sessions_and_isolation ... ok
test req_r12_embedded_api_and_order_sample ... ok
test req_r03_incremental_wal_checkpoint_and_reclaim ... ok
test req_r02_persistent_btree_and_secondary_indexes ... ok
test req_r15_release_performance_and_resource_baseline ... ok
test req_r01_bounded_page_storage_and_buffer_pool has been running for over 60 seconds
test req_r04_crash_and_corruption_recovery has been running for over 60 seconds
test req_r14_state_machine_and_concurrency_history has been running for over 60 seconds
test req_r01_bounded_page_storage_and_buffer_pool ... ok
test req_r04_crash_and_corruption_recovery ... ok
test req_r14_state_machine_and_concurrency_history ... ok

test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 145.48s
```

> 三条 `has been running for over 60 seconds` 是 libtest 的**进度提示行**，不是失败、不是 ignored、
> 不是过滤；对应的 `req_r01 / req_r04 / req_r14` 随后各自出现 `... ok`。该 target 汇总为
> `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`。

### 7. R01–R16 逐项实测证据（本轮窗口 B 生成、当前磁盘上的 20 份证据）

`target/product-acceptance-evidence/` 本轮共 **20** 份 `.log`，每份首三行为
`requirement:` / `command:` / `exit:`，本轮 `grep -h "^exit:" *.log | sort | uniq -c` →
**`20 exit: exit status: 0`**（0 份非 0）。20 份 mtime 落在 **04:17:00 → 04:21:03**，
即全部由第 4 节第 1b 行（统一入口窗口 B）写出。
说明：窗口 A 与第 3 条命令（`--all-targets`，其内含同一 `product_acceptance` target，145.48 s）
并发时曾写过同名证据；本轮为让磁盘证据与某一窗口严格对应，在两条命令结束后**独立重跑**了统一入口（窗口 B），
下表数值即取自这批可对应证据，逐项与窗口 B 顶层 ok 行互相印证。

| R | 本轮证据 command（逐字） | 本轮实测关键行（逐字） | 退出码 |
|---|---|---|---|
| R01 | `cargo test --release --test v1_resource_acceptance --features failpoints -- --test-threads=1 --nocapture r01_` | `EVIDENCE R01 rows=180000 user_payload=270000000 data.gdb=741937152 wal=53872500 pool=8MiB batches=900 keyset_pages=91 peak_rss_kib=45684 limit=131072 KiB samples=2936 child_self_reported_kib=44288 reopen_peak_rss_kib=65992`；`test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 49.02s`（filter 为 `r01_`，被匹配的 `r01_resource_child` 计入 `2 passed`） | 0 |
| R02 | `… --nocapture r02_`（resource）+ `… v1_storage_acceptance … r02_` | `EVIDENCE R02 point_lookups=1000 pages_read_min=3 max=4 avg=3.05 full_scan_pages=5074 ratio=0.079%`；storage 侧 `EVIDENCE R02 1000 pk point lookups: pages_read min=4 max=6 avg=4.50, full scan pages_read=48628, ratio=0.012%`、`secondary equality: 2000 rows, pages_read=8253 …`、`pk range 200 rows: pages_read=102`、`deleted 2000 rows: freelist_count 0 -> 298`、`reinserted 2000 rows … freelist 298 -> 0`、`overflow chains verified=605`；`2 passed / 0 failed / 9 filtered out`（storage）、`1 passed / 5 filtered out`（resource） | 0 |
| R03 | `… --nocapture r03_`（resource + storage 两份） | `EVIDENCE R03 one_row_update_baseline=100MiB wal_before=1083140 wal_after=1087280 delta=4140 limit=1048576 elapsed=2.826244ms`；`EVIDENCE R03 checkpoint: wal bytes 292276660 -> 1116100 … checkpoint records=1, checkpoint_lsn=Some(409)`、`auto-checkpoint samples [...] peak 3382780`、`DDL commit increments: 12340 / 12340 bytes with 67 tables` | 0 |
| R04 | `cargo test --release --test v1_recovery --features failpoints -- --test-threads=1 --nocapture r04_` | 6 个边界各 `EVIDENCE R04 boundary <name>: 20/20 seeds completed`（`v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete`），`(boundary, seed)` 去重计数 **120**；`test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 46.27s` | 0 |
| R05 | `cargo test --release --test v1_concurrency_acceptance --features failpoints -- --test-threads=1 --nocapture r05_` | `EVIDENCE R05 lost update: writers=156 committed=123 rolled_back=33 read_txns=164 timeouts=0 distinct_sessions=8 final=123`、`history log events=1288 (sequence numbers unique)`；`EVIDENCE R05 history: writers=160 committed=116 rolled_back=44 … events=1280`；`EVIDENCE R05 write skew: deductions=1, final total=50, readers checked 72 snapshots`；`EVIDENCE R05 reader/writer: 8 readers x 3 consistent queries, writer waited 308.719852ms then committed`；`5 passed / 0 failed / 0 ignored / 11 filtered out` | 0 |
| R06 | `… --nocapture r06_` | `EVIDENCE R06 stress: ops=1008 commits=405 rollbacks=78 timeouts=354 max_wait=25.369947ms err_cases=86`；`error recovery: 15 error classes exercised, 14 post-error transactions committed`；`bounded wait: writers=7 timeouts=7 max_wait_ms=200 retries_serial=true`；`cursor lifecycle: cursor held the latch 400.06911ms, freed in 1.51µs`；`resource limit: 1 MiB pool, 64 ResourceLimit errors, all sessions recovered`；`8 passed / 0 failed / 0 ignored / 8 filtered out` | 0 |
| R07–R11 | `cargo test --release --test v1_sql_acceptance … --nocapture rNN_`（5 份） | `test r07_schema_constraints_and_atomic_rollback ... ok`、`test r08_join_semantics_and_three_table_expected_rows ... ok`（三表 JOIN 未降级）、`test r09_grouping_aggregates_distinct_ordering_and_limits ... ok`、`test r10_subqueries_expressions_parameters_and_errors ... ok`、`test r11_explain_access_paths_stats_and_pushdown ... ok`，各 `1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out` | 0 |
| R12 | `… v1_sql_acceptance … r12_` + `… v1_public_api …`（4 次 spawn）+ `cargo run --release --example orders_inventory` | `test r12_public_api_prepare_streaming_errors_and_restart ... ok`（`1 passed / 6 filtered out`）；`v1_public_api` 证据**只有 1 份**，记录的 command filter 为最后一次 `data_and_indexes_survive_reopen_and_checkpoint`（`1 passed; 0 failed; 0 ignored; 0 measured; 32 filtered out`）——同名 slug 互相覆盖，见第 9 节第 5 条；样例 release 变体 `exit: exit status: 0` + 末行 `orders_inventory example OK`；本轮 dev 变体同样 exit 0（第 3 节） | 0 |
| R13 | `… v1_sql_acceptance … r13_` | `test r13_fixed_seed_differential_against_python_sqlite3 ... ok`、`test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 0.19s`；该子用例内 `cases.len() >= 1000`（`tests/v1_sql_acceptance.rs:1274`）与 `DIALECT_MANIFEST.len() == 10`（`:1271`）实际执行；差分基准由 `Command::new("python3")`（`:1296`）驱动；本轮实测本机 `python 3.12.3 sqlite3 lib 3.45.1`；该子日志不打印用例计数，本文不虚构数值 | 0 |
| R14 | `cargo test --release --test v1_concurrency_acceptance … --nocapture r14_` | `EVIDENCE R14 state machine: seed=0x140e000e steps=10000 writes=5539 reads=14042 rollbacks=948 restarts=270 commits=4132 constraint_errors=232 param_stmts=730 snapshots=100 final_hash=0x3a4bb39587f6510b data_bytes=12288 wal_segments=1 wal_bytes=11096680 trace=0x40545bcda9b1c7c8`；3 条固定种子历史 events `654 / 574 / 468`（序号唯一），seed `0x140e1001 / 0x9e3779b993588c16 / 0x3c6ef37312a3082b`；`EVIDENCE R14 timing: run A 29.180721543s, run B 33.69455858s, run C (no restarts) 32.770690355s`；`2 passed / 0 failed / 0 ignored / 14 filtered out`，`finished in 104.03s` | 0 |
| R15 | `cargo test --release --test v1_resource_acceptance … --nocapture r15_` | `round=1 rows=100000 … batch_p50_us=15590 batch_p95_us=19588 rows_per_sec=30805.7 read_p50_us=12 read_p95_us=14 range_p50_us=851 range_p95_us=876 join_p50_us=497216 join_p95_us=502714 conc_p50_us=356 conc_p95_us=25166 conc_ops_per_sec=825.1 db_bytes=27545600 wal_bytes=15275740 full_scan_pages=6668 max_lookup_pages=4`；`round=2 … rows_per_sec=31566.1 … conc_ops_per_sec=866.4`；`round=3 … rows_per_sec=34294.6 … conc_ops_per_sec=1167.0`；`machine=… git_sha=f247842c2bdde75f8b2e7af57d2300d616b9f967 rustc=rustc 1.100.1 (20ddd0171 2026-11-25) cargo=cargo 1.100.1 (3acc79c0c 2026-11-05) peak_rss_kib=33472 limit_kib=131072 samples=3056 rounds=3`；硬门槛本轮实测：`peak_rss_kib=33472 < 131072`、`max_lookup_pages*20=80 < full_scan_pages=6668`、R03 单行更新 WAL delta=4140 < 1048576 | 0 |
| R16 | `cargo build --release`（空源码树独立构建，证据 `R16-empty-build-cargo_build_--release.log`） | `exit: exit status: 0`、`` Finished `release` profile [optimized] target(s) in 5.34s ``，构建目录 `/tmp/geekdb-product-acceptance-empty-build-971381-…`；另 5 组检查（`assert_clean_source_tree`、legacy/migration、backup/restore、format 与 WAL 版本拒绝、CLI 往返，本轮核对函数行号 `tests/product_acceptance.rs:579/606/661/751/806/862`）在 `req_r16` 顶层用例内实际执行；这些内部检查无各自 libtest 汇总，本文不虚构子测试计数 | 0 |

### 8. warning 如实登记

第 4 节第 3 条命令（`--all-targets`）编译阶段有 **16 条** `tests/` 内既有 warning，cargo 自述原文：
``warning: `geekdb` (test "v1_recovery") generated 1 warning``、
``warning: `geekdb` (test "v1_storage_acceptance") generated 15 warnings (run `cargo fix --test "v1_storage_acceptance" -p geekdb` to apply 4 suggestions)``
（unused import / dead code / unused_mut / non_upper_case_globals），**0 error**，不影响退出码。
本轮按交接约束**不修改 `tests/`**，故原样保留并如实登记，与「通过」判定不冲突。
`cargo build --release`（第 4 节第 2 行）为 **0 warning、0 error**。

### 9. 本轮结论与未覆盖风险

1. **本轮指定子任务完成**：`cargo run --example orders_inventory` 以字面命令在本工作区、本 HEAD
   冷构建下直接运行，**exit 0**，53 行输出原样登记（第 3.3 节），末行 `orders_inventory example OK`，
   六段流程与 spec/v1/api.md §4 的 5 项子要求逐项对应（第 3.4 节），临时数据库目录运行后自清理。
2. **四条定向验证字面命令本轮全部真实通过（exit 0）**，且 req_r01–req_r16 十六个编号的
   `test req_rNN_... ... ok` 在本工作区日志中**逐字出现三个独立来源**：统一入口窗口 A（第 5.1 节）、
   统一入口窗口 B（第 5.2 节）、`--all-targets` 的 `product_acceptance` target（第 6 节）；
   三处顶层汇总均为 `16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，
   无缺失、无 `ignored`、无 `filtered out`。修复要求点名的 req_r01…req_r16 缺失记录已消除。
3. **本轮仍不宣称产品完成**：以下缺口逐条复核仍在，产品完成与发布标记归编排器，集成归控制器。
4. **R12 冻结命名入口缺口本轮再确证**（第 4 节第 6 行）：`cargo test --test v1_api` → **exit 101**
   `error: no test target named \`v1_api\` in default-run packages`；`spec/v1/acceptance-map.md:4`
   「**当前状态:全部未验证**」原文仍在；`Cargo.toml:3:version = "0.1.0"`；`ls: cannot access 'src/bin'`；
   `v1_isolation / v1_join / v1_aggregate / v1_explain / v1_session / v1_diff_sql / v1_release / v1_api / v1_cli / v1_state_machine / v1_isolation_history`
   **11 个冻结命名 target 全部 MISSING**（等价覆盖已在本节第 7 节逐项登记）。
5. **R12 证据文件名 slug 截断碰撞本轮再确证**：冻结 `tests/product_acceptance.rs:388-411` 为 R12
   **spawn 4 次** `v1_public_api` 定向子运行（filter 依次为 `error_classification_matrix_via_public_api`、
   `prepared_statement_round_trip`、`streaming_query_is_lazy_and_reports_final_stats`、
   `data_and_indexes_survive_reopen_and_checkpoint`），但磁盘上 `v1_public_api` 命名的证据只有 **1 份**
   （第 7 节 R12 行），记录的是最后一次 filter（`1 passed / 32 filtered out`）——同名 slug 互相覆盖。
   本轮按交接约束未修改 `tests/`，原样移交。
6. **R15 吞吐无下限断言（验证强度缺口）**：`tests/common/mod.rs:1442`、`:1444` 对 `rows_per_sec` /
   `conc_ops_per_sec` 只断言 `> 0`，真正硬门槛是 `peak_rss_kib < 131072`（`:1503`）与
   `max_lookup_pages * 20 < full_scan_pages`（`:1448`）；本轮吞吐 30805.7/31566.1/34294.6
   **低于**上一轮登记的 31949.3/31952.9/31295.0 中前两个值、高于第三个，本轮**不推断成因**
   （同一台机器、同一 HEAD、不同并发负载窗口），并再次确证吞吐回退不会被验收器判失败。
7. **本轮未覆盖（不以已跑命令冒充）**：原文第 6 节冻结字面命令矩阵（含 R15 `--ignored` 显式入口）、
   原文第 7 节 CLI 样例矩阵、`tests/v1_perf.rs` 的 4 个 `#[ignore]` perf 用例、doctest，本轮均**只保留历史记录**，
   未产生新的实测数字；R04 仍是进程中断而非真实掉电；R16 冷备份窗口边界未变；
   R13 依赖本机 `python3` + `sqlite3` 模块（本轮实测 `python 3.12.3 sqlite3 lib 3.45.1`），
   若评审机器缺该依赖则 R13 子用例会 panic（`tests/v1_sql_acceptance.rs:1302` 的 `python3 is required for R13`），属可复现性风险。

### 10. 复现本轮结论

```sh
cd /root/multi-agent-db/workspaces/a130eb94d35d
git rev-parse HEAD   # f247842c2bdde75f8b2e7af57d2300d616b9f967

# 本轮指定子任务（恢复子任务 3）
cargo run --example orders_inventory

# 另外三条定向验证字面命令（本轮同工作区实测，exit 0）
cargo build --release
cargo test --release --test product_acceptance --features failpoints -- --test-threads=1
cargo test --all-targets --features failpoints

# 本轮补充：冻结验收器 spawn 的 release 变体；R12 冻结命名缺口再确认（exit 101）
cargo run --release --example orders_inventory
cargo test --test v1_api
```

本轮证据：`target/r3b-logs/*.log`（7 份命令日志 + 起止时刻 `*_start.txt` / `*_end.txt` + 退出码 `*_exit.txt`）
与 `target/product-acceptance-evidence/`（20 份 `.log`，mtime 04:17:00 → 04:21:03，
全部 `exit: exit status: 0`）。`target/` 命中 `.gitignore:1`，未纳入 Git；评审可按上述命令在本工作区重新生成。
