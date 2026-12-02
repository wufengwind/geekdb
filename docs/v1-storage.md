# GeekDB v1 存储层：设计与使用说明

- 适用基线：本文正文为 main `53760ed`（2026-12-02，含 `123fb06` 的 WAL 取号修复）；
  **当前基线已推到 main `56dc809`**（= `5e15d74` + main `d7363bf` 的
  `tests/v1_public_api.rs`），差异一律先读下面第 0 节时效说明。
- 契约依据（冻结，字节级定义以契约为准，本文只作导读，不复制全部字段）：
  `spec/v1/storage-format.md`、`spec/v1/btree.md`、`spec/v1/wal-checkpoint.md`、
  `spec/v1/transactions.md`；产品要求 `spec/PRODUCT_REQUIREMENTS_V1.md` R01–R16；
  验收名单 `spec/v1/acceptance-map.md`、`spec/v1/independent-acceptance.md`。
- 本文口径：**只描述已合入 `src/v1/` 的模块与已实际执行的验证记录**（第 8 节）。
  未实测的阈值一律写「未验证」，不当作通过。
- 时效提醒（本轮只追加，**不改写历史正文**）：第 0–10 节全部按 main `53760ed`
  基线编写，其中「门面仍是 `todo!("C1")`、`src/v1` 内 `todo!()` 共 36 处」以及
  「`tests/v1_recovery.rs`、`tests/v1_storage_acceptance.rs`、`src/bin/v1_load.rs` 均不存在」
  在当前任务分支 `task/23acf11a7a3e`（HEAD `1e6c58f`）已部分不再成立：
  `grep -rn "todo!\|unimplemented!" src/v1 | wc -l` → **0**，两个测试入口已交付；
  但 `src/bin/v1_load.rs` **仍不存在**，R01 负载子进程改为测试二进制自重执行。
  该入口偏差的逐条对照与实测见**第 11 节**；第 0–10 节的其余基线陈述本轮未逐项
  复核，留给后续文档/集成岗位更新。

## 0. 时效说明（先读这段；以下 0.1–10 节是基线 `53760ed` 的原始记录，未被重写）

> **本文第 0–10 节写于基线 `53760ed`，作为历史记录原样保留；其中关于骨架与门面
> 不可用的结论在当前基线 main `56dc809` 上已过期。**
>
> 基线 main `56dc809` 的实际状态（逐条命令与退出码见 [progress.md](progress.md) 第 1.4 节）：
>
> 1. 第 0.1 节第 1 条已不成立：`geekdb::v1::Database::{open, open_with_config, session,
>    checkpoint, config}` 已在 `4b44b65`、`9eb11cb` 接线实现；`src/v1/lock.rs`（B4）、
>    `catalog_v1.rs`（B1）、`planner.rs`/`executor.rs`（B5）、`binder.rs`（B3）、
>    `parser.rs`（B2）均已实现。本轮实测 `grep -rniE "todo|fixme|xxx" src/` → **0 命中**
>    （exit 1）——第 1.3 节列出的 `src/v1` 内 **36 处 `todo!()`** 已全部消除。
> 2. 第 1.2 节“已合入但不属于 M1 的 v1 模块”现在**属于**交付范围（已实现，仍未验收）。
> 3. 第 4 节的“当前唯一被验证过的用法是组件级装配”已不成立：`v1_executor`/`v1_grouping`/
>    `v1_subquery`/`v1_planner`/`v1_transactions` 全部从公开 `Database`/`Session` API 驱动
>    （合计 40 例）。第 4 节的组件级装配仍然有效（供测试与验收 harness 使用），但实现
>    侧应使用门面。
> 4. 第 2–6 节的存储语义（目录布局、格式版本、恢复算法、WAL 记录、资源上限、错误语义）
>    仍然成立；但第 7 节的 R07–R15 对照列已过期：实现已合入，**但没有任何一项通过
>    独立验收**——`v1_recovery`、`v1_storage_acceptance`、`v1_session`、`v1_isolation`、
>    `v1_concurrency`、`v1_join`、`v1_aggregate`、`v1_explain`、`v1_api`、`v1_cli`、
>    `v1_release`、`v1_perf`、`v1_diff_sql`、`v1_state_machine`、`v1_isolation_history`
>    仍不存在（本轮逐条执行，均 exit 101）。
> 5. 第 9 节 F-1 已修复（`123fb06`），本基线 `v1_storage_core --features failpoints` →
>    22 passed / 0 failed。
> 6. 第 10 节“剩余缺口”：第 1–3 项（B1 catalog、B2/B3 parser+binder、B4 lock+session、
>    B5 planner+executor）**已交付实现并有开发自测**；第 4 项（C1 门面）实现已接线，但
>    `v1_api` 与样例仍缺失；第 5 项（C2/C3 CLI、migrate、备份恢复）与第 6 项（D1–D3 性能、
>    发布、产品验收）**未开始**。
> 7. 新增口径（已实测）：v1 打开只含 v0.1 `geekdb.wal` 的目录会报 `LegacyFormat`，
>    但**副作用分两级**：门面级 `Database::open` 不建 `data.gdb`、不建 `wal/`、
>    `geekdb.wal` 不变，但**会留下 0 字节 `geekdb.lock`**（取锁在格式判定之前）；
>    只有组件级 `detect_format` / `Pager::open_or_create_dir` 才不建任何文件（第 2 节）。
>    **反向不成立**：v0.1 引擎/CLI 不识别 v1 目录，会在同一目录另建
>    `geekdb.wal` 各写各的，且不持 `geekdb.lock`。详见
>    [progress.md](progress.md) 第 1.7 / 1.8 节。
> 8. 2026-08-03 文档返修（基线 main `56dc809`）：除上述第 7 条的副作用分级更正外，
>    本轮实测计数已变化——`cargo test` → **527 passed / 0 failed**、
>    `cargo test --features failpoints` → **548 passed / 0 failed**（v1 集成目标 18 个 /
>    cargo 计数 347，含 main `d7363bf` 新增的 `v1_public_api` 33 例；v0.1 回归 180/191）。
>    本基线 `src/`、`Cargo.toml`、`spec/` 与 `5e15d74` 逐字节一致
>    （`git diff --name-only 5e15d74 56dc809 -- src/ Cargo.toml Cargo.lock spec/` 为空），
>    因此本文正文（第 1–10 节）的字节级与行为结论仍成立。**但这些只是开发侧证据：
>    R01–R16 仍然没有任何一项通过独立验收**（上述 16 个入口在本基线仍全部 exit 101，
>    `tests/v1_public_api.rs` 不在验收矩阵名单内）。
>
> 当前完整进度、R01–R16 实测/未实测划分与剩余验收缺口一律以
> [docs/progress.md](progress.md) 第一部分与 [`README.md`](../README.md) 为准。

---

## 0.1 原文三句结论（基线 `53760ed` 的记录，未改动）

1. **v1 存储层还不是产品能力。** 产品入口 `geekdb::v1::Database::{open, open_with_config,
   session, checkpoint, config}` 仍是 `todo!("C1")`（`src/v1/mod.rs:81/85/89/93`，调用即
   panic）；`lock`（`src/v1/lock.rs`，5 处 `todo!("B4")`）、`session`（15 处）、
   `catalog_v1`（6 处）、`planner`（2 处）、`executor`（4 处）都是骨架。**应用目前无法
   通过公开 API 打开一个 v1 数据库**，也没有表、索引、约束、SQL 执行与并发会话。
2. **M1 存储基础尚未验收。** `spec/v1/acceptance-map.md` 的 M1 门禁要求
   `v1_pager / v1_buffer_pool / v1_keycode / v1_btree / v1_wal / v1_checkpoint /
   v1_recovery(failpoints) / v1_storage_acceptance` 全部通过；基线上
   `tests/v1_recovery.rs`、`tests/v1_storage_acceptance.rs`、`src/bin/v1_load.rs`
   **均不存在**，因此 R01、R02、R03、R04 的状态仍是「未验证」（第 7 节）。
   已交付的是**组件级 + 组件组合级**证据（`tests/v1_*.rs`、`tests/v1_storage_core.rs`）。
3. **完整产品（R01–R16）未验收，M2/M3/M4 未开始。** 本文任何一句“已实现”都不等于
   “已验收”，也不构成发布口径。v0.1 原型仍是唯一可从 CLI 实际使用的版本
   （见 `README.md` 与 `docs/progress.md` 第二部分）。

## 1. 已合入 / 未合入清单

### 1.1 已合入且生产路径无 `todo!()`（M1 相关）

| 模块 | 文件 | 合入提交 | 公开入口（节选） | 定向测试与本轮实测用例数 |
|---|---|---|---|---|
| pager | `src/v1/pager.rs` | `c7c3453`、`a159f1f`（`v1_pager_mid_flush` 注入，故意不作用于 page 0） | `PAGE_SIZE/META_MAGIC/FORMAT_VERSION`、`page_checksum`、`Meta::{new,decode,encode}`、`detect_format`、`Pager::{create,open,open_or_create_dir,read_page,write_page,allocate_page,allocate_free_page,free_page,read_meta,write_meta,truncate,sync,page_count,durable_pages,set_durable_pages}`、`ProcessLock::acquire` | `cargo test --test v1_pager` → 8 passed |
| buffer_pool | `src/v1/buffer_pool.rs` | `04c9a38`、`749baa8`、`a955732` | `BufferPool::{new,capacity_pages,fetch,fetch_new,read,write,mark_dirty,release_owner,unpin,restore,drop_frame,dirty_of,flush_committed,stats,reset_stats,pager}`、`SharedPool`、`PoolStats` | `cargo test --test v1_buffer_pool` → 9 passed；`cargo test --test v1_buffer` → 9 passed（**同一套用例的两个目标名**：`tests/v1_buffer_pool.rs` 以 `include!("v1_buffer.rs")` 复用，勿重复计数） |
| keycode | `src/v1/keycode.rs` | `c147166` | `MAX_KEY_LEN`、`encode_key`、`decode_key` | `cargo test --test v1_keycode` → 9 passed |
| undo（两级前像 + 分配回滚） | `src/v1/undo.rs` | `749baa8`、`c7eee65` | `UndoLog::{new,begin_statement,capture,allocate,rollback_statement,rollback_txn,commit_clear}`（`free` 为 `pub(crate)`） | 无独立目标；由 `tests/v1_btree.rs` 的 `btree_statement_and_transaction_rollbacks_restore_whole_tree`、`undo_statement_*` 2 例与 `tests/v1_storage_core.rs` 覆盖 |
| btree | `src/v1/btree.rs` | `114d82b`、`2824409`、`f3bb8fa`、`31dad79` | `create_root`、`search`、`insert`、`delete`、`free_tree`、`range`、`Cursor::next` | `cargo test --test v1_btree` → 13 passed |
| wal_v1 | `src/v1/wal_v1.rs` | `9c37dc3`、`a51ffc9`、`85a38c5`、`d42aa0c`、`f03c31b`、`123fb06` | `WAL_MAGIC/WAL_VERSION/WAL_HEADER_LEN/MIN_RECORD_LEN`、`CommitRecord`、`CheckpointRecord`、`encode_record/decode_record`、`WalV1::{open,next_lsn,append_commit,append_checkpoint,scan,delete_segments_below,total_bytes}` | `cargo test --test v1_wal` → 69 passed；带 `--features failpoints` → 72 passed |
| checkpoint（四阶段 + recover 编排） | `src/v1/checkpoint.rs` | `a159f1f`、`c19164a`、`a955732` | `Recovered{pool,next_txn_id,next_lsn}`、`recover(data_dir, config)`、`run_checkpoint(pool, wal)` | `cargo test --test v1_checkpoint` → 9 passed；带 feature → 14 passed |
| M1 组件组合 QA | `tests/v1_storage_core.rs` + `docs/v1-storage-core-qa.md` | `10031d4`（QA）、`123fb06`（返修） | — | `cargo test --test v1_storage_core --features failpoints` → 22 passed / 0 failed；不带 feature → 20 passed |

注：`tests/v1_storage_core.rs` 文件头的注释仍写着「2 个 RED 用例」，那是其交付基线
`10031d4` 的事实；`123fb06` 修复实现后这两个用例在本基线已转绿（第 9 节）。历史数字保留在
`docs/v1-storage-core-qa.md`，未被改写。

### 1.2 已合入但不属于 M1 的 v1 模块

| 模块 | 提交 | 实测 | 说明 |
|---|---|---|---|
| `src/v1/parser.rs`（B2） | `d766edb` | `cargo test --test v1_parser` → 55 passed | 语法与 `?` 参数占位可用，但无 binder 之后的执行链路 |
| `src/v1/binder.rs`（B3） | `b8f049d` | `cargo test --test v1_binder` → 46 passed | 依赖 `catalog_v1` 的骨架类型；M2 验收（R07/R10）尚未执行 |
| `src/v1/ast.rs`、`src/v1/stats.rs` | `963a09b`（架构轮） | 随全量编译 | 纯数据结构，无 `todo!()` |

### 1.3 尚未合入（骨架，`src/v1` 内 `todo!()` 共 36 处）

| 文件 | `todo!()` 数 | 阻塞的验收项 |
|---|---|---|
| `src/v1/session.rs` | 15 | R05/R06/R12/R14（B4） |
| `src/v1/catalog_v1.rs` | 6 | R07 表结构/约束/`CREATE INDEX`（B1） |
| `src/v1/lock.rs`（`DbLatch`） | 5 | R05/R06 并发闩（B4）。`ProcessLock` 已在 pager 中实现并有互斥用例 |
| `src/v1/mod.rs`（`Database`/`Config` 门面） | 4 | R12/R16（C1） |
| `src/v1/executor.rs` | 4 | R08/R09/R11（B5） |
| `src/v1/planner.rs` | 2 | R11（B5） |

此外 `src/bin/v1_load.rs`（A1 派单里的 R01 负载驱动子进程）**未交付**，
`examples/` 目录不存在，`tests/v1_recovery.rs`、`tests/v1_storage_acceptance.rs`
等 M1/M2 验收入口也都不存在。

> 上段与「不存在」的表述是 **main `53760ed` 基线**的历史记录，未被改写。
> 当前任务分支已交付 `tests/v1_storage_acceptance.rs`、`tests/v1_recovery.rs`，
> 但 `src/bin/v1_load.rs` 在本分支**仍然不存在**——R01 的负载子进程改由测试二进制
> 自重执行承担。该入口偏差的完整记录与实测证据见第 11 节。

## 2. 落盘布局与格式

目录布局（`spec/v1/storage-format.md` 第 1 节；实现见 `src/v1/pager.rs:21-23` 常量与
`src/v1/wal_v1.rs:234-235` 的 `segment_path`）：

```
<data_dir>/
  geekdb.lock       进程独占锁（flock LOCK_EX|LOCK_NB，src/v1/pager.rs:485-491）；
                    门面级取锁在格式判定之前（src/v1/mod.rs:95-97），因此
                    LegacyFormat 失败路径也会留下这个 0 字节文件
  data.gdb          页式数据文件：4 KiB 定长页，page 0 为 meta
  wal/
    wal-000001.log  WAL 段，6 位十进制序号，从 1 开始，超过 wal_segment_bytes 轮转
```

- 页常量：`PAGE_SIZE = 4096`、`PageId = u32`、页类型 1=Meta 2=Free 3=Internal 4=Leaf
  5=Overflow、`META_MAGIC = 0x3142_4447`（`GDB1`）、`FORMAT_VERSION = 2`
  （`src/v1/pager.rs:8-23`）。WAL 侧 `WAL_VERSION = 2`、头 32 字节、最短记录 36 字节。
- 每页 16 字节公共头：`page_type / flags / reserved / page_lsn / checksum`；
  `read_page` 校验 checksum，不符报 `PageCorrupted`，`write_page` 重算 checksum
  （用例：`write_recomputes_checksum_and_read_validates_it`）。
- v0.1 目录**显式拒绝**：`detect_format`（`src/v1/pager.rs:228-242`，由
  `Pager::open_or_create_dir` `src/v1/pager.rs:299-305` 第 301 行调用）在只有 `geekdb.wal`
  而无 `data.gdb` 时报 `DbError::LegacyFormat`。
  **副作用分两级，写文档/做验收时不要混**：
  - 组件级（本文第 2 节描述的路径）：`detect_format` / `Pager::open_or_create_dir`
    不建、也不改动任何文件——基线 `56dc809` 探针实测：调用后目录**只剩** `geekdb.wal`，
    连 `geekdb.lock` 也没有。入库用例
    `v01_directory_is_explicitly_rejected_without_creating_v1_files`
    （`tests/v1_pager.rs:353-371`）走的正是这条路径，断言无 `data.gdb`、无 `wal/`、源字节不变。
  - 门面级 `geekdb::v1::Database::open`：`open_with_config` 先 `config.validate()`
    （`src/v1/mod.rs:90`），再 `create_dir_all` → `ProcessLock::acquire` →
    `checkpoint::recover`（`src/v1/mod.rs:95-97`），而 `ProcessLock::acquire` 用
    `OpenOptions::new().read(true).write(true).create(true)` 打开 `geekdb.lock`
    （`src/v1/pager.rs:485-490`），因此报 `LegacyFormat` 后**目录里已经有一个 0 字节的
    `geekdb.lock`**；仍然不会创建 `data.gdb`、不会创建 `wal/`
    （`src/v1/checkpoint.rs:176-177`，且 `WalV1::open` 在 `src/v1/mod.rs:102` 更后），
    `geekdb.wal` 的内容与 mtime 不变（本轮基线 `56dc809` 探针实测，见 progress.md 第 1.7 节）。
    已入库的门面级用例（**均不断言 `geekdb.lock`**）：
    `v1_transactions::open_rejects_legacy_without_touching_source`（`tests/v1_transactions.rs:61-82`：
    源字节不变 + 无 `data.gdb` + 无 `wal/`）、
    `v1_public_api::legacy_v01_directory_is_refused_without_modification`
    （`tests/v1_public_api.rs:1162-1172`：`LegacyFormat` + 无 `data.gdb` + `geekdb.wal` 仍存在）；`spec/v1/api.md:58` 写「独占锁 → 格式判定」、`spec/v1/api.md:75` 对 `LegacyFormat`
    写“open 失败,不改动”，都是指不改动已有 v0.1 数据。反例（非法 `Config`）则是在取锁**之前**被拒，不建任何文件。
  **migrate 工具尚未交付**（C2），因此 v0.1 数据目前没有可用的迁移路径。
- 页内布局、溢出链、freelist 语义等字节级细节只在契约里定义，本文不重复。

## 3. 恢复与检查点语义（已实现部分）

- `checkpoint::recover(data_dir, config)`（`src/v1/checkpoint.rs:169`）按
  `spec/v1/wal-checkpoint.md` 第 5 节编排：`Pager::open_or_create_dir`（含 v0.1 拒绝）→
  读 meta → `WalV1::scan`（a–f 判定，仅最后一段允许物理残尾，截尾回到完整记录边界）→
  按 `lsn > last_checkpoint_lsn` 做纯页级 redo → 采纳检查点/含 page 0 的提交后像 →
  返回 `Recovered { pool, next_txn_id, next_lsn }`。损坏（页 checksum、记录头、
  长度字段、非末段截断）一律显式失败，不静默猜测、不改动文件。
- `checkpoint::run_checkpoint(pool, wal)`（`src/v1/checkpoint.rs:298`）实现四阶段：
  A `flush_committed`（脏页刷盘）→ B `append_checkpoint`（发布锚点记录）→
  C 写 page 0 并 sync（随后 `refresh_resident` 刷新池内 page 0 帧，避免旧锚点被后续
  提交带回）→ D `delete_segments_below`（安全回收被覆盖段）。日志非空时
  `checkpoint_lsn = next_lsn - 1`；无提交可锚时是 no-op（合法的 `lsn ≥ 1` 约束）。
- 第 4 阶段在**门面级已接线**（`src/v1/checkpoint.rs:339-342` 调用
  `src/v1/wal_v1.rs:617-641`）：只删“非当前段且段内记录 `lsn ≤ checkpoint_lsn`”，
  保留含边界 Checkpoint 记录的段，当前段永不回收，代码里没有 `min_required_lsn`，
  回收判定与活动读者无关。基线 `56dc809` 探针（`wal_segment_bytes = 4096`）实测：
  40 次插入后 41 个段 → `Database::checkpoint()` 后只剩新当前段；再来 40 次插入 +
  检查点后只剩 `wal-000083.log`，关闭重开 80 行全在。默认 16 MiB 阈值下小工作集
  不轮转，因此看不到段被删（不是回收未实现）。仍**不等于** R03 的 WAL 字节阈值实测
  （见 `docs/progress.md` 第 1.7 节）。
- 故障注入点（`--features failpoints`，默认构建下 `GEEKDB_FAILPOINT` 无效）：
  `v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、
  `v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete`。
  这 6 个边界已由 `tests/v1_storage_core.rs` 以**独立子进程真实 SIGABRT**
  （6 注入点 × 3 固定 seed）驱动并通过；**每边界 ≥20 种子的完整矩阵属于
  `tests/v1_recovery.rs`，尚未交付 → R04 未验证**。

## 4. 当前唯一被验证过的用法：组件级装配

> 以下片段镜像 `tests/v1_storage_core.rs` 的 `Core` harness（真实可执行版本就是该测试，
> 复现命令见第 8 节）。它是**内部装配路径，不是产品 API**：`src/v1` 目前是 crate 公开模块，
> 但这些签名不在 `spec/v1/api.md` 的稳定 API 承诺范围内，C1 门面落地后可能收敛。

```rust
use geekdb::v1::btree;
use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::checkpoint::{recover, run_checkpoint};
use geekdb::v1::pager::Pager;
use geekdb::v1::undo::UndoLog;
use geekdb::v1::wal_v1::{CommitRecord, WalV1};
use geekdb::v1::Config;
use std::sync::{Arc, Mutex};

// 1) 新建：pager → 定容缓冲池 → WAL 写者
let pager = Pager::create(&dir.join("data.gdb"))?;
let pool = Arc::new(Mutex::new(BufferPool::new(pager, 256)?)); // ≥ 256 页 = 1 MiB
let mut wal = WalV1::open(dir, 16 * 1024 * 1024)?;

// 2) 事务内改动只发生在池里（no-steal），所有页改动都要经 UndoLog 记前像
let txn: u64 = 1;
let mut undo = UndoLog::new();
undo.begin_statement(&pool.lock().unwrap());
let mut root: u32 = 0;
let mut stats = Default::default();
btree::insert(&mut *pool.lock().unwrap(), &mut root, &key, &value, txn, &mut undo, &mut stats)?;

// 3) 提交顺序是契约冻结的（wal-checkpoint.md 第 2 节）：
//    编码脏页整页后像（写 page_lsn=lsn、重算 checksum）→ append_commit
//    （write_all → flush → sync_all）→ release_owner → set_durable_pages
let lsn = wal.next_lsn();
let ids = pool.lock().unwrap().dirty_of(txn);
let pages = /* 逐页 fetch+read 出整像，置 page_lsn，重算 checksum */;
wal.append_commit(&CommitRecord { txn_id: txn, lsn, pages })?;
// 之后 release_owner(id, lsn) 与 pager().set_durable_pages(page_count())
// （逐行代码见 tests/v1_storage_core.rs 的 Core::commit_result）

// 4) 检查点（显式；阈值触发由未来的 session/C1 负责）
run_checkpoint(&mut *pool.lock().unwrap(), &mut wal)?;

// 5) 重启：recover 编排 WAL 重放，再重新接上 WAL 写者
let recovered = recover(dir, &Config::default())?;
let mut wal = WalV1::open(dir, 16 * 1024 * 1024)?; // next_lsn 已从磁盘记录播种
let _ = (recovered.pool, recovered.next_txn_id, recovered.next_lsn);
```

尚未提供、也**不得对外宣称**的部分：多会话（`Session` 全部 `todo!`）、
`DbLatch` 读写闩、catalog/DDL/约束（表、索引、`CREATE/DROP`）、`prepare/bind/execute`、
流式 `Rows`、`EXPLAIN`、CLI v1 子命令、`examples/orders_inventory.rs`。

## 5. 使用约束（写代码前必须知道）

| 约束 | 出处 | 当前证据 |
|---|---|---|
| 缓冲池容量下限 256 页（1 MiB） | `src/v1/buffer_pool.rs:10-11,74-79` | 已测：`capacity_must_be_at_least_256_pages`（`tests/v1_buffer.rs`） |
| `Config` 层约束（`buffer_pool_bytes ≥ 1 MiB 且为 4096 倍数`、`wal_segment_bytes ≥ 4096`） | `src/v1/mod.rs:62-76`（`validate`；`Config`/`Default` 见 `:43-59`；`recover` 第 1 步调用，`src/v1/checkpoint.rs:170`） | **无定向用例断言 `Config::validate` 的拒绝分支 → 未验证**；仅 `WalV1::open(segment_bytes = 0)` 的 `InvalidConfig` 由 `tests/v1_wal.rs:429` 覆盖 |
| 池容量是硬上限：无可用帧时报 `ResourceLimit`，不扩容、不换出未提交页 | `src/v1/buffer_pool.rs:176-181` | 已测：`capacity_is_a_hard_bound_and_exhaustion_reports_resource_limit` |
| **no-steal**：未提交脏页既不写回数据文件也不可被驱逐 | `spec/v1/wal-checkpoint.md` 第 5 节 | 已测：`uncommitted_dirty_pages_are_never_written_or_evicted`、`uncommitted_pages_are_never_written_back_and_oversized_txns_are_bounded` |
| 单个事务的脏页工作集必须 ≤ 池容量；**大批量写入必须分批提交**（契约第 6 条） | `spec/v1/README.md` 第 2 节 | 组件级已按此驱动（超限得到有界 `ResourceLimit` 并可回滚续写）；**R01 的 256 MiB 载荷 / 8 MiB 池 / 128 MiB 峰值 RSS 阈值未实测** |
| 提交协议顺序不可变（后像编码 → WAL sync → 释放 owner → durable 高水位） | `spec/v1/wal-checkpoint.md` 第 2 节 | 由 `tests/v1_storage_core.rs` harness 驱动；**产品自身的提交编排要等 B4/C1 落地后由门面级测试复验** |
| 每次提交只序列化脏页，禁止整份 Catalog 序列化（R03） | `spec/v1/README.md` 第 2 节第 2 条 | 实现即为脏页后像；**100 MiB 基线更新一行 WAL < 1 MiB 的阈值未实测** |
| 单进程独占：第二进程 `ProcessLock::acquire` 失败报 `DatabaseBusy` | `src/v1/pager.rs:480-485` | 已测：`process_lock_is_exclusive_and_released_on_drop`（组件级）；**产品级 `Database::open` 接线未实现 → R06 第二进程拒绝未验证** |
| 隔离级别将声明为 serializable（串行写者），不实现 MVCC | `spec/v1/transactions.md` | 未实现（`DbLatch`/`Session` 为骨架）→ R05 未验证 |
| 进程中断验证 ≠ 真实掉电验证 | `DEVELOPMENT_PLAN.md` 验收节 | 所有中断用例都是 `std::process::abort()`，仍需在文档中如实声明 |

## 6. 错误语义（已合入部分）

| 情形 | 结果 | 用例 |
|---|---|---|
| 数据页 checksum / 页类型 / meta 版本不符 | `PageCorrupted`（带 page_id），不返回数据、不改文件 | `write_recomputes_checksum_and_read_validates_it`、`meta_validation_rejects_bad_format_fields`、`an_overwritten_data_page_fails_loudly_instead_of_serving_garbage`、`a_single_bit_flip_inside_a_page_is_detected_by_the_page_checksum` |
| WAL 残尾（仅最后一段） | 截到完整记录边界并 sync，只丢未确认那一条 | `a_torn_wal_tail_is_cut_at_the_record_boundary_and_only_the_unacked_commit_is_lost` |
| 记录长度/magic/校验和损坏、非末段截断 | `WalCorrupted`，不得伪装成截尾、不改文件 | `a_damaged_record_length_is_not_disguised_as_a_torn_tail`、`a_corrupted_magic_in_an_earlier_record_is_fatal_not_truncation` |
| 记录框架完好但页后像内部损坏 | 按 `PageCorrupted` 判定 | `a_damaged_page_image_in_a_valid_commit_record_is_page_corruption` |
| freelist 含越界项 → 丢弃；`freelist_count` 与链长不符 | `PageCorrupted`（`c19164a`） | `recover_rejects_out_of_range_freelist_count_mismatch` |
| 打开 v0.1 目录 | 组件级 `detect_format`/`Pager::open_or_create_dir` 报 `LegacyFormat` 且不建任何文件；**门面级 `Database::open` 同报 `LegacyFormat`，不建 `data.gdb`/`wal/`、`geekdb.wal` 不变，但会留下 0 字节 `geekdb.lock`** | `v01_directory_is_explicitly_rejected_without_creating_v1_files`（组件级）、`v1_transactions::open_rejects_legacy_without_touching_source`、`v1_public_api::legacy_v01_directory_is_refused_without_modification`（门面级） |
| 池无可用帧 | `ResourceLimit`（有界错误，不是崩溃、不扩容） | `capacity_is_a_hard_bound_and_exhaustion_reports_resource_limit`、`uncommitted_pages_are_never_written_back_and_oversized_txns_are_bounded` |
| 编码键超过 `MAX_KEY_LEN = 1024`（`src/v1/btree.rs:634`）、行值超过 `u32::MAX`（`src/v1/btree.rs:415`） | `ResourceLimit` | **未验证**：现有用例只用 ≤ 1024 字节的键（`tests/v1_keycode.rs:149-155` 只断言上限常量本身与 sane 输入不越界），没有触发超限分支的断言 |
| 第二进程抢锁 | `DatabaseBusy` | `process_lock_is_exclusive_and_released_on_drop` |

## 7. R01–R16 对照（基线 `53760ed` 的真实状态）

状态词按 `spec/v1/independent-acceptance.md` 第 1.7 节：**只有真实命令 + 退出码 + 阈值实测**
才能写「通过」，否则写「未验证」。**下表没有任何一项是通过的验收。**

| 编号 | 状态 | 已有组件级证据 | 还缺什么 |
|---|---|---|---|
| R01 有界内存页式存储 | 未验证 | 池定容/pin/clock 淘汰/no-steal（`v1_buffer*` 9 例、`v1_storage_core` 驱逐与超限用例） | `src/bin/v1_load.rs` + `tests/v1_storage_acceptance.rs`；256 MiB 载荷、8 MiB 池、峰值 RSS ≤ 128 MiB 的 release 实测 |
| R02 持久化 B+Tree 主键与二级索引 | 未验证 | 主键树查找/插入分裂/删除重用/范围/换根/重启一致（`v1_btree` 13 例 + 组合级） | `catalog_v1`（B1）与索引 DDL；10 万行主键查找 `pages_read` < 全表扫描 5% 的实测 |
| R03 增量 WAL + 检查点 + 安全回收 | 未验证 | 记录编码/分段/追加同步/扫描 a–f/段回收/四阶段/多轮检查点（`v1_wal` 69–72、`v1_checkpoint` 9–14、组合级 3 例） | `tests/v1_storage_acceptance.rs`：100 MiB 基线更新一行 WAL < 1 MiB 的实测 |
| R04 崩溃与损坏恢复 | 未验证 | 6 注入点 × 3 seed 真实子进程 abort + 损坏/截尾判定矩阵（`v1_storage_core`） | `tests/v1_recovery.rs`：每边界 ≥20 固定种子；并保留「非真实掉电」声明 |
| R05 并发会话与隔离 | 未验证 | 无（`Session`/`DbLatch` 骨架） | B4 + `v1_isolation`/`v1_concurrency` |
| R06 冲突与资源生命周期 | 未验证 | `ProcessLock` 组件级互斥 | B4 + 门面接线 |
| R07 表结构与约束 | 未验证 | 无（`catalog_v1` 骨架） | B1 + `v1_catalog`/`v1_constraints` |
| R08–R11 查询/分组/子查询/EXPLAIN | 未验证 | parser（55）、binder（46）已合入 | B5 + 各独立目标 |
| R12 嵌入式 API 与样例 | 未验证 | 无（门面 `todo!("C1")`） | C1/C2/C3 |
| R13 独立 SQL 差分 | 未验证 | 无 | B6（≥1000 固定种子 vs python sqlite3） |
| R14 状态机与并发历史 | 未验证 | 无 | B7（≥10000 步） |
| R15 性能与资源基线 | 未验证 | 无 | D1（release ≥3 轮实测） |
| R16 发布与文档 | 未验证 | v0.1 目录拒绝路径已实现并测（副作用分级见第 2 节与 `docs/progress.md` 第 1.7 节：门面级会留下 0 字节 `geekdb.lock`，不建 `data.gdb`/`wal/`，`geekdb.wal` 不变；组件级不建任何文件）；本文与 `docs/progress.md` 提供限制说明 | C2 migrate、CLI、备份流程实测、空目录全新构建；**v0.1 侧不拒绝 v1 目录的缺陷未修** |

## 8. 验证记录（本文实际执行的命令）

在 `53760ed` 上、Linux x86_64（kernel 6.14.0-37-generic）、rustc/cargo 1.100.1、
增量 debug 构建（未 `cargo clean`）逐条执行；退出码为 cargo 进程本身的退出码：

| 命令 | 结果 | 退出码 |
|---|---|---|
| `cargo test --test v1_pager` | 8 passed / 0 failed | 0 |
| `cargo test --test v1_buffer_pool` | 9 passed / 0 failed | 0 |
| `cargo test --test v1_buffer` | 9 passed / 0 failed（与上一行同一套用例） | 0 |
| `cargo test --test v1_keycode` | 9 passed / 0 failed | 0 |
| `cargo test --test v1_btree` | 13 passed / 0 failed | 0 |
| `cargo test --test v1_wal` | 69 passed / 0 failed | 0 |
| `cargo test --test v1_wal --features failpoints` | 72 passed / 0 failed | 0 |
| `cargo test --test v1_checkpoint` | 9 passed / 0 failed | 0 |
| `cargo test --test v1_checkpoint --features failpoints` | 14 passed / 0 failed | 0 |
| `cargo test --test v1_storage_core --features failpoints` | 22 passed / 0 failed | 0 |
| `cargo test --test v1_storage_core` | 20 passed / 0 failed | 0 |
| `cargo test --test v1_parser` | 55 passed / 0 failed | 0 |
| `cargo test --test v1_binder` | 46 passed / 0 failed | 0 |
| `cargo test`（全量，含 v0.1 历史回归） | 427 passed / 0 failed，其中 v0.1 目标合计 180 例（与 v0.1 记录一致，无退化） | 0 |
| `cargo test --features failpoints` | 448 passed / 0 failed，其中 v0.1 目标合计 191 例 | 0 |
| `cargo check --all-targets` / `--features failpoints` | clean，0 告警 | 0 / 0 |
| `grep -rn "todo!\|unimplemented!" src/v1 \| wc -l` | 36（全部集中在第 1.3 节的 6 个文件） | 0（`wc -l` 退出码；匹配行已由第 1.3 节逐文件列出） |
| `cargo test --test v1_recovery` | error: no test target named `v1_recovery` | **101** |
| `cargo test --release --test v1_storage_acceptance` | error: no test target named `v1_storage_acceptance` | **101** |

表中最后两行是本轮**实际执行并失败**的命令（不是跳过）：两个 M1 独立验收入口在基线上
不存在 → 退出码 101，因此 R01/R03/R04 的验收仍为「未验证」（R04 的完整矩阵入口
`tests/v1_recovery.rs` 同理）。
其余未执行的命令：R01/R02/R03 的 RSS / 字节阈值测量、任何 R05–R16 入口、以及
`cargo build --release`（本轮未跑，不作为证据）。本文没有引用任何未在此表出现的实测数字。

## 9. F-1（重启后 WAL 取号倒退）的落地状态

`docs/v1-storage-core-qa.md` 第 3 节记录的 F-1：`WalV1::open` 曾把 `next_lsn` 固定为 1，
导致重启后写者取号倒退、显式检查点静默 no-op。

- 修复：`123fb06` 新增只读的 `next_lsn_from_disk`（`src/v1/wal_v1.rs:315`），
  在 `WalV1::open`（`src/v1/wal_v1.rs:441`）里按「已有记录最大 lsn + 1」播种，
  且**不修改任何文件**；判定顺序与 `scan` 的 a–f 一致（仅最后一段允许物理残尾）。
- 验证（本基线实跑）：原 RED 的 `wal_writer_lsn_continues_after_restart` 与
  `checkpoint_after_restart_anchors_the_last_committed_lsn` 均通过；
  `cargo test --test v1_storage_core --features failpoints` → 22 passed / 0 failed，
  不带 feature → 20 passed；`cargo test --test v1_wal --features failpoints` → 72 passed。
- 说明：`recover` 的返回值 `Recovered.next_lsn` 仍是恢复结果，写者句柄由
  `WalV1::open` 自行从磁盘播种（QA 建议的另一种签名变更未采纳，属于实现岗位的内部选择，
  不构成契约改动）。

## 10. 剩余缺口（按依赖顺序）

1. A7/M1 独立存储验收：`tests/v1_storage_acceptance.rs`（R01/R02/R03 存储级、release、
   RSS 阈值）+ `src/bin/v1_load.rs` + `tests/v1_recovery.rs`（R04，每边界 ≥20 种子）。
   **在此之前 M1 不能标记通过。**
2. B1 `catalog_v1`（表/索引/约束的持久化与 DDL）→ R07、并补齐 R02 的二级索引部分。
3. B4 `lock` + `session`（事务状态机、提交编排、故障态）→ R05/R06，并把第 4 节的
   「测试侧提交协议」换成产品自身实现后复验。
4. B5 `planner` + `executor` → R08/R09/R10/R11；C1 门面 → R12；C2/C3 → CLI、migrate、样例。
5. B6/B7/D1/D2/D3 独立差分、状态机、性能与发布验收 → M4 才能谈产品验收。

## 11. R01 入口偏差：`src/bin/v1_load.rs` 不存在，负载子进程为测试二进制自重执行

> 本节用途：**只记录入口偏差 + 可复现证据，供集成控制器核对**。冻结的
> `spec/v1/acceptance-map.md`、`spec/v1/independent-acceptance.md` 与 R01–R16 一字未改，
> 本文也不主张任何验收状态。适用基线：任务分支 `task/23acf11a7a3e` HEAD `1e6c58f`。

### 11.1 冻结文档要求 vs 仓库实际

| 项 | 冻结文档原文（位置） | 仓库实际（`1e6c58f` 实测） |
|---|---|---|
| R01 测试入口 | 「测试入口:`tests/v1_storage_acceptance.rs` + `src/bin/v1_load.rs`」（`spec/v1/independent-acceptance.md:133`） | `tests/v1_storage_acceptance.rs` 存在；`src/bin/v1_load.rs` **不存在** |
| 负载驱动子进程 | 「负载驱动子进程为 `src/bin/v1_load.rs`」+「(仅做数据库操作;数据生成在测试父进程,R01 口径)」（`spec/v1/acceptance-map.md:9-10`）、R01 行 `:14` | 仓库无 `src/bin/` 目录：`ls src/bin` → `No such file or directory`；`git ls-files 'src/bin/*' \| wc -l` → `0`；`Cargo.toml` 无 `[[bin]]`/`path =` 条目，自动发现的唯一产品 bin 是 `src/main.rs`（v0.1 CLI `geekdb`） |

结论：按冻结字面入口，`src/bin/v1_load.rs` 无法作为子进程启动。R01 的实际负载驱动子进程
是**同一测试文件里的 `acc_bulk_child` 测试函数**——父进程把测试二进制自身 `exec` 出来，用
libtest 的 `--exact` 只跑该函数（self-exec / 自重执行）。

### 11.2 实际入口的精确位置（`1e6c58f` 行号）

| 角色 | 位置 |
|---|---|
| 父进程 spawn（`std::env::current_exe()` + `--exact <name> --nocapture`） | `tests/v1_storage_acceptance.rs:990`（`spawn_child`；`current_exe()` 在 `:991`） |
| 父进程装载驱动（入口名 `"acc_bulk_child"`、8 个 `GEEKDB_ACC_*` 环境变量、10 ms 采样线程、`GO` 批间门控） | `tests/v1_storage_acceptance.rs:1168`（`run_bulk_child`，入口名 `:1170`，`GO` 写出 `:1233`，峰值合成 `:1260`） |
| 子进程入口 `#[test] fn acc_bulk_child()` | `tests/v1_storage_acceptance.rs:1397` |
| 子进程主体 | `tests/v1_storage_acceptance.rs:1271`（`acc_bulk_child_body`） |
| R01 用例（父进程侧生成数据 + 阈值断言） | `tests/v1_storage_acceptance.rs:1402`（`write_lines(&batch_file, …)` `:1454`；RSS 阈值断言 `:1530`/`:1541`） |

派单/上一轮记录里引用的 `1392`（`acc_bulk_child`）、`1266`（`acc_bulk_child_body`）、
「`1162` 附近」（`run_bulk_child`）对应提交 `7f0bb1c`；其后 `5920e6d`（+2 行）与
`1e6c58f`（+3 行）使行号整体下移，函数与语义未变。

### 11.3 测量协议语义未变（偏差只在“子进程载体”，不在“口径”）

逐条对照 `spec/v1/independent-acceptance.md` R01（§3 数据与驱动、可证伪场景 1–4）：

1. **数据生成在父进程**：父进程用固定种子生成 180000 行 × 1500 字节 payload 的 900 条
   多行 INSERT，写到临时文件 `r01_batches.sql`（`write_lines`，`:1454`），并在父进程侧
   独立算出期望校验和。**子进程不参与生成**。
2. **子进程只做数据库操作，且不得整份读入载荷**：子进程 `BufReader::read_line` 逐行取
   SQL 执行（`:1305`），每批 ack 后阻塞等父进程写 `GO`（`:1320` ↔ `:1233`）；只做
   `open_with_config(8 MiB)`、`CREATE TABLE`、分批 INSERT，以及
   `WHERE id > ? ORDER BY id LIMIT 2000` 的 keyset 分页扫描并逐行校验 payload。
3. **只计被测子进程的 VmHWM**：父进程在子进程存活期间以 10 ms 轮询
   `/proc/<pid>/status` 的 `VmHWM`（`:1192` 起的采样线程），并与子进程自读值取较大者
   （`:1260`）；父进程内存不计入被测进程，用例并断言样本数 ≥ 20 否则视为测量不可信
   （`:1525`）。与场景 4 的差异（**如实记录，不掩盖**）：实现里子进程是在**每批之间**
   阻塞等父进程的 `GO`（控制管道），而不是“全部完成后额外阻塞一次等父进程读数”；
   最终峰值因此取自「父进程采样最大值」与「子进程在 `ACC-BATCH` / `ACC-SCAN` 行自报的
   `VmHWM`」两者较大值，仍满足「取较大者」且不会偏乐观（`VmHWM` 是单调高水位）。
4. **口径只会更严，不会放松**：子进程载体是 libtest 测试二进制而非专用 `v1_load` bin，
   其 `VmHWM` **额外包含 libtest 框架 + 测试二进制映像的常驻开销**，全部计入同一个
   `≤ 131072 KiB` 预算。实测该开销下限（未设 `GEEKDB_ACC_MODE` 的 no-op 模式）：
   `/usr/bin/time -v <test-bin> --exact acc_bulk_child --nocapture` →
   Maximum resident set size = **2804 / 2832 / 2840 KiB**（3 次）。因此替代入口不可能给出
   比 `src/bin/v1_load.rs` 更宽松的 RSS 读数。
5. **阈值常量仍来自规格，且判定不宽于规格**：`R01_MIN_USER_PAYLOAD_BYTES = 256 MiB`（`:61`）、
   `R01_BUFFER_POOL_BYTES = 8 MiB`（`:67`）、`R01_MAX_RSS_KIB = 128 * 1024`（`:70`）、
   行数 180000 / payload 1500 字节（`:63`/`:65`），未下调；RSS 判定用的是
   `peak_rss_kib < 131072`（`:1530`/`:1541`），比规格写的「≤ 131072 KiB」更严。
6. **其余字面差异**（同样不放宽阈值，但控制器核对时应知道）：场景 2 原文为
   `WHERE id > ? ORDER BY id LIMIT ?`，实现里游标 `id > ?` 走参数绑定，分页大小 2000
   以常量 `R01_KEYSET_PAGE_ROWS` 拼进 SQL（`:1340`），仍满足「分页大小固定且不得一次性
   收集所有行」；场景 1 的“多行 INSERT”以 `INSERT INTO … VALUES (…), (…)` 批量形式
   生成（父进程 `:1434-1451`）。

### 11.4 本分支实测（证明替代入口真实可执行，非纯文档声明）

机器：Linux `6.14.0-37-generic` x86_64，Intel i7-14700F，31 GiB RAM，rustc/cargo 1.100.1，
`--release` 构建。命令与退出码：

```sh
cargo test --release --test v1_storage_acceptance -- --exact acc_bulk_child --nocapture
# test acc_bulk_child ... ok → 1 passed / 0 failed / 0 ignored，exit 0（自重执行入口可解析）

cargo test --release --test v1_storage_acceptance -- --exact r01_larger_than_memory_bounded_buffer_pool --nocapture
# 1 passed / 0 failed / 0 ignored，exit 0，finished in 48.82s
```

该次运行的 `EVIDENCE` 原文（未删减）：

```
EVIDENCE R01 generated sql_file=273329047 bytes payload=270000000 bytes batches=900
EVIDENCE R01 rows=180000 user_payload=270000000 data.gdb=741937152 wal_segments=4 wal_total=53872500 pool=8MiB batches=900 keyset_pages=91 max_pages_read_per_page=179629 total_pages_read=8173395 peak_rss_kib=45620 (limit 131072 KiB, ratio 0.35) samples=2910 child_self_reported_kib=44420
```

- 子进程（load 阶段）峰值 RSS **45620 KiB < 131072 KiB**，样本 2910 个；重开扫描子进程同样
  在阈值内；`data.gdb = 741937152` 字节 ≫ 池 8 MiB；插入/扫描行数与父进程独立校验和一致。
- **状态不变**：`spec/v1/acceptance-map.md` 的 R01 状态列仍是「未验证」，本文不改为「通过」，
  也不写进冻结文件。上述数字是 QA 侧在本分支的单次实测，是否作为 R01 验收入口登记由
  独立评审 / 编排器决定。
- 同一 self-exec 模式也用于 `tests/v1_recovery.rs:371`（R04 崩溃矩阵的子进程载体）；R04 的
  冻结入口只列 `tests/v1_recovery.rs`，**不构成入口偏差**。
- **最终验收重跑（恢复子任务 4，HEAD `3cd1f77`）**：两条规定命令各重跑 2 次均 exit 0
  （`cargo test --release --test v1_storage_acceptance` → 10 passed / 0 failed / 0 ignored；
  `cargo test --test v1_recovery --features failpoints` → 3 passed / 0 failed / 0 ignored），
  R01 峰值 RSS 另取 3 个 `VmHWM` 样本：**45056 / 45816 / 45796 KiB**（样本数 2873 / 2896 /
  2897），全部 < 131072 KiB。原文与差异说明见 [`final-validation.md`](final-validation.md) 第 10 节；
  上面的单次记录按原样保留。

### 11.5 需要控制器裁决的两项

- 若要求字面满足冻结入口，需新增 `src/bin/v1_load.rs` 作为独立负载驱动 bin，并把
  `run_bulk_child` 的 `current_exe()` 换成 `env!("CARGO_BIN_EXE_v1_load")`。**本子任务未新增该
  文件**（仅记录偏差），避免在未获集成口径前改动已跑通的测量协议。
- 第 11.3 节第 3/6 条的两个字面差异（控制管道阻塞时机、`LIMIT` 以常量而非 `?` 传入）是否
  需要按冻结文本逐字对齐，同样由控制器给定口径；本节只做登记，未自行改动测试。
- 顺带观察（不属于本节结论）：`max_pages_read_per_page=179629`、`total_pages_read=8173395`
  说明 keyset 分页每页几乎重读整棵树；R01 阈值不涉及该比值，是否影响 R02/R11 的
  `pages_read` 口径应由对应子任务评估，此处只留证据、不做判定。
