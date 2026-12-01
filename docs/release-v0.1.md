# GeekDB v0.1 版本说明（release notes）

- 版本：`geekdb 0.1.0`（`Cargo.toml`）；许可证 MIT，`LICENSE` 在本版本中未改动。
- 文档基线：交付分支 `c7b1b1a`（**尚未合入 main**，其基线 main `59c089f` 已并入
  `652ba63` 及 QA-RECOVERY `01b30bc` 与前两轮 DOC）。`c7b1b1a` 只改注释、`cfg` 门控与测试辅助，不改行为，因此本文件
  描述的代码行为与 CLI 输出与 `50e6720` 逐字一致。
- 验证状态：**RELEASE 最终规定验证已执行并通过**（`cargo test --all-targets --features failpoints`
  → 191 passed / 0 failed；`cargo build --release` → 通过、无告警），quickstart 全部示例逐块
  diff 一致；命令、退出码、发现的问题见 [`final-validation.md`](final-validation.md)。
  仍未闭合的只有 REVIEW 的 ENGINE / WAL 核心整体审查（第 9 节第 1 项）。
- 工具链与环境：rustc / cargo 1.100.1，Linux x86_64（28 核），除特别标注外均为 **debug 构建**；
  内存与耗时数字用 `/usr/bin/time -f '%M %e'` 在本机实测，换机器只保证量级与增长趋势一致。
- 口径：**已实现**指代码在该基线上真实存在；**已验证**指有测试用例或本文件标注的实测命令支撑。
  两者分开的地方会明确写出来。

## 1. 交付概览

| 模块 | 文件 | 公共入口 | 合入提交 |
|---|---|---|---|
| 契约 | `spec/semantics.md`、`spec/interfaces.md` | 语义与接口冻结依据 | `0164828` + 返修 `cb3dfdd` |
| 公共类型 | `src/value.rs`、`src/catalog.rs`、`src/ast.rs`、`src/error.rs` | `DataType`/`Value`、`Row`/`Column`/`Schema`/`Table`/`Catalog`、`Statement`/`Expr`、`DbError`（15 变体） | ARCH |
| SQL 解析 | `src/parser.rs` | `tokenize`、`parse`（单语句）、`parse_script`（整份批式） | `ea83b99` + 返修 `8aa8288` |
| 存储原语 | `src/storage.rs` | `schema_from_defs`、`Schema::validate`、`Table::{validate_row, insert, update_row, delete_rows, find_by_pk}`、`Catalog::create_table` | `3d0ff64` |
| WAL | `src/wal.rs` | `Wal::{open, append_commit}`、`encode_frame`、`frame_checksum`、`recover`、帧常量 | `10630ca`；failpoints 由 `ece73b0` 加入 |
| 执行引擎 | `src/engine.rs` | `Engine::{open, execute}`、`apply_mutation`、`select`、`eval`、`is_true` | `dd93b44` + `ece73b0` |
| facade | `src/lib.rs` | `Database::{open, execute, execute_script, in_transaction, is_faulted}` | 已接线（`ece73b0`） |
| CLI | `src/main.rs` | `--data-dir` / `--execute` / `--file` / `-h`，默认目录 `./geekdb-data` | `7817c12` + 返修 `0adfc4a` |
| 独立验收 | `tests/acceptance_sql.rs`、`tests/acceptance_recovery.rs` | 记录见 `docs/acceptance.md`、`docs/recovery-acceptance.md` | `4854667`、`01b30bc` |

调用关系固定为 `CLI → Database → parser + Engine → storage / wal`（`spec/interfaces.md` §1）。

## 2. 功能清单（全部来自当前 `src/`，非规划）

**类型与约束**（`value.rs`、`catalog.rs`、`storage.rs`）

- `BIGINT`（i64，含负数）、`BOOLEAN`、`TEXT`（UTF-8，无长度上限），外加 `NULL`；无隐式类型转换。
- 单列主键：声明 `PRIMARY KEY` 即隐式 `NOT NULL` 且全表唯一；一张表至多一个主键，也可以没有主键。
- 列级 `NOT NULL`；至少一列、列名唯一、至多一主键，否则报 `invalid schema`。

**语句**（`parser.rs`、`engine.rs`）

- `CREATE TABLE` / `INSERT`（单行，右值只允许字面量）/ `SELECT`（`*` 或列投影，允许重复列名，
  可带 `WHERE`）/ `UPDATE`（多列赋值，右值只允许字面量）/ `DELETE`。
- 表达式：`= != <> < <= > >=`、`AND`、`OR`、`NOT`、`IS [NOT] NULL`、括号；
  优先级 `OR < AND < NOT < 比较/IS NULL`；三值逻辑，`WHERE` 只保留求值为 `TRUE` 的行。
- `BEGIN` / `COMMIT` / `ROLLBACK`；一个活动事务；不显式 `BEGIN` 时每条变更语句自动提交。
- 事务内读己之写；事务内某条语句出错只回滚该条语句、事务保持活动；
  脚本中任一语法错误 → 整份脚本在执行前被拒绝、零状态变化。
- 标识符与关键字大小写不敏感（规范化为小写）；`--` 行注释；`''` 表示字符串内的单引号。

**持久化与恢复**（`wal.rs`、`engine.rs`）

- 单文件追加日志 `<data-dir>/geekdb.wal`；提交顺序固定：编码帧 → `write_all` → `flush` →
  `sync_all` → 更新可见内存状态 → 返回成功（先日志后可见）。
- 帧格式（小端，见 `spec/interfaces.md` §5）：`frame_len(4) magic(4) version(2) txn_id(8)
  payload_len(4) payload checksum(4)`，校验和为 CRC-32(IEEE)，覆盖 `magic..payload`。
- 恢复：完整且校验通过的帧逐帧应用（末帧快照生效）；**仅限**“剩余 < 22 字节”或
  “头部一致但剩余 < frame_len”两种情形判为物理截断并截尾，截后可继续追加；
  头部一致性失败、完整帧校验失败、版本不符、`txn_id` 非严格递增、中间帧损坏一律
  报 `WAL corrupted` 且**不改动文件**、打开失败。
- 故障态：WAL 写入/同步出现 `Io` 错误 → 进程进入故障态，此后变更语句与 `BEGIN`/`COMMIT`
  报 `database faulted`，`SELECT` 仍可读最后可见的已提交状态；v0.1 不自动解除，需重开。

**CLI 行为**（`main.rs`）

- `--execute` 可重复、`--file` 可重复、两者按命令行顺序在**同一会话**内执行；
  都不给且 stdin 不是终端时把整个 stdin 当脚本（空 stdin 是合法空操作）。
- 输出：`SELECT` 打印带边框表格 + `(N row|rows)`；变更打印 `N row(s) affected`；
  `CREATE TABLE` 打印 `table created`；事务控制打印 `transaction started` / `committed` / `rolled back`。
- 退出码：`0` 成功、`1` SQL 错误 / I/O 错误 / 打开或恢复失败、`2` 命令行用法错误；
  错误一律写 stderr，不会被静默跳过。脚本运行时错误首错即停，此前成功的语句保持生效。

## 3. 使用步骤（最短路径，完整版见 [quickstart.md](quickstart.md)）

```sh
cargo build                                   # 产出 target/debug/geekdb
BIN=./target/debug/geekdb

$BIN --data-dir ./mydb --execute "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
$BIN --data-dir ./mydb --execute "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
$BIN --data-dir ./mydb --execute "SELECT * FROM users"

# 显式事务必须在一个进程内串起来
$BIN --data-dir ./mydb --execute "BEGIN" --execute "UPDATE users SET name = 'alice!' WHERE id = 1" --execute "COMMIT"

# 脚本（--file 或 stdin），按 ';' 分隔
$BIN --data-dir ./mydb --file load.sql
printf 'DELETE FROM users WHERE id = 1;\n' | $BIN --data-dir ./mydb
```

进程退出即结束会话；下一次进程启动时从 `geekdb.wal` 恢复**已提交**状态。
不给 `--data-dir` 时使用默认目录 `./geekdb-data`（相对当前工作目录）。

## 4. 内存限制

代码依据（不是估算）：

- 全部数据常驻内存：`Table.rows: Vec<Row>`、`Catalog.tables: BTreeMap<String, Table>`，
  没有缓冲池、没有分页存储，也没有任何行数/字节数的软上限。
- 引擎**同时持有两份全量 Catalog**：`Engine.committed` 与 `Engine.working`
  （`src/engine.rs` 结构体字段）。
- 每条变更语句还会瞬时再多出若干份全量副本：`execute_mutation` 先 `before = working.clone()`
  作语句级快照；自动提交/`COMMIT` 时 `persist` 再 `CommitSnapshot{catalog: working.clone()}`；
  `encode_frame` 又把整份快照序列化成 JSON 字节缓冲并拷贝进帧缓冲。即“数据在内存里至少 2 份、
  提交瞬间约 3–4 份 + 一份序列化缓冲”。
- `SELECT` 把命中行**全量物化**到 `QueryResult.rows`（无 `LIMIT`、无游标、无流式输出）。
- 恢复路径 `wal::recover` 用 `fs::read` 把**整个 WAL 文件一次性读进内存**，再逐帧解析；
  因此打开时的峰值 RSS 随 WAL 总字节增长，而不只随“当前数据量”增长。
- 单个 WAL 帧的 `payload_len` 是 `u32`（`encode_frame`）：序列化快照超过约 4 GiB 时报
  `internal error: WAL payload exceeds u32 length`。此为代码层面的硬上限，**未实测触发**。
- `txn_id` 为 `u64`，回滚允许留下编号空洞；恢复后 `next_txn_id = 末帧 txn_id + 1`。

实测（debug 构建，表结构 `id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN`，
`/usr/bin/time` 的峰值 RSS 与墙钟时间）：

| 场景 | WAL 字节 | 峰值 RSS | 墙钟 |
|---|---|---|---|
| 1000 行装在**一个事务**里提交，随后新进程 `SELECT *` | 54,459（2 帧） | 3,024 kB | 0.00 s |
| 1000 行装成 **1000 条自动提交 INSERT**，随后新进程 `SELECT *` | 27,159,009（1001 帧） | 28,944 kB | 0.61 s |
| 同上（release 构建） | 27,159,009 | 28,672 kB | 0.10 s |
| 单事务提交 2,000 / 5,000 / 10,000 / 20,000 行 | — | 5,108 / 9,308 / 16,236 / 30,412 kB | 0.32 / 1.86 / 7.25 / 29.77 s |

结论与使用建议：

1. v0.1 适合**小到中等**数据集；上表显示同一份 1000 行数据，
   自动提交日志比单事务大 **500 倍**，打开该库的峰值 RSS 也从 3 MB 涨到 29 MB。
2. 打开/恢复成本与 **WAL 总字节**成正比（见第 5 节），数据不大但提交次数很多时同样会慢、会吃内存。
3. 单事务内的插入成本随行数近似平方增长（上表 2k→20k 行：0.32 s→29.77 s）：
   主键唯一性与 `UPDATE`/`DELETE` 的行匹配都是对 `Vec<Row>` 的线性扫描，`find_by_pk` 无索引。
4. 没有内存上限与 OOM 保护，进程被 OOM killer 杀掉时，未 `COMMIT` 的事务不会进入 WAL，
   已 `sync` 的帧按第 6 节语义恢复。此路径未单独做用例（failpoint 用的是 `abort()`）。
5. 单进程单会话：对同一数据目录同时运行两个 `geekdb` 没有加锁保护
   （`Wal::open` 只做 `append` 打开，无文件锁），并发行为**未定义也未测试**。

## 5. 日志增长限制

- 每次提交写**全量 Catalog 快照**，v0.1 不做 checkpoint、不做压缩、不做增量日志
  （`spec/semantics.md` §8 明确列为已知限制）。
- 因此日志总量 ≈ Σ(每次提交时的全库快照大小)，随行数与提交次数**平方级**增长。

实测（同表结构，每帧字节数含 26 字节帧头尾 + JSON 载荷）：

| 提交方式 | 帧数 | WAL 字节 | 末帧字节 | WAL / 末帧 |
|---|---|---|---|---|
| quickstart 的完整会话（11 次提交，含事务/回滚/脚本） | 11 | 6,284 | 783 | — |
| 建表 + 10 条自动提交 INSERT | 11 | 6,451 | 839 | 7.7× |
| 建表 + 100 条自动提交 INSERT | 101 | 294,905 | 5,522 | 53.4× |
| 建表 + 200 条自动提交 INSERT | 201 | 1,119,805 | 10,922 | 102.5× |
| 建表 + 1000 条自动提交 INSERT | 1001 | 27,159,009 | 54,125 | 501.8× |
| 建表 + **1000 行一个事务提交** | 2 | 54,459 | 54,122 | 1.0× |

要点：

1. 空库建表后的第一帧就有 **337 字节**（26 字节帧头尾 + 该 schema 的 JSON）；此后每多一行，
   每帧约多 53 字节，而帧数还会随提交次数增加——写得多、又删回去，日志也不会缩。
2. `DELETE` / `ROLLBACK` 不会缩小日志：回滚根本不写 WAL；删除只写一条新的全量快照帧。
3. 重开数据库会**截掉最后的不完整帧**（若存在），除此之外没有任何回收；
   v0.1 若要控制日志体积，唯一手段是**把变更打包进更少的显式事务**（上表 500 倍差异）。
4. 日志只追加、单文件；帧边界与 `txn_id` 序列可由 `spec/interfaces.md` §5 的布局直接解析
   （`tests/acceptance_recovery.rs` 自带一个独立扫描器作为交叉证据）。

## 6. “提交结果未知”的客户端语义

这是 v0.1 最需要客户端注意的一条：**没有收到成功回执 ≠ 没提交；收到错误 ≠ 已回滚。**

契约依据（`spec/semantics.md` §7/§9/§10）：崩溃只可能发生在“帧已同步、回执未发出”之间，
恢复后**允许**该事务存在；实现上提交顺序是日志先行，因此只要整帧已落盘，重开就会应用它。

四个中断点的实测（`cargo build --features failpoints` 的二进制，每行都是本轮真实命令与输出；
基础库均为“建表 + 干净提交 `id = 1`”，崩溃场景插入的是 `id = 2`）：

| 中断点 | 客户端看到 | 重开后可见状态 |
|---|---|---|
| `wal_mid_write`（写帧中途 `abort()`） | 退出码 134（SIGABRT）；已打印 `transaction started` / `1 row(s) affected`，**没有** `committed` | 该事务**不存在**；上一提交完好（`id = 1`）；日志从 719 字节截回 556 字节（上一个完整帧边界），可继续写且下次重开仍保留新内容 |
| `after_wal_sync`（`sync_all` 后、应用内存状态前 `abort()`） | 同上（退出码 134，无 `committed`），WAL 停在 883 字节 | 该事务**存在**（已同步的帧必须恢复），日志不再变短 |
| `before_commit_response`（已应用、回执前 `abort()`） | 自动提交场景：退出码 134，stdout 只有 stderr 里的 `GEEKDB_FAILPOINT:before_commit_response`，**没有** `1 row(s) affected` | 该事务**存在**（实测 `id = 7` 重开可见） |
| `wal_sync_error`（注入的 `fsync` 失败，非崩溃） | 退出码 1，stderr 报 `I/O error`，stdout 无 `committed`，**绝不回报已提交** | 该事务**存在**（`write_all + flush` 已成功，帧字节已在文件里） |

`wal_sync_error` 的实测片段（`$FB` = `cargo build --features failpoints` 产出的二进制；
数据目录 `d1` 里先干净地建表并插入 `id = 1`）：

```sh
$ GEEKDB_FAILPOINT=wal_sync_error $FB --data-dir d1 \
    --execute "BEGIN" --execute "INSERT INTO orders VALUES (2,'paid-but-unknown')" --execute "COMMIT"
# stdout（逐字）：
transaction started
1 row(s) affected
# stderr（逐字）：
GEEKDB_FAILPOINT:wal_sync_error
error: --execute: I/O error: injected WAL sync failure (failpoint wal_sync_error)
note: the failed statement was fully rolled back; earlier statements in this session stay applied
$ echo $?
1
```

stdout 里**没有** `committed`，进程以 1 退出；但换一个进程重新打开同一个目录：

```sh
$ $FB --data-dir d1 --execute "SELECT * FROM orders"
+----+------------------+
| id | item             |
+----+------------------+
| 1  | book             |
| 2  | paid-but-unknown |
+----+------------------+
(2 rows)
```

（本次实测 `d1/geekdb.wal` 为 892 字节，`id = 2` 那一帧就在里面。）

读法（重要，别被 note 误导）：

1. `note: the failed statement was fully rolled back` 说的是**当前进程内的可见状态**：
   `working` 回退到 `committed`，故障态下 `SELECT` 看不到未持久化的修改
   （`spec/semantics.md` §10，由 `tests/acceptance_recovery.rs` 的子进程用例断言）。
2. 它**不承诺** WAL 里没有这一帧。`wal_sync_error` 触发时帧字节已经 `flush` 进文件，
   因此重开后按 §9“完整且校验通过的帧必须恢复”该事务会重新出现。这是已记录的既有行为，
   见 `docs/recovery-acceptance.md` §6 限制 2；若要求“同步失败的事务重开必须消失”，
   需要先修订契约并给帧加“未确认”标记，v0.1 没有做。
3. 因此对客户端的**规定用法**：一旦 `COMMIT` 报错、进程被杀或回执缺失，
   就把这次提交当作**结果未知**，重新 `Database::open`（或新起 CLI 进程）
   查询业务主键/幂等标记来判定是否生效，**不要盲目重放**同一个写事务
   ——v0.1 没有事务令牌、没有幂等键、没有 `BEGIN` 时间戳可供判重。
4. 故障态是**进程内**的：同一进程后续写入一律 `database faulted`；重新打开数据库即可
   继续写（前提是新帧的 `txn_id` 仍严格递增，`recover` 会给出 `next_txn_id`）。

## 7. 已验证范围

### 7.1 测试资产与用例数（基线 `c7b1b1a` 实跑，`cargo clean` 后）

| 命令 | 结果 |
|---|---|
| `cargo build` | 通过，无告警 |
| `cargo build --release` | 通过，无告警（产物 850,352 字节） |
| `cargo check --all-targets` | clean，**0 告警**（`f87b0c9` 上的 3 条 dead-code 告警已由 `c7b1b1a` 消除） |
| `cargo check --all-targets --features failpoints` | clean，0 告警 |
| `cargo test` / `cargo test --all-targets` | **180 passed / 0 failed**（lib 16、acceptance_recovery 6、acceptance_sql 11、cli 21、public_api 11、skeleton 10、sql_parser 72、storage 11、wal 22；Doc-tests 0 例） |
| `cargo test --features failpoints` / `--all-targets --features failpoints` | **191 passed / 0 failed**（规定命令）；比不带 feature 多 11 例：`lib` 16→22（全部来自 `src/engine.rs` 的 `engine_txn::engine_txn_failpoint_*`：4 个父进程用例用 `--exact` 派生 `engine_txn_failpoint_child_commit` / `child_sync_error` 两个子进程角色）+ `acceptance_recovery` 6→11，其余目标同上 |
| `cargo test --test acceptance_sql` | 11 passed（QA-SQL，`4854667`） |
| `cargo test --test acceptance_recovery --features failpoints` | 11 passed（QA-RECOVERY，`01b30bc`） |
| `cargo test --test public_api` | 11 passed（`c7b1b1a` 新增：`spec/interfaces.md` 第 4 节冻结接口逐条回归） |
| `cargo test --test cli` | 21 passed |
| `cargo test --lib` / `cargo test --features failpoints --lib` | 16 / 22 passed |

`tests/engine.rs`、`tests/transactions.rs` **不存在**，因此 `spec/interfaces.md` §8 为 ENGINE
写的字面命令 `cargo test --test engine --test transactions` 目前不可执行；ENGINE 的用例交付在
`src/engine.rs` 的 `#[cfg(test)] mod engine_sql / engine_txn`（等价命令为上面两条 `--lib`）。
差异记录见 `docs/progress.md` §3，处置权在 REVIEW / 协调者。

### 7.2 已独立验收的行为

- SQL 面（`tests/acceptance_sql.rs`，11 例）：类型/NULL/`NOT NULL`/主键约束、三值逻辑与
  `WHERE` 只保留 `TRUE`、表达式优先级、主键非空且唯一（INSERT 与 UPDATE）、`UPDATE` 只改指定列
  与 `affected` 计数、多行变更的语句原子性、事务控制错误后事务仍可用、
  自动提交/提交/回滚/读己之写、仅已提交状态可重启恢复、标识符大小写与重复投影、全表删除后表仍在。
  覆盖矩阵与结论见 [acceptance.md](acceptance.md)。
- 故障面（`tests/acceptance_recovery.rs`，11 例，真实 CLI 子进程 + 真实 failpoint 触发点）：
  干净提交后跨进程恢复、未提交事务退出后不恢复（WAL 字节逐字节相同）、`wal_mid_write` 截尾恰好
  回到上一完整帧边界且可续写再恢复、尾部 < 22 字节按物理截断处理、`after_wal_sync` 与
  `before_commit_response` 崩溃后已同步事务必须存在且客户端无成功回执、`wal_sync_error`
  使 CLI 退出码 1 且不回报 committed、故障态拒绝后续写入（`DatabaseFaulted`）、
  完整帧比特翻转与中间帧损坏均报 `WAL corrupted` 且文件不被改动、`frame_len` 损坏不得误判为截尾。
  证据与 4 项变异测试见 [recovery-acceptance.md](recovery-acceptance.md)。
- 模块级：`tests/wal.rs` 22 例（帧布局、往返、截尾、损坏、版本/txn 规则）、
  `tests/storage.rs` 11 例、`tests/sql_parser.rs` 72 例、`tests/skeleton.rs` 10 例。
- CLI 级：`tests/cli.rs` 21 例（新进程运行 `target/debug/geekdb`，含跨进程持久化、
  未提交不恢复、脚本首错即停与语法错误整份拒绝、损坏 WAL 打开失败、退出码 0/1/2）。
- 文档示例：`docs/quickstart.md` 的每一条命令与输出（含 `--help` 原文、表格输出、三值逻辑示例、
  显式事务、重启恢复、`WAL = 6284 字节`、各类错误消息与退出码、损坏日志打开失败且文件仍 64 字节、
  默认目录 `./geekdb-data` 的创建）都在本基线上从全新数据目录按文档顺序重跑并逐条比对一致。
- 本文件第 4/5/6 节的每个数字与每段 transcript 都是本轮实测产出（示例数据目录建在系统临时目录，
  运行后不在仓库留 `geekdb-data/` 或 `*.wal`）。

### 7.3 未验证 / 不在本版本承诺范围

- **真实断电**：崩溃类用例用 `std::process::abort()` 模拟进程被杀，写入的字节仍由内核落盘；
  未验证脏页在断电时的丢失顺序，也不承诺断电级 durability。
- **真实 `fsync` 失败**：只有注入的 `wal_sync_error`，没有制造过内核层面的同步失败。
- 多进程/并发访问同一数据目录；无锁协议，未测试。
- 超大数据集与超 4 GiB 帧路径；只有第 4 节的抽样测量。
- 交互式 REPL、跨平台（仅在 Linux x86_64 验证）、Windows/macOS 行为。
- 备份、日志压缩、checkpoint、快照导出：v0.1 无相关实现。
- 性能调优结论：所有耗时均为 debug 构建下的单机抽样，不构成基准测试。

## 8. 明确不支持（本版本不宣传这些能力）

以下能力在 v0.1 **既未实现也未验收**，任何文档与示例都不应把它们当成可用特性：

- `JOIN`、多表查询、表别名与 `t.col` 限定名；
- 聚合函数、`GROUP BY`、子查询、`DISTINCT`、`ORDER BY`、`LIMIT`/`OFFSET`；
- MVCC 与多版本可见性（实现是“单活动事务 + 全量快照克隆”的模型，不存在并发事务）；
- 网络服务、多机部署与**复制**；
- 分页存储、缓冲池、索引（除主键线性查找外无二级索引）、checkpoint/日志压缩；
- 算术与字符串函数、`CAST`、隐式类型转换、多行 `INSERT`、`UPDATE`/`INSERT` 右值表达式、
  块注释、引号标识符、反斜杠转义；
- 用户/权限、备份恢复工具、DDL 变更（`ALTER TABLE`）。

## 9. 已知缺陷与发布门禁

本版本尚未闭合的两项计划任务（`DEVELOPMENT_PLAN.md` 模块表）：

1. **REVIEW**：SQL、CLI、DOC 各一轮返修已合入（`8aa8288`、`0adfc4a`、`652ba63`）；
   **ENGINE / WAL 核心整体审查仍未完成**，待处理清单见 `docs/progress.md` §5。
   其中三条已记录的代码侧遗留**已由 RELEASE 验证修掉**（`c7b1b1a`，行为不变）：
   - `src/lib.rs:1` 的过期 `// TODO(ARCH): skeleton phase allows; ...` 注释，
     以及已无实际作用的 crate 级 `#![allow(dead_code)]` / `#![allow(unused_variables)]` → 已删除。
   - `src/wal.rs` failpoints 模块的注释写着“仅在 `failpoints` 启用时编译”，
     实际只有私有函数 `active()` 被 `cfg` 包住 → 注释已改为与实现一致。
   - `cargo check --all-targets`（不带 feature）的 3 条 dead-code 告警
     （`DataDir::wal_len`、`CliRun::expect_crashed_at`、`PartialFrame` 的 4 个未读字段）
     → 前两者改为 `#[cfg(feature = "failpoints")]`、后者加带注释的 `#[allow(dead_code)]`，
     现在两种 feature 组合下都是 0 告警（断言未改，6 / 11 例结果不变）。
2. ~~**RELEASE**：最终“规定验证”由集成控制器在最新 main 上执行，命令清单见第 10 节。~~
   **已执行**（见第 10 节与 `final-validation.md`）；发布提交与 tag 仍由协调者打。
3. `spec/interfaces.md` 第 8 节为 ENGINE 列的字面命令 `cargo test --test engine --test
   transactions` 仍不可执行（入口未交付，见 `docs/progress.md` §3）。本轮新增的
   `tests/public_api.rs` 从测试侧逐条核对了第 4 节全部冻结接口，但不改变该入口口径；
   需要 REVIEW / 协调者按第 9 节接口变更流程裁定。

## 10. 发布验证清单（已于 `c7b1b1a` 执行，结果见 [`final-validation.md`](final-validation.md)）

```sh
cargo build
cargo check --all-targets
cargo check --all-targets --features failpoints
cargo test                                            # 期望 180 passed / 0 failed
cargo test --features failpoints                      # 期望 191 passed / 0 failed
cargo test --all-targets --features failpoints         # 规定验证命令，期望 191 passed / 0 failed
cargo build --release                                  # 规定验证命令，期望通过、无告警
cargo test --test acceptance_sql                      # 期望 11 passed
cargo test --test acceptance_recovery --features failpoints   # 期望 11 passed
cargo test --test public_api                          # 期望 11 passed
cargo test --test cli                                 # 期望 21 passed
# 另：在系统临时目录逐块重跑 docs/quickstart.md 的示例并 diff（14 组，期望全 PASS）
```

全部 11 条命令与 quickstart 重放脚本本轮实际执行过（先 `cargo clean`）：退出码均为 0，
用例数与上表一致，`grep -rnE 'todo!|unimplemented!|TODO|FIXME|XXX' src/` 无匹配。

恢复验收**必须**带 `--features failpoints`：中断类用例在该 feature 下才编译，
不带时 `acceptance_recovery` 只跑 6 例。

---

相关文档：[README.md](../README.md) ·
[快速上手](quickstart.md) ·
[进度与验证记录](progress.md) ·
[RELEASE 最终规定验证记录](final-validation.md) ·
[QA-SQL 验收记录](acceptance.md) ·
[QA-RECOVERY 验收记录](recovery-acceptance.md) ·
语义契约 `spec/semantics.md` · 接口契约 `spec/interfaces.md`
