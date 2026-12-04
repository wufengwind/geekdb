# v1 隔离级别、并发模型与限制

- 核对基线：HEAD `761c31ac7c6f6fa2c1c2c4467704a4bad1f0f1b5`（分支 `task/b7af7937c8ec`，
  恢复子任务 5）。`git diff f16f7af076f6fd8cb161c31fd565177c23971332..HEAD -- src spec tests Cargo.toml`
  为空：内核/契约/测试与 f16f7af 基线逐字节一致。构建与性能记录见
  [perf-baseline.md](perf-baseline.md)；R01–R16 入口/证据/缺口见 [spec-matrix.md](spec-matrix.md)。
- 子任务 7 复核（HEAD `d482681`，代码逐字节一致）：第 9 节 QA 目标已重跑确认
  （`v1_concurrency_acceptance` 16 passed / 87.15s、`v1_recovery --features failpoints` 3 passed /
  40.86s、`v1_transactions` 10、`v1_btree` 13、`v1_planner` 3，均 exit 0），第 4 节 `flock` 占锁
  `DatabaseBusy`（exit 1）与第 5 节 `--config` 拒绝（exit 1/2）已用 release CLI 复现；
  第 2/5 节锁超时/资源上限探针为子任务 5 实测，其结论由上述 `v1_concurrency_acceptance` 佐证。
  记录见 [progress.md](../progress.md) 第 1.11 节。
- 环境（实测）：Linux x86_64（内核 `6.14.0-37-generic`），rustc / cargo 1.100.1，
  28 逻辑 CPU，`MemTotal: 32539316 kB`。验证日期 2026-12-03。`cargo build --release` exit 0（5.35s）。
- 冻结口径来自 [spec/v1/transactions.md](../../spec/v1/transactions.md) §1；本文补的是
  **在当前 HEAD 上实测到的行为**，不改变承诺。所有数字/错误文本来自文中字面命令的真实输出
  （release CLI + 仓库外探针 `/tmp/opencode/iso5/probe`，只用 `geekdb::v1` 公开 API；
  转录在仓库外，不进 Git）。
- **验证入口现状（照实说）**：派单字面命令 `cargo test --test v1_release` 与隔离独立验收的
  acceptance-map 字面命令 `cargo test --test v1_isolation --test v1_concurrency`（R05）、
  `cargo test --test v1_session --test v1_concurrency`（R06）在本工作区**均 exit 101**
  （`no test target named …`，冻结目标名不存在，见 [spec-matrix.md](spec-matrix.md) §18）。
  实际存在的最近 QA 入口是 `tests/v1_concurrency_acceptance.rs`（R05/R06/R14，16 例），
  本轮实跑 exit 0。本文如实记录两者，不以实际入口的通过冒充字面命令通过，也不自行认定等价。

## 1. 对外声明的隔离级别

契约原文（`spec/v1/transactions.md:8`，对外文档必须逐字一致）：

> **serializable,串行写者。**

含义与实现（`src/v1/lock.rs`、`src/v1/session.rs`）：

- 进程内**一把全局读写闩** `DbLatch`（`lock.rs:18-84`）。写事务（`BEGIN` 或自动提交写语句）
  从开始到 COMMIT/ROLLBACK 持**排他闩**（`session.rs:112-123`）；读事务（`BEGIN READ`、
  自动提交 `SELECT`、流式 `Rows`）持**共享闩**（`session.rs:125-132`、:255-261）。
- 因此同一时刻**至多一个写事务**，且写事务与任何读事务互斥 → 构造上不存在脏读、
  丢失更新、write skew。**不实现 MVCC 版本链**（`transactions.md` §1 明写）。
- 读事务看到的是它拿到共享闩那一刻的一致快照。
- 公平性：有写者等待时新的共享请求排在它后面（写者优先，`lock.rs:44`），避免写者饿死；
  单闩、无锁升级、无嵌套获取 → **构造上不可能死锁**。
- 跨进程：**单进程独占**，第二进程 `open` 直接 `DatabaseBusy`；跨进程多写者明确不支持（第 4 节）。

## 2. 实测：同进程多会话（lock_timeout = 200 ms）

探针核心（完整程序在仓库外 `/tmp/opencode/iso5/probe`，只用公开 API）：

```rust
let db = Database::open_with_config(dir,
    Config { lock_timeout: Duration::from_millis(200), ..Config::default() })?;
let (mut a, mut b) = (db.session()?, db.session()?);
a.begin()?;                                   // A 持排他闩、未提交
let t0 = Instant::now();
let r = b.execute("SELECT id FROM t WHERE id = 1");   // B 抢共享闩
// r == Err(DbError::LockTimeout)，耗时 ≈ 200 ms
```

本轮实测（`t(id BIGINT PRIMARY KEY, v BIGINT)`，预置 1 行 `(1,10)`）：

| 场景 | 实测 | 耗时 |
| --- | --- | --- |
| S1 A `BEGIN`（未提交）时 B `SELECT` | `LockTimeout` | **200.04 ms** |
| S2 A `BEGIN` 时 B 再 `BEGIN` | `LockTimeout`；B `in_transaction()` 仍 `false`（**超时不留半个事务**） | 200.06 ms |
| S3 A `BEGIN READ` 时 B `INSERT` | `LockTimeout` | 200.08 ms |
| S4 A `BEGIN READ` 时 B `SELECT` | **正常返回** `[[BigInt(1)]]`（共享闩可并发持有） | 0.09 ms |
| S5 两个活动读者 A、B + 第三会话 C `BEGIN` | C `LockTimeout`；A、B 仍各自 `SELECT` 成功 `[[BigInt(10)]]`（**读者不受影响**） | 200.07 ms |
| S6 A `UPDATE v=99` 并 `COMMIT` 后 B `SELECT` | **正常返回** `[[BigInt(99)]]`（释放后可重试） | 0.02 ms |

`LockTimeout` 的 Display 文本是 `lock timeout: bounded wait exceeded`（`src/error.rs:73`）。
`transactions.md` §1 承诺“活动读者不因另一个会话 BEGIN 被拒绝”，S4/S5 就是它。

真实多线程下的行为由 `tests/v1_concurrency_acceptance.rs`（R05/R06/R14，16 例）覆盖：
同进程 ≥8 会话跨 `std::thread` 真并发、无脏读、无丢失更新、无 write skew、活动读者不被拒绝、
串行化历史可重建。本轮实跑 `cargo test --test v1_concurrency_acceptance` → **exit 0，
16 passed / 0 failed，86.63s**；R05 5 例（`r05_eight_sessions_never_observe_uncommitted_data`、
`r05_active_readers_are_not_rejected_by_a_waiting_writer`、`r05_no_lost_update_with_eight_writer_sessions`、
`r05_no_write_skew_between_two_deducting_sessions`、`r05_serializable_history_over_eight_sessions`）、
R06 8 例（含 `r06_lock_contention_times_out_bounded_and_retry_after_release_succeeds`、
`r06_zero_lock_timeout_fails_immediately_and_recovers`、`r06_second_process_gets_database_busy_and_reopen_succeeds`）。
**注意**：acceptance-map 的 R05/R06 字面目标名 `v1_isolation`/`v1_concurrency`/`v1_session`
不存在（exit 101），命名偏差待控制器裁决（[spec-matrix.md](spec-matrix.md) §18），本文不自行认定等价。

## 3. 会话模型

```text
Idle ─BEGIN─> Write(排他闩) ─COMMIT─> WAL 同步协议 ─> Idle
Idle ─begin_read─> Read(共享闩) ─COMMIT/ROLLBACK─> Idle
Idle ─写语句─> 隐式 Write ─成功─> 自动 COMMIT ─> Idle
Write ─语句错误─> rollback_statement ─> Write(事务保持活动)
Write ─ResourceLimit/Io─> rollback_txn(+Io 置 faulted)─> Idle
任意 ─Session drop─> 活动事务 rollback
```

（状态机来自 `spec/v1/transactions.md` §3；实现在 `src/v1/session.rs`。）

实测要点：

| 事项 | 证据 |
| --- | --- |
| `BEGIN` / `UPDATE` / `ROLLBACK` 后数据不变 | [quickstart.md](quickstart.md) §3（`id=5, amount=35` 未被改成 1）；[backup-recovery.md](backup-recovery.md) §2.1 副本 `id=5 → 35` |
| 语句失败只回滚该语句 | CLI 每条错误后打印 `note: the failed statement was fully rolled back; earlier statements in this session stay applied`（`src/cli/v1.rs:304-308`） |
| 多行 `INSERT` 违反 `CHECK` → 整条语句回滚 | [quickstart.md](quickstart.md) §3（`rows_total=200`，没有半条数据） |
| `ResourceLimit` → **整个事务**回滚 | 本轮探针（1 MiB 池，行形 `(i,'x',1)`）：`inserted_before_error=8349 in_txn_after=false`，重开后 `COUNT(id)=0`；同口径见 [api-examples.md](api-examples.md) §7 |
| `Session: Send`，故意 `!Sync` | `src/v1/session.rs:99-105`（`_not_sync: PhantomData<Cell<()>>`）；探针 `assert_send::<Session>()` 编译期通过 |
| 一个 session 同时只能有一个游标 | `query(&mut self) -> Result<Rows<'_>>`（`session.rs:186`）可变借用 session；游标存活期间再调 `query`/`execute` 触发编译期 `E0499`，必须先 `drop(rows)` |
| `Session::drop` 回滚活动事务 | 状态机 + `tests/v1_transactions.rs`（10 例，本轮 exit 0；`dropping_a_write_session_releases_the_latch`） |

## 4. 单进程独占与跨进程

`Database::open` 第一步就是对 `geekdb.lock` 做 `flock(LOCK_EX | LOCK_NB)`
（`ProcessLock`，`src/v1/pager.rs:480-505`，`LOCK_FILE_NAME` :23；打开顺序
`create_dir_all → flock → recover` 见 `src/v1/mod.rs:95-97`）。本轮实测三种触发方式：

```text
# 1) 探针 hold 打开目录并睡 4s（持 flock），另一个 CLI 立刻开同一目录
$ geekdb v1 /tmp/opencode/iso5/xproc -c "SELECT id FROM t"
error: cannot open v1 database in '/tmp/opencode/iso5/xproc': database busy: another process holds the exclusive lock
exit=1
# hold 释放后同一目录立刻可开，已提交数据可见
$ geekdb v1 /tmp/opencode/iso5/xproc -c "SELECT id FROM t"
| 1 |
exit=0

# 2) 外部程序用 flock 占住锁文件（内核之外的人也能看到锁是真的）
$ flock -x /tmp/opencode/iso5/xproc/geekdb.lock -c 'sleep 2' &
$ geekdb v1 /tmp/opencode/iso5/xproc -c "SELECT id FROM t"
error: cannot open v1 database in '/tmp/opencode/iso5/xproc': database busy: another process holds the exclusive lock
exit=1

# 3) 同一进程里第二次 Database::open(同一目录)（探针 busy）
BUSY in-process second open=DatabaseBusy display="database busy: another process holds the exclusive lock"
BUSY after_release reopen=ok rows=[[BigInt(10)]]
```

另测“后台 CLI 正在灌数”时第二进程被拒：`geekdb v1 race --file race.sql`（20 000 行
autocommit）后台运行，1s 后第二个 CLI 开同一目录 → `database busy …`（exit 1）；
灌数完成（exit 0）后 `SELECT COUNT(id)` = 20000。

放掉锁之后同一目录可以立刻重开（实测），并且已提交数据可见。
`DatabaseBusy` 的 Display 文本在 `src/error.rs:70-72`。

**这不是“可配置的并发开关”**：`--config lock_timeout=…` 只影响*进程内*闩的等待上限，
不会让第二个进程排队。多进程访问同一数据目录的推荐做法是**每个进程各持一份目录拷贝**
（见 [backup-recovery.md](backup-recovery.md)），或由宿主进程自己串行化。

## 5. 配置项与硬限制

| 项 | 默认 | 校验/边界 | 实测 |
| --- | --- | --- | --- |
| `buffer_pool_bytes` | 8 MiB（`DEFAULT_BUFFER_POOL_BYTES`，`src/v1/mod.rs:37`；下限 `MIN_BUFFER_POOL_BYTES` 1 MiB :38） | ≥ 1 MiB 且为 4096 的倍数，否则 `InvalidConfig`（`Config::validate` :62-77） | `--config buffer_pool_bytes=1024` → `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096`（exit 1） |
| `lock_timeout` | 5 000 ms（`mod.rs:54`） | `--config lock_timeout=<ms>`；0 = 立即失败不等待 | `--config lock_timeout=200 --stats` 回显 `lock_timeout_ms=200`；200 ms 下的超时见第 2 节 |
| `wal_segment_bytes` | 16 MiB（`mod.rs:39`） | ≥ 4096（`mod.rs:70-74`，与 `spec/v1/api.md:23` 一致） | 4096 / 8192 / 65535 实测建表写入可用（exit 0）；4095 → `invalid config: wal_segment_bytes must be >= 4096`（exit 1） |
| `wal_checkpoint_threshold_bytes` | 64 MiB（`mod.rs:40`） | 0 = 关闭自动检查点 | `--config wal_checkpoint_threshold_bytes=0 --stats` 回显 `wal_checkpoint_threshold_bytes=0`（exit 0） |
| 未知键 | — | 用法错误，exit 2 | `error: unknown --config key nope (expected buffer_pool_bytes, lock_timeout, wal_segment_bytes or wal_checkpoint_threshold_bytes)`（exit 2） |
| 单行内联上限 | `MAX_INLINE_ROW = 2048` 字节（`pager.rs:19`） | 超出走 `PAGE_OVERFLOW` 链 | 大文本行读写正常（`tests/v1_btree.rs`，本轮 13 passed exit 0） |
| 页大小 | 4096，固定 | 打开时校验 `page_size` | 见 [format-and-migration.md](format-and-migration.md) §3 |

**缓冲池是硬上限，不是提示**：单事务能弄脏的页数受池容量约束（`transactions.md` §4.5）。
本轮探针实测（行形 `(i, 'x', 1)`，`orders(id BIGINT PRIMARY KEY, customer TEXT NOT NULL,
amount BIGINT NOT NULL CHECK (amount > 0))`）：

- `buffer_pool_bytes = 1 MiB`：显式事务里连续单行 `INSERT` 到第 **8 349** 行报
  `resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame`，
  `in_transaction()` 变 `false`（**整事务回滚**），同会话随后 DDL/SELECT 正常，重开 `COUNT(id)=0`。
- 默认 8 MiB 池：**一条多行 `INSERT … VALUES` 50 000 行**单事务可提交（affected=50000，
  重开 COUNT=50000）；**100 000 行一条语句**触发同一 `ResourceLimit`，整事务回滚，重开 COUNT=0。
- **分批提交（每批数百到数千行）不受此限**——R01/R15 的 10 万、18 万行负载就是分批灌的
  （见 [perf-baseline.md](perf-baseline.md)）；迁移工具也按每 2000 行一个事务分批
  （`src/cli/tools.rs:26-29`）。

（旧版本文的 `10 612` 来自行形未知的外部探针、不可复现，已按本轮可复现探针的 `8 349` 改正；
与 [api-examples.md](api-examples.md) §7 同口径。）

## 6. SQL 能力边界（实测错误文本）

以下都来自当前 `target/release/geekdb v1`（本轮逐条实跑），不是推测：

| 用法 | 实测结果 |
| --- | --- |
| `SELECT 1`（无 `FROM`） | `syntax error: expected keyword FROM`（exit 1）——v1 的 `SELECT` 必须带 `FROM` |
| `ALTER TABLE …` / `TRUNCATE TABLE …` / `WITH …` / `SAVEPOINT …` | `syntax error: unexpected keyword ALTER at start of statement`（同形：`TRUNCATE` / `WITH` / `SAVEPOINT`）——**无 DDL 变更、无截断、无 CTE、无保存点** |
| `SELECT … WHERE a BETWEEN 10 AND 20` | `syntax error: expected exactly one statement: found trailing input or additional statements`（**`BETWEEN` 未实现**，改写为 `a >= 10 AND a <= 20` 实测返回 2 行 exit 0） |
| `WHERE b LIKE 'x%'` | `syntax error: expected exactly one statement: found trailing input or additional statements` |
| `SELECT UPPER(b) FROM t` | `syntax error: expected keyword FROM`（函数调用不被解析为投影） |
| `SELECT b \|\| b FROM t` | `syntax error: illegal character: '\|'`（契约把 `LIKE`/`\|\|`/字符串函数列为不支持，`spec/v1/sql.md:281` D9） |
| `SELECT … UNION SELECT …`、`FOR UPDATE` | `syntax error: expected exactly one statement: found trailing input or additional statements`（未实现） |
| `CREATE INDEX … (a, id)` | `syntax error: expected ')'`——**索引只支持单列** |
| `CREATE INDEX … (a) WHERE a > 10` | `syntax error: expected exactly one statement: found trailing input or additional statements`——**无部分索引** |
| `JOIN t t2 ON …`（别名不带 `AS`） | `syntax error: expected keyword ON`——表别名**必须写 `AS`**；`JOIN t AS t2 ON …` 实测返回 3 行 exit 0 |
| `ORDER BY <SELECT 别名>` | `unknown column: total`——排序键只能是底层列，不能用投影别名 |
| 相关子查询（`EXISTS (… i.id = o.id)`） | `unsupported: correlated subquery`；非相关 `IN (SELECT …)` 实测返回 2 行 exit 0 |
| `EXPLAIN INSERT …` | `unsupported: EXPLAIN currently requires a SELECT statement`；`EXPLAIN EXPLAIN …` → `syntax error: EXPLAIN cannot be nested` |
| CLI 里的 `?` 参数 | `parameter count mismatch: expected 1, found 0`——**CLI 不做参数绑定**，`?` 被解析成占位符但无值可绑 |
| CLI 里的 `$1` | `syntax error: illegal character: '$'`——`$` 在 v1 词法里非法；`prepare`/`bind` 只在 Rust API 有（见 [api-examples.md](api-examples.md) §4） |
| `GROUP BY` 选择不分组列 | `GROUP BY violation: customer`（`SELECT customer, COUNT(id) … GROUP BY amount`） |
| 整数除零 | `division by zero`（`SELECT id, id / 0 FROM t`） |
| 列数不符 | `syntax error: INSERT row 1 has 2 values but the column list has 1 columns` |

## 7. 计划器的取径规则（无代价模型）

`EXPLAIN` 实测（`tests/v1_planner.rs` 3 例本轮 exit 0 + 本节命令；表 `t(id PK, a BIGINT, b TEXT)`
3 行、`i_a ON t(a)`）：

| 谓词 | 计划（实测扫描算子） |
| --- | --- |
| `WHERE id = 2`（主键等值） | `IndexScan table=t index=PRIMARY_KEY start=Included(0x0380…02) end=Included(0x0380…02)` |
| `WHERE id > 1`（主键范围） | `IndexScan … start=Excluded(0x0380…01) end=Unbounded` |
| `WHERE a = 20`（二级索引等值，`i_a`） | `IndexScan table=t index=i_a start=Included(0x0380…14) end=Excluded(0x0380…15)` |
| `WHERE a > 5` / `a >= 5 AND a <= 25`（二级索引范围） | **`Scan table=t`**（不用二级索引） |
| `WHERE id = 1 OR id = 2` | **`Scan`**（不做 OR 的索引合并） |
| `ORDER BY id`（主键有序） | 仍然 `Sort keys=[s0.c0 ASC]`——**不会**用 B+Tree 顺序免排序 |
| `COUNT(*)` | `Aggregate group_by=[] aggs=[COUNT(*)] -> Scan table=t columns=[]`（投影下推到 0 列） |
| `WHERE id IN (SELECT id FROM t2)` | `Filter predicate=(s0.c0 IN (subquery#0)) -> Scan` |
| 自我连接 `t JOIN t AS t2 ON t.id=t2.id` | `Join kind=INNER on=(s0.c0 = s1.c0)` + 两个 `Scan`（其一 `alias=t2`） |

（每条计划外层都还有 `Project` / `Filter` 包装，上表只列关键扫描/连接算子；完整文本见
仓库外转录 `cli-boundaries.log`。）

计划器是**规则式**的：谓词/投影下推可观察，但没有统计信息与代价模型。
后果本轮复测（同一句 `SELECT id FROM orders WHERE customer = 'ada' ORDER BY id`，
200 行 / 7 页的 `orders` 表，与 [quickstart.md](quickstart.md) §4 同口径）：

| 状态 | 访问路径 | `pages_read` | `rows_visited` |
| --- | --- | --- | --- |
| 主键点查 `WHERE id = 7` | IndexScan PRIMARY_KEY | **2** | 1 |
| 建 `customer_idx` 前 | `Scan` | **7** | 200 |
| `CREATE INDEX customer_idx ON orders(customer)` 后 | `IndexScan customer_idx` | **102** | 50 |
| `DROP INDEX customer_idx` 后 | `Scan` | **7** | 200 |

索引在小表上把访问的**行数**降下来了（200→50），却把**页数**涨了约 15 倍（7→102）——
因为它没有代价模型可以比较。另外二级索引上的范围谓词（`amount >= 700`，建 `amount_idx` 后）
实测仍走 `Scan table=orders`，目前没有任何 hint 语法可以干预
（`grep -rn "USE INDEX" src/ tests/ spec/` 无命中，见 [quickstart.md](quickstart.md) §4）。

## 8. 其它明确限制

| 限制 | 说明 |
| --- | --- |
| 事务隔离不可调 | 没有 `READ COMMITTED` / `REPEATABLE READ` 语法；想改快照口径必须走 `BEGIN READ`（共享闩快照） |
| 无嵌套事务 / 保存点 | `SAVEPOINT` 语法未实现（第 6 节） |
| 无 DDL 变更 | 加列、改类型、重命名都要建新表搬数据（`ALTER TABLE` 未实现） |
| 无视图 / 触发器 / 存储过程 / 权限 | 解析器没有这些关键字 |
| 只有 Unix | `flock` 走 `libc` FFI，Windows 不支持（`spec/v1/storage-format.md:21`“仅支持 Unix”；`pager.rs:507-518`） |
| 非 durability 分级 | 每次提交都 `sync_all`（`session.rs:521-525` → `WalV1::append_commit`）；没有 `synchronous = OFF` 之类的开关 |
| 事务 ID / LSN 上限 | `next_txn_id` 溢出报 `resource limit: transaction id overflow`（`src/v1/session.rs:465-476`） |
| 未做真实掉电验证 | R04 只覆盖**进程中断**边界（`kill -9` / failpoint abort），见 [backup-recovery.md](backup-recovery.md) §5 |
| 交互式 shell 是**单会话**（R17） | `geekdb shell DIR` 与 `geekdb v1 DIR -i` 每进程只建一个 `Database` + 一个 `Session`（`src/cli/shell.rs::run`、`src/cli/v1.rs::run`），没有切库/多连接点命令；同目录第二进程 `database busy` exit 1（2026-12-04 实测）。第 3 节的多会话/多线程口径**只能通过库 API 得到** |
| shell 无行编辑 / 历史 / 补全（R17） | 输入是 `BufRead::read_line`；实测 `printf 'SELECT\x1b[C 1;\n.quit\n' \| geekdb shell DIR` 报 `syntax error: illegal character: '\u{1b}'`（exit 1）。触发：按方向键/Tab/Ctrl-R；预期：要么当作普通字符（当前行为），不应假装能编辑行 |
| shell 无参数绑定（R17） | 第 6 节两行 CLI 限制在两个 shell 入口同样成立（实测 `?` → `parameter count mismatch`；入口 B exit 1、入口 A exit 0） |
| shell 的 `.tables` 不参与闩/快照（R17） | 实测：`BEGIN;` + `CREATE TABLE pending_t(…)` 后 `.tables` 立即列出 `pending_t`，`ROLLBACK;` 后消失；因此它**不是**已提交表集合的一致性读取（库侧同口径见 [api-examples.md](api-examples.md) §15） |
| shell 的 TTY 行为只人工核对（R17） | 横幅/提示符/续行提示仅在 `script -qec … /dev/null` 伪终端下验证（exit 0）；真机终端的各 `TERM`、resize、Ctrl-C/SIGINT **未验证**，`tests/v1_shell.rs` 15 例全部走管道 |

## 9. 验证记录（2026-12-03，本工作区实测）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build --release` | 0 | Finished，5.35s |
| `cargo test --test v1_release`（派单字面命令） | **101** | **失败**：`no test target named 'v1_release'`。冻结 QA 目标不存在（spec-matrix R16/§18），如实记录 |
| `cargo test --test v1_isolation --test v1_concurrency`（acceptance-map R05 字面） | **101** | **失败**：`no test target named 'v1_isolation'`。冻结目标名不存在 |
| `cargo test --test v1_session --test v1_concurrency`（acceptance-map R06 字面） | **101** | **失败**：`no test target named 'v1_session'`。冻结目标名不存在 |
| `cargo test --test v1_concurrency_acceptance`（R05/R06/R14 实际 QA） | 0 | 16 passed / 0 failed，86.63s |
| `cargo test --test v1_recovery --features failpoints`（R04，backup-recovery §5 引用） | 0 | 3 passed / 0 failed，40.60s |
| `cargo test --test v1_transactions`（§3 Session drop 引用） | 0 | 10 passed / 0 failed，0.65s |
| `cargo test --test v1_btree`（§5 溢出行引用） | 0 | 13 passed / 0 failed，0.03s |
| `cargo test --test v1_planner`（§7 取径引用） | 0 | 3 passed / 0 failed，0.10s |
| 第 2 节探针 `lock`（S1–S6） | 0 | 超时 200.04–200.08 ms，S4/S6 正常返回 |
| 第 5 节探针 `rl` / `big` | 0 | 1 MiB 池 8349 行整事务回滚；8 MiB 池 50k 提交 / 100k ResourceLimit |
| 第 4 节探针 `busy` / `hold` + CLI / `flock` / 后台灌数 | 逐条标注 | 三种触发均 `DatabaseBusy` exit 1，释放后可开 |
| 第 5–7 节全部 CLI 命令 | 逐条标注 | 仓库外临时目录按序执行；转录 `cli-boundaries.log` |

原始转录与探针都在仓库外 `/tmp/opencode/iso5/`（`probe-lock-rl-busy.log`、`probe-big.log`、
`cli-xproc.log`、`cli-race.log`、`cli-boundaries.log`、`probe/`），不进 Git。
**2026-12-04 追加**：上表五行 R17 shell 限制在 HEAD `10f4ff9` 实跑（命令与退出码见
[quickstart.md](quickstart.md) 第 15.7 节），未改动第 1–7 节的 2026-12-03 实测值。
R01–R16 的最终验收状态以 [spec-matrix.md](spec-matrix.md) 与
`spec/v1/acceptance-map.md` 为准；本文只证明所列命令在当前 HEAD 可复现。