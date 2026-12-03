# v1 隔离级别、并发模型与限制

- 核对基线：HEAD `f16f7af076f6fd8cb161c31fd565177c23971332`（构建与测试记录见
  [perf-baseline.md](perf-baseline.md)）。
- 冻结口径来自 [spec/v1/transactions.md](../../spec/v1/transactions.md) §1；本文补的是
  **在当前 HEAD 上实测到的行为**，不改变承诺。

## 1. 对外声明的隔离级别

契约原文（`spec/v1/transactions.md:8`，对外文档必须逐字一致）：

> **serializable,串行写者。**

含义与实现（`src/v1/lock.rs`、`src/v1/session.rs`）：

- 进程内**一把全局读写闩** `DbLatch`。写事务（`BEGIN` 或自动提交写语句）从开始到
  COMMIT/ROLLBACK 持**排他闩**；读事务（`BEGIN READ`、自动提交 `SELECT`、流式 `Rows`）
  持**共享闩**。
- 因此同一时刻**至多一个写事务**，且写事务与任何读事务互斥 → 构造上不存在脏读、
  丢失更新、write skew。**不实现 MVCC 版本链**（`transactions.md` §1 明写）。
- 读事务看到的是它拿到共享闩那一刻的一致快照。
- 公平性：有写者等待时新的共享请求排在它后面（写者优先），避免写者饿死；
  单闩、无锁升级、无嵌套获取 → **构造上不可能死锁**。
- 跨进程：**单进程独占**，第二进程 `open` 直接 `DatabaseBusy`；跨进程多写者明确不支持。

## 2. 实测：同进程多会话

复现程序 `/tmp/gdbdocfault`（只用 `geekdb::v1` 公开 API，`Config.lock_timeout = 200ms`）：

| 场景 | 实测 |
| --- | --- |
| A `BEGIN`（未提交）时 B 执行 `SELECT` | `lock timeout: bounded wait exceeded`，耗时 **200.08 ms**（= `lock_timeout`） |
| A `BEGIN` 时 B 再 `BEGIN` | 同上；且 B 的 `in_transaction()` 仍为 `false`（**超时不会留下半个事务**） |
| A `BEGIN READ` 时 B 执行 `INSERT` | `lock timeout: bounded wait exceeded`，200.09 ms |
| A `BEGIN READ` 时 B 执行 `SELECT` | **正常返回**（共享闩可并发持有） |
| 两个活动读者 + 第三个会话 `BEGIN` | 写者 `lock timeout: bounded wait exceeded`（200.07 ms），读者不受影响 |

`LockTimeout` 的 Display 文本在 `src/error.rs:73`（`lock timeout: bounded wait exceeded`）；
`transactions.md` §1 承诺“活动读者不因另一个会话 BEGIN 被拒绝”，上表最后两行就是它。

真实多线程下的行为由 `tests/v1_concurrency_acceptance.rs`（R05/R06/R14，16 例）覆盖：
同进程 ≥8 会话跨 `std::thread` 真并发、无脏读、无丢失更新、活动读者不被拒绝。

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
| `BEGIN` / `UPDATE` / `ROLLBACK` 后数据不变 | quickstart 第 4 节（`id=5, amount=35` 未被改成 1） |
| 语句失败只回滚该语句 | CLI 在每条错误后打印 `note: the failed statement was fully rolled back; earlier statements in this session stay applied` |
| 多行 `INSERT` 违反 `CHECK` → 整条语句回滚 | quickstart 第 5 节（`rows_total=200`，没有半条数据） |
| `ResourceLimit` → **整个事务**回滚 | `/tmp/gdbdocfault`：`inserted_before_error=10612 in_txn_after=false`，重开后 `COUNT(id)=0` |
| `Session: Send`，故意 `!Sync` | `src/v1/session.rs:176-184`（`_not_sync: PhantomData<Cell<()>>`）；`assert_send::<Session>()` 实测通过 |
| 一个 session 同时只能有一个游标 | `Rows<'s>` 可变借用 session；游标存活期间再调 `query`/`execute` 触发编译期 `E0499`（实测），必须先 `drop(rows)` |
| `Session::drop` 回滚活动事务 | 状态机 + `tests/v1_transactions.rs`（10 例） |

## 4. 单进程独占与跨进程

`Database::open` 第一步就是对 `geekdb.lock` 做 `flock(LOCK_EX | LOCK_NB)`
（`src/v1/pager.rs` 的 `ProcessLock`；顺序见 `src/v1/mod.rs:88-115`）。

实测三种触发方式：

```text
# 1) 后台 CLI 正在跑，另一个 CLI 立刻打开同一目录
error: cannot open v1 database in './s50000': database busy: another process holds the exclusive lock
exit=1

# 2) 外部程序用 flock 占住锁文件（内核之外的人也能看到锁是真的）
$ flock -x ./s50000/geekdb.lock -c 'sleep 2' &
$ geekdb v1 ./s50000 -c "SELECT id FROM t"
error: cannot open v1 database in './s50000': database busy: another process holds the exclusive lock
exit=1

# 3) 同一进程里第二次 Database::open(同一目录)
open: DatabaseBusy
```

放掉锁之后同一目录可以立刻重开（实测），并且已提交数据可见。

**这不是“可配置的并发开关”**：`--config lock_timeout=…` 只影响*进程内*闩的等待上限，
不会让第二个进程排队。多进程访问同一数据目录的推荐做法是**每个进程各持一份目录**，
或由宿主进程自己串行化。

## 5. 配置项与硬限制

| 项 | 默认 | 校验/边界 | 实测 |
| --- | --- | --- | --- |
| `buffer_pool_bytes` | 8 MiB（`DEFAULT_BUFFER_POOL_BYTES = 8 * 1024 * 1024`，`src/v1/mod.rs:31`） | ≥ 1 MiB 且为 4096 的倍数，否则 `InvalidConfig` | `--config buffer_pool_bytes=1024` → `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096`（exit 1） |
| `lock_timeout` | 5 000 ms | `--config lock_timeout=<ms>` | 200 ms 下的超时见第 2 节 |
| `wal_segment_bytes` | 16 MiB | ≥ 4096（`src/v1/mod.rs:64-77`，与 `spec/v1/api.md:23` 一致） | 4096 / 8192 / 65535 实测可用；4095 → `invalid config: wal_segment_bytes must be >= 4096` |
| `wal_checkpoint_threshold_bytes` | 64 MiB | 0 = 关闭自动检查点 | `--config wal_checkpoint_threshold_bytes=0` 实测回显 0 |
| 未知键 | — | 用法错误，exit 2 | `error: unknown --config key nope (expected buffer_pool_bytes, lock_timeout, wal_segment_bytes or wal_checkpoint_threshold_bytes)` |
| 单行内联上限 | `MAX_INLINE_ROW = 2048` 字节 | 超出走 `PAGE_OVERFLOW` 链 | 大文本行读写正常（`tests/v1_btree.rs`） |
| 页大小 | 4096，固定 | 打开时校验 `page_size` | 见 [format-and-migration.md](format-and-migration.md) §3 |

**缓冲池是硬上限，不是提示**：单事务能弄脏的页数受池容量约束。实测
`buffer_pool_bytes = 1 MiB` 时，显式事务里连续 `INSERT` 到第 **10 612** 行报
`resource limit: buffer pool is full of pinned or uncommitted pages; no evictable frame`，
事务被整体回滚（第 3 节）。默认 8 MiB 池下，单事务 50 000 行
（`INSERT … VALUES` 多行一条语句）可提交，100 000 行一条语句则触发同一错误；
**分批提交（每批数百到数千行）不受此限**——R01/R15 的 10 万、18 万行负载就是分 200/900 批灌的
（见 [perf-baseline.md](perf-baseline.md)）。

## 6. SQL 能力边界（实测错误文本）

以下都来自当前 `target/release/geekdb v1`，不是推测：

| 用法 | 实测结果 |
| --- | --- |
| `SELECT 1`（无 `FROM`） | `syntax error: expected keyword FROM`（exit 1）——v1 的 `SELECT` 必须带 `FROM` |
| `ALTER TABLE …` / `TRUNCATE TABLE …` / `WITH …` / `SAVEPOINT …` | `syntax error: unexpected keyword ALTER at start of statement`（同形：`TRUNCATE` / `WITH` / `SAVEPOINT`）——**无 DDL 变更、无截断、无 CTE、无保存点** |
| `SELECT … WHERE a BETWEEN 10 AND 20` | `syntax error: expected exactly one statement: found trailing input or additional statements`（**`BETWEEN` 未实现**，改写为 `a >= 10 AND a <= 20` 实测可用） |
| `WHERE b LIKE 'x%'`、`UPPER(b)`、`a \|\| b` | 同上语法错误——契约本身就把 `LIKE` / `\|\|` / 字符串函数列为不支持（`spec/v1/sql.md:281` D9） |
| `SELECT … UNION SELECT …`、`FOR UPDATE` | 语法错误（未实现） |
| `CREATE INDEX … (a, id)` | `syntax error: expected ')'`——**索引只支持单列**；带 `WHERE` 的部分索引同样报语法错误 |
| `JOIN t t2 ON …`（别名不带 `AS`） | `syntax error: expected keyword ON`——表别名**必须写 `AS`**；`JOIN t AS t2 ON …` 实测可用 |
| `ORDER BY <SELECT 别名>` | `unknown column: total`——排序键只能是底层列，不能用投影别名 |
| 相关子查询 | `unsupported: correlated subquery`；非相关 `IN` / `EXISTS` / 标量子查询实测可用 |
| `EXPLAIN INSERT …` | `unsupported: EXPLAIN currently requires a SELECT statement`；`EXPLAIN EXPLAIN …` → `syntax error: EXPLAIN cannot be nested` |
| CLI 里的 `?` / `$1` 参数 | `syntax error: illegal character: '$'`——**CLI 不做参数绑定**，`prepare`/`bind` 只在 Rust API 有（见 [api-examples.md](api-examples.md) §4） |
| `GROUP BY` 选择不分组列 | `GROUP BY violation: customer` |
| 整数除零 | `division by zero` |
| 列数不符 | `syntax error: INSERT row 1 has 2 values but the column list has 1 columns` |

## 7. 计划器的取径规则（无代价模型）

`EXPLAIN` 实测（`tests/v1_planner.rs` 3 例 + 本节命令）：

| 谓词 | 计划 |
| --- | --- |
| `WHERE id = 2`（主键等值） | `IndexScan table=t index=PRIMARY_KEY start=Included(…) end=Included(…)` |
| `WHERE id > 1`（主键范围） | `IndexScan … start=Excluded(…) end=Unbounded` |
| `WHERE a = 20`（二级索引等值，`i_a`） | `IndexScan table=t index=i_a start=Included(0x…14) end=Excluded(0x…15)` |
| `WHERE a > 5` / `a >= 5 AND a <= 25`（二级索引范围） | **`Scan`**（不用二级索引） |
| `WHERE id = 1 OR id = 2` | **`Scan`**（不做 OR 的索引合并） |
| `ORDER BY id`（主键有序） | 仍然 `Sort keys=[s0.c0 ASC]`——**不会**用 B+Tree 顺序免排序 |
| `COUNT(*)` | `Aggregate group_by=[] aggs=[COUNT(*)] -> Scan table=t columns=[]`（投影下推到 0 列） |
| `WHERE id IN (SELECT …)` | `Filter predicate=(s0.c0 IN (subquery#0)) -> Scan` |
| 自我连接 | `Join kind=INNER on=(s0.c0 = s1.c0)` + 两个 `Scan`（其一 `alias=t2`） |

计划器是**规则式**的：谓词/投影下推可观察，但没有统计信息与代价模型。
后果实测过（同一句 `SELECT id FROM orders WHERE customer = 'ada' ORDER BY id`，200 行 / 7 页的表）：
建 `customer_idx` 后走 `IndexScan`，`pages_read=102 rows_visited=50`；
不建（或 `DROP INDEX` 后）走 `Scan`，`pages_read=7 rows_visited=200`（见
[quickstart.md](quickstart.md) 第 4 节）。索引在小表上把访问的**行数**降下来了，
却把**页数**涨了 15 倍——因为它没有代价模型可以比较。另外二级索引上的范围谓词
（`amount >= 700`）实测不建索引也走 `Scan`，目前没有任何 hint 语法可以干预。

## 8. 其它明确限制

| 限制 | 说明 |
| --- | --- |
| 事务隔离不可调 | 没有 `READ COMMITTED` / `REPEATABLE READ` 语法；想改快照口径必须走 `BEGIN READ`（共享闩快照） |
| 无嵌套事务 / 保存点 | `SAVEPOINT` 语法未实现（第 6 节） |
| 无 DDL 变更 | 加列、改类型、重命名都要建新表搬数据（`ALTER TABLE` 未实现） |
| 无视图 / 触发器 / 存储过程 / 权限 | 解析器没有这些关键字 |
| 只有 Unix | `flock` 走 `libc`，Windows 不支持（`spec/v1/storage-format.md` §1 明写“仅支持 Unix”） |
| 非durability分级 | 每次提交都 `sync_all`；没有 `synchronous = OFF` 之类的开关 |
| 事务 ID / LSN 上限 | `next_txn_id` 溢出报 `resource limit: transaction id overflow`（`src/v1/session.rs:465-477`） |
| 未做真实掉电验证 | R04 只覆盖**进程中断**边界（`kill -9` / failpoint abort），见 [backup-recovery.md](backup-recovery.md) §5 |
