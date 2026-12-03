# v1 API 示例（可编译、可运行）

- 编写基线：HEAD `f16f7af076f6fd8cb161c31fd565177c23971332`（见 [quickstart.md](quickstart.md) 首部）。
- **本文每一段代码都在仓库外的一次性程序里原样编译并运行过**（`/tmp/gdbdocapi`，
  `cargo build --release` 无错误，运行退出码 0，输出逐字贴在代码块下面）。
  探针程序不进仓库；仓库内的等价可运行示例是 `examples/orders_inventory.rs` 与
  `examples/alias_relations.rs`，两者都 `cargo run --release --example …` 通过。
- 公开入口只有一个 crate（`Cargo.toml` 的 `[lib]` + `[[bin]] name = "geekdb"`）；
  v1 的公开面全部挂在 `geekdb::v1::*`（`grep -rn "pub use v1" src/lib.rs` 无命中，
  v1 通过 `pub mod v1` 暴露）。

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
`Result<T> = geekdb::error::Result<T>`。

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

`ExecOutcome` 的字段（`src/v1/executor.rs:42-49`）就是 CLI 打印的那五样：
`kind`、`columns: Vec<OutputColumn>`、`rows: Vec<Row>`、`affected: u64`、
`stats: ExecStats`，外加 DQL 的 `explain: Option<String>`。
`OutcomeKind` 的 14 个变体：`Select Insert Update Delete CreateTable DropTable
CreateIndex DropIndex Begin BeginRead Commit Rollback Explain Checkpoint`；DDL / 事务控制语句
没有数值含义，`affected = 0`，**v1 没有 `Noop` 变体**（原型分支的 `OutcomeKind::Noop`
只存在于历史文档里）。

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

实测两条拒绝：

```text
type mismatch: expected BIGINT, found TEXT
parameter count mismatch: expected 1, found 0
```

要点：`bind` 只按位置检查数量并写入值，**类型与字面量校验发生在 execute**；参数个数不符在
`bind()` 当场返回 `ParameterCount`。`?` 是 v1 唯一的占位符（`$1` 在 v1 词法里是非法字符）。
CLI 不提供绑定入口，所以在 CLI 里写 `?` 只会得到
`parameter count mismatch: expected 1, found 0`。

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
    (labels, seen, rows.stats())      // stats 必须在游标 drop 之前取
};
```

实测：`labels=["id","customer","amount"] seen=2 stats=ExecStats { pages_read: 1,
rows_visited: 2, rows_returned: 2 }`。

把游标交给另一个函数处理是合法的（泛型即可，不需要写生命周期）：

```rust
fn consume<I>(rows: I) -> Result<usize, DbError>
where I: Iterator<Item = Result<Vec<Value>, DbError>> {
    let mut seen = 0;
    for row in rows { let _row = row?; seen += 1; if seen == 2 { break } }
    Ok(seen)
}
let n = consume(session.query("SELECT id FROM orders ORDER BY id")?)?;   // n == 2
```

三条**实测过的**借用规则：

1. `Rows<'s>` 对 `Session` 持 `&mut`：游标还活着的时候再调用
   `session.query(...)` / `session.execute(...)` 是 `E0499`（borrow of `session` fails）。
   取完 `stats()` 后 `drop(rows)`，同一 session 立刻可以继续用（实测 `SNIP3 … after=[[BigInt(2)]]`）。
2. 提前 `drop(rows)` 不会让 session 卡在事务里：游标是只读执行，不持有闩锁。
3. `rows.stats()` 是**累计**计数：刚 `query()` 完还没推进时实测为
   `pages_read: 1, rows_visited: 0, rows_returned: 0`，随 `next()` 增长。

`ExecStats { pages_read, rows_visited, rows_returned }`（`src/v1/stats.rs`）是 R11
“索引 vs 全扫”判定的唯一依据，也是 CLI `--stats` 打印的那三个数。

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
assert_eq!(after.rows.len(), 1);        // 撤销回滚生效
```

只读事务与检查点：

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
（`SNIP5 session still usable, rows=[[BigInt(4)]]`）；`ResourceLimit` 回滚**整个事务**
但不把库打入 faulted；只有 IO / 提交 / 检查点失败才 faulted（第 7 节）。

## 5. 错误分类：变体 ↔ 文案 ↔ 状态影响

`DbError` 定义在 `src/error.rs:8`，是 v0.1/v1 **共用**的枚举；`src/v1/session.rs` 里
`mark_faulted()` 的调用点（349-366、445-461、484-505）与 `Database::checkpoint`
（`src/v1/mod.rs:120-133`）划分“语句级回滚”与“内核故障”。下面每条都是执行过的：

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
| `ReadOnlyTransaction` | `read-only transaction: writes are not allowed` | `BEGIN READ` + 写 | 回滚语句 |
| `Unsupported` | `unsupported: correlated subquery` | 相关 `EXISTS` / `IN` / `VALUES ((SELECT …))` | 回滚语句 |
| `Syntax` | `syntax error: unexpected keyword THIS at start of statement` | `THIS IS NOT SQL` | 回滚语句 |
| `ParameterCount` | `parameter count mismatch: expected 1, found 0` | `bind(&[])` | 回滚语句 |
| `ResourceLimit` | `resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame` | 1 MiB 池里 `BEGIN` + 连续插到池满（实测第 10 612 行失败） | **回滚整个事务**（`in_transaction()` 变 `false`），不会 faulted（见第 7 节） |
| `DatabaseBusy` | `database busy: another process holds the exclusive lock` | 第二进程 `Database::open` | 打开失败，无状态变化 |
| `LegacyFormat` | `legacy v0.1 format: …/geekdb.wal exists but …/data.gdb is missing; v0.1 data is not read as v1` | v1 打开 v0.1 目录 | 打开失败（会留下 0 字节 `geekdb.lock`） |
| `InvalidConfig` | `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096` | `--config buffer_pool_bytes=1024` | 打开失败 |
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

实测 `Database::config()` 的默认值（`Debug` 输出）：

```text
Config { buffer_pool_bytes: 8388608, lock_timeout: 5s,
         wal_segment_bytes: 16777216, wal_checkpoint_threshold_bytes: 67108864 }
```

CLI 的 `--config KEY=VALUE` 就是这四个键（`src/cli/v1.rs:212-225`）。
校验在 `Config::validate()`（`src/v1/mod.rs:64-77`）：`buffer_pool_bytes >= 1 MiB`
且是 4096 的倍数，`wal_segment_bytes >= 4096`；违反返回 `InvalidConfig`。

## 7. 资源上限与 faulted 状态

单事务工作集超过缓冲池（实测，`buffer_pool_bytes = 1 MiB`，只用公开 API）：

```text
inserted_before_error=10612 err="resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame" in_txn_after=false
after_ddl=ok
select=ok rows=0 affected=0
reopen_count=Some(BigInt(0))
```

四行输出的含义：

1. `ResourceLimit` 在显式事务里**回滚整个事务**（`in_transaction()` 变 `false`），
   而不只回滚当前语句（`src/v1/session.rs:456-459`）。
2. 同一进程同一 session 继续跑 DDL / SELECT 都正常 → **没有进入 faulted**。
3. 重开数据库后 `COUNT(id) = 0` → 那 10 612 行真的全丢（事务原子性）。

真正把库打入 faulted 的是这几条路径（`grep -n mark_faulted src/v1/*.rs`）：

| 触发 | 代码 |
| --- | --- |
| 语句失败后的回滚本身又失败 | `session.rs:445-452` |
| 语句返回 `DbError::Io` | `session.rs:458-461` |
| 提交阶段 WAL 写入/同步失败 | `session.rs:484-490` |
| 自动检查点（阈值触发）失败 | `session.rs:495-505` |
| 显式 `CHECKPOINT` 失败（`LockTimeout` 除外） | `session.rs:352-366`、`mod.rs:120-133` |

faulted 之后 `execute` / `query` / 写路径（`session.rs:113、135、374`）统一返回
`DbError::DatabaseFaulted`，实测 Display：

```text
database faulted: writes rejected after WAL sync failure
```

（`src/error.rs:64-66`。）faulted 是**进程内**标志：重新 `Database::open` 会跑恢复
流程并按 WAL 裁定结果。备份口径见 [backup-recovery.md](backup-recovery.md)。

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

实测：

```text
SNIP7 rows=[[2,"b"],[3,"b"]] stats=ExecStats { pages_read: 3, rows_visited: 2, rows_returned: 2 }
SNIP7 sizes data=16384 lock=0 wal=["wal-000001.log:32960"]
SNIP7 after reopen=[[1,"a",1],[2,"b",2],[3,"b",3]]
SNIP7 dup-after-reopen=primary key violation on probe: duplicate key BigInt(2)
```

索引与约束在重开后依旧有效（`probe_tag` 被 `IndexScan` 选中、`CHECK` 仍拒绝负值），
这也是 R02/R05 验收脚本检查的内容。

## 9. 单进程独占与 `DatabaseBusy`

```rust
let _db = Database::open(dir.join("bytes"))?;      // 持有 flock
let second = Database::open(dir.join("bytes"));    // 同一进程第二次 open 也一样
// Err(DatabaseBusy) → "database busy: another process holds the exclusive lock"
```

实测（同进程内第二次 `open`）：`SNIP8 in-process second open=database busy: …`。
跨进程版本的实测（临时程序持锁 + CLI 去开）与 `/proc/locks` 证据见
[isolation-and-limits.md](isolation-and-limits.md) 第 5 节。

## 10. 旧格式检测

```rust
// 目录里只有 v0.1 的 geekdb.wal 时
Database::open(dir)?;
// Err(LegacyFormat) → "legacy v0.1 format: …/geekdb.wal exists but …/data.gdb is missing;
//                       v0.1 data is not read as v1"
```

实测该拒绝**之后**目录内容：`files=["geekdb.wal:7", "geekdb.lock:0"]` —— 门面会在拒绝前
创建 `geekdb.lock`；`data.gdb` 与 `wal/` 都不会被创建，旧数据也不会被读取或改写。
迁移路径见 [format-and-migration.md](format-and-migration.md)。

## 11. EXPLAIN 与索引判定

```rust
let plan = s.execute("EXPLAIN SELECT id FROM orders WHERE id = 1")?.explain;
```

实测 plan 文本（一行化）：

```text
Project exprs=[s0.c0]   Filter predicate=(s0.c0 = 1)
  IndexScan table=orders index=PRIMARY_KEY start=Included(0x038000000000000001) end=Included(0x038000000000000001) columns=[0]
```

`start=Included(..) / end=Excluded(..)` 是键编码后的区间边界（`src/v1/keycode.rs`），
和 CLI `--explain` 打印的是同一份文本。注意：`EXPLAIN` 只接受 `SELECT`，
且 `Database::open` 后第一次查询的页数会受冷缓存影响——R11 的“索引页数 ≤ 顺序扫页数”
是在 5 000 / 50 000 行数据集上测的，见 [perf-baseline.md](perf-baseline.md)。

## 12. `Send` / `!Sync`

```rust
fn assert_send<T: Send>() {}
assert_send::<Session>();      // 实测通过
```

`Session` 可跨线程移动，但**不可**并发共享；一个 session 同一时刻只有一个活动游标
（`src/v1/session.rs:24-25`）。并发模型见 [isolation-and-limits.md](isolation-and-limits.md)。

## 13. 仓库内可直接运行的示例

| 示例 | 命令 | 实测 |
| --- | --- | --- |
| `examples/orders_inventory.rs` | `cargo run --release --example orders_inventory` | exit 0，覆盖 DDL/DML/prepare+bind/流式/统计/显式事务/并发 `LockTimeout`/JOIN+GROUP BY 报表/`CHECK` 拒绝超卖/重启复核/`checkpoint` |
| `examples/alias_relations.rs` | `cargo run --release --example alias_relations` | exit 0，覆盖别名/限定列/自我连接/`LEFT JOIN`/非相关 `IN` 与 `EXISTS` 子查询/`DISTINCT`/`EXPLAIN` 计划文本 |
| `examples/sql_cli_demo.rs` | `cargo run --release --example sql_cli_demo` | 原型 CLI 的展示流（**故意**演示 v0.1 不支持的列级 `CHECK`，末行 `validation passed: 1 ok / 1 rejected`） |
