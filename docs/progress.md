# GeekDB 进度记录

> 本文分两部分。**第一部分**记录当前 v1 产品轮（`DEVELOPMENT_PLAN.md` 的 A/B/C/D 任务、
> `spec/PRODUCT_REQUIREMENTS_V1.md` 的 R01–R16）到 M1 阶段的真实状态；**第二部分**原样保留
> v0.1 教学原型的进度与验证记录，作为历史回归基线。v0.1 的“数据全驻内存、无 JOIN/索引/并发”
> 等范围限制自 v1 轮起不再约束产品，但其代码、测试与验收记录继续运行、继续有效。

---

## 第一部分：v1 产品轮进度（M1 存储基础，基线 `53760ed`）

### 1.1 结论口径（先读这段）

- 本次更新由 v1 轮的文档任务编写：**只改文档**（本文件 + 新建 `docs/v1-storage.md` +
  在 `docs/v1-storage-core-qa.md` 顶部补一段时效说明），未动 `src/`、`tests/`、`spec/`，
  未操作 main、未推送。
- **完整产品尚未验收。** R01–R16 在 `spec/v1/acceptance-map.md` 与
  `spec/v1/independent-acceptance.md` 里的状态仍是**全部“未验证”**；M2/M3/M4 尚未开始，
  不存在任何“通过”的独立验收入口。任何对外发布/完成表述都不成立。
- **M1 也尚未验收**：M1 门禁要求 `v1_pager / v1_buffer_pool / v1_keycode / v1_btree /
  v1_wal / v1_checkpoint / v1_recovery(failpoints) / v1_storage_acceptance` 全部通过，
  而基线上 `tests/v1_recovery.rs`、`tests/v1_storage_acceptance.rs`、`src/bin/v1_load.rs`
  **不存在**，R01（256 MiB 载荷 / 8 MiB 池 / RSS ≤ 128 MiB）、R02（10 万行页读取比例）、
  R03（100 MiB 基线 WAL < 1 MiB）、R04（每边界 ≥ 20 固定种子）的阈值一律未实测。
- 已达成的是：A1–A6 的**实现**已合入，A7 的**组件组合级 QA**已合入，且 QA 记录的阻断缺陷
  F-1 已由 `123fb06` 修复（第 1.4 节实跑转绿）。这不等于存储验收通过。
- v1 目前**不可供应用使用**：门面 `geekdb::v1::Database::*` 仍是 `todo!("C1")`
  （`src/v1/mod.rs:81/85/89/93`，调用即 panic），`session`/`lock`/`catalog_v1`/`planner`/
  `executor` 同样是骨架。当前唯一被验证过的用法是组件级装配（`tests/v1_storage_core.rs`），
  细节与约束见 [`v1-storage.md`](v1-storage.md)。可实际使用的仍然只有 v0.1 CLI。

### 1.2 任务状态（v1 轮，只列已合入 main 的部分）

| 任务 | 交付 | 状态 | 合入提交 | 定向验证与本轮实测 |
|---|---|---|---|---|
| A1 | pager、页校验、ProcessLock、Meta 助手 | **部分完成** | `c7c3453` | `cargo test --test v1_pager` → 8 passed；**派单里的负载驱动 `src/bin/v1_load.rs` 未交付** |
| A2 | buffer_pool（定容、pin、clock 淘汰、no-steal） | 已合入 | `04c9a38` | `cargo test --test v1_buffer_pool` → 9 passed；`--test v1_buffer` → 9 passed（同一套用例的两个目标名，`tests/v1_buffer_pool.rs` 用 `include!` 复用，勿重复计数） |
| A3 | keycode 保序编码 | 已合入 | `c147166` | `cargo test --test v1_keycode` → 9 passed |
| A4 | btree + undo（分裂/删除/重用/范围/换根/两级前像） | 已合入 | `749baa8`、`114d82b`、`2824409`、`f3bb8fa`、`c7eee65`、`31dad79` | `cargo test --test v1_btree` → 13 passed |
| A5 | wal_v1（记录编码、分段、追加同步、扫描原语、段回收） | 已合入 | `9c37dc3`、`a51ffc9`、`85a38c5`、`d42aa0c`、`f03c31b` | `cargo test --test v1_wal` → 69 passed（带 `--features failpoints` → 72 passed） |
| A6 | checkpoint 四阶段 + recover 编排 + 注入边界 | 已合入 | `a159f1f`、`c19164a`、`a955732` | `cargo test --test v1_checkpoint --features failpoints` → 14 passed（不带 → 9 passed）；**派单里的 `--test v1_recovery` 目标不存在** |
| A7 | M1 独立存储验收（R01/R02/R03 存储级） | **未交付**（组件组合级 QA 已交付） | QA `10031d4`、返修 `123fb06` | `cargo test --test v1_storage_core --features failpoints` → 22 passed / 0 failed（不带 → 20 passed）；记录见 [`v1-storage-core-qa.md`](v1-storage-core-qa.md)；`cargo test --release --test v1_storage_acceptance` 已执行，**exit 101（目标不存在）** |
| B2 | parser v1（全语法、参数占位） | 已合入 | `d766edb` | `cargo test --test v1_parser` → 55 passed |
| B3 | binder（名字/类型/分组/子查询校验） | 已合入 | `b8f049d` | `cargo test --test v1_binder` → 46 passed |
| B1 / B4 / B5 | catalog+约束 / lock+session / planner+executor | **未开始**（骨架） | — | `src/v1/catalog_v1.rs` 6、`src/v1/session.rs` 15、`src/v1/lock.rs` 5、`src/v1/planner.rs` 2、`src/v1/executor.rs` 4、`src/v1/mod.rs` 4 处 `todo!()`（合计 36） |
| C1–C4 / D1–D3 | 门面接线、CLI v1、样例、性能/发布/产品验收 | **未开始** | — | `examples/` 不存在；`v1_api/v1_cli/v1_release/v1_perf/v1_diff_sql/v1_state_machine/v1_isolation_history` 等目标均不存在 |

### 1.3 v1 模块入口速查

| 模块 | 文件 | 状态 | 关键入口 |
|---|---|---|---|
| pager | `src/v1/pager.rs` | 已实现 | `PAGE_SIZE/META_MAGIC/FORMAT_VERSION`、`page_checksum`、`Meta`、`detect_format`、`Pager::{open_or_create_dir,read_page,write_page,allocate_free_page,free_page,read_meta,write_meta,sync,durable_pages,set_durable_pages}`、`ProcessLock::acquire` |
| buffer_pool | `src/v1/buffer_pool.rs` | 已实现 | `BufferPool::{new,fetch,fetch_new,read,write,mark_dirty,release_owner,unpin,restore,drop_frame,dirty_of,flush_committed,stats,pager}`、`SharedPool` |
| keycode | `src/v1/keycode.rs` | 已实现 | `encode_key`、`decode_key`、`MAX_KEY_LEN` |
| undo | `src/v1/undo.rs` | 已实现 | `UndoLog::{begin_statement,capture,allocate,rollback_statement,rollback_txn,commit_clear}` |
| btree | `src/v1/btree.rs` | 已实现 | `create_root`、`search`、`insert`、`delete`、`free_tree`、`range`、`Cursor::next` |
| wal_v1 | `src/v1/wal_v1.rs` | 已实现 | `WalV1::{open,next_lsn,append_commit,append_checkpoint,scan,delete_segments_below,total_bytes}`、`encode_record/decode_record` |
| checkpoint | `src/v1/checkpoint.rs` | 已实现 | `recover(data_dir, config) -> Recovered{pool,next_txn_id,next_lsn}`、`run_checkpoint(pool, wal)` |
| parser / binder | `src/v1/parser.rs`、`src/v1/binder.rs` | 已实现（未接线到执行） | v1 语法 + `?` 参数；`BoundStatement`/`OutputColumn` |
| lock / session / catalog_v1 / planner / executor / facade | `src/v1/*.rs` | **骨架 `todo!()`** | 见 `docs/v1-storage.md` 第 1.3 节 |

### 1.4 本轮实际执行的验证记录（基线 `53760ed`，Linux x86_64，rustc/cargo 1.100.1，增量 debug 构建）

```sh
cargo test --test v1_pager                                   # 8 passed    exit 0
cargo test --test v1_buffer_pool                             # 9 passed    exit 0
cargo test --test v1_buffer                                  # 9 passed    exit 0（同一套用例）
cargo test --test v1_keycode                                 # 9 passed    exit 0
cargo test --test v1_btree                                   # 13 passed   exit 0
cargo test --test v1_wal                                     # 69 passed   exit 0
cargo test --test v1_wal --features failpoints               # 72 passed   exit 0
cargo test --test v1_checkpoint                              # 9 passed    exit 0
cargo test --test v1_checkpoint --features failpoints        # 14 passed   exit 0
cargo test --test v1_storage_core --features failpoints      # 22 passed / 0 failed  exit 0
cargo test --test v1_storage_core                            # 20 passed   exit 0
cargo test --test v1_parser                                  # 55 passed   exit 0
cargo test --test v1_binder                                  # 46 passed   exit 0
cargo test                                                   # 427 passed / 0 failed  exit 0
cargo test --features failpoints                             # 448 passed / 0 failed  exit 0
cargo check --all-targets                                    # clean，0 告警  exit 0
cargo check --all-targets --features failpoints              # clean，0 告警  exit 0
cargo test --test v1_recovery                                # exit 101：no test target named v1_recovery
cargo test --release --test v1_storage_acceptance             # exit 101：no test target named v1_storage_acceptance
```

- `427 = 247（v1 目标）+ 180（v0.1 历史回归）`；`448 = 257 + 191`。
  **v0.1 的 180 / 191 与第二部分记录的基线数字完全一致，无退化**（第二部分第 4.4 节）。
- 本轮文档任务**没有新增或修改任何测试、没有修改 `src/`**；只复跑既有命令并把结果对应到
  当前基线。中断类用例（`v1_checkpoint`、`v1_storage_core` 的子进程 abort 组）必须带
  `--features failpoints` 才编译，因此恢复类结论一律以带该 feature 的命令为准。
- **未执行**（因此对应项仍为“未验证”）：R01/R02/R03 的 release 资源阈值实测、R04 的
  每边界 ≥ 20 种子完整矩阵、R05–R16 的任何入口。上面两条命令已实际执行，均以退出码
  **101** 失败（目标不存在），不是本轮跳过。`cargo build --release` 本轮未跑，
  不在本文当作证据。

### 1.5 F-1 缺陷的落地状态

`docs/v1-storage-core-qa.md`（基线 `10031d4`）记录 2 个故意保留的 RED 用例，同一根因 F-1：
重启后 `WalV1::open` 的 `next_lsn` 从 1 起算 → 追加记录 lsn 倒退 → 下一次 `recover` 报
`WalCorrupted`，且重启后的显式 `run_checkpoint` 静默 no-op。

- 修复已合入：`123fb06`（`next_lsn_from_disk`，`src/v1/wal_v1.rs:315`，在
  `WalV1::open` 的 `src/v1/wal_v1.rs:441` 调用；只读扫描，不改动文件）。
- 本基线复跑：两个原 RED 用例 `wal_writer_lsn_continues_after_restart`、
  `checkpoint_after_restart_anchors_the_last_committed_lsn` 均通过，
  `cargo test --test v1_storage_core --features failpoints` → 22 passed / 0 failed。
- 该修复**只消除组件级证据**：R03/R04 的验收阈值仍未实测，QA 记录的原始数字按其自身基线
  保留（历史记录未被改写）。

### 1.6 v1 轮剩余缺口（按依赖顺序）

1. **M1 收口（当前最紧迫）**：A1 的 `src/bin/v1_load.rs`、A6 的 `tests/v1_recovery.rs`、
   A7 的 `tests/v1_storage_acceptance.rs` 三个缺失入口，以及 R01/R02/R03/R04 的 release
   阈值实测。在它们给出“命令 + 退出码 + 实测值”之前，M1 只能记“未验收”。
2. B1 `catalog_v1`（表/索引/约束/DDL）→ R07 与 R02 的二级索引部分；B4 `lock`+`session`
   → R05/R06 并把提交协议从“测试侧驱动”换成产品自身实现后复验；B5 `planner`+`executor`
   → R08–R11；C1 门面 → R12；C2/C3 CLI/migrate/样例；B6/B7 差分与状态机；D1–D3 性能、
   发布与 M4 产品验收。
3. 文档侧待补：v1 迁移政策、隔离级别声明、崩溃边界、格式版本、备份恢复流程属 R16，
   必须等 C1/C2 落地后有实测才能写（现在写就是无证据声明）。
4. 长期声明：**进程中断（`abort()`）不等同于真实掉电验证**；`docs/v1-storage.md` 与本文
   都必须保留该限制。

### 1.7 R01 入口偏差登记（任务分支 `task/23acf11a7a3e`，HEAD `1e6c58f`）

本节只补充当前任务分支与冻结验收地图的**入口差异**，不改写上面按 main `53760ed` 记录的
历史事实：

- 第 1.6 节第 1 项的三个缺失入口中，`tests/v1_recovery.rs` 与 `tests/v1_storage_acceptance.rs`
  已在当前任务分支交付；**`src/bin/v1_load.rs` 仍不存在**（仓库无 `src/bin/` 目录，
  `Cargo.toml` 无 `[[bin]]`），而 `spec/v1/acceptance-map.md:9`、`:14` 与
  `spec/v1/independent-acceptance.md:133` 把它列为 R01 负载驱动子进程。
- 实际入口：测试二进制自重执行。父进程 `spawn_child`（`tests/v1_storage_acceptance.rs:990`，
  `current_exe()` 在 `:991`）以 `--exact acc_bulk_child` 启动子进程入口（`:1397`，主体
  `acc_bulk_child_body` 在 `:1271`），驱动在 `:1168`。
- 测量协议语义未变：父进程预生成 270,000,000 字节载荷与期望校验和，子进程只做数据库
  操作且逐行读 SQL；只计子进程 `/proc/<pid>/status:VmHWM`。子进程额外包含 libtest 开销
  （no-op 模式实测峰值 2804/2832/2840 KiB），因此 RSS 口径**更严格而非放宽**。
- 本分支实测（命令、退出码与 `EVIDENCE` 原文见 `docs/v1-storage.md` 第 11.4 节）：

  ```sh
  cargo test --release --test v1_storage_acceptance -- --exact r01_larger_than_memory_bounded_buffer_pool --nocapture
  # 1 passed / 0 failed / 0 ignored，exit 0，finished in 48.82s
  ```

  子进程峰值 RSS 45620 KiB（上限 131072 KiB，2910 个样本）；恢复子任务 4 的最终验收重跑
  （两条规定命令各 2 次：10 passed / 3 passed，均 exit 0、0 ignored；R01 `VmHWM` 峰值
  45056 / 45816 / 45796 KiB，样本 2873 / 2896 / 2897）见
  [`final-validation.md`](final-validation.md) 第 10 节。
  **R01 在冻结表里的状态仍为「未验证」**，本文不自行改为通过；是否认可该替代入口或
  要求补交 `src/bin/v1_load.rs`，由集成控制器 / 编排器决定。
- 逐条对照与行号证据见 [`v1-storage.md`](v1-storage.md) 第 11 节。
- **返修轮重跑（任务分支 `task/7066222ec095`，交接 `e347b53e61a2`，起点 `8a113f8`）**：两条
  规定命令重新实跑并通过——`cargo test --release --test v1_storage_acceptance` 3 次均
  **exit 0、10 passed / 0 failed / 0 ignored**（341.78 / 342.47 / 340.90 s），
  `cargo test --test v1_recovery --features failpoints` 2 次均 **exit 0、3 passed / 0 failed /
  0 ignored**（38.72 / 38.45 s）；R01 `VmHWM` 峰值 45772 / 44476 / 45788 KiB（均 < 131072 KiB，
  样本 3050 / 2935 / 2937），全部只取测试自身打印的 `EVIDENCE R01` 行。
  派单返修项 `cargo test --test v1_storage_acceptance --features failpoints` 的 900 s 超时
  **已定位为超时上限过小，而非挂死或用例被跳过**：该命令（debug profile，且不是冻结入口）
  实测 **exit 0、11 passed / 0 failed / 0 ignored、2641.30 s ≈ 44 分钟**，仅 r01 / r02 两个用例
  超过 60 s 看门狗。控制器复验请按规定用 `--release`（≈350 s），若确需跑不带 `--release` 的
  `--features failpoints` 组合，超时上限须 ≥ 2700 s。未改任何代码、测试、阈值或种子；
  记录见 [`final-validation.md`](final-validation.md) 第 11 节。

---

## 第二部分：v0.1 历史进度记录（原样保留）

> 以下正文自 v0.1 的 DOC/RELEASE 文档任务交付后未作改动。“文档基线 `c7b1b1a`”“尚未合入 main”
> 等表述是当时的记录：`c7b1b1a` 现已被集成控制器并入 main（当前 main `53760ed`），
> v0.1 的 180 / 191 例回归在第 1.4 节的本基线复跑中仍然全部通过。

- 文档基线：交付分支 `c7b1b1a`（**尚未合入 main**，其基线 main `59c089f` 已并入
  `652ba63` 及 QA-RECOVERY `01b30bc`、前两轮 DOC `fa34a87` / `99388e8` / `1cbcb76`；
  `c7b1b1a` 在该基线上做 RELEASE 验证修复）；本文与 `README.md`、`docs/quickstart.md`、
  `docs/release-v0.1.md`、`docs/final-validation.md` 描述的树与此一致
  （`c7b1b1a` 只改注释与 `cfg` 门控，行为仍等同 `fe1d40f`）。
- 本次更新由 RELEASE 最终规定验证任务编写：逐条执行了规定命令与 `docs/quickstart.md` 的全部
  示例，并把发现的四处遗留一并修复（`src/lib.rs` 注释与 crate 级 allow、`src/wal.rs` 注释、
  `tests/acceptance_recovery.rs` 的 dead-code 告警、新增 `tests/public_api.rs`）。未动 main、
  未推送、未改 spec。
- 与上一版的区别：文档不再把 QA-RECOVERY 当作缺口（已合入），而是把基线、命令与实测
  数字重新对到当前树；本轮另补上三块以前只有一句“无 checkpoint”的限制详节：**内存
  限制**、**日志增长限制**、**提交结果未知语义**（均附本轮实测数字，见第 5 节）。
  同时删除了已过期的模块状态描述（不再把已合入的实现写“待完成/未开始”，
  REVIEW 改口径为“部分完成”）。
- 结论口径：GeekDB 已可从 CLI 建表、增删改查、显式事务/自动提交、重启恢复已提交状态；
  SQL / 事务语义与故障恢复（进程中断、截尾续写、日志损坏、故障态拒绝写入）已分别由
  QA-SQL 与 QA-RECOVERY 独立验收；**RELEASE 的最终规定验证已执行并通过**
  （[`final-validation.md`](final-validation.md)）。仍未闭合的只有 REVIEW（ENGINE / WAL
  核心整体审查）。进程中断验证仍不等同于真实断电验证。
- **不宣传未实现能力**：JOIN、聚合、子查询、MVCC、网络服务、复制、分页存储均不在 v0.1，
  四份文档只将其列为“不支持/未验收”。

## 1. 计划任务状态

| 编号 | 交付 | 状态 | 提交 / 证据 |
|---|---|---|---|
| ARCH | 语义契约、公共类型、模块骨架 | 已合入 | `0164828` + 返修 `cb3dfdd`（恢复判定顺序、脚本解析语义、故障回滚） |
| SQL | tokenizer、parser、脚本解析 | 已合入 | `ea83b99` + 返修 `8aa8288`（评审后新增 11 例回归） |
| STORE | Catalog / 内存表 / 约束检查 | 已合入 | `3d0ff64` |
| WAL | 帧编码、追加同步、恢复 | 已合入，**已被 engine 调用** | `10630ca`；`ece73b0` 追加 `failpoints` 模块（注入开关由 feature 门控，见第 2 节） |
| ENGINE | 表达式求值、语句执行、事务与提交、恢复接线、故障态 | 已合入 | `dd93b44`（表达式 + 内存变更）、`ece73b0`（事务/恢复/WAL failpoint）；用例在 `src/engine.rs` 的 `#[cfg(test)] mod engine_sql / engine_txn` |
| CLI | 参数、SQL 输入、结果输出 | 已合入 | `7817c12` + 返修 `0adfc4a`（测试隔离到系统 temp，补仓库清洁断言） |
| QA-SQL | 独立 SQL 与事务验收 | **已合入** | `4854667`（`tests/acceptance_sql.rs` 11 例，首次运行即全部通过）+ 验收记录 `docs/acceptance.md`；本轮复跑 `cargo test --test acceptance_sql` → 11 passed |
| QA-RECOVERY | 重启/截断/校验失败/中断点验收 | **已合入** | `01b30bc`（`tests/acceptance_recovery.rs`：带 feature 11 例、不带 feature 6 例）+ 验收记录 `docs/recovery-acceptance.md`；本轮复跑两条命令均通过（第 4.2 节） |
| REVIEW | 核心实现审查与修复 | 部分完成 | SQL（`8aa8288`）、CLI（`0adfc4a`）、DOC（两轮返修 + 本轮）已合入；**ENGINE / WAL 核心整体审查仍未完成**，待办见第 5 节 |
| DOC | 用户手册、可执行例子、限制、验收记录、版本说明 | **已交付（本任务）** | 本文件 + `README.md` + `docs/quickstart.md` + `docs/release-v0.1.md`（新增） |
| RELEASE | 最终规定验证、版本说明 | **已执行**（本任务） | `docs/final-validation.md`：两条规定命令通过（191 passed / 0 failed，release 构建无告警），quickstart 14 组块级 diff 全 PASS；修复提交 `c7b1b1a` |

## 2. 模块入口

| 模块 | 文件 | 公开入口 | 状态 |
|---|---|---|---|
| value | `src/value.rs` | `DataType`、`Value`、`Value::{is_null, data_type}` | 已实现 |
| catalog | `src/catalog.rs` | `Row`、`Column`、`Schema::{column_index, pk_index}`、`Table`、`Catalog::{new, get, get_mut}` | 已实现 |
| ast | `src/ast.rs` | `ColumnDef`、`Projection`、`Assignment`、`Statement`、`Expr`、`BinaryOp`、`UnaryOp` | 已实现 |
| error | `src/error.rs` | `DbError`（15 变体）、`Result`、`Display`、`std::error::Error`、`From<io::Error>` | 已实现 |
| parser | `src/parser.rs` | `Token`、`tokenize`、`parse`、`parse_script` | 已实现 |
| storage | `src/storage.rs` | `schema_from_defs`、`Schema::validate`、`Table::{new, validate_row, insert, update_row, delete_rows, find_by_pk}`、`Catalog::create_table` | 已实现 |
| wal | `src/wal.rs` | 常量 `WAL_VERSION/FRAME_MAGIC/FRAME_HEADER_LEN/FRAME_CHECKSUM_LEN/MIN_FRAME_LEN`、`Wal::{open, append_commit, path}`、`CommitSnapshot`、`RecoveryOutcome`、`encode_frame`、`frame_checksum`、`encode_payload`、`decode_payload`、`recover`；`pub(crate) mod failpoints`（`is_active`、`crash`）：**模块本身始终编译**，`cfg(feature = "failpoints")` 只包住私有函数 `active()`（`src/wal.rs` 第 27–51 行）；feature 未启用时 `active()` 恒返回 `None`，因此不读 `GEEKDB_FAILPOINT`、不会触发任何故障注入，只有 feature 启用时才会按环境变量命中注入点 | 已实现并被 engine 调用 |
| engine | `src/engine.rs` | `ResultKind`、`QueryResult::{empty, select}`、`Engine::{open, execute, in_transaction, is_faulted}`（`begin`/`commit`/`rollback`/`execute_mutation`/`persist` 为契约 §4.4 的私有方法）、`apply_mutation`、`select`、`eval`、`is_true` | 已实现（`unimplemented!()` 占位已全部移除，`src/` 中已无该宏） |
| facade | `src/lib.rs` | `Database::{open, execute, execute_script, in_transaction, is_faulted}` + 各模块 re-export | 已接线，运行时可用；过期的 `TODO(ARCH)` 注释与 crate 级 allow 已于 `c7b1b1a` 删除 |
| cli | `src/main.rs` | `main`、`USAGE`；选项 `--data-dir` / `--execute` / `--file` / `-h` 与 `--help`（支持 `--flag=VALUE`），默认数据目录 `./geekdb-data`，日志 `<data-dir>/geekdb.wal` | 已实现 |

调用关系保持不变（`spec/interfaces.md` 第 1 节）：`CLI → Database → parser + Engine → storage / wal`；
parser 不依赖 storage/wal/engine，storage 不依赖 parser/wal/engine，wal 只依赖 catalog/value/error。

## 3. 测试与用例清单

用例数为对 `tests/*.rs` 与 `src/` 中 `#[test]` 的静态计数；下表给出测试目标、用例数、
覆盖要点与定向命令，**表中每一条定向命令都在基线 `c7b1b1a` 上实际执行并通过**
（逐条结果见第 4.2 / 4.3 / 4.4 节；`c7b1b1a` 之前的基线结果仍保留在 4.1–4.3）。

| 测试目标 | 用例数 | 覆盖要点 | 定向命令 |
|---|---|---|---|
| `tests/skeleton.rs` | 10 | 公共类型辅助、schema 查找、`QueryResult` 形状、`is_true`、`CommitSnapshot` JSON 往返、CRC-32 标准向量、帧原语、AST 构造、错误 `Display` | `cargo test --test skeleton` |
| `tests/sql_parser.rs` | 72 | 词法（大小写、`<>`/`!=`、`''` 转义、行注释、`i64` 边界、非法字符、未闭合字符串）、五种 DDL/DML + 事务控制、标识符小写化、保留字拒绝、表达式优先级与括号、元数检查、`parse` 单语句、`parse_script` 批式 all-or-nothing | `cargo test --test sql_parser` |
| `tests/storage.rs` | 11 | `schema_from_defs` 推导 nullable、`Schema::validate`、`validate_row`、主键 NULL、`insert`/`find_by_pk`、失败插入无副作用、`update_row` 排除自身、失败更新保数据、`delete_rows` 顺序、越界/重复下标、`create_table` 重名 | `cargo test --test storage` |
| `tests/wal.rs` | 22 | 快照编解码往返、`BTreeMap` 顺序确定性、帧字节布局、`Wal::open`/`path`、`append_commit` 帧序列、干净恢复、缺文件/空文件、尾帧截断后续写再恢复、<22 与 [22,26) 尾部、`frame_len` 损坏不得判为截断、校验和/magic/version/txn 不一致、非严格递增、中间帧损坏、payload JSON 损坏 | `cargo test --test wal` |
| `tests/cli.rs` | 21 | 新进程启动 `target/debug/geekdb`：`--help` 退出 0、三种输入源与 `--flag=VALUE`、多来源按序执行、跨进程持久化、未提交事务不恢复、`ROLLBACK`、输出格式（列名/NULL/TRUE-FALSE/affected/行数）、SQL 错误、脚本首错即停与语法错误整份拒绝、I/O 错误、损坏 WAL 打开失败、默认目录创建与复用、用法错误退出码 2。用例在系统 temp 的一次性目录里运行，结束后断言仓库无 `geekdb-data/` 与 `*.wal` | `cargo test --test cli` |
| `tests/acceptance_sql.rs`（QA-SQL） | 11 | 类型/NULL/NOT NULL/主键约束、三值逻辑真值表与 WHERE 只保留 TRUE、表达式优先级、主键非空且唯一（INSERT/UPDATE）、UPDATE 只改指定列与 affected 计数、多行变更的语句原子性、显式事务在语句/控制错误后仍可用、自动提交/提交/回滚/读己之写、仅已提交状态可重启恢复、标识符大小写不敏感与重复投影、全量删除后表仍持久存在 | `cargo test --test acceptance_sql` |
| `tests/acceptance_recovery.rs`（QA-RECOVERY） | 11（不带 feature 6） | 真实 CLI 子进程 + `--data-dir` 指向系统 temp：干净提交后重启恢复可见状态、事务未提交退出后不恢复（WAL 字节不变）、`wal_mid_write` 残尾恰好截到上一完整帧边界且可续写、尾部 < 22 字节按物理截断处理、`after_wal_sync` 崩溃后已同步事务必须存在、`before_commit_response` 崩溃后事务存在且无成功回执、`wal_sync_error` 使 CLI 退出码 1 且绝不回报 committed、故障态拒绝后续写入（子进程走库 API）、完整帧校验和损坏与中间帧损坏均报 `WAL corrupted` 且不改动文件、`frame_len` 损坏不得误判为截尾 | `cargo test --test acceptance_recovery --features failpoints` |
| lib 单元测试 `engine::engine_sql` | 10 | 比较的类型/NULL/顺序规则、三值真值表全覆盖、列绑定与 `IS [NOT] NULL`、CREATE/INSERT 的 schema 顺序与约束、SELECT 投影/重复列/只保留 TRUE、UPDATE 计数与行序保持、DELETE 顺序、多行更新主键冲突原子性、0 行仍校验列名、未知列与非变更语句拒绝 | `cargo test --lib` |
| `tests/public_api.rs`（RELEASE 验证新增） | 11 | `spec/interfaces.md` 冻结公开接口的逐条回归（§3 公共类型、§4.1 parser、§4.2 storage、§4.3 wal、§4.4 engine/facade、§6 错误类型）：`DataType` 3 变体与 `Value` 4 变体辅助、`Row/Column/Schema/Table/Catalog` 与 `column_index`/`pk_index`/`new`/`get`/`get_mut`/`create_table`、`Token` 15 变体与 `tokenize`/`parse`/`parse_script`、`schema_from_defs`/`Schema::validate`/`Table::{new,validate_row,insert,update_row,delete_rows,find_by_pk}`、`DbError` 15 变体与 `Display`/`std::error::Error`/`From<io::Error>`、5 个 WAL 常量与 `Wal::{open,append_commit,path}` + `encode_frame`/`frame_checksum`/`encode_payload`/`decode_payload`/`recover`（截尾/损坏/不改文件）、`Engine::{open,execute,in_transaction,is_faulted}` + `apply_mutation`/`select`/`eval`/`is_true` + `Database::{open,execute,execute_script,in_transaction,is_faulted}` | `cargo test --test public_api` |
| lib 单元测试 `engine::engine_txn`（默认） | 6 | BEGIN/COMMIT/ROLLBACK 与读己之写、事务内语句错误只回滚该语句且事务保持活动、事务控制错误不改状态、自动提交语句失败原子性、COMMIT 落盘且恢复应用已提交状态、脚本批式解析与首错即停 | `cargo test --lib` |
| lib 单元测试 `engine::engine_txn`（failpoints） | +6 | 4 个中断点驱动 + 2 个子进程辅助：写帧中途崩溃（截尾、保留上一次提交）、`sync` 后应用前崩溃（事务被恢复）、响应前崩溃（事务被恢复）、`sync` 注入 I/O 错误进入故障态（`DatabaseFaulted` 拒绝写入、SELECT 只见已提交状态） | `cargo test --features failpoints --lib` |

合计：默认 `cargo test` **180 例**（lib 16 + acceptance_recovery 6 + acceptance_sql 11 +
cli 21 + public_api 11 + skeleton 10 + sql_parser 72 + storage 11 + wal 22）；
`cargo test --features failpoints` **191 例**（lib 22、acceptance_recovery 11）。
规定命令 `cargo test --all-targets --features failpoints` 同为 191 例（基线 `c7b1b1a`，
`cargo clean` 后实跑，见第 4.4 节）。

已交付的独立验收：`tests/acceptance_sql.rs`（11 例，QA-SQL，提交 `4854667`）与
`tests/acceptance_recovery.rs`（11 例，QA-RECOVERY，提交 `01b30bc`），用例预期
全部取自 `spec/semantics.md` / `spec/interfaces.md`；覆盖矩阵与已确认缺陷记录见
[`acceptance.md`](acceptance.md)，恢复/故障态证据与变异测试记录见
[`recovery-acceptance.md`](recovery-acceptance.md)。注意两者的“重启”含义不同：
QA-SQL 在同一进程内关闭并重新 `Database::open`（WAL 恢复路径），QA-RECOVERY 则启动
真实 CLI 子进程并用 `abort()` 制造中断。

缺口（如实记录）：`tests/engine.rs`、`tests/transactions.rs` **不存在**。
`spec/interfaces.md` 第 8 节列的 ENGINE 字面命令现在仍无法执行：

```sh
$ cargo test --test engine
error: no test target named `engine` in default-run packages
help: available test targets:
    acceptance_recovery
    acceptance_sql
    cli
    skeleton
    sql_parser
    storage
    wal
```

两个 QA 入口（`acceptance_sql`、`acceptance_recovery`）本轮均可执行且通过；但中断类用例
只在 `--features failpoints` 下编译，因此恢复验收必须带该 feature（不带时只跑 6 例）。
`tests/recovery.rs` 不是契约要求（第 8 节只列 QA 两个入口），上一版文档将其列为缺口属误记。
处置建议（不在 DOC 权限内）：由 REVIEW 或协调者按 `spec/interfaces.md` 第 9 节接口变更
流程统一 ENGINE 入口口径（补 `tests/engine.rs` / `tests/transactions.rs`，或修订文档）。

## 4. 验证证据

### 4.1 交付提交中的记录

| 提交 | 记录的结果 |
|---|---|
| `0164828` / `cb3dfdd`（ARCH） | `cargo check --all-targets`（clean）；`cargo test --test skeleton`（10 passed） |
| `ea83b99`（SQL） | `cargo test --test sql_parser` → 61 passed；另 40 万例畸形输入 fuzz（无 panic） |
| `8aa8288`（SQL 返修） | `cargo test --test sql_parser` → 72 passed |
| `3d0ff64`（STORE） | 提交信息**未记录**命令与结果 |
| `10630ca`（WAL） | 提交信息**未记录**命令与结果 |
| `dd93b44` / `ece73b0`（ENGINE） | 提交信息**未记录**命令与结果（仅有标题） |
| `7817c12`（CLI） | `cargo test --test cli` → 21 passed；`cargo check --all-targets` clean；`cargo test` → 16 lib + 21 cli + 10 skeleton + 72 sql_parser + 11 storage + 22 wal 全通过；quickstart 建表/事务示例（当时编号 §3–§4）在新 temp 目录执行 |
| `0adfc4a`（CLI 返修） | `cargo test --test cli` → 21 passed；单用例隔离运行且仓库无残留；`cargo check --all-targets`、`cargo test` 全量通过；quickstart 建表/事务示例复执行输出一致 |
| `fa34a87`（上一轮 DOC） | `cargo build` / `cargo check --all-targets` clean；`cargo test` → 152 passed；`cargo test --features failpoints` → 158 passed；`cargo test --test cli` → 21 passed；quickstart 示例逐条复执行（基线 `fe1d40f`） |
| `4854667`（QA-SQL） | `cargo test --test acceptance_sql` → 11 passed（首次运行即全部通过，未删减断言）；详见 `docs/acceptance.md` |
| `01b30bc`（QA-RECOVERY） | `cargo test --test acceptance_recovery --features failpoints` → 11 passed；不带 feature → 6 passed；全量 `cargo test` 与 `cargo test --features failpoints` 均通过；4 次变异注入均被捕获后已 `git checkout --` 还原；详见 `docs/recovery-acceptance.md` |

### 4.2 上一轮 DOC 返修复跑（基线 `50e6720`，rustc / cargo 1.100.1，Linux x86_64）

```sh
cargo build                                  # Finished，无告警
cargo check --all-targets                    # 3 条 dead-code 告警（均来自 tests/acceptance_recovery.rs）
cargo check --all-targets --features failpoints   # Finished，clean（0 告警）
cargo test                                   # 169 passed / 0 failed
                                             #   lib 16, acceptance_recovery 6, acceptance_sql 11,
                                             #   cli 21, skeleton 10, sql_parser 72, storage 11, wal 22
cargo test --features failpoints             # 180 passed / 0 failed（lib 22、acceptance_recovery 11）
# 第 3 节的定向命令逐条复跑（均为独立进程运行）：
cargo test --test skeleton                   # 10 passed
cargo test --test sql_parser                 # 72 passed
cargo test --test storage                    # 11 passed
cargo test --test wal                        # 22 passed
cargo test --test cli                        # 21 passed
cargo test --test acceptance_sql             # 11 passed
cargo test --test acceptance_recovery        # 6 passed（不带 feature，中断类用例不编译）
cargo test --test acceptance_recovery --features failpoints   # 11 passed
cargo test --lib                             # 16 passed（engine_sql 10 + engine_txn 6）
cargo test --features failpoints --lib       # 22 passed
cargo test --test engine                     # 失败：no test target named `engine`（见第 3 节缺口）
```

`docs/quickstart.md` 中每一段命令与输出（含 `--help` 原文、建表/插入/更新/删除/查询表格、
三值逻辑示例（当前 4 行：`active = TRUE` 同时排除 `FALSE` 与 `NULL` 两行，
`active = TRUE OR name IS NULL` 只排除 `active` 为 `NULL` 的第 4 行）、`--file` 与 stdin 脚本、
显式事务 COMMIT/ROLLBACK/读己之写/事务内语句错误、新进程重启恢复、未提交事务不恢复、
WAL 文件 6284 字节、各条错误消息与退出码 0/1/2、损坏 WAL 打开失败且不改动文件（64 字节不变））
都在本轮从全新数据目录按文档顺序重新执行并逐条比对一致（先在 `091c559` 上逐条比对，
并入 `50e6720` 后重新 `cargo build` 开新目录再跑一次，表格、行数与 WAL 6284 字节均一致；
`src/` 与 `Cargo.toml` 在两基线间未变）；不支持的语法（聚合、`GROUP BY`、
表别名/`.`、多行 `INSERT`、`AS`）的报错文本也已实测；默认数据目录 `./geekdb-data` 的创建
（内含 `geekdb.wal`）也在系统 temp 工作目录里复现过。示例全部跑在临时目录，运行后仓库无
`geekdb-data/` 与 `*.wal` 残留；第 7 节收尾的 `rm -rf ./quickstart-db ./broken-db ./db
./demo.sql ./load.sql` 也已实测，执行后临时目录只剩 `.` 与 `..`。

DOC 任务只**复跑**了既有测试（包括 QA-SQL 与 QA-RECOVERY 两个验收套件），没有新增用例、
没有修改 `src/` 或 `tests/`，也没有重做 `docs/recovery-acceptance.md` 第 4 节的变异测试；
故障验收结论以该文件为凭，本文只记录复跑结果。

### 4.3 本轮 DOC 最终交付的复跑与实测（基线 `f87b0c9`）

上面 4.2 的命令在新基线重新执行，结果逐字一致：`cargo build`（无告警）、
`cargo check --all-targets`（同样 3 条告警）、`cargo check --all-targets --features failpoints`
（clean）、`cargo test` → **169 passed / 0 failed**、
`cargo test --features failpoints` → **180 passed / 0 failed**、
`cargo test --test acceptance_sql` → 11 passed、
`cargo test --test acceptance_recovery --features failpoints` → 11 passed、
`cargo test --test acceptance_recovery` → 6 passed。`docs/quickstart.md` 的全部示例
也从全新数据目录按顺序重跑（表格、行数与 WAL 6284 字节均一致）。

额外在本基线上实跑了四项（`src/` 未变，因此结论与 `50e6720` 等价）：

| 实测填目 | 结果（debug 构建） |
|---|---|
| 日志增长：建表 + 10 / 100 / 200 / 1000 条自动提交 INSERT | WAL 6,451 / 294,905 / 1,119,805 / 27,159,009 字节（帧数 11 / 101 / 201 / 1001，末帧 839 / 5,522 / 10,922 / 54,125） |
| 同样 1000 行装进**一个事务** | WAL 54,459 字节（2 帧）→ 与上行相差 **约 500 倍** |
| 内存：新进程打开 + `SELECT *` 全表 | 27 MB 日志 → 峰值 RSS 28,944 kB / 0.61 s（release 28,672 kB / 0.10 s）；54 KB 日志 → 3,024 kB / 0.00 s |
| 单事务写入量级（2k / 5k / 10k / 20k 行） | RSS 5,108 / 9,308 / 16,236 / 30,412 kB；墙钟 0.32 / 1.86 / 7.25 / 29.77 s |
| 四个中断点的客户端可见行为（`--features failpoints` 二进制） | `wal_mid_write`→SIGABRT(134)、事务不存在、日志 719→556 字节（截回上一完整帧边界）且可续写；`after_wal_sync`（WAL 883 字节）/ `before_commit_response`（自动提交场景）→SIGABRT、事务存在；`wal_sync_error`→退出码 1 + `I/O error`、无 `committed` 回执，日志 892 字节，**重开后该事务存在** |

以上数字与 transcript 均已写入 `docs/release-v0.1.md`（第 4–6 节）与 `docs/quickstart.md`
（第 6、8 节）；实测数据目录全部建在系统临时目录，仓库内无 `geekdb-data/` 与 `*.wal` 残留。

### 4.4 RELEASE 最终规定验证（基线 `c7b1b1a`，rustc / cargo 1.100.1，Linux x86_64）

本任务先复跑全部验证、再修复发现的问题，完整记录（命令、退出码、逐块 diff、发现与处置）
已单独落到新建的 [`final-validation.md`](final-validation.md)。概要：

```sh
cargo clean                                             # Removed 2749 files, 562.4MiB
cargo build --release                                # 规定命令：exit 0，无告警
cargo test --all-targets --features failpoints       # 规定命令：exit 0，191 passed / 0 failed
cargo test --all-targets                             # exit 0，180 passed
cargo test --features failpoints / cargo test        # exit 0，191 / 180 passed，Doc-tests 0 例
cargo check --all-targets                            # exit 0，clean（修复前为 3 条告警）
cargo check --all-targets --features failpoints      # exit 0，clean
cargo build                                          # exit 0，无告警
cargo test --test engine                             # exit 101：no test target named `engine`（第 3 节）
grep -rnE 'todo!|unimplemented!|TODO|FIXME|XXX' src/  # 无匹配（exit 1）
grep -rn 'panic!("not implemented' src/               # 无匹配（exit 1）
```

`docs/quickstart.md` 的每一段命令与输出也用一次性脚本在系统临时目录重放并逐块 `diff`：
debug 构建（含带 `failpoints` 的二进制跑 §8.3 的四个中断点）**14/14 PASS**，
release 二进制复跑除 failpoint 外的 **13/13 PASS**（脚本退出码 0）。包括：`--help` 原文与
退出码、附着形式 `--execute --file`、默认 `./geekdb-data` 的创建、§3 `demo.sql` 与五条
不支持语法、§4 基础与三值逻辑、§5 事务四类结果、§6 `--file` + 重启 + 帧扫描（11 帧 / 6,284
字节）+ 损坏 WAL（64 字节不变）、§7 全部错误与退出码 0/1/2、脚本整体拒绝、以及 §6/§8.2 的
日志增长数字（27,159,009 / 54,459 字节）。四个中断点的实测结果与文档一致：
`wal_mid_write` 退出 134、残尾截回上一完整帧边界（本数据集 552 → 712 字节，重开后回到 552）且
只见已提交的 `1:book`；`after_wal_sync` / `before_commit_response` 退出 134 且事务已存在；
`wal_sync_error` 退出 1 + `I/O error`、无 `committed` 回执但重开后该事务存在；不带该 feature 的
二进制完全忽略 `GEEKDB_FAILPOINT`（正常提交、退出码 0）。新写的 `tests/public_api.rs` 11 例
全部通过（带/不带 feature）；示例均在临时目录执行，跑完后工作树 `git status` 只余本文档改动，
无 `geekdb-data/` 与 `*.wal` 残留。

本轮对 `src/` 与 `tests/` 的修改见提交 `c7b1b1a`（四处，均为 `final-validation.md` 第 7 节
记录的遗留/缺口，无行为变更）；未改任何断言、未改 `spec/`、未弱化任何检查。

## 5. 已知限制

- **RELEASE 最终规定验证已执行**（本任务，基线 `c7b1b1a`）：两条规定命令、六个验收入口、
  `docs/quickstart.md` 的 14 组示例块与四个中断 transcript 全部通过，详见
  [`final-validation.md`](final-validation.md)。原记的三处代码侧遗留与一处接口缺口已在该
  提交修复（行为不变）。
- 故障验收已由 QA-RECOVERY 交付（`01b30bc`，带 feature 11 例），但其已声明的限制仍成立：
  **进程中断不等同于真实断电**（`abort()` 模拟进程被杀，写入的字节仍由内核落盘；断电不在
  v0.1 范围）；`wal_sync_error` 是注入的 sync 失败而非崩溃（帧已写入，重开后该事务仍会恢复）；
  残尾 < 22 字节的用例手写尾部字节（帧本体仍由 CLI 真实提交）；CLI 首错即停，故障态后的
  第二条语句只能由库 API 子进程观察；中断类用例必须带 `--features failpoints` 才编译。
- QA-SQL 已合入（`4854667`）：SQL / 事务语义不再只是开发自测；但该套件的“重启”是在同一
  进程内重新 `Database::open`，验证的是 WAL 恢复路径，CLI 级的跨进程重启仍由 `tests/cli.rs` 覆盖。
- ~~`cargo check --all-targets`（不带 feature）有 3 条 dead-code 告警，全部来自
  `tests/acceptance_recovery.rs`（`DataDir::wal_len`、`CliRun::expect_crashed_at`、
  `PartialFrame` 的 4 个未读字段）~~ **已修（`c7b1b1a`）**：前两者改为
  `#[cfg(feature = "failpoints")]`，后者加带注释的 `#[allow(dead_code)]`；现在两种
  feature 组合下 `cargo check --all-targets` 都是 0 告警，断言未改（6 / 11 例不变）。
- ~~`src/wal.rs` 第 19–23 行的模块注释与实现不符~~ **已修（`c7b1b1a`）**：改为说明
  “模块始终编译，只有 `active()` 受 feature 门控；默认构建下 `GEEKDB_FAILPOINT` 无效”，
  并用不带 feature 的构建实测过“注入名无效仍正常提交”。
- ~~`src/lib.rs:1` 仍保留 `// TODO(ARCH)` 与 crate 级 allow~~ **已修（`c7b1b1a`）**：
  注释与两条 crate 级 allow 均删除；`src/` 仍无 `todo!()` / `unimplemented!()` / TODO / FIXME。
- **内存限制**（DOC 轮实测，详表见 `docs/release-v0.1.md` 第 4 节）：数据全驻内存且无上限、
  无 OOM 保护；引擎常驻两份全量 Catalog，提交瞬间额外分语句快照/提交快照/序列化缓冲（约
  3–4 份）；`SELECT` 全量物化；恢复用 `fs::read` 读入整个 WAL，因此峰值内存跟日志总字节
  挂钩（27 MB 日志 → 28,944 kB RSS）；单帧 `payload_len` 为 `u32`（超约 4 GiB 报
  `internal`，未实测触发）；单事务插入耗时随行数近似平方增长（无索引，线性扫描）。
- **日志增长限制**（本轮实测）：每次提交写全量快照，无 checkpoint/压缩/增量，`DELETE` /
  `ROLLBACK` 不释放空间；1000 条自动提交 INSERT → 27,159,009 字节，而同样 1000 行一个事务
  → 54,459 字节（约 500 倍）。v0.1 控制日志体积的唯一手段是减少提交次数。
- **提交结果未知（客户端语义）**：`COMMIT` 报错 / 回执缺失 / 进程被杀都**不蕴含**事务未提交；
  实测 `wal_sync_error`（会话以退出码 1 结束、未回报 committed）后新进程仍能看到该事务，
  `after_wal_sync` 与 `before_commit_response` 崩溃后同样已提交；CLI 那行“the failed statement
  was fully rolled back”只描述当前进程可见状态。v0.1 无事务令牌/幂等键，因此客户端必须
  重开数据库核对而非盲目重放（四个中断点矩阵与 transcript 见 `docs/release-v0.1.md` 第 6 节）。
- 单进程单会话：对一个数据目录同时只跑一个 `geekdb`，v0.1 无跨进程加锁协议
  （`Wal::open` 不做文件锁），并发行为未定义且未测试。
- 无交互式 REPL：终端下既无 `--execute` 也无 `--file`、且 stdin 是终端时报用法错误（退出码 2）。
- WAL 每次提交写全量 Catalog 快照，无 checkpoint / 压缩，日志随提交单调增长。
- SQL 层限制（v0.1 设计内）：无 JOIN、聚合、子查询、`ORDER BY`、`LIMIT`、算术运算、
  多行 `INSERT`、块注释、引号标识符、反斜杠转义、隐式类型转换；`UPDATE`/`INSERT` 右值只允许字面量。
- `TEXT` 值原样打印：含换行的文本会跨行显示、破坏表格边框对齐。
- ENGINE 验收入口与 `spec/interfaces.md` 第 8 节字面命令不一致（第 3 节缺口条目）。

## 6. 下一步（依赖顺序 ARCH → SQL ∥ STORE → WAL → ENGINE → CLI → QA → REVIEW → DOC → RELEASE）

1. ~~QA-SQL~~ 已合入（`4854667`，11 例通过，记录见 `docs/acceptance.md`）。
2. ~~QA-RECOVERY~~ 已合入（`01b30bc`，带 feature 11 例 / 不带 feature 6 例，记录见
   `docs/recovery-acceptance.md`）；上一轮 DOC 在基线 `f87b0c9` 上复跑过两条命令，本轮
   RELEASE 在 `c7b1b1a` 上再次确认为 6 / 11 例通过。
3. REVIEW（对 QA 的依赖已解除）：对 `dd93b44`、`ece73b0`、`10630ca` 绑定提交做核心实现审查与
   修复。原记的三处代码侧遗留已由 RELEASE 验证修掉（`c7b1b1a`），REVIEW 只需补
   ENGINE / WAL 核心整体审查；并裁定 `spec/interfaces.md` 第 8 节 ENGINE 入口口径
   （本轮已用 `tests/public_api.rs` 从测试侧守住第 4 节签名）；若对“提交结果未知”要求更严格
   （如同步失败的事务重开必须消失），需先修订 `spec/semantics.md` 再改 WAL/ENGINE。
4. ~~DOC~~ 本任务已交付最终文档：`README.md`、`docs/quickstart.md`、`docs/progress.md` 与
   新建的 `docs/release-v0.1.md`。若 REVIEW 改动 `src/`，DOC 需重新复跑第 4 节命令并
   校对示例输出与 WAL 字节数（包括第 4.3 节的内存/日志实测表）。
5. ~~RELEASE：在最新 main 上执行 `docs/release-v0.1.md` 第 10 节的命令清单，并将该文件从
   “候选版本说明”改为正式发布说明（补上最终发布提交与 tag）。~~ **已执行**（本任务）：
   第 10 节命令与两条规定命令已在 `c7b1b1a` 上全部跑完并通过（`docs/final-validation.md`）；
   发布提交与 tag 仍由协调者打。若后续 REVIEW 再改动 `src/`，需重跑清单并更新该记录。

> 第二部分结束。v1 产品轮的“下一步”见第 1.6 节；v0.1 的 REVIEW（ENGINE / WAL 核心整体
> 审查）与 `spec/interfaces.md` 第 8 节 ENGINE 入口口径仍是**遗留项**，但自 v1 轮起不再
> 作为产品完成条件——产品完成以 R01–R16 全部真实执行通过为准（M4 + 控制器核对）。
> v0.1 代码、测试与验收记录继续作为历史回归保留，任何 v1 任务不得破坏其既有可验证行为。
