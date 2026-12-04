# v1 API 示例（可编译、可运行）

- 验证基线：任务分支 `task/e6b2cdf97e08`，HEAD `1ca9d141603098d2b60fb0594b51abeccf6b00bf`
  （`src/`、`tests/` 与旧文档基线 `f16f7af` 一致，见 [quickstart.md](quickstart.md) 首部）。
- 子任务 7 复核（HEAD `d482681`，代码逐字节一致）：第 14 节引用的 QA 目标
  （`v1_public_api` 33 / `v1_application` 13 / `cli` 21）、样例与派单字面命令
  （`v1_api`/`v1_cli` exit 101）已重跑确认，见 [progress.md](../progress.md) 第 1.11 节。
  本文 SNIP/RL 探针输出为子任务 3 实测；其锁超时/资源上限结论另由子任务 7 实跑的
  `v1_concurrency_acceptance`（16 passed）与 isolation-and-limits 探针佐证。
- 第 15 节（R17 追加的 `Database::table_names()`）于 **2026-12-04 在 HEAD `10f4ff9`**
  用同类一次性探针实跑（`/tmp/opencode/r17-docs-8d0bae643977/apiprobe`，path 依赖本仓库，
  `cargo run --release --bin apiprobe` / `--bin latchprobe` 均 exit 0），输出逐字贴在
  第 15 节；第 0–14 节未改动。
- **本文代码片段都于 2026-12-03 在仓库外的一次性探针程序里编译并运行过**
  （`/tmp/opencode/docverify-e6b2cdf97e08/apiprobe`，path 依赖本仓库，
  `cargo run --release --bin apiprobe` 退出码 0；片段被包进探针的 main 流程，
  断言逐条执行，输出逐字贴在代码块下面。探针使用临时目录，片段中的示例路径
  （如 `/var/lib/geekdb/shop`）由读者自定；探针与转录不进仓库）。旧版引用的
  `/tmp/gdbdocapi` 在本工作区不存在，其数值凡与本次实测不一致的均已改正。
  仓库内的等价可运行示例是 `examples/orders_inventory.rs`
  与它的薄壳别名 `examples/order_inventory.rs`，两者本次 `cargo run --release --example …`
  均 exit 0。**旧版提到的 `examples/alias_relations.rs`、`examples/sql_cli_demo.rs`
  在 `examples/` 里不存在，相关说法已删除。**
- 公开入口只有一个 crate：cargo 自动发现 `src/lib.rs`（库 `geekdb`）与 `src/main.rs`
  （二进制 `geekdb`）；`Cargo.toml` **没有**显式 `[lib]`/`[[bin]]` 段（旧版说法有误）。
  v1 的公开面全部挂在 `geekdb::v1::*`（`grep -rn "pub use v1" src/lib.rs` 无命中，exit 1；
  v1 通过 `pub mod v1` 暴露）。
- 派单字面命令 `cargo test --test v1_api --test v1_cli` 在本工作区**失败（exit 101，
  目标不存在）**，详见第 14 节验证记录。

## 0. 依赖与入口

```toml
[dependencies]
geekdb = { path = "." }        # 集成测试的写法；外部项目改成 git/registry 坐标
```

```rust
use geekdb::v1::{Config, Database, ExecOutcome, ExecStats, OutcomeKind, Rows, Session};
use geekdb::{DbError, Value};   // DbError / Value 由 crate 根 re-export
```

`Row` 是 `geekdb::catalog::Row = Vec<Value>`（`src/catalog.rs:7`），
`Result<T> = geekdb::error::Result<T>`（`src/error.rs:5`）。以上 import 在探针里编译通过。

## 1. 打开数据库、DDL 与自动提交 DML

```rust
let db = Database::open("/var/lib/geekdb/shop")?;          // 空目录 = 新建
let mut session = db.session()?;

session.execute(
    "CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT NOT NULL, \
     amount BIGINT NOT NULL CHECK (amount > 0))",
)?;

let outcome: ExecOutcome = session.execute(
    "INSERT INTO orders VALUES (1, 'ada', 300), (2, 'bob', 120)",
)?;
assert_eq!(outcome.kind, OutcomeKind::Insert);
assert_eq!(outcome.affected, 2);

let back = session.execute("SELECT id, customer, amount FROM orders ORDER BY id")?;
assert_eq!(back.kind, OutcomeKind::Select);
assert_eq!(
    back.rows,
    vec![
        vec![Value::BigInt(1), Value::Text("ada".into()), Value::BigInt(300)],
        vec![Value::BigInt(2), Value::Text("bob".into()), Value::BigInt(120)],
    ]
);
```

实测：`SNIP1 labels=["id", "customer", "amount"] stats=ExecStats { pages_read: 1,
rows_visited: 2, rows_returned: 2 }`。

`ExecOutcome` 的字段（`src/v1/executor.rs:41-49`）就是 CLI 打印的那五样：
`kind`、`columns: Vec<OutputColumn>`、`rows: Vec<Row>`、`affected: u64`、
`stats: ExecStats`，外加 DQL 的 `explain: Option<String>`。
`OutcomeKind` 的 14 个变体（`src/v1/executor.rs:23-39`）：`Select Insert Update Delete
CreateTable DropTable CreateIndex DropIndex Begin BeginRead Commit Rollback Explain
Checkpoint`；DDL / 事务控制语句没有数值含义，`affected = 0`，**v1 没有 `Noop` 变体**
（原型分支的 `OutcomeKind::Noop` 只存在于历史文档里）。

## 2. 应用侧 API：prepare / bind / execute

```rust
let mut session = db.session()?;
let mut stmt = session.prepare("SELECT id, amount FROM orders WHERE id = ?")?;
assert_eq!(stmt.param_count(), 1);
assert_eq!(stmt.columns().len(), 2);

stmt.bind(&[Value::BigInt(1)])?;
let rows = stmt.execute(&mut session)?;
assert_eq!(rows.rows.len(), 1);

stmt.bind(&[Value::Text("nope".into())])?;          // bind() 本身不报错
let err = stmt.execute(&mut session).unwrap_err();  // 错误在 execute() 暴露
assert_eq!(err.to_string(), "type mismatch: expected BIGINT, found TEXT");
```

实测两条拒绝（探针输出逐字）：

```text
SNIP2 wrong-type execute: type mismatch: expected BIGINT, found TEXT
SNIP2 bind(&[]): parameter count mismatch: expected 1, found 0
```

要点：`bind` 只按位置检查数量并写入值（`src/v1/session.rs:621-630`），**类型与字面量校验
发生在 execute**（`validate_bound_parameters`，`session.rs:210-217`）；参数个数不符在
`bind()` 当场返回 `ParameterCount`。`?` 是 v1 唯一的占位符（`$1` 在 v1 词法里是非法字符，
CLI 实测 `syntax error: illegal character: '$'`）。CLI 不提供绑定入口，所以在 CLI 里写 `?`
只会得到 `parameter count mismatch: expected 1, found 0`。

## 3. 流式游标 `Rows` 与真实统计

```rust
let mut session = db.session()?;
let (labels, seen, stats) = {
    let mut rows: Rows = session.query("SELECT id, customer, amount FROM orders ORDER BY id")?;
    let labels: Vec<String> = rows.columns().iter().map(|c| c.label.clone()).collect();
    let mut seen = 0;
    while let Some(row) = rows.next() {
        let row: Vec<Value> = row?;
        seen += 1;
    }
    (labels, seen, rows.stats())      // stats() 是 Rows 的方法，须在游标 drop 之前取
};
```

实测：`SNIP3 labels=["id","customer","amount"] seen=2 stats=ExecStats { pages_read: 1,
rows_visited: 2, rows_returned: 2 }`。

把游标交给另一个函数处理是合法的（泛型即可，不需要写生命周期）：

```rust
fn consume<I>(rows: I) -> Result<usize, DbError>
where I: Iterator<Item = Result<Vec<Value>, DbError>> {
    let mut seen = 0;
    for row in rows { let _row = row?; seen += 1; if seen == 2 { break } }
    Ok(seen)
}
let n = consume(session.query("SELECT id FROM orders ORDER BY id")?)?;   // 实测 n == 2
```

三条**实测过的**借用规则：

1. `Rows<'s>` 对 `Session` 持 `&mut`：游标还活着的时候再调用
   `session.query(...)` / `session.execute(...)` 是编译错误 `E0499`（探针
   `src/bin/e0499.rs` 实测编译失败，exit 101，``cannot borrow `session` as mutable
   more than once at a time``）。取完 `stats()` 后 `drop(rows)`，同一 session 立刻可以
   继续用（实测 `SNIP3 after-drop rows=[[BigInt(2)]]`）。
2. 游标存活期间持**共享闩**（`src/v1/executor.rs:161` 的 `guard`），耗尽或 `drop` 时
   释放（`finish()`，`executor.rs:167-171`）；自动提交 SELECT 不在显式事务里，
   提前 `drop(rows)` 不会让 session 卡在事务中。旧版“不持有闩锁”的说法不准确，已改正。
3. `rows.stats()` 是**累计**计数：刚 `query()` 完还没推进时实测为
   `ExecStats { pages_read: 1, rows_visited: 0, rows_returned: 0 }`，随 `next()` 增长。

`ExecStats { pages_read, rows_visited, rows_returned }`（`src/v1/stats.rs`）是 R11
“索引 vs 全扫”判定的依据，也是 CLI `--stats` 打印的那三个数。

## 4. 显式事务与失败后的可继续使用性

```rust
session.begin()?;
session.execute("INSERT INTO orders VALUES (10, 'carol', 10)")?;
let mine = session.execute("SELECT id FROM orders ORDER BY id")?;   // 读自己的写入
assert!(mine.rows.len() >= 3);
session.commit()?;
assert!(!session.in_transaction());

session.begin()?;
session.execute("DELETE FROM orders WHERE id = 10")?;
session.rollback()?;
let after = session.execute("SELECT id FROM orders WHERE id = 10")?;
assert_eq!(after.rows.len(), 1);        // 撤销回滚生效（实测 rows=1）
```

只读事务与检查点（探针实测输出）：

```rust
session.execute("BEGIN READ")?;
let err = session.execute("INSERT INTO orders VALUES (79, 'z', 1)").unwrap_err();
assert_eq!(err.to_string(), "read-only transaction: writes are not allowed");
let err = session.execute("CHECKPOINT").unwrap_err();
assert_eq!(err.to_string(),
    "invalid operation: CHECKPOINT cannot run inside an active transaction");
session.execute("ROLLBACK")?;
```

**失败之后的状态**（实测）：语句级错误只回滚该语句，session 之后照常工作
（探针先触发 `INSERT (1,'dup',5)` 的 PK 冲突，再插 `(4,'dan',4)` 并查回：
`SNIP5 session still usable, rows=[[BigInt(4)]]`）；`ResourceLimit` 回滚**整个事务**
但不把库打入 faulted（第 7 节实测）；IO / 提交 / 检查点失败才 faulted（第 7 节，代码级）。

## 5. 错误分类：变体 ↔ 文案 ↔ 状态影响

`DbError` 定义在 `src/error.rs:8`，是 v0.1/v1 **共用**的枚举；`src/v1/session.rs` 里
`mark_faulted()` 的调用点（353-367、433-463、478-508）与 `Database::checkpoint`
（`src/v1/mod.rs:120-132`）划分“语句级回滚”与“内核故障”。下面每条 Display 都是本次
探针执行过的（触发 SQL 在探针里逐条运行）：

| 变体 | 实测 Display | 触发 SQL | 状态影响 |
| --- | --- | --- | --- |
| `PrimaryKeyViolation` | `primary key violation on orders: duplicate key BigInt(1)` | `INSERT INTO orders VALUES (1,'dup',5)` | 回滚语句，后续可用 |
| `CheckViolation` | `CHECK violation on orders: amount>0` | `INSERT … VALUES (202,'fox',-1)` | 回滚**整条**语句（R07） |
| `NotNullViolation` | `NOT NULL violation: orders.customer` | `INSERT INTO orders VALUES (78, NULL, 5)` | 回滚语句 |
| `UnknownColumn` | `unknown column: missing` | `INSERT INTO orders (id, customer, amount, missing) …` | 回滚语句 |
| `UnknownTable` | `unknown table: ghost` | `SELECT id FROM ghost` | 回滚语句 |
| `TypeMismatch` | `type mismatch: expected BIGINT, found TEXT` | `WHERE amount = 'text'`、绑错类型 | 回滚语句 |
| `GroupByViolation` | `GROUP BY violation: customer` | `SELECT id, customer FROM orders GROUP BY id` | 回滚语句 |
| `DivisionByZero` | `division by zero` | `SELECT id / 0 FROM orders WHERE id = 1` | 回滚语句 |
| `InvalidOperation` | `invalid operation: CHECKPOINT cannot run inside an active transaction` | 事务内 `CHECKPOINT` | 回滚语句 |
| `ReadOnlyTransaction` | `read-only transaction: writes are not allowed` | `BEGIN READ` + 写 | 语句拒绝，事务保持 |
| `Unsupported` | `unsupported: correlated subquery` | 相关 `EXISTS` / 相关 `IN` | 回滚语句 |
| `Unsupported` | `unsupported: subquery in VALUES` | `VALUES (…, (SELECT …))`（相关与否都拒绝） | 回滚语句 |
| `Syntax` | `syntax error: unexpected keyword THIS at start of statement` | `THIS IS NOT SQL` | 解析失败，无执行 |
| `ParameterCount` | `parameter count mismatch: expected 1, found 0` | `bind(&[])` | 无状态变化 |
| `ResourceLimit` | `resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame` | 1 MiB 池里 `BEGIN` + 连续单行插入，实测成功 8 349 行后下一条 INSERT 报错（见第 7 节） | **回滚整个事务**（`in_transaction()` 变 `false`），不会 faulted |
| `DatabaseBusy` | `database busy: another process holds the exclusive lock` | 第二进程 / 同进程第二次 `Database::open` | 打开失败，无状态变化 |
| `LegacyFormat` | `legacy v0.1 format: …/geekdb.wal exists but …/data.gdb is missing; v0.1 data is not read as v1` | v1 打开 v0.1 目录 | 打开失败（会留下 0 字节 `geekdb.lock`） |
| `InvalidConfig` | `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096` | `buffer_pool_bytes=1024` | 打开失败 |
| `LockTimeout` | `lock timeout: bounded wait exceeded`（`src/error.rs:73`） | 会话 A `BEGIN` 未提交时，会话 B 跑 `SELECT`（`lock_timeout = 200ms`，实测 200.08 ms 后报错） | 语句失败，**事务未开始**（`in_transaction()` = false），数据不变 |

## 6. `Config` 与 `--config` 的对应关系

```rust
let config = Config {
    buffer_pool_bytes: 1024 * 1024,            // 页缓存硬上限（不是提示）
    lock_timeout: std::time::Duration::from_millis(500),
    wal_segment_bytes: 1024 * 1024,
    wal_checkpoint_threshold_bytes: 1024 * 1024,
};
let db = Database::open_with_config(dir, config)?;
dbg!(db.config());
```

实测 `Config::default()` 与自定义值的 `Debug` 输出（探针逐字）：

```text
SNIP6 default Config { buffer_pool_bytes: 8388608, lock_timeout: 5s, wal_segment_bytes: 16777216, wal_checkpoint_threshold_bytes: 67108864 }
SNIP6 custom Config { buffer_pool_bytes: 1048576, lock_timeout: 500ms, wal_segment_bytes: 1048576, wal_checkpoint_threshold_bytes: 1048576 }
```

CLI 的 `--config KEY=VALUE` 就是这四个键：入口在 `src/cli/v1.rs:370-373`，键名解析与
用法错误在 `apply_config_override`（`src/cli/mod.rs:86-110`）。校验在
`Config::validate()`（`src/v1/mod.rs:62-77`）：`buffer_pool_bytes >= 1 MiB` 且是 4096 的
倍数，`wal_segment_bytes >= 4096`；违反返回 `InvalidConfig`（实测文案见第 5 节）。

## 7. 资源上限与 faulted 状态

单事务工作集超过缓冲池。本文探针的核心代码如下（完整程序在仓库外，见第 14 节；
`buffer_pool_bytes = 1 MiB`，只用公开 API；行数取决于行宽与池记账，旧版的 10 612
来自行形未知的外部探针，不可复现，已删除）：

```rust
let db = Database::open_with_config(&dir,
    Config { buffer_pool_bytes: 1024 * 1024, ..Config::default() })?;
let mut s = db.session()?;
s.execute("CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT NOT NULL, \
           amount BIGINT NOT NULL CHECK (amount > 0))")?;
s.begin()?;
let mut inserted = 0u64;
let rl_err = loop {
    match s.execute(&format!("INSERT INTO orders VALUES ({inserted}, 'x', 1)")) {
        Ok(_) => inserted += 1,
        Err(err) => break err,
    }
};
assert!(matches!(rl_err, DbError::ResourceLimit(_)));
// 之后：in_transaction() == false；同一 session 继续 DDL / SELECT 均正常；
// drop(db) 重开后 COUNT(id) == 0
```

实测输出（逐字）：

```text
RL inserted_before_error=8349 err="resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame" in_txn_after=false
RL after_ddl=ok
RL select=ok rows=0 affected=0
RL reopen_count=BigInt(0)
```

四行输出的含义：

1. `ResourceLimit` 在显式事务里**回滚整个事务**（`in_transaction()` 变 `false`），
   而不只回滚当前语句（`src/v1/session.rs:454-458`）。
2. 同一进程同一 session 继续跑 DDL / SELECT 都正常 → **没有进入 faulted**。
3. 重开数据库后 `COUNT(id) = 0` → 那 8 349 行真的全丢（事务原子性）。

真正把库打入 faulted 的是这几条路径（`grep -n mark_faulted src/v1/*.rs`，代码级结论）：

| 触发 | 代码 |
| --- | --- |
| 语句失败后的回滚本身又失败 | `session.rs:446-452` |
| 语句返回 `DbError::Io` | `session.rs:459-461` |
| 提交阶段 WAL 写入/同步失败 | `session.rs:485-490` |
| 自动检查点（阈值触发）失败 | `session.rs:495-504` |
| 显式 `CHECKPOINT` 失败（`LockTimeout` 除外） | `session.rs:353-367`、`mod.rs:120-132` |

faulted 之后 **`begin` / `commit` / 写语句**统一返回 `DbError::DatabaseFaulted`
（检查点：`session.rs:113-115、135-137、374-376`）；**SELECT / `query` 读路径不检查
该标志**（`execute_select_statement` / `query_statement` 无 `is_faulted` 调用）——旧版
“execute / query 统一拒绝”的说法过宽，已按代码改正。faulted 状态需要真实 IO / 提交 /
检查点失败才能触发，仅靠公开 API 无法稳定复现，故上表状态影响是**代码级结论**；
Display 文本已实测（探针直接构造该公开变体）：

```text
SNIP12 DatabaseFaulted display=database faulted: writes rejected after WAL sync failure
```

（`src/error.rs:64-66`。）faulted 是**进程内**标志：重新 `Database::open` 会跑恢复
流程并按 WAL 裁定结果（`src/v1/mod.rs:88-114`）。备份口径的冻结契约见
`spec/v1/api.md` §5；完整备份恢复流程与实测见 [backup-recovery.md](backup-recovery.md)
（子任务 5 补建，子任务 7 复核可复现）。

## 8. 重启可见性与检查点

```rust
let db = Database::open(dir.join("bytes"))?;
let mut s = db.session()?;
s.execute("CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL, qty BIGINT CHECK (qty >= 0))")?;
s.execute("INSERT INTO probe VALUES (1,'a',1), (2,'b',2), (3,'b',3)")?;
s.execute("CREATE INDEX probe_tag ON probe(tag)")?;
let out = s.execute("SELECT id, tag FROM probe WHERE tag = 'b' ORDER BY id")?;
db.checkpoint()?;                        // 同步刷脏页 + 发布新的 data.gdb 基线
drop(s); drop(db);                       // 关闭进程

let db = Database::open(dir.join("bytes"))?;   // 新进程 = 恢复 + 重开
let mut s = db.session()?;
assert_eq!(s.execute("SELECT id, tag, qty FROM probe ORDER BY id")?.rows.len(), 3);
```

实测（探针逐字）：

```text
SNIP7 rows=[[BigInt(2), Text("b")], [BigInt(3), Text("b")]] stats=ExecStats { pages_read: 3, rows_visited: 2, rows_returned: 2 }
SNIP7 plan=Sort keys=[s0.c0 ASC] |   Project exprs=[s0.c0, s0.c1] |     Filter predicate=(s0.c1 = 'b') |       IndexScan table=probe index=probe_tag start=Included(0x046200) end=Excluded(0x046201) columns=[0, 1]
SNIP7 sizes data=16384 lock=0 wal=["wal-000001.log:32960"]
SNIP7 after reopen=[[BigInt(1), Text("a"), BigInt(1)], [BigInt(2), Text("b"), BigInt(2)], [BigInt(3), Text("b"), BigInt(3)]]
SNIP7 dup-after-reopen=primary key violation on probe: duplicate key BigInt(2)
SNIP7 check-after-reopen=CHECK violation on probe: qty>=0
```

索引与约束在重开后依旧有效（`probe_tag` 被 `IndexScan` 选中、`CHECK` 仍拒绝负值、
PK 仍拒绝重复）。重启一致性场景由 `tests/v1_application.rs`（本次实测 13 例通过）
覆盖；R 项映射见 [spec-matrix.md](spec-matrix.md)。

## 9. 单进程独占与 `DatabaseBusy`

```rust
let _db = Database::open(dir.join("bytes"))?;      // 持有 flock
let second = Database::open(dir.join("bytes"));    // 同一进程第二次 open 也一样
// Err(DatabaseBusy) → "database busy: another process holds the exclusive lock"
```

实测（同进程内第二次 `open`）：`SNIP8 in-process second open=database busy: another
process holds the exclusive lock`。跨进程版本的实测（`flock` 占锁 + CLI 去开，exit 1）
见 [quickstart.md](quickstart.md) 第 10 节与
[isolation-and-limits.md](isolation-and-limits.md) 第 4 节。

## 10. 旧格式检测

```rust
// 目录里只有 v0.1 的 geekdb.wal 时
Database::open(dir)?;
// Err(LegacyFormat) → "legacy v0.1 format: …/geekdb.wal exists but …/data.gdb is missing;
//                       v0.1 data is not read as v1"
```

实测该拒绝**之后**目录内容：`SNIP10 files=["geekdb.lock:0", "geekdb.wal:7"]` —— 门面会在
拒绝前创建 `geekdb.lock`；`data.gdb` 与 `wal/` 都不会被创建，旧数据也不会被读取或改写。
迁移路径见 [format-and-migration.md](format-and-migration.md)。

## 11. EXPLAIN 与索引判定

```rust
let plan = s.execute("EXPLAIN SELECT id FROM orders WHERE id = 1")?.explain;
```

实测 plan 文本（探针逐字，多行原样）：

```text
Project exprs=[s0.c0]
  Filter predicate=(s0.c0 = 1)
    IndexScan table=orders index=PRIMARY_KEY start=Included(0x038000000000000001) end=Included(0x038000000000000001) columns=[0]
```

`start=Included(..) / end=Excluded(..)` 是键编码后的区间边界（`src/v1/keycode.rs`），
和 CLI `--explain` 打印的是同一份文本。注意：`EXPLAIN` 只接受 `SELECT`。
“索引页数显著少于全扫”的实测依据有两处：`tests/v1_planner.rs:95-101` 在 **2 048 行**
数据集上断言 `indexed.pages_read * 5 < full.pages_read`；[perf-baseline.md](perf-baseline.md)
第 4 节在 **100 000 行**上记录最坏点查 4 页对全扫 6 668 页（`4 × 20 < 6668`）。
旧版“5 000 / 50 000 行”的说法没有对应记录，已改正。

## 12. `Send` / `!Sync`

```rust
fn assert_send<T: Send>() {}
assert_send::<Session>();      // 实测通过（SNIP12）
```

`Session` 可跨线程移动，但**不可**并发共享：`_not_sync: PhantomData<Cell<()>>`
（`src/v1/session.rs:99-105`）。探针 `src/bin/notsync.rs` 把 `&Session` 交给
`std::thread::spawn` 实测编译失败（exit 101，``E0277: `Cell<()>` cannot be shared
between threads safely``）。一个 session 同一时刻只有一个活动游标：
`query(&mut self) -> Rows<'_>`（`session.rs:186-189`）可变借用会话，游标存活期间再调
`query`/`execute` 触发 `E0499`（第 3 节实测）。并发模型见
[isolation-and-limits.md](isolation-and-limits.md)。

## 13. 仓库内可直接运行的示例

`examples/` 目录下**只有两个文件**（实测 `ls`）：

| 示例 | 命令 | 本次实测 |
| --- | --- | --- |
| `examples/orders_inventory.rs` | `cargo run --release --example orders_inventory` | exit 0，墙钟 2.88s；覆盖 DDL/DML/prepare+bind/流式/统计/显式事务/并发 `LockTimeout`/JOIN+GROUP BY 报表/`CHECK` 拒绝超卖/重启复核/`checkpoint` |
| `examples/order_inventory.rs` | `cargo run --release --example order_inventory` | exit 0，墙钟 2.88s；内容是 `include!("orders_inventory.rs")` 的薄壳，跑同一份代码 |

旧版表格里的 `examples/alias_relations.rs` 与 `examples/sql_cli_demo.rs` **不存在**，
两行已删除。

## 14. 验证记录（2026-12-03，本工作区实测）

探针命令均在探针目录 `/tmp/opencode/docverify-e6b2cdf97e08/apiprobe` 内执行
（本次实际用等价的 `--manifest-path` 形式）：

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo run --release --bin apiprobe`（仓库外探针，path 依赖本仓库） | 0 | 本文全部 SNIP/RL/LT 输出；转录 `08-apiprobe.log` |
| `cargo build --release --bin e0499`（探针，预期编译失败） | 101 | `E0499`：游标存活时再借 session |
| `cargo build --release --bin notsync`（探针，预期编译失败） | 101 | `E0277`：`Session` 非 `Sync` |
| `cargo test --test v1_api --test v1_cli`（派单字面命令） | **101** | **失败**：``error: no test target named `v1_api` ``；`tests/v1_api.rs`、`tests/v1_cli.rs` 不存在（交付缺口，如实记录） |
| `cargo test --test v1_public_api --test v1_application --test cli`（实际存在的最近目标） | 0 | 33 + 13 + 21 passed，0 failed；**不冒充上一条字面命令的通过** |
| `cargo run --example orders_inventory` | 0 | debug，含编译墙钟 8.52s |
| `cargo run --release --example orders_inventory` / `order_inventory` | 均 0 | 各 2.88s |

探针与原始转录在仓库外 `/tmp/opencode/docverify-e6b2cdf97e08/`，不进 Git。
R01–R16 的最终验收状态以 [spec-matrix.md](spec-matrix.md) 与
`spec/v1/acceptance-map.md` 为准。

## 15. `Database::table_names()`（R17 追加的公开 API，2026-12-04 探针实测）

第 0–14 节写于 R17 之前，未覆盖这个方法；本节按同一口径补一节。实现
`src/v1/mod.rs:144`（文档注释 `src/v1/mod.rs:138-143`），签名：

```rust
pub fn table_names(&self) -> Result<Vec<String>>   // Vec<String>，字典序，只列表名
```

口径（本轮实测，不引入推测）：

- 返回**字典序**表名 `Vec<String>`；空库（含刚直建出来的缺失目录）返回 `Vec::new()`。
- **只列表名**：`CREATE INDEX beta_i ON beta(id)` 之后仍只有 `["alpha", "beta"]`，
  索引名不出现；`DROP TABLE beta` 后消失，重开进程结果一致（持久化在 catalog 里）。
- 只持 `shared.catalog` 锁，**不参与 DB 闩、不产生快照**：显式事务内**尚未提交**的
  `CREATE TABLE` 会立即出现在返回值里，`ROLLBACK` 后又消失。同线程/跨线程都可调用
  （`Session` 本身 `!Sync`，见第 12 节；`Database` 是 `Send`，方法只取互斥锁）。
- 因此它适合 CLI `.tables`（`src/cli/shell.rs`、`src/cli/v1.rs` 都走这个方法）与
  "看目录里有什么表"，**不适合**当作隔离一致性检查；要确认已提交可见性请重开进程
  或先 `checkpoint`（本文第 8 节 / [quickstart.md](quickstart.md) 第 5 节）。

探针（仓库外临时 crate `/tmp/opencode/r17-docs-8d0bae643977/apiprobe`，`path` 依赖本仓库，
`cargo run --release --bin apiprobe -- $D/probe-db` → exit 0，逐字输出；探针不进 Git）：

```rust
let db = Database::open(&dir)?;                     // 缺失目录 → 直接创建（R17）
println!("empty: {:?}", db.table_names()?);
let mut s = db.session()?;
s.execute("CREATE TABLE beta (id BIGINT PRIMARY KEY)")?;
s.execute("CREATE TABLE alpha (id BIGINT PRIMARY KEY)")?;
s.execute("CREATE INDEX beta_i ON beta(id)")?;
println!("after ddl: {:?}", db.table_names()?);
let mut s2 = db.session()?;
s2.execute("BEGIN")?;
s2.execute("CREATE TABLE gamma (id BIGINT PRIMARY KEY)")?;
println!("inside open txn (other session): {:?}", db.table_names()?);
s2.execute("ROLLBACK")?;
println!("after rollback: {:?}", db.table_names()?);
s.execute("DROP TABLE beta")?;
println!("after drop: {:?}", db.table_names()?);
drop((s2, s, db));
let db2 = Database::open(&dir)?;
println!("reopened: {:?}", db2.table_names()?);
```

```text
empty: []
after ddl: ["alpha", "beta"]
inside open txn (other session): ["alpha", "beta", "gamma"]
after rollback: ["alpha", "beta"]
after drop: ["alpha"]
reopened: ["alpha"]
dir entries: ["geekdb.lock", "wal", "data.gdb"]
```

最后一行同时是 R17 的目录语义证据：一次 `Database::open(不存在的目录)` 之后，
目录里出现 `data.gdb` + `wal/` + `geekdb.lock`（数据库是目录，不是单文件）。

同一事务窗口内的对照探针（同 crate 的 `src/bin/latchprobe.rs`，`Config.lock_timeout = 200 ms`，
`cargo run --release --bin latchprobe -- $D/latch-db` → exit 0）证明"闩仍然生效、只是 `table_names()` 不等闩"：

```text
table_names during open txn: ["base", "pending"]
other session SQL read: Some("lock timeout: bounded wait exceeded")
table_names after rollback: ["base"]
```

CLI 侧同口径实测（`geekdb shell`，exit 0）：`BEGIN;` + `CREATE TABLE pending_t(…)` 后
`.tables` 输出 `committed_t` 与 `pending_t`，`ROLLBACK;` 后只剩 `committed_t`
（[quickstart.md](quickstart.md) 第 15.6 节）。

测试与状态：`cargo test --test v1_public_api` 本轮 35 passed（含
`table_names_starts_empty_on_a_missing_directory_and_tracks_ddl` 与
`table_names_is_visible_from_other_threads_and_consistent_with_sql` 两例）、
`cargo test --test v1_shell` 15 passed（`.tables` 端到端）。两例均是实现岗自测，
**没有独立 QA 入口**；该方法的公开契约**尚未进入 `spec/v1/api.md` §1**——§1 附录目前
只是待批草案（[progress.md](../progress.md) 第 1.12.1 节），冻结契约文件未被本任务改动
（`git diff --name-only -- spec/` 为空，见第 1.15.1 节）。
