# GeekDB v0.1 恢复验收记录（QA-RECOVERY）

- 任务分支：`task/4cd6a2a5253e`
- 被测对象：真实 `geekdb` CLI 子进程（`env!("CARGO_BIN_EXE_geekdb")`，`--data-dir` 指向
  系统临时目录下每个用例专有的目录）
- 测试文件：`tests/acceptance_recovery.rs`
- 定向验证命令：`cargo test --test acceptance_recovery --features failpoints`
- 语义依据：`spec/semantics.md` §7（事务）、§8（日志）、§9（恢复）、§10（故障态）；
  帧格式与判定顺序依据 `spec/interfaces.md` §5

## 1. 结论

规定的定向验证命令通过：**11 passed / 0 failed**。`src/wal.rs` 与 `src/engine.rs`
未做任何修改（验收过程中没有发现需要修复的缺陷；第 4 节的变异测试证明用例确实能
捕获这些缺陷）。全量 `cargo test --features failpoints` 与默认 `cargo test` 亦全部通过。

## 2. 用例与被验证的契约

中断类用例全部通过 `failpoints` feature 的**真实触发点**产生进程中断或 I/O 失败：
`wal_mid_write`、`after_wal_sync`、`wal_sync_error`（`src/wal.rs::append_commit`）、
`before_commit_response`（`src/engine.rs` 的 `commit_response_failpoint`，自动提交与
显式 COMMIT 两条调用路径都覆盖）。触发点命中以子进程 stderr 上的
`GEEKDB_FAILPOINT:<name>` 标记 + SIGABRT（信号 6，无退出码）为证据，不是手工伪造的
“崩溃结果”。

| 用例 | 场景（触发方式） | 期望（契约） | 结果 |
|---|---|---|---|
| `restart_after_clean_commit_restores_visible_state` | 自动提交 + 显式 BEGIN/COMMIT + NULL/BOOLEAN 行，进程正常退出后重启 | §7/§8：只有变更语句落帧（txn 1..5）；§9：完整帧恢复；行序按物理顺序；只读重启不改写日志；恢复后可继续追加（txn 6、7 严格递增） | 通过 |
| `uncommitted_transaction_is_not_recovered_after_process_exit` | 会话内 BEGIN + INSERT + DELETE 后**正常退出**；另有 ROLLBACK 会话 | §7：事务内变更不写 WAL（WAL 字节与会话前逐字节相同）；§9：重启后未提交事务不存在；会话内仍读己之写；被丢弃事务不破坏编号单调性 | 通过 |
| `wal_mid_write_crash_truncates_tail_and_append_continues` | 自动提交 INSERT 在写帧中途 `abort()`；随后重启、续写；再用 UPDATE 重复一次 | §9 第 4 步：崩溃现场是「头部一致但 `available < frame_len`」的合法前缀，旧帧未被触碰；重启后截尾**恰好回到上一完整帧边界**（文件字节等于崩溃前基线）；bob/UPDATE 不可见；截断后可继续追加并再次恢复 | 通过 |
| `tail_shorter_than_header_is_truncated_on_open` | 在真实提交的日志尾部追加 7 字节（< 22 字节帧头） | §9 第 2 步：同样判为物理截断而非损坏；打开成功、截尾、可继续追加（见第 5 节限制 3） | 通过 |
| `crash_after_wal_sync_restores_synced_transaction` | BEGIN/INSERT/COMMIT，`sync_all` 完成后、应用前 `abort()` | §7/§9 中断点 2：帧已完整落盘（扫描得到干净帧序列，末帧快照含 bob）；客户端不会看到 `committed`；重启后**该已同步事务必须存在**；恢复后继续追加（txn 4） | 通过 |
| `crash_before_commit_response_restores_committed_transaction` | 自动提交 INSERT 在响应前 `abort()`；再用 BEGIN/UPDATE/COMMIT 覆盖第二个调用点 | §7/§9 中断点 3：已同步已应用、响应丢失 → 重启后事务存在；客户端不会拿到 `row(s) affected` / `committed` 回执 | 通过 |
| `wal_sync_error_fails_the_committing_cli_session` | `sync_all` 注入 I/O 失败，CLI 会话 COMMIT | §6/§10：CLI 以退出码 1 结束并报 `I/O error`，**绝不回报 committed**；故障态是进程内的，重开后可再次写入（限制 2） | 通过 |
| `helper_wal_sync_error_child_session` | 同一触发点，父用例把测试二进制作为真实子进程启动（`--exact`），子进程内走公共 `Database` API | §10：COMMIT 报 `Io` → `is_faulted()` 为真、活动事务被清除、故障态 SELECT 只见最后已提交状态（`alice`，看不到 `bob`）；此后 INSERT/UPDATE/DELETE/CREATE TABLE/BEGIN/COMMIT 一律 `DatabaseFaulted`，ROLLBACK 报 `NoActiveTransaction`；被拒写入不再追加任何日志字节 | 通过 |
| `checksum_corruption_in_last_complete_frame_fails_open` | CLI 提交 3 帧后翻转末帧 payload 中 `'bob'` 的一个比特（帧头/frame_len/payload_len 全部仍一致） | §9 第 5 步（中断点 4）：只有 CRC-32 能检出的损坏必须让打开失败；CLI 退出码 1，stderr 含 `WAL corrupted` + `checksum mismatch` + `cannot open database`；stdout 不返回任何行；**文件字节保持不变**（不截断、不重写） | 通过 |
| `middle_frame_corruption_fails_even_with_valid_later_frames` | 翻转第 2 帧 payload 中 `'alice'` 的一个比特，其后两帧保持完好 | §9（中断点 5）：中间帧损坏必须报错；用例同时证明“跳过坏帧继续扫”在字节层面可行（其余帧校验通过），但契约禁止；CLI 打开失败、不返回行、文件不被改动 | 通过 |
| `corrupted_frame_len_is_not_reported_as_physical_truncation` | 分别把末帧 `frame_len` 抬高（声明长度 > 文件剩余字节）和压低（错位边界） | §9 第 3 步：头部一致性校验（`frame_len == 26 + payload_len`）**必须先于截尾判定**；两种损坏都必须报 `WAL corrupted`（消息含 `frame_len`）并以退出码 1 结束，不得被当成“写一半的残帧”而静默丢弃已同步提交；文件字节不变 | 通过 |

用例之间互不干扰：每个用例调用 `DataDir::new(tag)` 在 `std::env::temp_dir()` 下创建
`geekdb-recovery-<tag>-<pid>-<counter>-<nanos>` 专有目录（已存在即断言失败），`Drop`
递归删除；`cli()` 固定 `current_dir` 为该临时目录并显式传 `--data-dir`，因此即使 CLI 回
退到默认 `./geekdb-data` 也不会落进仓库。每个用例前后都会断言仓库根目录没有
`geekdb-data/` 与 `geekdb.wal` 残留。运行结束后 `ls -d /tmp/geekdb-recovery-*` 为空。

## 3. 断言强度说明

- 恢复结果一律通过**新进程**的 CLI 查询输出（解析 SELECT 网格）判定，不看进程内存状态。
- WAL 侧使用与 `spec/interfaces.md` §5 完全一致的字节布局解码（小端 `frame_len/magic/
  version/txn_id/payload_len` + payload + CRC-32），并复用契约里的公共
  `frame_checksum` / `decode_payload` 还原 `CommitSnapshot`：断言帧数、`txn_id` 序列
  `[1,2,3,...]`、末帧快照的真实行集（`Vec<Vec<Value>>`），以及“文件是否被改动/截断”
  的逐字节比较。测试自身的扫描器只是交叉证据，最终判定由被测 CLI 的恢复流程给出。
- 崩溃类用例断言“客户端没有收到成功回执”（stdout 不含 `committed` / `row(s) affected`），
  与“恢复后事务存在”同时成立，才符合 §7「已同步但响应丢失」的允许语义。

## 4. 变异测试（证明用例不是空跑）

在实现中人为注入 4 个缺陷，逐个确认至少一个用例失败，随后 `git checkout --` 还原：

| 注入的缺陷 | 位置 | 被捕获的用例 |
|---|---|---|
| 截尾判定先于头部一致性校验（违反 §9 第 3 步顺序） | `src/wal.rs::recover` | `corrupted_frame_len_is_not_reported_as_physical_truncation` |
| 忽略整帧 CRC-32 比对 | `src/wal.rs::verify_frame` | `checksum_corruption_in_last_complete_frame_fails_open`、`middle_frame_corruption_fails_even_with_valid_later_frames` |
| 恢复后不把残尾截掉（`set_len` 被跳过） | `src/wal.rs::recover` | `wal_mid_write_crash_truncates_tail_and_append_continues`、`tail_shorter_than_header_is_truncated_on_open` |
| WAL `Io` 失败不置 `faulted`（违反 §10） | `src/engine.rs::persist` | `wal_sync_error_fails_the_committing_cli_session`（经真实子进程 `helper_wal_sync_error_child_session`） |

四次变异后均还原源码；提交前 `git status` 干净（只新增本文件与测试文件）。

## 5. 实际运行记录

```
$ cargo test --test acceptance_recovery --features failpoints
running 11 tests
test helper_wal_sync_error_child_session ... ok
test checksum_corruption_in_last_complete_frame_fails_open ... ok
test middle_frame_corruption_fails_even_with_valid_later_frames ... ok
test corrupted_frame_len_is_not_reported_as_physical_truncation ... ok
test uncommitted_transaction_is_not_recovered_after_process_exit ... ok
test tail_shorter_than_header_is_truncated_on_open ... ok
test wal_sync_error_fails_the_committing_cli_session ... ok
test restart_after_clean_commit_restores_visible_state ... ok
test crash_after_wal_sync_restores_synced_transaction ... ok
test crash_before_commit_response_restores_committed_transaction ... ok
test wal_mid_write_crash_truncates_tail_and_append_continues ... ok

test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo test --test acceptance_recovery          # 不带 feature：6 个非中断用例
test result: ok. 6 passed; 0 failed; ...

$ cargo test --features failpoints               # 全量（分目标）
unittests src/lib.rs   ok. 22 passed
unittests src/main.rs  ok. 0 passed
tests/acceptance_recovery.rs ok. 11 passed
tests/cli.rs           ok. 21 passed
tests/skeleton.rs      ok. 10 passed
tests/sql_parser.rs    ok. 72 passed
tests/storage.rs       ok. 11 passed
tests/wal.rs           ok. 22 passed
Doc-tests geekdb       ok. 0 passed            # 全部 0 failed
```

连续 3 次运行 `cargo test --test acceptance_recovery --features failpoints` 结果一致
（无时序抖动）。

## 6. 限制与遗留

1. **进程中断 ≠ 真实断电**：failpoint 用 `std::process::abort()` 模拟进程被杀，写入的
   字节仍由内核落盘；未验证脏页在断电时的丢失顺序，v0.1 也不承诺断电级 durability。
2. `wal_sync_error` 是**注入的 sync 失败**，不是崩溃：`write_all + flush` 已成功，整帧
   字节已在文件中。因此该会话进入故障态并拒绝后续写入（§10），但**重新打开后**按 §9
   「完整且校验通过的帧必须恢复」该事务会可见（用例断言了这一可观测事实）。真实
   `fsync` 失败通常同样意味着数据可能已经落盘；v0.1 无“丢弃未确认末帧”的机制，也未做
   checkpoint。若协调者认为「同步失败的事务在重开后必须消失」是更强的要求，需要改
   `spec/semantics.md` §9/§10 并在 WAL/ENGINE 增加未确认标记 —— 本任务未擅自收紧语义。
3. §9 第 2 步（残尾 < 22 字节）无法由现有触发点精确构造（`wal_mid_write` 写的是半个
   帧，长度必然 ≥ 帧头），该用例只手写 7 个尾部字节；帧本体仍由 CLI 真实提交产生。
4. CLI 首错即停（`src/main.rs`），所以「故障态之后仍拒绝写入」无法在同一 CLI 进程里发
   第二条语句观察；该断言由真实子进程 `helper_wal_sync_error_child_session`（走公共
   `Database` API，同一 failpoint 触发点）承担。若希望完全用 CLI 覆盖，需要 CLI 岗位提供
   类似 `--continue-on-error` 的会话模式，本任务未改动 `src/main.rs`。
5. 崩溃类用例带 `#[cfg(feature = "failpoints")]`（与 `src/engine.rs` 既有 failpoint 用例
   同一约定）。不带该 feature 时它们不参与编译，因此 QA 的恢复中断点验收必须以
   `--features failpoints` 运行。
6. 本文件只记录恢复/故障态验收；SQL 语义与事务行为的独立验收属于
   `tests/acceptance_sql.rs`（QA-SQL，不在本任务范围）。
