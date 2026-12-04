# GeekDB 进度记录

> 本文分两部分。**第一部分**记录当前 v1 产品轮（`DEVELOPMENT_PLAN.md` 的 A/B/C/D 任务、
> `spec/PRODUCT_REQUIREMENTS_V1.md` 的 R01–R16）到基线 main `56dc809` 的真实状态
> （M1–M3 均未验收）；
> **第二部分**原样保留
> v0.1 教学原型的进度与验证记录，作为历史回归基线。v0.1 的“数据全驻内存、无 JOIN/索引/并发”
> 等范围限制自 v1 轮起不再约束产品，但其代码、测试与验收记录继续运行、继续有效。

---

## 第一部分：v1 产品轮进度（基线 main `56dc809`：存储 + SQL + 事务主体已合入，M1–M3 均未验收）

### 1.1 结论口径（先读这段）

- 本次更新由 v1 轮的文档任务编写：**只改文档**（`README.md` + 本文件 +
  `docs/v1-storage.md`），未动 `src/`、`tests/`、`spec/`，未操作 main、未推送。
  基线 main `56dc809`：上一版文档基线 `5e15d74` 加上 main 上的 `d7363bf`（新增
  `tests/v1_public_api.rs`，33 例），已按任务要求用 `git merge --no-edit 56dc809…`
  并入当前任务分支；改动前工作树与 HEAD 一致。已核
  `git diff --name-only 5e15d74 56dc809 -- src/ Cargo.toml Cargo.lock spec/` 为空
  → 相对上一版，本基线只多了测试与文档，**代码未变**。
- 本轮为**文档返修**：按评审要求删除了两处无法复现的「已实现」表述——旧版第 1.3 节列出的
  `MAX_VALUE_LEN=65535`、`MAX_PAGE_CELLS=256`、`MAX_ROWS_PER_TABLE=1_000_000` 常量在 `src/` 与
  `spec/` 中均不存在（`grep` 0 命中），旧版把查询工作区写成固定 1 MiB 也不成立（实际取自
  `config.buffer_pool_bytes`，默认 8 MiB；1 MiB 只是 `tests/v1_grouping.rs` 自己设置的池大小）。
  更正见第 1.3 节「关于『资源上限』的可复现口径」、第 1.5 节 R01 行与第 1.8 节第 5 条，
  以及 `README.md` 第 0 节第 7 条、第 2 节 R01 行与第 4.1 / 4.3 节；`docs/v1-storage.md`
  第 5 节的 `Config::validate` 行号也更正为 `src/v1/mod.rs:62-76`。本轮同样**只改文档**。
- **本轮（基线 main `56dc809`）返修一个事实错误**：旧版文档把 v1 对 v0.1 目录的拒绝写成
  “不创建/不改动任何文件”（`README.md` 第 0 节第 6 条与第 4.4 节、本文 1.5/1.7 节、
  `docs/v1-storage.md` 第 2 节、第 6 节错误对照表的 `LegacyFormat` 行与第 7 节 R16 行）。门面级实测不成立：
  `geekdb::v1::Database::open` 在 `open_with_config` 里按 `create_dir_all` →
  `ProcessLock::acquire` → `checkpoint::recover` 的顺序执行（`src/v1/mod.rs:95-97`），
  取锁在格式判定之前，而 `ProcessLock::acquire` 用 `OpenOptions::create(true)` 打开
  `geekdb.lock`（`src/v1/pager.rs:485-490`），因此报 `LegacyFormat` 后**目录里会留下一个
  0 字节的 `geekdb.lock`**；确实不会创建 `data.gdb`（`detect_format` 在
  `Pager::open_or_create_dir`（`src/v1/pager.rs:299-305`，第 301 行调用）里先于
  `Pager::create`，判定本体 `src/v1/pager.rs:228-242`）、不会创建 `wal/`
  （`src/v1/checkpoint.rs:176-177`：先 `open_or_create_dir`
  再建 `wal/`；门面自身的 `WalV1::open` 在 `src/v1/mod.rs:102`，更后），也不会改动
  `geekdb.wal` 的内容与 mtime。“不创建任何文件”仅对
  **组件级** `detect_format` / `Pager::open_or_create_dir` 成立（本轮探针直接调用
  `Pager::open_or_create_dir` 后目录只剩 `geekdb.wal`，无锁文件）。更正见本文 1.7 节与
  `README.md` 第 4.4 节；该差异不改变 R16 的**未验证**状态。
- **产品未完成，R01–R16 没有任何一项通过独立验收。** `spec/v1/acceptance-map.md` 与
  `spec/v1/independent-acceptance.md` 的状态列一律是「未验证」，本轮未改动、也不会由文档
  改成「通过」。本轮实测：验收矩阵里 **16 个入口不存在**（逐条 exit 101，见第 1.4 节）。
- 与上一份进度记录（基线 `53760ed`）相比的实质变化：`src/v1/` 已由骨架变成可用实现。
  `geekdb::v1::Database::{open,open_with_config,session,checkpoint,config}` 不再是
  `todo!("C1")`；`catalog_v1`、`lock`、`session`、`planner`、`executor`、`binder`、`parser`
  全部落地；`grep -rn "todo!\|unimplemented!\|TODO\|FIXME" src/` → **0 命中**（exit 1）。
  因此 `docs/v1-storage.md` 第 0.1/1/1.3 节（“36 处 todo!()”“门面不可调用”）已经过期，
  该文件顶部已补时效说明。
- **M1 仍未验收**：门禁要求 `v1_recovery`（failpoints）与 `v1_storage_acceptance` 通过，
  两者在基线上**不存在**，负载驱动 `src/bin/v1_load.rs` 也不存在（`ls src/bin` →
  No such file or directory）。R01 的 256 MiB 载荷 / 8 MiB 池 / 峰值 RSS ≤ 128 MiB、
  R02 的 10 万行页读取比例、R03 的 100 MiB 基线 WAL < 1 MiB、R04 的每边界 ≥ 20 固定种子
  **一律未实测**（本轮只有 6 边界 × 3 种子的组件级证据）。
- **M2 未验收**：B1–B5（catalog/约束、parser、binder、lock/session、planner/executor）
  的实现已合入并有开发自测 + 一轮组件级独立 QA，但 R05/R06/R08/R09/R11 的
  独立验收入口（`v1_session`、`v1_isolation`、`v1_concurrency`、`v1_join`、`v1_aggregate`、
  `v1_explain`）全部不存在；R07/R10 的目标名虽存在（`v1_catalog`/`v1_constraints`/
  `v1_subquery`/`v1_binder`），用例却出自实现岗，独立 QA 未按
  `spec/v1/independent-acceptance.md` 重做预期。
- **M3 未开始**：`tests/v1_api.rs`、`examples/orders_inventory.rs`、
  `geekdb v1` / `geekdb migrate` / `geekdb checkpoint` 子命令均不存在
  （`src/main.rs` 里 `v1` 出现 0 次）。当前可实际使用的产品入口仍只有 **v0.1 CLI**。
- 任何“已实现”的表述在本文件里都带证据：**命令 + 退出码 + 用例数**；没有证据的阈值一律写
  “未实测”。

### 1.2 任务状态（v1 轮，只列已合入的部分）

| 任务 | 交付 | 状态 | 合入提交 | 定向验证（本轮实跑） |
|---|---|---|---|---|
| A1 | pager：页格式/校验、freelist、meta、`ProcessLock`、`detect_format` | **部分完成** | `c7c3453`、`a159f1f` | `v1_pager` → 8 passed / exit 0；**派单里的负载驱动 `src/bin/v1_load.rs` 未交付** |
| A2 | buffer_pool（定容、pin、clock、no-steal、有界） | 已合入 | `04c9a38`、`749baa8`、`a955732` | `v1_buffer_pool` → 9 passed；`v1_buffer` → 9 passed（`include!` 复用同一套，勿重复计数） |
| A3 | keycode 保序编码 | 已合入 | `c147166` | `v1_keycode` → 9 passed |
| A4 | btree + undo（查找/分裂/删除/页重用/范围/换根/两级前像） | 已合入 | `114d82b`、`2824409`、`f3bb8fa`、`31dad79`、`c7eee65`、`749baa8` | `v1_btree` → 13 passed |
| A5 | wal_v1（记录编码、分段、追加同步、扫描原语、段回收） | 已合入 | `9c37dc3`、`a51ffc9`、`85a38c5`、`d42aa0c`、`f03c31b` | `v1_wal` → 69 passed；带 `failpoints` → 72 passed |
| A6 | checkpoint 四阶段 + `recover` + 注入边界 | **部分完成** | `a159f1f`、`c19164a`、`a955732` | `v1_checkpoint` → 9 passed；带 `failpoints` → 14 passed；**`--test v1_recovery` 不存在（exit 101）** |
| A7 | M1 独立存储验收（R01/R02/R03/R04 阈值） | **未交付**（组件组合级 QA 已交付） | QA `10031d4`、返修 `123fb06` | `v1_storage_core` → 20 passed；带 `failpoints` → 22 passed；`cargo test --release --test v1_storage_acceptance` → **exit 101** |
| B1 | catalog_v1 + DDL + 约束执行 | 已合入 | `b43f952`、`7a78943`、`dd4b66b`、`9eb11cb`；测试补强 `1d9355e` | `v1_catalog` → 17 passed；`v1_constraints` → 10 passed |
| B2 | parser v1（全语法、`?` 参数） | 已合入 | `d766edb` | `v1_parser` → 55 passed |
| B3 | binder（名字/消歧/类型/分组/子查询/三值） | 已合入 | `b8f049d`、`9eb11cb`、`8be2057` | `v1_binder` → 46 passed |
| B4 | lock + session（全局闩、事务状态机、提交编排、故障态） | 已合入 | `4b44b65`、`9eb11cb` | `v1_transactions` → 10 passed |
| B5 | planner + executor + EXPLAIN + ExecStats | 已合入 | `9eb11cb`、`8be2057`、`f680859`、`7c3fe11` | `v1_executor` 10、`v1_grouping` 8、`v1_subquery` 9、`v1_planner` 3 passed |
| C1 | 门面接线（`Database`/`Config`/恢复装配/阈值检查点） | **实现已合入，验收未做** | `4b44b65`（`src/v1/mod.rs`）、`9eb11cb`（接线）；main `d7363bf` 补上门面级契约测试 | 上面 5 个 SQL 目标全部只经公开 `geekdb::v1::*` 驱动；`cargo test --test v1_public_api` → **33 passed**（本轮）；**`spec/v1/acceptance-map.md` 要求的 `tests/v1_api.rs` 仍不存在**（`cargo test --test v1_api` → exit 101） |
| 公开 API 契约套件（非验收入口） | `tests/v1_public_api.rs`（33 例，只 `use geekdb::v1::*` 与 `geekdb::{DbError,Value,DataType}`） | 已合入 | main `d7363bf`（本任务分支已合入 main `56dc809`） | 固定公开类型签名/`Send` 与 `!Sync` 契约/错误分类矩阵/文件布局；开发侧证据，**不得引用为 R12/R16 验收通过** |
| C2 / C3 | CLI v1 子命令、`geekdb migrate`、`examples/` | **未开始** | — | `src/main.rs` 无 v1 入口；`src/bin/`、`examples/` 目录不存在 |
| D1 / D2 / D3 | 性能基线、发布验收、产品验收 | **D1 测量已交付；D2/D3 未开始** | `cbde6d8`、`5b0d4e2` | `v1_perf` release 三轮 + R01/R02/R03 复断言 → 4 passed、exit 0；`v1_resource_acceptance` → 6 passed、exit 0；`docs/v1/perf-baseline.md` 已记录机器/提交/p50/p95/吞吐/RSS/文件大小。`v1_release`/`v1_diff_sql`/`v1_state_machine`/`v1_isolation_history` 仍 exit 101（非本任务） |

### 1.3 v1 模块入口速查（基线 main `56dc809`；`src/` 与 `5e15d74` 逐字节一致。全部已实现，无骨架；行数为 `wc -l`）

| 模块 | 行数 | 关键公开入口 |
|---|---|---|
| facade | `src/v1/mod.rs` 142 | `Config{buffer_pool_bytes,lock_timeout,wal_segment_bytes,wal_checkpoint_threshold_bytes}` + `Default` + `validate`（<1 MiB 或非 4096 倍数 → `InvalidConfig`）、`Database::{open,open_with_config,session,checkpoint,config}`；打开顺序 = `create_dir_all` → `ProcessLock::acquire` → `checkpoint::recover` → `CatalogCache::load` → `WalV1::open` |
| pager | `src/v1/pager.rs` 529 | `PAGE_SIZE/META_MAGIC/FORMAT_VERSION/PAGE_*`、`page_checksum`、`Meta`、`detect_format`(`:228`)、`Pager::{open_or_create_dir,read_page,write_page,allocate_free_page,free_page,read_meta,write_meta,sync,truncate,page_count,durable_pages,set_durable_pages}`、`ProcessLock::acquire`(`:485`，`flock(LOCK_EX\|LOCK_NB)`) |
| buffer_pool | `src/v1/buffer_pool.rs` 401 | `BufferPool::{new,fetch,fetch_new,read,write,mark_dirty,release_owner,unpin,restore,drop_frame,dirty_of,flush_committed,stats,reset_stats,pager,capacity_pages}`、`SharedPool = Arc<Mutex<BufferPool>>` |
| keycode | `src/v1/keycode.rs` 116 | `encode_key`、`decode_key`、`MAX_KEY_LEN` |
| btree | `src/v1/btree.rs` 1400 | `create_root`(`:256`)、`search`(`:369`)、`insert`(`:624`)、`delete`(`:1125`)、`free_tree`(`:1207`)、`scan_range`(`:1227`)、`range`(`:1300`) + `Cursor::next(&mut ExecStats)`(`:1353`)；本模块**不定义**键/值上限，只引入并校验：`MAX_KEY_LEN = 1024`（定义 `src/v1/keycode.rs:4`，`btree.rs:5` 引入：`insert` 超限报 `ResourceLimit`(`:633`)、读叶 cell 遇超长键报 `PageCorrupted`(`:137`，`corrupted()` `:82`)、`delete` 对超长键直接返回未命中(`:1133`)）、`MAX_INLINE_ROW = 2048`（定义 `src/v1/pager.rs:19`，`btree.rs:7` 引入，`:498/:671` 决定内联或 Overflow 链）；文件私有常量只有 `BTREE_HEADER=28`(`:13`)、`OVERFLOW_HEADER=24`(`:14`)、`OVERFLOW_CAPACITY=PAGE_SIZE-OVERFLOW_HEADER`(`:15`)；行值唯一的上限是 `u32::MAX` 字节（`u32::try_from(value.len())`，`:414-415`） |
| undo | `src/v1/undo.rs` 292 | `UndoLog::{new,begin_statement,capture,allocate,rollback_statement,rollback_txn,commit_clear}`（另有 `pub(crate) free`） |
| wal_v1 | `src/v1/wal_v1.rs` 645 | `WalV1::{open,next_lsn,append_commit,append_checkpoint,scan,delete_segments_below,total_bytes,current_segment}`、`encode_record/decode_record` |
| checkpoint | `src/v1/checkpoint.rs` 343 | `recover(data_dir, config) -> Recovered{pool,next_txn_id,next_lsn}`(`:169`)、`run_checkpoint(pool, wal)`(`:298`) |
| catalog_v1 | `src/v1/catalog_v1.rs` 1639 | `CatalogCache::{load,create_table,drop_table,create_index,drop_index,get_table,tables,insert_row,delete_row,set_row,pk_bounds,index_bounds,scan_index,rollback_statement,commit_publish}`、`IndexTarget::{PrimaryKey,Unique,NonUnique}`、`RowKey`、`encode/decode_table_def`、`encode/decode_row` |
| lock | `src/v1/lock.rs` 128 | `DbLatch::{new,shared(timeout),exclusive(timeout)}` + `SharedGuard`/`ExclusiveGuard`（写者优先、`Condvar` 有界等待、无升级无嵌套） |
| session | `src/v1/session.rs` 646 | `Session::{begin,begin_read,commit,rollback,execute,execute_script,query,prepare,in_transaction,is_faulted}`、`PreparedStatement::{param_count,columns,bind,execute,query}`；`Shared` 持 `_lock: ProcessLock`(`:33/53`)，`impl Drop for Session`(`:552`) |
| parser / binder / ast | `src/v1/{parser,binder,ast}.rs` 953/1264/134 | v1 全语法（DDL/DML/DQL/JOIN/聚合/子查询/EXPLAIN/事务控制/`?`）→ `Statement` → `BoundStatement`+`OutputColumn` |
| error | `src/error.rs` 109 | `DbError` 共 **33 个变体**（v0.1 基线 `963a09b^` 为 15 个，逐名比对新增 18 个：`DatabaseBusy`、`LockTimeout`、`LegacyFormat`、`PageCorrupted`、`InvalidConfig`、`ResourceLimit`、`UniqueViolation`、`CheckViolation`、`ForeignKeyViolation`、`NumericOverflow`、`DivisionByZero`、`AmbiguousColumn`、`GroupByViolation`、`Unsupported`、`ParameterCount`、`IndexAlreadyExists`、`UnknownIndex`、`ReadOnlyTransaction`）、`Result<T>`、`Display`、`From<io::Error>` |
| executor / planner / stats | `src/v1/{executor,planner,stats}.rs` 2158/977/13 | `plan(bound, catalog)`(`planner.rs:44`)、`explain(&plan)`(`:705`)、`ExecOutcome{rows,affected,stats,explain}`、`OutcomeKind`、`Rows`(`executor.rs:157`：`Iterator` + `columns` + `stats`，`impl Drop` `:211`)、`ExecStats{pages_read,rows_visited,rows_returned}`(`stats.rs:2`)、阻塞算子与物化子查询共享一条确定性工作区预算 `QueryWorkspace`（`executor.rs:270`，`new(limit)` `:276`，构造点 `:355` 与 `:386`）：`limit` **直接取 `shared.config.buffer_pool_bytes`**（默认 8 MiB，`src/v1/mod.rs:37`），超限报 `ResourceLimit`（`charge` `:283`，判定 `:290`），**不落盘**（`:266-269` 注释 “deliberately does not spill”） |

**关于「资源上限」的可复现口径（本轮返修补充）**：基线 `5e15d74` 的代码与规格里**没有**
值长度、页内 cell 数、每表行数这类硬上限常量，也没有独立的工作区上限常量——
`grep -rn 'MAX_VALUE_LEN\|MAX_PAGE_CELLS\|MAX_ROWS_PER_TABLE\|MAX_QUERY_WORKSPACE_BYTES' src/ spec/`
→ **0 命中（exit 1）**。实际生效且可在源码定位的限制只有：`MAX_KEY_LEN = 1024`
（`src/v1/keycode.rs:4`）、`MAX_INLINE_ROW = 2048`（`src/v1/pager.rs:19`，超过则写 Overflow 链）、
行值 `u32::MAX` 字节（`src/v1/btree.rs:414-415`）、以及查询工作区预算 = 配置的
`buffer_pool_bytes`（`src/v1/executor.rs:355,386`）。页内 cell 数由 4 KiB 页可用区自然决定，
不是常量；早期文档里写过的 `MAX_VALUE_LEN=65535`/`MAX_PAGE_CELLS=256`/`MAX_ROWS_PER_TABLE=1_000_000`
与「固定 1 MiB 工作区」均**不成立**，已删除。

### 1.4 本轮实际执行的验证记录（基线 main `56dc809`，Linux x86_64 kernel 6.14.0-37，rustc/cargo 1.100.1）

全部命令**逐条独立执行**并记录退出码；本轮在上一轮留下的 `target/` 上做增量构建
（不是全新构建），日志留在 `/tmp`（非交付物）。

```sh
cargo test                                             # exit 0，527 passed / 0 failed
cargo test --features failpoints                       # exit 0，548 passed / 0 failed
cargo check --all-targets                              # exit 0，0 告警（touch 后重编计数）
cargo check --all-targets --features failpoints        # exit 0，0 告警
cargo build --release                                  # exit 0，target/release/geekdb 907,016 字节

# v1 组件层
cargo test --test v1_pager                             # exit 0，8 passed
cargo test --test v1_buffer_pool                       # exit 0，9 passed
cargo test --test v1_buffer                            # exit 0，9 passed（同一套用例）
cargo test --test v1_keycode                           # exit 0，9 passed
cargo test --test v1_btree                             # exit 0，13 passed
cargo test --test v1_wal                               # exit 0，69 passed
cargo test --test v1_wal --features failpoints         # exit 0，72 passed
cargo test --test v1_checkpoint                        # exit 0，9 passed
cargo test --test v1_checkpoint --features failpoints  # exit 0，14 passed
cargo test --test v1_storage_core                      # exit 0，20 passed
cargo test --test v1_storage_core --features failpoints# exit 0，22 passed

# v1 SQL / 事务层
cargo test --test v1_parser                            # exit 0，55 passed
cargo test --test v1_binder                            # exit 0，46 passed
cargo test --test v1_catalog                           # exit 0，17 passed
cargo test --test v1_constraints                       # exit 0，10 passed
cargo test --test v1_transactions                      # exit 0，10 passed
cargo test --test v1_executor                          # exit 0，10 passed
cargo test --test v1_grouping                          # exit 0，8 passed
cargo test --test v1_subquery                          # exit 0，9 passed
cargo test --test v1_planner                           # exit 0，3 passed
cargo test --test v1_public_api                        # exit 0，33 passed（main d7363bf 新增）

# v0.1 历史回归（不得破坏）
cargo test --test acceptance_sql                       # exit 0，11 passed
cargo test --test acceptance_recovery                  # exit 0，6 passed
cargo test --test acceptance_recovery --features failpoints  # exit 0，11 passed
cargo test --test public_api                           # exit 0，11 passed
cargo test --test cli                                  # exit 0，21 passed

# 验收矩阵缺口（本轮在合并 main `56dc809` 后逐条复跑，不是跳过）
cargo test --test v1_recovery                          # exit 101 no test target named `v1_recovery`
cargo test --release --test v1_storage_acceptance      # exit 101 no test target named `v1_storage_acceptance`
cargo test --test v1_isolation                         # exit 101（同类：v1_concurrency v1_session v1_join
                                                       #   v1_aggregate v1_explain v1_query v1_api v1_cli
                                                       #   v1_release v1_perf v1_diff_sql v1_state_machine
                                                       #   v1_isolation_history —— 逐条执行，全部 exit 101）
cargo run --example orders_inventory                   # exit 101 no example target named `orders_inventory`
```

计数口径：

- `527 = 347（18 个 v1 集成目标，含 `v1_buffer`/`v1_buffer_pool` 重复的同一套 9 例）
  + 180（v0.1）`；v1 唯一用例 **338**。`548 = 357 + 191`。与上一版的 494/515 差 33 例，
  全部来自合并 main 带入的 `tests/v1_public_api.rs`（`cargo test --test v1_public_api`
  → 33 passed）；它只 `use geekdb::v1::*` 与 `geekdb::{DbError, Value, DataType}`，
  覆盖公开文件布局、`Config` 默认值/非法值、流式 `Rows`、`PreparedStatement`、事务状态机、
  错误分类矩阵、重开/检查点、第二进程 `DatabaseBusy`、同进程第二次 `open`、8 会话并发、
  Drop 释放内核资源、`ResourceLimit` 后内核仍可用、legacy 目录拒绝与 v0.1 目录交叉。
  （v0.1 侧 180 = `src/lib.rs` 16 个单元测试 + 8 个集成目标 164；`src/v1/` 无
  `#[cfg(test)]` 内联用例，已用 `cargo test --lib` 确认仍是 16 passed。）
- v0.1 侧逐目标计数与 `docs/final-validation.md` 第 2.1 节**完全一致**
  （lib 16/22、`skeleton` 10、`sql_parser` 72、`storage` 11、`wal` 22、`public_api` 11、
  `acceptance_sql` 11、`acceptance_recovery` 6/11、`cli` 21 → 180 / 191），无退化；
  Doc-tests 0 例（库无 doc 示例）。
- 中断/崩溃类用例（`v1_checkpoint`、`v1_storage_core` 第 7 组、`v1_wal` 注入组）必须带
  `--features failpoints` 才编译，恢复类结论一律以带该 feature 的命令为准。
- v0.1 CLI 冒烟（本轮重跑 `target/release/geekdb`，空目录 `/tmp/v01doc`）：四条语句
  （CREATE / INSERT / SELECT * / SELECT ... WHERE active = TRUE）各 exit 0，目录内只生成
  `geekdb.wal`（本轮实测仍为 722 字节），无 `data.gdb`/`wal/`/`geekdb.lock`（已逐条 `test -e` 确认）。
- 本轮文档任务**没有新增/修改任何测试，没有改 `src/`**；第 1.7 节的字节观测来自基线
  `5e15d74` 的工作区外一次性探针（`/tmp/gdbprobe`，仅调用公开 API），本基线 `src/` 未变因此
  沿用；本轮另用工作区外探针（`/tmp/gdblegacy`、`/tmp/v1probe`，均不入库）**重新实测**了
  `LegacyFormat` 失败路径的文件副作用（第 1.7 节）与 v0.1/v1 混目录行为。

### 1.5 关键用例（评审定位用；不是验收结论）

| 需求 | 用例（目标::函数名） |
|---|---|
| R01 | `v1_buffer_pool::`（定容/clock/`ResourceLimit`）、`v1_storage_core::`（钉住帧不写盘）、`v1_grouping::blocking_result_operators_have_a_bounded_recoverable_workspace`（该用例自己把 `buffer_pool_bytes` 配成 1 MiB（`tests/v1_grouping.rs:420`），工作区预算取自该配置，错误文本含 `query workspace` 与 `1048576`） |
| R02 | `v1_btree::insert_recursively_splits_internal_pages_and_upserts_duplicates`、`full_leaf_accepts_a_middle_key_with_two_binary_splits`、`cursor_honours_bounds_and_crosses_right_siblings`、`v1_catalog::create_non_unique_index_populates_existing_rows_and_persists`、`v1_catalog::secondary_index_tracks_insert_update_and_delete`、`v1_planner::secondary_index_is_the_executed_path_and_reduces_real_io_and_rows` |
| R03 | `v1_wal::`（记录/分段/追加同步）、`v1_checkpoint::checkpoint_then_recover_applies_post_checkpoint_tail`、`v1_storage_core::checkpoint_after_restart_anchors_the_last_committed_lsn`、`wal_writer_lsn_continues_after_restart` |
| R04 | `v1_storage_core::crash_boundaries::crash_at_every_wal_and_checkpoint_boundary_recovers_the_composition`（6 边界 × `SEEDS=[7,101,2024]` 真实子进程 `SIGABRT`，断言里带 “trigger/expected” 文案）、`a_torn_wal_tail_is_cut_at_the_record_boundary_and_only_the_unacked_commit_is_lost`、`a_damaged_record_length_is_not_disguised_as_a_torn_tail`、`a_corrupted_magic_in_an_earlier_record_is_fatal_not_truncation`、`a_single_bit_flip_inside_a_page_is_detected_by_the_page_checksum` |
| R05/R06 | `v1_transactions::eight_session_writers_are_serial`、`eight_session_readers_share_the_latch`、`writer_is_exclusive_and_wait_is_bounded`、`writer_waiting_has_priority_over_new_readers`、`dropping_a_write_session_releases_the_latch`、`session_allows_one_transaction_at_a_time`、`open_holds_single_process_lock`、`v1_executor::dropping_a_stream_releases_the_shared_latch_without_materializing_results`；main `d7363bf` 新增：`v1_public_api::read_only_transaction_rejects_writes_but_keeps_the_transaction`、`statement_failure_keeps_the_transaction_and_rolls_back_only_that_statement`、`active_reader_is_not_rejected_by_another_session_begin`、`lock_timeout_is_bounded_and_leaves_the_transaction_unstarted`、`second_process_open_reports_database_busy`、`second_session_in_this_process_is_rejected_as_busy`、`dropping_rows_or_session_releases_kernel_resources`、`eight_sessions_share_one_database_without_dirty_reads_or_lost_updates` |
| R07 | `v1_constraints::not_null_rejects_insert_and_update_without_partial_changes`、`check_false_is_rejected_and_null_passes`、`multi_row_statement_rolls_back_all_rows_on_a_later_constraint_failure`、`multi_row_unique_duplicate_in_one_statement_rolls_back_atomically`、`foreign_key_rejects_parent_primary_key_update_with_referencing_child`、`v1_executor::foreign_keys_and_primary_key_moves_preserve_statement_atomicity` |
| R08/R09/R10/R11 | `v1_executor::inner_left_and_three_table_joins_preserve_outer_null_semantics`、`v1_grouping`（5 聚合/HAVING/DISTINCT/多列 ORDER BY/LIMIT-OFFSET/AVG 类型）、`v1_subquery`（标量/IN/EXISTS/参数化）、`v1_binder::correlated_and_values_subqueries_are_rejected_without_changing_data`、`v1_planner::join_explain_exposes_safe_pushdown_without_changing_left_join_semantics` |
| R12 | `v1_executor::crud_expressions_projection_and_prepared_reuse_use_the_real_database`、`v1_transactions::transaction_control_statements_run_through_execute`、`explicit_checkpoint_is_idempotent_and_exposed`；main `d7363bf`：`v1_public_api::public_types_satisfy_the_frozen_threading_contract`、`a_stream_borrows_the_session_exclusively`、`open_session_and_execute_surface`、`prepared_statement_round_trip`、`prepared_statement_binds_schema_at_prepare_time`、`bind_type_mismatch_is_reported_per_execution`、`streaming_query_is_lazy_and_reports_final_stats`、`streaming_error_terminates_the_stream_without_breaking_the_session`、`execute_script_follows_the_batched_contract`、`error_classification_matrix_via_public_api`、`prepared_statement_can_be_reused_across_sessions_of_one_database`、`session_move_between_threads_proves_send` |
| R16 | `v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`（组件级）、`v1_transactions::open_rejects_legacy_without_touching_source`、`v1_public_api::legacy_v01_directory_is_refused_without_modification`、`v1_public_api::open_creates_the_documented_v1_file_layout`（后两条为门面级，main `d7363bf`）；**拒绝路径的文件副作用分级见第 1.7 节** |

### 1.6 隔离与并发：真实语义与证据边界

实现与 `spec/v1/transactions.md` 第 1–2 节一致，声明口径是 **serializable，串行写者**：

- 单进程内一把全局读写闩（`src/v1/lock.rs`，`Condvar` + `readers/writer/waiting_writers`
  计数）：写事务从 `BEGIN`/自动提交写语句起持**排他闩**直至 COMMIT/ROLLBACK；
  读事务（`begin_read()`、自动提交 SELECT、流式 `Rows`）持**共享闩**。
- 无 MVCC 版本链；脏读/丢失更新/write skew 由该闩模型在构造上排除（同一时刻至多一个写者，
  且写者与读者互斥，未提交页只存在于被钉住的池帧内）。
- **活动读者不因另一会话 `BEGIN` 被拒绝**：写者 `BEGIN` 等待共享闩，超
  `config.lock_timeout`（默认 5000 ms，0 = 不等待）报 `DbError::LockTimeout`；
  已有写者等待时新共享请求排在其后（写者优先，防饿死）。无锁升级、无嵌套获取 → 构造上无死锁。
- 会话丢弃 = 回滚活动事务并释放闩（`impl Drop for Session`，`src/v1/session.rs:552`）；
  流式 `Rows` 丢弃等同语句结束（`impl Drop for Rows`，`src/v1/executor.rs:211`）。
- 提交路径细节：`wal_checkpoint_threshold_bytes` 超阈值的自动检查点在**提交返回前、
  同一排他闩内**执行（`src/v1/session.rs:492-504`）；失败则 `mark_faulted`；
  `ResourceLimit` / `Io` 错误会回滚**整个事务**，其余错误只回滚该语句（`:455-461`），
  `Io` 同时把内核置为故障态（`:459-461`）。
- 故障态：写侧（`begin`/`commit`/自动提交写语句，`src/v1/session.rs:114/136/375`）报
  `DatabaseFaulted`，**读侧仍可见最后已提交状态**（契约 `transactions.md:86`；
  `begin_read()` 不做故障检查即为此意）；只读事务里执行写语句报 `ReadOnlyTransaction`
  （`src/v1/session.rs:378`）；`CHECKPOINT` 在活动事务内报 `InvalidOperation`
  （`src/v1/session.rs:353-357`）；流式 `query` 只接受 SELECT（`:263-267`、`:285-288`、`:637-641`）。
- 跨进程：**单进程独占**，`geekdb.lock` 上的 `flock(LOCK_EX|LOCK_NB)`，第二进程 open 报
  `DbError::DatabaseBusy`；多进程写、网络服务、复制、高可用**不支持**，也不得被宣传为已支持。

**证据边界（必须一起引用）**：上述仅有开发侧用例（第 1.5 节 R05/R06 行，`v1_transactions`
共 10 例，闩本身只有 2 例覆盖等待/优先），并且：

1. `begin_read()` 本身有开发用例（`tests/v1_transactions.rs:99/109/127/214/286/311`：
   嵌套 BEGIN 报 `TransactionAlreadyActive`、读者共享闩、写者优先与有界等待）；
   **只读事务里执行写语句 → `ReadOnlyTransaction`** 这条分支自 main `d7363bf` 起
   **已有门面级用例**（`v1_public_api::read_only_transaction_rejects_writes_but_keeps_the_transaction`，
   `tests/v1_public_api.rs:673-685`）：本轮 `grep -rn "ReadOnlyTransaction" tests/v1_*.rs`
   → 4 命中（均在该文件）；旧版写的“该分支 0 命中 → 只读事务的写拒绝语义未测”
   在本基线**不再成立**。
2. `DatabaseFaulted` **仍无门面级 Io 注入用例**（本轮 `grep -rn "DatabaseFaulted" tests/v1_*.rs`
   → 0 命中；实现点 `src/v1/session.rs:114/136/375`、`mark_faulted` 调用点 `:363/447/460/486/500`）。
3. R05/R06/R14 的独立 QA 入口 `v1_isolation`/`v1_concurrency`/`v1_session`/
   `v1_isolation_history` **不存在**（本轮逐条执行，exit 101）。`tests/v1_public_api.rs` 是
   **开发侧**公开 API 契约套件：目标名不在 `spec/v1/acceptance-map.md` 的入口名单里，
   也没有按 `spec/v1/independent-acceptance.md` 由 QA 岗独立重做预期，因此它**不能**被
   当作这些入口的替身，也不改变任何编号的「未验证」状态。

所以隔离级别当前口径是「**已实现、已自测、未独立验收**」，不得写成“Serializable 已验收”。

### 1.7 存储格式：目录布局、拒绝路径的真实副作用与字节实测

格式定义以 `spec/v1/storage-format.md`、`spec/v1/wal-checkpoint.md` 为准，基线
`56dc809`（`src/` 与 `5e15d74` 完全一致，已用 `git diff --name-only` 核对）已按该
定义落地。下方的页/记录级字节观测来自 `5e15d74` 那轮的一次性探针（工作区外，**仅调用**
`geekdb::v1::Database` / `Session::execute` / `Database::checkpoint` 公开 API；进程 A 序列：
`CREATE TABLE probe(id BIGINT PRIMARY KEY, tag TEXT NOT NULL, qty BIGINT CHECK (qty >= 0))`
→ 单条多行 `INSERT ... VALUES (1,'a',1),(2,'b',2),(3,'b',3)` → `CREATE INDEX probe_tag
ON probe(tag)` → `SELECT ... WHERE tag='b' ORDER BY id` → `EXPLAIN` → `db.checkpoint()`
→ 再 SELECT → 违反 CHECK 的 INSERT；进程 B 重新 `open` 后跑全表 SELECT 与重复主键 INSERT）
在新目录 `/tmp/gdbdoc/db` 实测得到（与旧目录 `/tmp/gdb-v1-probe/db` 字节完全一致）：

```
目录 /tmp/gdb-v1-probe/db
  data.gdb            16,384 字节 = 4 页
  geekdb.lock             0 字节（flock 持有，进程退出即释放；取锁在格式判定之前，
                              因此 LegacyFormat 失败路径也会留下这个文件，见下）
  wal/wal-000001.log 32,960 字节，4 条记录

page 0（meta）: page_type=1  flags=0  reserved=0  page_lsn=3  checksum=0x76be7d2f
  magic="GDB1"(0x3142_4447)  format_version=2  reserved=0  page_size=4096
  catalog_root=2  freelist_head=0  freelist_count=0  next_table_id=2
  last_checkpoint_lsn=3  total_pages=4

wal/wal-000001.log（小端）
  @0      record_len=12340 magic=GWAL version=2 type=1(Commit)     txn=1 lsn=1 payload=12304 → 3 个脏页
  @12340  record_len= 4140 magic=GWAL version=2 type=1(Commit)     txn=2 lsn=2 payload= 4104 → 1 个脏页
  @16480  record_len=12340 magic=GWAL version=2 type=1(Commit)     txn=3 lsn=3 payload=12304 → 3 个脏页
  @28820  record_len= 4140 magic=GWAL version=2 type=2(Checkpoint) txn=0 lsn=3 payload= 4104 → meta 后像

  → 一个自动提交写事务 = 一条 Commit 记录 + 只含脏页后像（txn1 建表 3 页、
    txn2 多行 INSERT 1 页、txn3 建索引 3 页），无全库快照；检查点记录只带 meta 后像。
```

同目录**另起进程**重新 `Database::open` 后：3 行全部可见
（`[[1,'a',1],[2,'b',2],[3,'b',3]]`，`ExecStats{pages_read:1,rows_visited:3,rows_returned:3}`），
二级索引仍走 `IndexScan`；写入进程内的索引查询 `SELECT id, tag FROM probe WHERE tag='b'
ORDER BY id` 返回 `[[2,'b'],[3,'b']]`、`ExecStats{pages_read:3,rows_visited:2,rows_returned:2}`，
`EXPLAIN` 文本为 `Project exprs=[s0.c0] | Filter predicate=(s0.c1 = 'b') |
IndexScan table=probe index=probe_tag start=Included(0x046200)
end=Excluded(0x046201) columns=[0, 1]`；重复主键报
`primary key violation on probe: duplicate key BigInt(2)`；违反 CHECK 的 INSERT 报
`CHECK violation on probe: qty>=0`，且两者**都没产生新 WAL 记录也没改数据页**
（报错后 `wal-000001.log` 仍 32,960 字节 / 4 条，`data.gdb` 仍 16,384 字节）。

额外一个探针（`/tmp/gdbprobe2`）跨**三次进程重启 + 两次 `checkpoint()`**（建表与两行
→ checkpoint → 重启后读 2 行、再插一行、再 checkpoint → 再重启后读 3 行），全程无
`WalCorrupted`、无丢行（最后一次重启后 `wal/wal-000001.log` 为 28,900 字节）。

本基线（`56dc809`）另跑了两个体量探针（工作区外 `/tmp/gdblegacy`，仅公开 API）。
第一个用默认 `Config`（`wal_segment_bytes = 16 MiB`），逐条插入：

| 阶段 | `data.gdb` | `geekdb.lock` | `wal/` |
|---|---|---|---|
| `CREATE TABLE` + 1 行 `INSERT` | 12,288 B（3 页） | 0 B | `wal-000001.log` 16,480 B |
| + 1,999 行逐条 `INSERT` + `CREATE INDEX` | 323,584 B（79 页） | 0 B | 9,022,180 B（**仍只有 1 个段**） |
| `db.checkpoint()` 后 | 323,584 B（**不缩页**） | 0 B | 9,026,320 B（没轮转，因此无段可回收） |
| 关闭（drop `Session`/`Database`）后 | 323,584 B | 0 B | 9,026,320 B |

要点：每页 4,096 B 且 `data.gdb` 长度始终是 4,096 的整数倍；`geekdb.lock` 全程 0 字节
（只靠 `flock`，不写内容）；单行自动提交的 WAL 量级约 4.1 KB/行（记录头 32 B + 每个脏页
4,096 B 后像），2,000 行写的 WAL 比数据文件本身大得多。**默认配置下没超过 16 MiB 就不
轮转**，而 `delete_segments_below` 永不删当前段（`src/v1/wal_v1.rs:622-641`），所以上表的
“检查点后没删段”只是只有一个段，**不是**回收没接线的证据。

第二个探针把 `wal_segment_bytes` 配成下限 4,096 B，验证段回收在**门面级**确实已接线
（`src/v1/checkpoint.rs:339-342` 的第 4 阶段调用）：

- 建表 + 40 次插入后有 41 个段（`wal-000001.log` 12,340 B，`wal-000002..41.log` 各 4,140 B）；
  `db.checkpoint()` 后**只剩新当前段** `wal-000042.log`(4,140 B)，旧 41 段全部被 unlink。
- 再插 40 行 + 再 `checkpoint()` → 只剩 `wal-000083.log`；关闭后重新 `Database::open`，
  `SELECT id FROM t` 仍返回 **80 行**（回收后的目录可正常恢复）。
- 回收判定只看“非当前段 + 段内记录 `lsn ≤ checkpoint_lsn`”，并保留含本次边界 Checkpoint
  记录的段（`src/v1/wal_v1.rs:617-641`）；代码里**没有** `min_required_lsn`，也没有
  “活动读者”参与回收判定（`grep -rn min_required_lsn src/v1` → 0 命中），即回收与读者无关，
  安全性靠“当前段永不删 + 保留边界段 + 第 4 阶段可重入”。所以 R03 的缺口在**阈值未实测**，
  不在回收接线。

两个探针都**只是开发侧体量观测**：不能当作 R03「100 MiB 基线更新一行 → 新增 WAL
< 1 MiB」、R01 峰值 RSS ≤ 128 MiB 或 R04 每边界 ≥20 种子的实测。

复现方式：在工作区外新建 cargo 包，`[dependencies] geekdb = { path = "<本仓库>" }`，
只用 `geekdb::v1::Database` / `Session::execute` / `Database::checkpoint` 公开 API 重复
上述语句序列，再用 `stat -c %s` 与 `python3` 的小端结构解析（`struct.unpack_from`，
页头 16B、记录头 32B）读字节。

页/记录级字节布局的回归由 `v1_pager::create_writes_a_valid_meta_page_and_restarts`、
`meta_validation_rejects_bad_format_fields`、`v1_wal::checksum_covers_bytes_4_to_len_minus_4`、
`bad_magic_rejected` 守住，因此上述观测**可复现**；但这**不等于** R01/R02/R03/R04 的
阈值已实测，也不是 `spec/v1/acceptance-map.md` 要求的独立验收入口。

**拒绝 v0.1 目录时到底写了什么（本轮返修，基线 `56dc809` 复验）**：旧版文档（含本文与
`README.md`、`docs/v1-storage.md`）把这条路径写成“不创建/不改动任何文件”或“不写任何 v1
文件”，对**门面级不成立**：

| 入口 | 返回 | 结果目录 | 不变项 |
|---|---|---|---|
| `geekdb::v1::Database::open`（门面） | `LegacyFormat` | `geekdb.lock`（**新建**，0 字节）+ `geekdb.wal` | `geekdb.wal` 内容/mtime 不变；**无** `data.gdb`、**无** `wal/` |
| `Pager::open_or_create_dir`（组件，本轮探针实测） | `LegacyFormat` | 只有 `geekdb.wal` | 不创建任何文件 |
| `detect_format`（组件，本轮探针实测） | `LegacyFormat` | 只有 `geekdb.wal` | 不创建任何文件 |
| `Database::open_with_config` + 非法 `Config`（对照组） | `InvalidConfig` | **空目录** | 不建 `geekdb.lock`/`data.gdb`/`wal/`：`config.validate()?` 在 `src/v1/mod.rs:90`，先于 `create_dir_all`（`:95`） |

代码依据：`src/v1/mod.rs:95-97` 依次执行 `create_dir_all` → `ProcessLock::acquire` →
`checkpoint::recover`；`ProcessLock::acquire` 用
`OpenOptions::new().read(true).write(true).create(true)` 打开 `geekdb.lock`
（`src/v1/pager.rs:485-490`）；格式判定在 `Pager::open_or_create_dir`
（`src/v1/pager.rs:228-242`，由 `Pager::open_or_create_dir`（`src/v1/pager.rs:299-305`）
在第 301 行调用，而后者由 `src/v1/checkpoint.rs:176` 调用）里报错，`wal/` 要到
`src/v1/checkpoint.rs:177` 才创建（门面自己的 `WalV1::open` 在 `src/v1/mod.rs:102`，更后）。
本轮探针（工作区外 `/tmp/gdblegacy`，仅调用公开 API，不入库；目录内只有一个 8 字节、
mtime 固定在 2020-01-01 的 `geekdb.wal`）分别走三种入口，实测：

- 门面 `Database::open` → `legacy v0.1 format: …/geekdb.wal exists but …/data.gdb is
  missing; v0.1 data is not read as v1`；事后目录 `geekdb.lock`(0) + `geekdb.wal`(8，
  mtime 不变)，无 `data.gdb`、无 `wal/`。
- `Pager::open_or_create_dir` 与 `detect_format` → 同一条 `LegacyFormat` 文本；事后目录
  **只有** `geekdb.wal`，无 `geekdb.lock`、无 `data.gdb`、无 `wal/`。
- 对照组（空目录）：`buffer_pool_bytes=4096` 与 `wal_segment_bytes=4095` 两次被拒
  （`invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096` /
  `invalid config: wal_segment_bytes must be >= 4096`）后目录仍为空；随后合法
  `Database::open` 成功并建出 `data.gdb`/`geekdb.lock`/`wal/`。
已入库用例与这不矛盾：`v1_transactions::open_rejects_legacy_without_touching_source`
（`tests/v1_transactions.rs:61-82`：断言 `geekdb.wal` 字节不变、无 `data.gdb`、无 `wal/`）与
`v1_public_api::legacy_v01_directory_is_refused_without_modification`（`tests/v1_public_api.rs:1162-1172`：
断言 `LegacyFormat`、无 `data.gdb`、`geekdb.wal` 仍在）**都不断言锁文件**（名字里的
“without touching source / without modification”指的是源数据）。
`v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`
（`tests/v1_pager.rs:353-371`）走的是**组件级** `detect_format` +
`Pager::open_or_create_dir`，断言的是「无 `data.gdb`、无 `wal/`、`geekdb.wal` 字节不变」；
本轮探针实测该路径确实**连 `geekdb.lock` 也没建**（目录只剩 `geekdb.wal`）。冻结契约 `spec/v1/api.md:58` 本身就把 open 顺序写成「独占锁 → 格式判定」，
`spec/v1/api.md:75` 对 `LegacyFormat` 写的“open 失败,不改动”指不改动已有 v0.1 数据，
不是“不建锁文件”。此更正**不改变 R16 的未验证状态**。

### 1.8 已知缺陷与未闭合口径（本轮保留，不改代码）

1. **v0.1 引擎不拒绝 v1 目录（跨版本隔离缺口，R16 相关）。**
   - 触发：对已存在 v1 库（含 `data.gdb`）的目录调用 legacy 入口
     （`target/debug/geekdb --data-dir <v1 目录>`，或 `geekdb::Database::open`）；
     legacy 不持 `geekdb.lock`（本轮 grep：`src/engine.rs`/`src/wal.rs`/`src/storage.rs`/
     `src/main.rs`/`src/lib.rs` 内 `geekdb.lock|flock|LOCK_FILE_NAME` 0 命中），因此可与 v1 进程同时打开同一目录。
   - 实际（本轮在基线 `56dc809` 复跑）：legacy open 成功；`SELECT * FROM probe` 报 `unknown table: probe`
     （看不到 v1 表）；随后 `CREATE TABLE late` / `INSERT` 在同一目录另建
     `geekdb.wal`（本轮实测仍为 390 字节）并正常提交；v1 之后重开该目录时因 `data.gdb` 存在而
     **静默忽略** `geekdb.wal`，两套数据互不可见、互不报错。
   - 期望：`spec/v1/storage-format.md` 第 1 节 + R16「不得静默误读」→ 任一侧都应拒绝或
     明确告警；迁移只能通过显式 `geekdb migrate <v0_dir> <v1_dir>` 完成。
   - 现状：`src/v1/pager.rs:228 detect_format` 只被 v1 侧使用；`src/main.rs` 无任何 v1
     入口（grep 计数 0）。判定为**缺陷保留、未修**；临时约束是“一个数据目录只属于一个引擎
     版本”。
2. **没有 v1 CLI / 迁移 / 备份恢复入口**（C2/C3 未开始），R16 的文档-工具闭环无法完成。
3. **`Config::validate` 的门面级用例自 main `d7363bf` 起已存在**：
   `v1_public_api::config_validation_is_rejected_before_any_io`（`buffer_pool_bytes` 小于
   1 MiB / 非 4096 倍数、`wal_segment_bytes` < 4096 → `DbError::InvalidConfig`，且被拒的
   open 不留半建库）与 `defaults_match_the_frozen_config_table`；组件层旧证据仍在
   （`v1_buffer::capacity_must_be_at_least_256_pages` 断言 `BufferPool::new` 报
   `InvalidConfig`；`v1_wal.rs:429` 断言段大小报 `InvalidConfig`）。
   实现侧 `Database::open_with_config` 先 `config.validate()`（`src/v1/mod.rs:90`）、
   再 `create_dir_all`（`src/v1/mod.rs:95`），**因此非法配置是“先判定后 IO”，不会建
   `geekdb.lock`**（与上面 LegacyFormat 路径不同）；`checkpoint::recover` 也会调 `validate`
   （`src/v1/checkpoint.rs:170`）。仍缺的是**独立** QA 入口（`v1_api`）。
4. **B+Tree 无合并/再平衡**（`grep -n "merge" src/v1/btree.rs` → 0 命中）：大量删除后
   低占用页不会回收（仅整树 `free_tree` 与 freelist 重用），与 `spec/v1/btree.md` 的
   “非根页允许低占用”一致，但对 R02/R15 的页读取比例是长期风险，性能基线未测。
5. **阻塞算子不落盘**（`executor.rs:266` 注释明示 “deliberately does not spill”）：
   排序/分组/DISTINCT 共享的确定性工作区预算 = 配置的 `buffer_pool_bytes`（默认 8 MiB，
   `executor.rs:355,386`），超过即报 `ResourceLimit`，不是可恢复的大查询能力；调小池容量会
   同时收紧该预算（代码里没有独立的 1 MiB 工作区常量）。
6. **相关子查询与 `VALUES (SELECT ...)` 报 `Unsupported`**（由
   `v1_binder::correlated_and_values_subqueries_are_rejected_without_changing_data` 固定）；
   `OutputColumn` 契约只有 `{label, data_type: Option<DataType>}`（`spec/v1/sql.md:78`，
   实现一致 `src/v1/binder.rs:9-12`），推断不出的表达式 `data_type` 为 `None`
   （`src/v1/binder.rs:461-464`）；独立 QA 若要按 `spec/v1/independent-acceptance.md:370`
   同时断言 `data_type` 与值，需先确认聚合/表达式列的类型推断覆盖。
7. **进程中断 ≠ 真实掉电**：本轮崩溃证据全部是独立子进程 `SIGABRT`（6 边界 × 3 种子），
   长期声明必须保留在 README 与本文件中。

### 1.9 F-1 缺陷的落地状态

`docs/v1-storage-core-qa.md`（基线 `10031d4`）记录 2 个故意保留的 RED 用例，同一根因 F-1：
重启后 `WalV1::open` 的 `next_lsn` 从 1 起算 → 追加记录 lsn 倒退 → 下一次 `recover` 报
`WalCorrupted`，且重启后的显式 `run_checkpoint` 静默 no-op。

- 修复已合入：`123fb06`（`next_lsn_from_disk`，只读扫描不改动文件），调用点在
  `src/v1/wal_v1.rs` 的 `WalV1::open`。
- 本基线复跑：`wal_writer_lsn_continues_after_restart`、
  `checkpoint_after_restart_anchors_the_last_committed_lsn` 均通过，
  `cargo test --test v1_storage_core --features failpoints` → 22 passed / 0 failed（exit 0）。
- 该修复**只消除组件级证据**：R03/R04 的验收阈值仍未实测；QA 记录的原始数字按其自身基线
  保留，历史记录未被改写。

### 1.10 v1 轮剩余缺口（按依赖顺序）

1. **M1 收口**：交付 `src/bin/v1_load.rs`、`tests/v1_recovery.rs`（每边界 ≥ 20 固定种子，
   含 `v1_wal_mid_write`/`v1_wal_after_sync`/`v1_pager_mid_flush`/
   `v1_checkpoint_after_flush`/`after_publish`/`before_delete`）、
   `tests/v1_storage_acceptance.rs`（R01 RSS ≤ 128 MiB、R02 页读取 < 5%、R03 新增 WAL < 1 MiB，
   release 模式）；给出命令 + 退出码 + 实测值之前，M1 记「未验收」。
2. **M2 独立 QA**：`v1_session`/`v1_isolation`/`v1_concurrency`（R05/R06，需覆盖
   `DatabaseFaulted` 注入分支；`begin_read`/`ReadOnlyTransaction` 已由 main `d7363bf` 的
   `v1_public_api` 补上门面级用例，但仍未独立验收）、`v1_join`（R08）、
   `v1_aggregate`（R09）、`v1_explain`（R11），以及按 `spec/v1/independent-acceptance.md`
   从产品规格重做预期的 R07/R10 独立用例（现有同名目标由实现岗交付，不能替代）。
3. **M3 产品接入**：`tests/v1_api.rs` + `examples/orders_inventory.rs`（R12）；
   `geekdb v1` / `geekdb migrate` / `geekdb checkpoint` 与 `v1_cli`/`v1_release`（R16）；
   并修掉第 1.8 节第 1 条的 legacy 反向不拒绝缺陷。
4. **D1/D2/D3**：`tests/v1_diff_sql.rs`（R13，≥1000 固定种子 vs Python sqlite3）、
   `tests/v1_state_machine.rs` + `tests/v1_isolation_history.rs`（R14，≥10000 步）、
   `tests/v1_perf.rs` + `docs/v1/perf-baseline.md`（R15，release ≥3 轮，记 SHA/负载/p50/p95/
   RSS/体积）；随后发布验收与 M4 完整矩阵。**产品验收标记由编排器/控制器执行**，
   开发 Agent 不操作 main、不推送。
5. **文档侧长期口径**：隔离级别（serializable + 串行写者）、崩溃边界（进程中断非真实掉电）、
   格式版本（`GDB1`/v2、`GWAL`/v2）、单进程独占（`DatabaseBusy`）、v0.1 与新格式的关系
   （含第 1.8 节缺陷）必须与本文和 `README.md` 保持一致；R16 的正式交付物是 CLI +
   迁移 + 备份恢复实测，不是这些说明本身。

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

### 1.11 恢复子任务 7：最终文档验收与验证记录（任务分支 `task/7df10e13fc73`，交接 `75e70507a1eb`，起点 `d482681`）

本节是恢复子任务 1–6 之后的**最终文档验收轮**：统一 README、快速入门、API 示例、
格式/迁移、隔离/限制、备份恢复、性能基线与规格矩阵的链接、命令、证据与状态口径，
并逐条复现文档声称可运行的关键命令。**只改文档**（README.md、docs/v1/ 四份、本文件）；
`spec/`、`src/`、`tests/`、`Cargo.toml`、`Cargo.lock` 未改动
（`git diff a502bad HEAD -- spec/ src/ tests/ Cargo.toml Cargo.lock` 为空，已核）。
**R01–R16 没有任何一项被本轮标记验收**；冻结表状态列仍全部「未验证」，
最终产品验收（M4 完整矩阵 + 名单/退出码/SHA 核对）仍待集成控制器/编排器执行。

环境（实测）：Linux x86_64（kernel 6.14.0-37-generic），rustc/cargo 1.100.1，28 逻辑 CPU。
验证日期 2026-12-03。原始转录在仓库外 `/tmp/opencode/docverify-7df10e13fc73/`（不进 Git）。

#### 1.11.1 派单三条命令（真实退出码）

```sh
git diff --check                                # exit 0（无输出；文档修订后复检亦 exit 0）
cargo test --test v1_release --test v1_cli      # exit 101：error: no test target named `v1_release`
cargo run --example orders_inventory            # exit 0，输出 orders_inventory example OK
```

`v1_release`/`v1_cli` 冻结 QA 目标**仍不存在**（R16 缺口，未闭合，不以其它测试冒充）。

#### 1.11.2 构建与样例

```sh
cargo build --release                           # exit 0，5.30s，target/release/geekdb 1,934,928 字节
cargo run --example orders_inventory            # exit 0（debug）
```

样例覆盖：建表（PK/NOT NULL/UNIQUE/CHECK/REFERENCES + 索引）、prepare/bind 批量插入、
第二写者 `LockTimeout`、索引点查 pages_read=2 对全扫 26、三表 JOIN+GROUP BY 流式报表、
超卖 CHECK 拒绝 + ROLLBACK、关闭重开复核 + 显式 checkpoint。

#### 1.11.3 文档关键命令逐条复现（release 二进制，仓库外临时目录）

- **quickstart §1–§8、§10 + README §1.3/§1.4**（转录 `05-cli-walkthrough.log`，61 条命令）：
  建表/目录布局/xxd 页头、200 行事务导入、`--stats` pages_read=7、回滚 id=5 仍 35、
  多行 CHECK 违反整条回滚（COUNT 仍 200）、只读事务拒写、主键点查 2 页、
  二级索引 7→102→7 页（建/删索引驱动）、EXPLAIN IndexScan/Scan、
  SQL CHECKPOINT + `geekdb checkpoint`（data.gdb 49152 / wal 98640 字节，与文档一致）、
  事务内 CHECKPOINT 拒绝、v0.1→v1 迁移往返（含 UPDATE 后 'alice!'）、
  备份整目录拷贝可续写 / 只拷 data.gdb 丢 id=300（`(0 rows)`）、
  `--config` 合法/非法（exit 1）/未知键（exit 2）、§10 全部不支持语法错误文本、
  legacy CLI、`flock` 占锁 `DatabaseBusy`（exit 1）释放后可开（exit 0）——**逐条与文档一致**。
- **format-and-migration §2/§4/§5/§6/§7/§8**（转录 `06-fmt-repro.log`）：
  字节重建 data.gdb 36864 / wal 914220、crc 0x36175bd8、records {1:201, 2:2}、
  LegacyFormat 留 0 字节 geekdb.lock、`wal_segment_bytes=4096` 轮转 7 段→检查点后
  只剩 wal-000008.log 4140 B（**checkpoint 也须带 `--config wal_segment_bytes=4096`**，
  否则检查点记录并入当前段、剩 8280 B，两者均正确回收、重开 COUNT=6）、
  meta 比特翻转 / 版本 2→3 重算校验和 → PageCorrupted（exit 1）、
  v0.1 反向不拒绝 v1 目录缺陷复现（legacy CREATE exit 0、v1 不可见）、
  迁移 3 表 2002 行、源 md5 不变、四条拒绝 + 保留字预检（目标目录不创建）——**逐条一致**。
- **backup-recovery §2/§3/§4/§5/§8**（转录 `07-bk-repro.log`）：
  只拷 data.gdb 丢 id=300、整目录副本 201、重开 materialization（md5 改变）、
  空目录恢复（无锁文件可开、自动重建）、残尾截断 -100/-4140 丢末笔可续写、
  完整 WAL 记录损坏 / 缺段 / meta 页 / 叶页损坏明确失败（exit 1，md5 不变）、
  持锁 checkpoint 被拒、kill -9 autocommit（已提交前缀 278→279 可见、可续写）——**一致**。
  kill -9 显式事务探针因事务在 1s 内已提交、kill 落空（`No such process`），
  未提交不可见结论以确定性 `v1_recovery --features failpoints`（下）为准，不冒充手工 kill 实测。

#### 1.11.4 文档引用的 QA 目标（本轮实跑，均 exit 0）

```sh
cargo test --test v1_public_api --test v1_application --test cli   # 33 + 13 + 21 passed
cargo test --test v1_transactions                                  # 10 passed
cargo test --test v1_btree                                         # 13 passed
cargo test --test v1_planner                                       # 3 passed
cargo test --test v1_concurrency_acceptance                        # 16 passed（87.15s，R05/R06/R14）
cargo test --test v1_recovery --features failpoints                # 3 passed（40.86s，R04）
cargo test --test v1_sql_acceptance                                # 7 passed（R07–R13，含 r13 python3 3.12.3 差分）
```

这些是**实际存在的最近 QA 入口**，不是冻结字面命令的通过记录。
release 重负载冻结命令（`v1_storage_acceptance` ≈344s、`v1_perf --ignored` ≈152s、
`v1_resource_acceptance` ≈151s）本轮未复跑，沿用恢复子任务 1（README 第 6.2 节）与
子任务 6（perf-baseline 第 1–6 节，HEAD `9b383a7`）在**同一代码**上的已提交实测记录。

#### 1.11.5 静态检查与冻结完整性

```sh
grep -rn 'todo!\|unimplemented!\|TODO\|FIXME' src/   # 0 命中（exit 1）
grep -rn "USE INDEX" src/ tests/ spec/               # 0 命中（exit 1）
git diff --stat a502bad HEAD -- spec/ src/ tests/ Cargo.toml Cargo.lock   # 空
```

R01–R16 在 `spec/PRODUCT_REQUIREMENTS_V1.md` 与 `spec/v1/acceptance-map.md` 编号齐全
（各 16 项，无删/改号/标记不适用），acceptance-map 状态列全部「未验证」。

#### 1.11.6 剩余限制（如实，未闭合）

1. **13 个冻结字面 QA 目标仍不存在**（`v1_isolation`/`v1_concurrency`/`v1_session`/
   `v1_join`/`v1_aggregate`/`v1_explain`/`v1_query`/`v1_api`/`v1_cli`/`v1_release`/
   `v1_diff_sql`/`v1_state_machine`/`v1_isolation_history`，逐条 exit 101）；
   R01 负载驱动 `src/bin/v1_load.rs` 仍不存在。命名/载体偏差待控制器裁决（spec-matrix §18）。
2. **v0.1 引擎反向不拒绝 v1 目录**缺陷未修（R16「不得静默误读」缺口）；
   一个数据目录只属于一个引擎版本。
3. **进程中断 ≠ 真实掉电**：R04 全部证据是 failpoint abort / kill -9（page cache 存活）。
4. **`DatabaseFaulted` 无门面级 Io 注入用例**（代码级结论）。
5. 本轮**未运行 M4 完整矩阵**；release 重负载命令沿用同代码已提交记录（1.11.4）。
6. **R01–R16 未验收**：本轮是文档验收与命令复现，不是产品验收标记。

### 1.12 R17 任务记录：交互式 shell 与 `Database::table_names`（任务分支 `task/57282eb697bd`，2026-12-04）

新增需求 R17：不存在的文件（v1 数据目录）可直接创建，并可弹出类似 sqlite 的交互式
shell。交付范围：

- `src/cli/v1.rs`：`geekdb v1 <dir> -i/--shell` 交互式 shell；终端里无输入源时自动
  进入（原先是用法错误 exit 2，属 R17 明确替换的行为，无既有测试断言该分支）；
  语句逐行累积、在字符串字面量与 `--` 注释之外的 `;` 处执行（见 1.12.4 返修），
  错误报告后会话继续；点命令 `.help` / `.tables` /
  `.stats [on|off]` / `.checkpoint` / `.quit`/`.exit`。管道 stdin 不带 `-i` 的批式
  行为与退出码不变（`tests/v1_shell.rs` 有回归用例）。v0.1 默认引擎与
  `tests/cli.rs` 未触碰。
- `src/v1/mod.rs`：`Database::table_names(&self) -> Result<Vec<String>>`，只锁
  `shared.catalog`、复用 `CatalogCache::tables()` 返回排序表名；空库空 `Vec`；
  不改任何现有签名/错误变体/存储格式。
- 测试：`tests/v1_public_api.rs` +2 例（空库/缺失路径直建、建表排序、索引不计、
  DROP、多会话、跨线程 Arc、脚本 DDL+DML 一致性、失败 DDL 不变、事务
  COMMIT/ROLLBACK 与 SQL 可见性一致、重开持久）；新建 `tests/v1_shell.rs` 6 例
  （子进程真实二进制，管道 `--shell`；含批式契约回归与 `--explain` 冲突 exit 2）。
- 文档：README 第 1 节、docs/v1/quickstart.md 第 12 节（含逐字转录与
  `script` 伪终端 tty 自动进入实测）。

#### 1.12.1 api.md §1 附录草案（提交协调者确认，未私改冻结契约）

以下为拟追加到 `spec/v1/api.md` §1 `impl Database` 块的文本；**本任务未修改
`spec/v1/api.md`**，若未获批则 `table_names` 与 `.tables` 一并回退并上报：

```rust
pub fn table_names(&self) -> Result<Vec<String>>;
```

> `table_names` 返回当前 catalog 缓存中的表名，按字典序排列；空数据库返回空
> `Vec`。仅获取 `shared.catalog` 锁，与 SQL 绑定读取同一 `CatalogCache`
> （`tables()`），不新增错误变体、不改存储格式；已提交 DDL 提交后即可见，显式
> 事务内的未提交 DDL 遵循现有共享缓存/回滚语义（ROLLBACK 后回到已提交快照）。
> 当前实现恒返回 `Ok`（无 I/O 路径），`Result` 签名保留给错误分类演进。
> CLI `geekdb v1` 的 `.tables` 点命令（R17 交互式 shell）依赖本方法。

#### 1.12.2 真实验证命令与结果（2026-12-04，Linux x86_64，rustc/cargo 1.100.1，本工作区）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build` / `cargo build --release` | 0 / 0 | Finished，无新告警 |
| `cargo test --test v1_public_api` | 0 | 35 passed（原 33 + table_names 2 例），0 failed |
| `cargo test --test v1_shell` | 0 | 6 passed，0 failed |
| `cargo test --test cli`（v0.1 回归） | 0 | 21 passed，0 failed |
| `cargo test --test v1_catalog --test v1_transactions` | 0 | 17 + 10 passed，0 failed |
| `cargo check --all-targets` | 0 | 仅 `v1_storage_acceptance` 既有告警，新改文件 0 告警 |
| release 二进制 `--shell` 管道转录 | 0 | 见 quickstart.md 第 12 节（缺目录直建、`.tables` 排序、`'ann;'` 引号分号、`.checkpoint`） |
| release 二进制 tty 自动进入（`script -qec … /dev/null`） | 0 | 提示符出现、目录自动创建、`.tables` 正常（第 12 节转录） |

> 评审返修（1.12.4）后本表命令全部复跑并通过；`tests/v1_shell.rs` 由 6 例增至 7 例，
> 另加 `cargo test --bin geekdb` 的 3 例词法单测（数字以 1.12.4 为准）。

#### 1.12.3 剩余限制（如实）

1. tty 自动进入分支的仓库内自动化只有伪终端手工记录，`tests/v1_shell.rs` 走
   `-i` 强制路径（CI 无 tty）。
2. shell 每个条目执行一条语句；一行内多条 `;` 分隔语句报错（sqlite 支持多条），
   需多条时用 `--file`。
3. `.tables`/`table_names` 的附录文本尚待协调者批准（1.12.1）；批准前
   `spec/v1/api.md` 保持原样，公开表面与该契约存在一处已声明的未批增量。
4. 本任务只跑派单相关目标；完整矩阵仍归 M4。

#### 1.12.4 评审返修：shell 条目完成改为词法判定（2026-12-04，同分支）

评审结论 request_changes 的唯一实质缺陷（已复现）：`src/cli/v1.rs` 的条目完成判定
是 `buffer.trim_end().ends_with(';')`——只看行尾字符，不跟踪字符串/注释状态。触发
与预期：多行 TEXT 值中某行以 `;` 结尾（`INSERT INTO t VALUES (1, 'a;` 换行
`b');`）会被误判为条目结束，报两条 `unterminated string literal` 且该行从未插入；
语句中途 `--` 注释内的 `;`（`SELECT id -- pick;` 换行 `FROM t;`）会把一条合法语句
拆成两条错误。同一语句走 `-c` 批式路径正常，说明是 shell 自身的录入缺陷；sqlite3
（R17 的参照）只在字面量与注释之外的 `;` 处完成条目。首版
`docs/v1/quickstart.md` 第 12 节「`TEXT` 值内的 `;` 不影响判定」的断言因此被证伪。

修复（只动 `src/cli/v1.rs` 与文档，无签名/错误变体/存储格式变更）：

- 新增 `statement_terminator()`：按内核 tokenizer（`src/v1/parser.rs`）同一套词法
  扫描缓冲，`'…'`（`''` 为转义引号、可跨行）与 `--`（到行尾）内的 `;` 不计；条目在
  最后一个顶层 `;` 处结束，`;` 之后只允许空白或整段注释（`SELECT 1; -- done` 立即
  执行，`SELECT 1; '未闭合` 继续等待续行）。未闭合字面量随 EOF 丢弃、exit 0。
- `interactive()` 相应调整：续行按原样入缓冲（不再 `trim`），因此多行 TEXT 值里的
  空行与缩进保真；裸 `;` 仍是 no-op。首行仍去空白，点命令判定不变。
- 文档：模块注释、`V1_USAGE`、`.help` 文本、README 第 1 节、
  `docs/v1/quickstart.md` 12.1（含返修前后逐字转录）同步为词法口径，原断言已更正。
- 测试：`tests/v1_shell.rs` 新增
  `semicolon_inside_literal_or_comment_does_not_split_the_entry`（评审两条反例 +
  空行/缩进/`''` 转义 + 与 `-c` 批式路径取值一致）；`src/cli/v1.rs` 新增 3 例
  `statement_terminator` 词法单测。历史 6 例、批式契约与 v0.1 回归未动。

真实验证命令与结果（2026-12-04，Linux x86_64，rustc/cargo 1.100.1，本工作区）：

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build` / `cargo build --release` | 0 / 0 | Finished，无新告警 |
| `cargo test --bin geekdb` | 0 | 3 passed（`cli::v1::shell_completion_tests`），0 failed |
| `cargo test --test v1_shell` | 0 | 7 passed（含新增反例回归），0 failed |
| `cargo test --test v1_public_api` | 0 | 35 passed，0 failed（R17 库侧无回归） |
| `cargo test --test cli`（v0.1 回归） | 0 | 21 passed，0 failed |
| `cargo test --test v1_catalog --test v1_transactions` | 0 | 17 + 10 passed，0 failed |
| `cargo check --all-targets` | 0 | 仅 `tests/v1_storage_acceptance.rs`、`tests/v1_recovery.rs` 既有告警；改动文件 0 告警 |
| 反例复现/修复对照（debug 返修前 → release 返修后） | 0 | 见 quickstart.md 12.1 转录：返修前 4 条 `error: statement:` 且 `(0 rows)`，返修后一次插入、一次查询 |

返修后剩余限制：条目一次一条语句（限制 2）与 tty 分支只有伪终端记录（限制 1）不变；
新增记录——`;` 之后的非注释文本会让条目继续等待下一个顶层 `;`，届时按「一条语句」
规则报语法错误（不静默拆分为两条）。

### 1.13 R17 独立 `geekdb shell` 入口（任务分支 `task/44453849fe9e`，2026-12-04）

在 1.12 的 `geekdb v1 ... -i/--shell` 之外，R17 追加独立子命令
`geekdb shell <data_dir> [--config k=v] [--stats]`。交付范围：

- 新建 `src/cli/shell.rs`：只走公开 `Session::execute`/`query`/`execute_script`，
  输出复用 `print_grid`/`write_outcome` 与既有 outcome 文案。缺目录由
  `Database::open_with_config` 自动创建；已存在的普通文件在打开前明确拒绝
  （不覆盖）；v0.1 目录报 `LegacyFormat`；第二进程报 `DatabaseBusy`（均 exit 1）。
- 行式循环：顶层 `;` 逐条执行，字符串 `'…'`（`''` 转义）与 `--` 注释内的 `;`
  不结束语句，支持多行续行；一行多个顶层 `;` 也逐条执行。TTY 显示横幅与
  `geekdb> `/`   ...> ` 提示符，管道无横幅/提示符但语句、点命令与退出码一致。
- 点命令：`.help`、`.tables`（`Database::table_names()`）、`.read FILE`
  （`Session::execute_script`，逐条渲染结果）、`.quit`/`.exit`。语句/点命令失败
  打印 `error:` + 可选 `note:` 到 stderr 后继续；任一失败 exit 1、全成功 exit 0、
  用法错误 exit 2；EOF/`.quit`/`.exit` 正常退出并回滚未提交事务。
- `src/cli/mod.rs` 声明 `shell` 模块并新增只带退出码的 `CliError::reported`
  （main 对空 message 不额外打印）；`src/main.rs` 追加 `shell` 分发并同步未知
  子命令提示；`src/cli/legacy.rs` 的 `USAGE` 与 `src/cli/v1.rs` 的 `V1_USAGE`
  仅追加 `geekdb shell <data_dir> ...` 一行。v0.1 前端行为与 `tests/cli.rs`
  断言零改动。未新增依赖。
- 测试：`tests/v1_shell.rs` 原 7 例保留，新增 8 例子进程用例（自动创建+跨进程
  重启持久、多行与字符串/注释内分号、单行多语句、点命令与 `.read`、错误继续与
  三种退出码、EOF 回滚重开、普通文件/v0.1 目录/第二进程拒绝、帮助文本）；
  `src/cli/shell.rs` 新增 5 例单测（点命令切分、词法分号、尾随注释、单行多语句、reported）。

真实验证命令与结果（2026-12-04，Linux x86_64，rustc/cargo 1.100.1，本工作区）：

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build --release` | 0 | Finished，`target/release/geekdb` 可执行 |
| `cargo test --test v1_shell` | 0 | 15 passed，0 failed（原 7 + 新增 8） |
| `cargo test --bin geekdb` | 0 | 8 passed（`cli::shell` 5 + `cli::v1` 3），0 failed |
| `cargo test --test cli`（v0.1 回归） | 0 | 21 passed，0 failed，断言未改 |
| `cargo check --all-targets` | 0 | 仅 `v1_storage_acceptance`/`v1_recovery` 既有告警；改动文件无告警 |
| release `geekdb shell` 管道成功/错误/拒绝转录 | 0 / 1 | 见 [docs/v1/quickstart.md](v1/quickstart.md) 第 13 节：缺目录直建、`--stats`、`.read`、一行多语句、错误 exit 1、普通文件/legacy/用法错误 exit 1/1/2 |
| release 伪终端（`script -qec ... /dev/null`） | 0 | 横幅与 `geekdb> ` 提示符出现，`.tables` 正常；转录同第 13 节 |

剩余限制（如实）：

1. `.read FILE` 走 `execute_script` 的批式契约：整份语法错误时零执行；执行期首错
   停止，之前语句保持生效（与 `--file` 一致），失败前已成功语句的结果不回显。
2. 仓库内自动化通过管道驱动；TTY 横幅/提示符分支用 `script` 伪终端实测记录，
   CI 不依赖 pty。
3. 独立 shell 仍是单进程调试入口：单进程独占 flock、无网络/跨进程多写者；完整
   产品验收状态仍以 `spec/v1/acceptance-map.md` 为准，本记录不是 R01–R16 验收。

### 1.14 R17 派单核对：`geekdb v1` tty 分支接入「同一 shell 循环」（任务分支 `task/e42a61791d41`，2026-12-04，未获批 → 按派单取消实现）

派单内容：把 `src/cli/v1.rs`「无输入源且 stdin 为终端」分支由
`CliError::usage`（exit 2）改为调用任务 2（`src/cli/shell.rs`）的同一 shell 循环；
`-c`/`--file`/`--explain`/管道 stdin/空 stdin no-op 的行为与退出码完全不变；同步
`V1_USAGE`；起草 `spec/v1/api.md` §3 附录提交协调者确认；**仅在确认获批后实施**，
「未获批则取消本任务，不影响任务 2 交付」。

核对结论（两条，均在本工作区实测，见 1.14.4）：

1. **派单前提已过时。** 该分支在 main 上（`ddfd222`，记录见 1.12）早已不是 usage
   exit 2：`src/cli/v1.rs:147-153` 在 `inputs.is_empty() && explain.is_none() &&
   !shell` 且 `io::stdin().is_terminal()` 时置 `opts.shell = true`，落到
   `src/cli/v1.rs::interactive()`，正常退出 exit 0。伪终端实测（无输入源、stdin 为
   tty）显示 `geekdb> ` 提示符、缺目录直接创建（`data.gdb`/`geekdb.lock`/`wal`）、
   exit 0。`grep -n "CliError::usage" src/cli/v1.rs` 的 12 处命中全在参数解析阶段
   （1.14.1），与 tty 分支无关。因此 R17「不存在的文件可直接创建 + 弹出类似 sqlite
   的交互式 shell」在 tty 与 `-i/--shell` 两条路径上当前均已成立、且有用例覆盖。
2. **派单剩下的增量只是「同一循环」这一条去重**，而它改变已文档化的 CLI 行为：
   当前 `geekdb v1 -i/--shell`（`v1.rs::interactive`）与 `geekdb shell`
   （`shell.rs::read_eval_loop`）是两份行循环实现，实测差异见 1.14.2（横幅、提示符
   条件、一行多语句、点命令集合、语句报错后的退出码 0 → 1）。把 v1 的 tty 分支改接
   到任务 2 的循环属于 `spec/v1/api.md` §3 冻结契约的用户可见变更，按 DEVELOPMENT_PLAN
   交付规则 2 与 `spec/v1/README.md`「先经协调者确认并改契约，再改实现」必须**先获批**；
   本工作区、`spec/`、`docs/` 与 git 历史中找不到任何批准记录（1.12.1 的
   `Database::table_names` §1 附录草案同样仍标注「待协调者批准」）。

**处置**：按派单「未获批则取消本任务」执行 —— `src/`、`spec/`、`tests/`
**零改动**（`git diff --name-only main` 为空），任务 2 的 `geekdb shell` 交付与
既有 15 例 `tests/v1_shell.rs` 用例不受影响；本节只留核对记录与 §3 附录草案
（1.14.3）供协调者裁决。派单要求的 `tests/v1_shell.rs` 追加管道回归用例随实现一并
延后（未动 tests/）；非 TTY 路径当前的不变性由既有
`piped_stdin_without_shell_keeps_the_batch_contract`、
`inputs_run_before_the_shell_and_explain_conflicts_exit_two` 与 1.14.4 的管道实测
共同证明。

#### 1.14.1 `src/cli/v1.rs` 现有 exit 2 分支（与 tty 分支无关）

`-c/--command/--execute` 空 SQL、`-f/--file` 空路径、`--stats` 带值、
`-i/--shell/--interactive` 带值、`--explain` 空 SQL、`--explain` 重复、未知选项、
`<data_dir>` 含 `=`、空 `<data_dir>`、`<data_dir>` 重复、缺 `<data_dir>`、
`--explain` 与 `-c`/`--file`/`-i`/stdin 冲突（`--explain cannot be combined`）。

#### 1.14.2 两份循环的实测差异（release 二进制，同一输入，1.14.4 转录）

| 观察点 | `geekdb v1 … -i/--shell`（`v1.rs::interactive`） | `geekdb shell`（`shell.rs::read_eval_loop`） |
|---|---|---|
| 横幅 | 无 | TTY 显示 `GeekDB v1 interactive shell (R17)`，管道不显示 |
| 提示符 | 一律显示（管道也显示） | 仅 TTY 显示 |
| 一行多个顶层 `;` | 整段作一条提交 → 1 条 `expected keyword FROM` | 逐条执行 → 2 条错误 |
| 语句报错后的退出码 | 0（`V1_USAGE`：shell 会话报完错仍 exit 0） | 1（`CliError::reported(1)`） |
| `.stats [on\|off]`、`.checkpoint` | 支持（`stats: off`、`checkpoint complete`） | `error: unknown dot command` |
| `.read FILE` | `error: unknown dot command` | 支持（走 `Session::execute_script`） |
| `Database::table_names` 出错 | `CliError::io` 中止会话并 exit 1 | 打印 `error:` 后继续，最终 exit 1 |
| 条目完成判定 | `v1.rs::statement_terminator`（取**最后一个**顶层 `;`，1.12.4 词法版） | `shell.rs::next_statement_terminator`（取**第一个**顶层 `;` 后循环，同一词法规则但允许一行多语句） |
| EOF 时未提交事务 | 依赖 `Session::drop` 回滚（`src/v1/session.rs:552-559`） | `read_eval_loop` 显式 `session.rollback()`（回滚失败计入 exit 1）；**净效果实测一致**：两边重开后 `COUNT(id)` 都是 0 |

> 若协调者批准统一，取向建议（本次**不**实现）：以 `read_eval_loop` 为唯一循环，
> 把「横幅/提示符开关、点命令集合、报错后退出码」作参数传入，使 v1 的 `-i/--shell`
> 逐项保持 1.12/1.12.4 已验收的行为（含 `.stats`/`.checkpoint` 与 exit 0），否则会与
> `docs/v1/quickstart.md` 第 12 节已记录的 exit 0 语义冲突。

#### 1.14.3 `spec/v1/api.md` §3 附录草案（提交协调者确认，本任务未改 `spec/`）

拟追加到 §3「CLI 与工具」末尾：

```text
- R17（交互式 shell）：`geekdb v1 <data_dir>` 无输入源且 stdin 为终端时直接进入
  sqlite 风格 shell，`-i/--shell` 在管道上强制进入；`geekdb shell <data_dir>` 是
  同一 shell 循环的独立入口。`<data_dir>` 缺失时由 `Database::open_with_config`
  直接创建（已存在的普通文件先拒绝、不覆盖；v0.1 目录 `LegacyFormat`；第二进程
  `DatabaseBusy`，均 exit 1）。
- 循环语义（两入口一致）：条目在字符串字面量（`''` 转义）与 `--` 注释之外的顶层
  `;` 处结束；顶层 `;` 之后的非注释文本按「一条语句」规则报语法错误；点命令
  `.help`、`.tables`、`.read FILE`、`.stats [on|off]`、`.checkpoint`、
  `.quit`/`.exit`；错误即时以 `error:` + 可选 `note:` 打到 stderr，会话继续。
- 退出码：全部成功 0；任一语句/点命令报错 1；EOF/`.quit` 且无错误 0，未提交事务
  回滚；用法错误 2。`-c`/`--file`/`--explain`/管道 stdin/空 stdin no-op 的既有行为
  与退出码不变（`tests/v1_shell.rs` 有回归用例）。
- 仅终端（`IsTerminal`）显示横幅与 `geekdb> `/`   ...> ` 提示符；管道输入无横幅
  无提示符，语句、点命令与退出码一致。
```

若协调者取向「保留两份循环」，则附录只保留第 1 条第一句与第 4 条，并在 1.14.2
表上注明差异为契约内容本身。

#### 1.14.4 真实验证命令与结果（2026-12-04，Linux x86_64，rustc/cargo 1.100.1，本工作区）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build` / `cargo build --release` | 0 / 0 | Finished，无新告警 |
| `cargo test --test v1_shell`（派单定向验证） | 0 | 15 passed，0 failed（未增删用例） |
| `cargo test --bin geekdb` | 0 | 8 passed（`cli::shell` 5 + `cli::v1` 词法 3） |
| `cargo test --test cli`（v0.1 回归） | 0 | 21 passed，0 failed，断言未改 |
| `cargo test --test v1_public_api` | 0 | 35 passed，0 failed |
| `cargo check --all-targets` | 0 | 仅 `v1_storage_acceptance`/`v1_recovery` 既有告警 |
| `T=$(mktemp -d); printf 'CREATE TABLE keep …;\n.quit\n' \| script -qec "./target/release/geekdb v1 $T/a" /dev/null`（stdin 为伪终端、无输入源） | 0 | 出现 `geekdb> `，`$T/a` 直接创建出 `data.gdb`/`geekdb.lock`/`wal`；语句报错后仍 exit 0，`.read` 报 unknown dot command，`.stats`/`.checkpoint` 可用 |
| `./target/release/geekdb v1 $T/null </dev/null` | 0 | 无输出（空 stdin no-op 不变），目录直建 |
| 同输入管道 `… geekdb v1 $T/b --shell` | 0 | 有提示符（非 TTY 也打印），一行多 `;` 只报 1 条语法错误 |
| 同输入管道 `… geekdb shell $T/c` | 1 | 无提示符，一行多 `;` 报 2 条语法错误，`.stats` 为 unknown dot command |
| `printf 'CREATE TABLE t (id BIGINT PRIMARY KEY);\n' \| … geekdb v1 $T/piped` | 0 | 输出 `table created`、无 `geekdb> `（非 TTY 批式路径不变） |
| `git diff --name-only main` | 0 | 空（实现取消，仅本文档与 quickstart 第 14 节） |

剩余限制（如实）：

1. 「同一 shell 循环」仍未获批，本任务未提交任何代码改动；`V1_USAGE` 与
   `docs/v1/quickstart.md` 第 12/13 节按现状描述，未改写。
2. tty 分支在 CI 内无 pty 自动化（沿用 1.12.3 限制 1），本次仍以 `script` 伪终端
   人工核对外观并如实记录，不等于真机终端验收。
3. 1.12.1 的 api.md §1 `table_names` 附录草案与本节 §3 附录草案都还等协调者裁决；
   批准前 `spec/v1/api.md` 与实现之间存在已声明的未批增量。



### 1.15 R17 文档任务：shell 用法章节与口径核对（任务分支 `task/8d0bae643977`，2026-12-04，HEAD `10f4ff9`）

派单：为 R17（「不存在的文件可以直接创建，可以弹出类似 sqlite 的交互式 shell」）补齐
用法文档——`README.md` 第 1.2 / 6 节、`docs/v1/quickstart.md` 的 shell 章节（入口用法、
点命令清单、多行/分号规则、退出码约定、「数据库是目录」的自动创建语义、限制清单），
并按「协调者已确认结果」处理 `spec/v1/api.md` §1/§3 附录。边界：不改 `src/`、`tests/`，
不改动 R01–R16 与冻结验收名单，不 merge、不 push。

#### 1.15.1 `spec/v1/api.md` 附录的处理结论：**未落稿**

- 核对动作：`grep -rn "R17\|table_names\|geekdb shell\|interactive" spec/v1/api.md` 无命中
  （exit 1）；`grep -rn "协调者" --include="*.md" .` 命中的全部是「待协调者确认/批准」
  （本文 1.12.1 / 1.14.3、`README.md` 第 1.2 节第 6 项、`docs/v1/quickstart.md` 第 14 节），
  **没有任何批准记录**；上一任务提交 `aef1274` 的说明亦写明「spec/、docs/ 与 git 历史中
  均无批准记录，故按派单未获批则取消实现执行」。
- 结论：派单口径「仅按协调者已确认结果落文字」= 已确认集合为空 → `spec/v1/api.md`
  **一字未改**（`git diff --name-only` 不含 `spec/`）。§1 `Database::table_names` 与
  §3 CLI/shell 两份附录草案继续留在本文 1.12.1 / 1.14.3 供协调者裁决。
- 替代落地：已实测的**现状**（不是契约条款、不是提议）写入用户文档——`README.md`
  第 1.2 节（入口表 + 目录语义 + 分号规则 + 退出码 + R17 限制清单）、
  `docs/v1/quickstart.md` 第 15 节（shell 参考汇总）、第 15.6 节（限制清单逐条带触发）、
  `docs/v1/api-examples.md` 第 15 节（`table_names()` 探针）、
  `docs/v1/isolation-and-limits.md` §8 新增 5 行、`docs/v1/spec-matrix.md` 第 20 节登记。

#### 1.15.2 本轮实测命令与结果（release 二进制，仓库外 `$D=$(mktemp -d)`）

`cargo build --release` → exit 0，`target/release/geekdb` **1,986,048** 字节
（2026-12-03 记录的 1,934,928 是 `1ca9d14`/`d482681` 基线值）。环境：Linux x86_64
（kernel `6.14.0-37-generic`）、rustc / cargo 1.100.1、28 逻辑 CPU。

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo test --test v1_shell`（派单定向验证） | 0 | 15 passed / 0 failed，0.08 s，用例未增删 |
| `cargo test --bin geekdb` | 0 | 8 passed（`cli::shell` 5 + `cli::v1` 词法 3），0.00 s |
| `cargo test --test cli`（v0.1 回归） | 0 | 21 passed / 0 failed，0.02 s |
| `cargo test --test v1_public_api` | 0 | 35 passed / 0 failed，1.17 s（含 `table_names` 2 例） |
| `bash /tmp/opencode/r17-docs-8d0bae643977/verify.sh` → `verify.log` | 0 | 23 个编号步骤（自动建目录/普通文件/v0.1/busy/点命令/分号/退出码/EOF 回滚/非法字符/`?`/伪终端/usage/`--stats`/`--config`），逐条 `exit=` 实录 |
| `printf '.quit\n' \| $BIN shell $D/a/nested/db` | 0 | 缺失多级目录直建：`data.gdb` 12,288 B、`wal/wal-000001.log` 16,480 B、`geekdb.lock` 0 B |
| `printf '.quit\n' \| $BIN v1 $D/v1auto -i` | 0 | 同上，且管道模式仍打印 `geekdb> ` |
| `printf '.quit\n' \| $BIN shell $D/afile` / `$BIN v1 $D/afile -i` | 1 / 1 | 普通文件拒开；`shell` 文案精确且 md5 前后一致（`73925dec…`），`v1 -i` 只报 `I/O error: File exists (os error 17)` |
| `printf '.quit\n' \| $BIN shell $D/legacy` | 1 | `legacy v0.1 format …`；`geekdb.wal` md5 不变（`878135f5…`），目录多出 0 字节 `geekdb.lock` |
| 后台持锁 + `printf '.quit\n' \| $BIN shell $D/busydb` / `v1 … -i` | 1 / 1 | `database busy: another process holds the exclusive lock` |
| `printf '.help\n.read $D/load.sql\n.tables\n' \| $BIN shell $D/dotdb` | 0 | `.read` 建表 + 插入 + `COUNT(id)=1`，`.tables` → `loaded` |
| `printf '.stats\n.checkpoint\n.read …\n.quit\n' \| $BIN shell` / `printf '.read …\n.quit\n' \| $BIN v1 -i` | 1 / 0 | 互不支持的点命令：入口 B 报错置 1，入口 A 报错仍 0 |
| `printf 'SELECT 1; SELECT 2;\n.quit\n'` → B / A | 1 / 0 | B 逐条执行 → 2 条 `expected keyword FROM`；A 整段一条 → 1 条 |
| 值内 `;`（多行 TEXT）、注释内 `;`、`it''s; fine`、尾随注释、裸 `;` | 0 | 15.4 规则全部复现；条目在顶层 `;` 处结束 |
| `printf 'BEGIN;\nINSERT INTO keep VALUES (99);\n' \| $BIN shell $D/err` 后重开 `SELECT COUNT(id)` | 0 / 0 | EOF 回滚未提交事务（仍 1 行）；`geekdb v1 -i` 同口径（`k` 表 `COUNT(id)`=0） |
| 未闭合字面量到 EOF | 0 | 条目丢弃、无报错，重开 `COUNT(id) FROM u` = 0 |
| 缺参 / 未知选项 / `--explain … -i` / `--config bogus=1` | 均 2 | 用法错误口径一致（`v1` 缺目录同样 2） |
| `--config buffer_pool_bytes=1024`（两入口） | 1 / 1 | `invalid config: … must be >= 1 MiB and a multiple of 4096`；`ls -d $D/cfg* \| wc -l` = 0（**不建目录**） |
| `$BIN shell $D/x --stats` / `$BIN v1 $D/y -i --stats` / 单独 `--config` | 0 | `--stats` 先打印 `config: buffer_pool_bytes=8388608 …` 行 + 每条语句后 `stats: pages_read=1 …`；`--config` 单独用不打印 |
| `printf 'SELECT\x1b[C 1;\n.quit\n' \| $BIN shell $D/esc` | 1 | `syntax error: illegal character: '\u{1b}'` → 无行编辑/历史/补全 |
| `printf 'SELECT id FROM q WHERE id = ?;\n.quit\n'` → B / A / `-c` | 1 / 0 / 1 | `parameter count mismatch: expected 1, found 0` → 无交互参数绑定 |
| `printf '…\n' \| script -qec "$BIN shell $D/tty1" /dev/null` | 0 | 伪终端：横幅 `GeekDB v1 interactive shell (R17)` + `geekdb> ` + 续行 `   ...> `，缺目录直建 |
| `printf '…\n' \| script -qec "$BIN v1 $D/tty2" /dev/null` | 0 | TTY 无输入源**自动进入** shell（仅提示符、无横幅），`.tables`/`.checkpoint` 可用 |
| `BEGIN;` + `CREATE TABLE pending_t` 后 `.tables`（入口 B） | 0 | 列出 `committed_t` **与未提交的 `pending_t`**；`ROLLBACK;` 后只剩 `committed_t` |
| 库侧探针 `apiprobe` / `latchprobe`（path 依赖本仓库，`cargo run --release`） | 0 / 0 | `empty: []` → `["alpha","beta"]`（索引不在内）→ 事务内 `["alpha","beta","gamma"]` → 回滚后 `["alpha","beta"]` → `reopened: ["alpha"]`；`latchprobe`：事务窗口内另一会话 SQL 读取报 `lock timeout: bounded wait exceeded` |
| `$BIN shell`（缺参）/ `$BIN shell --help` / `$BIN --help` | 2 / 0 / 0 | usage 已含 `geekdb shell <data_dir> [--config k=v] [--stats]`（legacy 帮助第 9 行同） |
| `git status --porcelain src/ tests/ spec/ Cargo.toml Cargo.lock` | 0 | **空输出**：实现、测试、冻结契约与依赖清单零改动 |

转录与探针都在仓库外 `/tmp/opencode/r17-docs-8d0bae643977/`
（`verify.sh`、`verify.log`、`apiprobe/`），不进 Git；文档里引用的每条命令与退出码
均取自这些实录，无一条是推断。

#### 1.15.3 剩余限制（如实）

1. **真机终端未验证**：横幅/提示符/续行只有 `script(1)` 伪终端人工核对；CI 与
   `tests/v1_shell.rs` 15 例全部走管道，`TERM` 变体、窗口 resize、Ctrl-C/SIGINT
   行为仍无证据（`README.md` 第 1.2 节限制 4、`docs/v1/quickstart.md` 第 15.6 节）。
2. **两份 shell 循环仍未去重**（1.14 结论不变），文档只描述现状：入口 A 语句报错
   exit 0、入口 B exit 1；`.stats`/`.checkpoint` 仅 A、`.read` 仅 B。
3. **`spec/v1/api.md` §1/§3 附录草案仍待批准**，批准前契约正文与已发布实现之间存在
   已声明的未批增量（`table_names()` 与 CLI/shell 行为）。
4. **R17 无独立 QA 入口**：`tests/v1_shell.rs` 等全部是实现岗自测；R17 状态为
   **未验证**，且不在 `spec/v1/acceptance-map.md` 名单内（是否入册由协调者决定）。
5. `geekdb v1 <普通文件> -i` 的错误文案不如 `geekdb shell` 精确（`File exists (os error 17)`
   vs `path exists but is not a directory; refusing to overwrite it`）——本任务只记录，
   不改实现。
6. **R01–R16 与冻结验收名单未改动**：`spec/PRODUCT_REQUIREMENTS_V1.md`、
   `spec/v1/acceptance-map.md` 逐字节未变；`docs/v1/spec-matrix.md` 第 0/19 节的
   16 项映射与「状态全未验证」口径不变（R17 单列第 20 节）。

---

## 第二部分：v0.1 历史进度记录（原样保留）

> 以下正文自 v0.1 的 DOC/RELEASE 文档任务交付后未作改动。“文档基线 `c7b1b1a`”“尚未合入 main”
> 等表述是当时的记录：`c7b1b1a` 现已被集成控制器并入 main（当前 main 为第一部分的
> `56dc809`），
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
