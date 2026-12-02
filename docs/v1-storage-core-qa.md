# GeekDB v1 M1 存储内核组件组合 QA（tests/v1_storage_core.rs）

- 任务分支：`task/fef5f1bf95b5`
- 岗位：存储与恢复测试工程师（独立 QA，不修改被测实现）
- 被测对象：v1 内核组件组合 `pager` + `buffer_pool` + `btree` + `wal_v1` + `checkpoint`
  （+ `undo` / `keycode` / `stats`）。未调用 v0.1 旧存储（`src/storage.rs`、`src/wal.rs`
  引擎路径）充当内核。
- 测试文件：`tests/v1_storage_core.rs`（新增，22 个 `#[test]`，其中 1 个为 failpoint
  子进程入口）
- 定向验证命令：
  - `cargo test --test v1_storage_core --features failpoints`
  - `cargo test --test v1_storage_core`（不含 failpoint 中断组）
- 语义依据（冻结）：`spec/PRODUCT_REQUIREMENTS_V1.md` R02/R03/R04、
  `spec/v1/storage-format.md`、`spec/v1/btree.md`、`spec/v1/wal-checkpoint.md`
- 提交协议在测试侧按 `wal-checkpoint.md` §2 冻结顺序驱动（编码脏页整像 →
  `append_commit` → `release_owner` → `set_durable_pages`），因为会话/门面（B4/C1）
  尚未实现。**本文件通过只说明 M1 组件基础，不等于 R01–R16 产品验收。**

## 0. 时效说明（由后续文档任务追加，未改动本文任何原始记录）

- 本文第 1、2、3 节的数字属于 QA 交付基线 `10031d4`（当时 **20 passed / 2 failed**，
  F-1 证据保留），**作为历史记录原样保留**。
- 集成控制器随后合入了 F-1 的实现修复 `123fb06`（`WalV1::open` 从磁盘已有记录播种
  `next_lsn`，`src/v1/wal_v1.rs:315`/`:441`，只读不改动文件）。文档任务在当前 main
  `53760ed` 上重跑本文件第 5 节的三条命令，结果为：
  - `cargo test --test v1_storage_core --features failpoints` → **22 passed / 0 failed**（exit 0）
  - `cargo test --test v1_storage_core` → **20 passed / 0 failed**（exit 0）
  - 两个原 RED 用例 `wal_writer_lsn_continues_after_restart`、
    `checkpoint_after_restart_anchors_the_last_committed_lsn` 单独过滤运行均通过（exit 0）
- 因此：**在当前基线上没有已知 RED 用例**；`tests/v1_storage_core.rs` 文件头注释里的
  “2 个 RED 用例”已过期（测试文件不属文档任务范围，本轮未改动）。
- 该转绿**只说明 F-1 根因已修、组件组合级证据变绿**，不改变本文“通过只说明 M1 组件基础，
  不等于 R01–R16 产品验收”的结论：R01/R02/R03 的资源阈值与 R04 的“每边界 ≥ 20 固定种子”
  完整矩阵仍**未验证**（入口 `tests/v1_storage_acceptance.rs`、`tests/v1_recovery.rs`、
  `src/bin/v1_load.rs` 均不存在）。M1 状态与缺口清单见 [`v1-storage.md`](v1-storage.md)。

## 1. 结论

- 带 failpoints 特性：**20 passed / 2 failed**；不带：**18 passed / 2 failed**。
- 2 个失败用例是**故意保留的 RED 证据**（同一根因，见第 3 节 F-1），不是用例不稳定，
  也不是为了凑绿而放宽断言。其余 20 个用例全绿。
- 未修改 `src/` 任何文件；`cargo test --test v1_checkpoint` 仍为 9 passed（未回归）。

## 2. 用例与契约

| 组 | 用例 | 触发方式 | 期望（契约出处） | 结果 |
|---|---|---|---|---|
| 0 前提 | `the_encoded_key_order_matches_the_value_order` | 直接对 `keycode` 编码 | storage-format §6：字节序 == 值序、单 BIGINT 键 9 字节、`decode_key` 往返；钉住本文件 QA 模型的前提 | 通过 |
| 1 驱逐 | `qa_encoded_leaf_page_survives_eviction_and_reread_byte_identical` | 测试侧独立编码整页 → 写盘 → 驱逐 → 重读 | storage-format §5/§6：页内布局（`free_start=28+2n`、`content_start`、cell 指针、严格升序、内联/溢出描述符）与页头 checksum/page_lsn 逐字节保持 | 通过 |
| 1 驱逐 | `large_tree_stays_correct_after_clock_eviction_and_rereads_from_disk` | 900×1 KiB 行，池 256 页 → 强制 clock 淘汰 | R02/btree.md：驱逐后重读仍全树可读，审计与模型逐键等值，内部/叶子/溢出页计数一致 | 通过 |
| 2 no-steal | `uncommitted_pages_are_never_written_back_and_oversized_txns_are_bounded` | 单事务写 4 000×1000 B（> 池容量）后回滚 | wal-checkpoint §5「不得提前写未提交脏页」：已落盘页字节完全不变、追加页只允许零填充占位、有界 `ResourceLimit`（不得挂死/静默覆盖）、回滚后高水位复位且可续写 | 通过 |
| 3 重启 | `restart_replays_wal_commits_and_keeps_the_btree_identical_to_the_model` | 仅 WAL 重放（无检查点）后 `recover` | wal-checkpoint §5 第 3/6 步：全部提交可见、`next_lsn`/`next_txn_id` 续号、页图与模型一致 | 通过 |
| 3 重启 | `restart_combines_the_published_checkpoint_with_the_wal_tail` | 检查点 + WAL 尾巴混合恢复 | §4/§5：锚点前的记录不重放、锚点后的尾巴重放，重启后树与模型一致 | 通过 |
| 4 检查点 | `checkpoint_publishes_the_tree_and_reclaims_covered_segments` | 正常 A→B→C→D | §4 四阶段：meta 锚点发布、被覆盖段回收、段号无空洞 | 通过 |
| 4 检查点 | `repeated_checkpoints_keep_recovery_possible_every_round` | 多轮检查点 | R03「反复检查点」每轮都能恢复且状态不丢 | 通过 |
| 4 检查点 | `freed_pages_are_reused_across_restarts_instead_of_growing_the_file` | 删除 → 检查点 → 重启 → 重插 | R03 空间回收：文件高水位不随轮次增长，释放页被重用 | 通过 |
| 4 检查点 | `free_tree_returns_every_page_to_the_freelist_across_restart` | `free_tree` + 检查点 + 重启 | btree.md §1：根归 0、含溢出页在内的每个树页回到 freelist、类型计数自洽 | 通过 |
| 5 损坏 | `an_overwritten_data_page_fails_loudly_instead_of_serving_garbage` | 直接覆写 `data.gdb` 中一个完整错误页 | storage-format §5 / wal-checkpoint §5：`pager.read_page` 必须 `PageCorrupted`，重启后查询显式失败，不得静默返回垃圾或猜测数据 | 通过 |
| 5 损坏 | `a_single_bit_flip_inside_a_page_is_detected_by_the_page_checksum` | 单 bit 翻转 | 同上：页 checksum 必须命中，且不因打开而改写文件 | 通过 |
| 5 损坏 | `a_corrupted_meta_page_blocks_restart_without_rewriting_any_file` | 覆写 page 0 | wal-checkpoint §5 第 1 步：`recover` 明确失败，数据/WAL 文件字节一字不改 | 通过 |
| 5 损坏 | `a_torn_wal_tail_is_cut_at_the_record_boundary_and_only_the_unacked_commit_is_lost` | 尾部半条记录 | §5 第 3.b/3.d/3.f：截尾恰好回到完整记录边界，只丢未确认那一条 | 通过 |
| 5 损坏 | `a_damaged_record_length_is_not_disguised_as_a_torn_tail` | 改 `record_len` 字段 | §5 第 3.c：长度损坏必须 `WalCorrupted`，不得伪装成截尾 | 通过 |
| 5 损坏 | `a_corrupted_magic_in_an_earlier_record_is_fatal_not_truncation` | 改中段记录 magic | §5 第 3.c：非末段的头部非法 → 致命错误，不得就地截断继续 | 通过 |
| 5 损坏 | `a_damaged_page_image_in_a_valid_commit_record_is_page_corruption` | 记录框架完好、页后像内部损坏 | §5 第 3.e：帧结构合法但页像坏 → 按页损坏判定，不得当成残缺尾部 | 通过 |
| 5 损坏 | `wal_replay_repairs_an_overwritten_page_held_by_a_later_commit` | 覆写检查点已发布、且被尾巴提交持有的页 | §5 重放幂等：尾巴整像必须盖回损坏页（逐字节等于 WAL 后像） | 通过 |
| 7 中断 | `crash_at_every_wal_and_checkpoint_boundary_recovers_the_composition` | 6 注入点 × 3 固定 seed = 18 个**独立子进程真实 SIGABRT**（`v1_wal_mid_write`、`v1_wal_after_sync`、`v1_pager_mid_flush`、`v1_checkpoint_after_flush`、`v1_checkpoint_after_publish`、`v1_checkpoint_before_delete`） | §2/§4/§5：见第 2.1 节逐项 | 通过 |
| 6 证据 | `wal_writer_lsn_continues_after_restart` | 重启后重新 `WalV1::open` 并按 `wal.next_lsn()` 取号提交 | §5 第 6 步 + §3.e | **RED（F-1）** |
| 6 证据 | `checkpoint_after_restart_anchors_the_last_committed_lsn` | 重启后跑显式检查点 | R03 + §4 阶段 B/C/D | **RED（F-1）** |

### 2.1 中断边界的逐项期望(文件第 7 节)（全部通过）

| 注入点 | 崩溃瞬间事实 | 恢复期望 | 追加校验 |
|---|---|---|---|
| `v1_wal_mid_write` | 记录写到一半 | 截尾回到完整记录边界；该提交丢失，更早提交一条不少 | 恢复后 WAL 字节数 == 子进程运行前的完整记录字节数 |
| `v1_wal_after_sync` | 记录已完整落盘并 fsync，但客户端未收到 ack | 视为已提交，必须重放可见 | 恢复不得截掉任何字节；`next_lsn = 尾巴 lsn + 1` |
| `v1_pager_mid_flush` | 检查点阶段 A 第一次非零页写盘写了一半 | 尾巴 WAL 把该页修回整像 | 尾巴提交里每个数据页与文件字节逐一相等 |
| `v1_checkpoint_after_flush` | A 完成、B 未做 | 锚点不前移、旧段不回收、数据完整 | 磁盘锚点仍为上一个检查点 lsn |
| `v1_checkpoint_after_publish` | B 完成、C 未做 | 磁盘 meta 落后一跳，恢复必须采纳 WAL 里 checkpoint 的 meta 后像 | 恢复后 page 0 锚点 == 新 lsn |
| `v1_checkpoint_before_delete` | C 完成、D 未做 | 锚点已发布、被覆盖段仍在（证明 D 没跑） | 重启后再跑一次回收必须真的删掉旧段且段号无空洞，树仍可读 |

每个中断用例还断言：`assert_no_segment_gap`（无空洞段号）、恢复后 `range` 结果与独立
QA 模型逐行相等、树审计（叶子链/内部页分隔键/溢出链）与模型一致，以及**崩溃后数据库
仍可继续写入并提交**（再提交一批 → 重启可见）。

## 3. Findings

### F-1（阻断 R03 与 C1 接入）：重启后 WAL 写者取号倒退

- 触发：`recover()` 之后重新 `WalV1::open(dir, segment_bytes)`，按
  `spec/v1/transactions.md` §2 的 `lsn = wal.next_lsn()` 取号再提交一条事务，
  或在此之上调用 `run_checkpoint`。
- 期望：`spec/v1/wal-checkpoint.md` §5 第 6 步明确「恢复完成后
  `wal.next_lsn = 最大记录 lsn + 1`」；据此取号必须让日志严格递增，重启后的显式
  检查点必须发布新锚点（§4 阶段 B/C）并回收被覆盖段（阶段 D）。
- 实测：
  - `WalV1::open`（`src/v1/wal_v1.rs:389`）把 `next_lsn` 固定为 1，且无任何公开
    写入路径（`grep "pub fn" src/v1/wal_v1.rs` 只有 `open` 一个构造入口；
    `Recovered.next_lsn` 只是 `recover` 的返回值，无法灌回句柄）。
  - 后果 1（数据不可用）：追加一条 `lsn = 1` 的提交后，下一次恢复直接失败
    `WalCorrupted("record lsn 1 violates ordering against previous lsn 3")`
    ——已提交数据变成打不开的库。
  - 后果 2（R03 失效）：`run_checkpoint` 开头
    `checkpoint_lsn = wal.next_lsn().checked_sub(1)`（`src/v1/checkpoint.rs:302`）
    算得 0，于是 `return Ok(())` 静默 no-op：既不写 Checkpoint 记录，也不发布 meta
    锚点，旧段永不回收；重启后的数据库检查点形同不存在，WAL 只增不减。
- 影响面：任何按冻结契约实现的写者（C1 会话/门面）在重启路径上都会踩到；
  非重启路径不受影响（其余 20 个用例全绿）。
- 建议修复方向（归 B1/C1 与集成负责人定夺，本 QA 不改实现）：
  `recover` 返回可直接使用的已播种 `WalV1`（例如返回
  `Recovered { pool, wal, next_txn_id, next_lsn }`），或提供
  `WalV1::open_after_recovery(dir, segment_bytes, next_lsn)` 之类的显式入口；
  同时让 `run_checkpoint` 对「日志非空但 `next_lsn <= 已有最大 lsn`」报错而不是
  静默返回。
- 证据保留方式：`tests/v1_storage_core.rs` 第 6 节两个用例保持 RED，断言强度未放宽。

## 4. 限制与未覆盖项

- 仅 M1 组件基础，不等于 R01–R16 产品验收；SQL 语义、并发会话、CLI/门面
  （B3/B4/C1）不在本文件范围。
- failpoint 是进程内 `abort()`，**不等于真实掉电/内核级 I/O 失败验证**。
- R04「每个边界 ≥20 固定种子」的完整矩阵属于 `tests/v1_recovery.rs`；本文件对中断
  边界使用 6 注入点 × 3 固定 seed，对损坏路径使用固定 seed 的定向用例。
- 提交协议由测试侧驱动（`Core` harness），因此「产品自身提交顺序」仍需 C1 落地后
  由门面级测试复验。

## 5. 复现

```bash
cargo test --test v1_storage_core --features failpoints          # 20 passed / 2 failed(F-1 证据)
cargo test --test v1_storage_core wal_writer_lsn -- --nocapture  # 只看 F-1 根因断言
cargo test --test v1_storage_core checkpoint_after_restart       # 只看 F-1 检查点后果
```
