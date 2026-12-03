# GeekDB v1 快速上手（内核 CLI）

- 编写基线：任务分支 `task/ce3baf90f286`，HEAD `f16f7af076f6fd8cb161c31fd565177c23971332`。
- 环境：Linux x86_64（内核 6.6.102），rustc / cargo 1.100.1，28 逻辑 CPU，约 31 GiB 内存。
- **本文的命令与输出是在该基线上按顺序实际执行得到的**（原始转录在仓库外
  `/tmp/docverify/16-qs3.log`；仓库不保存运行时目录，见 `.gitignore` 的 `*.db` / `*.wal`）。
  长结果表用 `…` 省略中间行，其余逐字保留；`exit=` 是每条命令的真实退出码。
- **v0.1 是历史原型**：`docs/quickstart.md` 记录的是 v0.1 演示引擎的 CLI 用法，只作回归
  基线。v1 的 R01–R16 状态一律以 [spec-matrix.md](spec-matrix.md) 为准，本文不对任何需求
  条目作“已验收”结论。
- 依赖边界：`Cargo.toml` 只有 `serde`、`serde_json`、`crc32fast`，**没有第三方数据库依赖**；
  `grep -rn "todo!\|unimplemented!" src/` 与 `grep -rn "TODO\|FIXME" src/` 均无命中（退出码 1）。

## 0. 构建与入口

```sh
$ cargo build --release
$ ls -l target/release/geekdb
-rwx------ 2 root root 1934928 12月  3 09:50 target/release/geekdb
```

一个二进制里有两个互不相通的门面：

| 入口 | 引擎 | 说明 |
| --- | --- | --- |
| `geekdb --data-dir DIR --execute SQL` | v0.1 历史原型 | 只有 `geekdb.wal`，没有页式存储 |
| `geekdb v1 DIR [选项]` | v1 内核（产品方向） | `data.gdb` + `wal/` + `geekdb.lock` |
| `geekdb migrate V0DIR V1DIR` | 一次性离线迁移 | 只读 v0.1 目录，写新的 v1 目录 |
| `geekdb checkpoint DIR` | v1 显式检查点 | 打印 `data.gdb` 与 WAL 的真实字节数 |

退出码（实测）：成功 `0`，执行期错误 `1`，用法错误 `2`。

## 1. 一个 v1 数据目录长什么样

```sh
$ geekdb v1 ./shop -c "CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT NOT NULL, amount BIGINT NOT NULL CHECK (amount > 0))"
table created
exit=0
$ ls -l ./shop ./shop/wal
./shop:
-rw------- 1 root root 12288 data.gdb
-rw------- 1 root root     0 geekdb.lock
drwx------ 2 root root  4096 wal

./shop/wal:
-rw------- 1 root root 12340 wal-000001.log
```

- `data.gdb`：4 KiB 页，`GDB1` 魔数 + 格式版本 `2`（首 16 字节
  `0100 0000 0400 0000 0000 0000 7ce6 a4af`），只由内核写入。
- `wal/wal-<seq>.log`：增量 WAL 段，默认段上限 16 MiB，超过滚动新段。
- `geekdb.lock`：`flock` 文件（0 字节），**同一目录同时只允许一个进程打开**。

## 2. 批量导入、查询与执行统计

`load.sql` 由脚本生成：200 行装进一个事务。

```sh
$ geekdb v1 ./shop --file load.sql
transaction started
200 row(s) affected
committed
exit=0

$ geekdb v1 ./shop -c "SELECT id, customer, amount FROM orders ORDER BY amount DESC LIMIT 3" --stats
config: buffer_pool_bytes=8388608 lock_timeout_ms=5000 wal_segment_bytes=16777216 wal_checkpoint_threshold_bytes=67108864
+-----+----------+--------+
| id  | customer | amount |
+-----+----------+--------+
| 200 | cy       | 1400   |
| 199 | bob      | 1393   |
| 198 | ada      | 1386   |
+-----+----------+--------+
(3 rows)
stats: pages_read=7 rows_visited=200 rows_returned=3
exit=0
```

`config:` 行是本次会话实际生效的配置，`stats:` 行是内核 `ExecStats` 的真实计数
（读过多少页、访问多少行、返回多少行），不是估算值。

## 3. 事务、回滚与语句原子性

```sh
$ geekdb v1 ./shop -c "BEGIN" -c "UPDATE orders SET amount = 1 WHERE id = 5" -c "ROLLBACK" -c "SELECT id, amount FROM orders WHERE id = 5"
transaction started
1 row(s) affected
rolled back
+----+--------+
| id | amount |
+----+--------+
| 5  | 35     |
+----+--------+
(1 row)
exit=0

# 回滚生效：第 5 行仍是原值 35（id * 7 = 35），不是被 UPDATE 过的 1

$ geekdb v1 ./shop -c "INSERT INTO orders VALUES (201,'eve', 5), (202,'fox', -1)"
error: -c: CHECK violation on orders: amount>0
note: the failed statement was fully rolled back; earlier statements in this session stay applied
exit=1

$ geekdb v1 ./shop -c "SELECT COUNT(id) AS rows_total FROM orders"
+------------+
| rows_total |
+------------+
| 200        |
+------------+
(1 row)                    # 仍是 200：整条多行 INSERT 被原子回滚，第一行也没留下
exit=0
```

- 多行写语句违反约束时**整条语句**回滚（R07），同一会话之后的语句继续可用（R06）。
- 只读事务里写数据被拒绝：

```sh
$ geekdb v1 ./shop -c "BEGIN READ" -c "INSERT INTO items VALUES (9, 'x')"
read-only transaction started
error: -c: read-only transaction: writes are not allowed
exit=1
```

## 4. 索引、EXPLAIN 与真实代价（小表上二级索引可能更贵）

```sh
$ geekdb v1 ./shop -c "CREATE INDEX customer_idx ON orders (customer)"
index created
exit=0

$ geekdb v1 ./shop --explain "SELECT id FROM orders WHERE customer = 'ada' ORDER BY id"
Sort keys=[s0.c0 ASC]
  Project exprs=[s0.c0]
    Filter predicate=(s0.c1 = 'ada')
      IndexScan table=orders index=customer_idx start=Included(0x0461646100) end=Excluded(0x0461646101) columns=[0, 1]

$ geekdb v1 ./shop --explain "SELECT id FROM orders WHERE amount > 1000 ORDER BY id"
Sort keys=[s0.c0 ASC]
  Project exprs=[s0.c0]
    Filter predicate=(s0.c2 > 1000)
      Scan table=orders columns=[0, 2]
```

同一份 200 行数据上实测的页数（下面三行是**完全同一条 SQL**
`SELECT id FROM orders WHERE customer = 'ada' ORDER BY id`，表共 7 页）：

| 查询 / 状态 | 访问路径 | `pages_read` | `rows_visited` | `rows_returned` |
| --- | --- | --- | --- | --- |
| `SELECT id, customer FROM orders WHERE id = 7` | 主键点查 | **2** | 1 | 1 |
| 同一条 `customer = 'ada'`，**建索引前** | `Scan` | **7** | 200 | 50 |
| 同一条，`CREATE INDEX customer_idx ON orders(customer)` 之后 | `IndexScan customer_idx start=Included(0x0461646100) end=Excluded(0x0461646101)` | **102** | 50 | 50 |
| 同一条，`DROP INDEX customer_idx` 之后 | `Scan` | **7** | 200 | 50 |

必须照实写的三条结论：

1. **主键点查的页数远低于全表扫描**；R02/R15 的“最差点查页数 × 20 < 全扫页数”断言是在
   100 000 行数据集上测得的（见 [perf-baseline.md](perf-baseline.md) 第 4 节），
   `max_lookup_pages * 20 < full_scan_pages` 在 `tests/common/mod.rs:1447-1450` 里是硬断言。
2. **二级索引会把 `rows_visited` 从 200 降到 50，但在小表上 `pages_read` 从 7 涨到 102**
   （逐行回表要跨叶页）。v1 planner 没有代价模型：二级索引上的**等值**谓词一律走索引，
   不会比较两条路径的实际页数（实测 `WHERE amount >= 700` 这种二级索引范围谓词反而走 `Scan`）。
   `DROP INDEX` 后同一查询回到 7 页，证明路径切换完全由索引存在与否驱动。
3. v1 **没有 `USE INDEX` / `FORCE INDEX` 语法**（`grep -rn "USE INDEX" src/ tests/ spec/` 无命中）；
   要拿到全扫对照，就写一个索引服务不了的谓词或干脆不带 `WHERE`（测试与压测用的正是
   `SELECT id FROM perf_kv`）。

## 5. 显式检查点与重启可见性

```sh
$ geekdb v1 ./shop -c "CHECKPOINT"
checkpoint complete
exit=0
$ geekdb checkpoint ./shop
checkpoint complete
data.gdb: 49152 bytes
wal: 78100 bytes in 1 segment(s)
exit=0
```

每次新的进程执行 `geekdb v1 ./shop` 都会先恢复（读 `data.gdb`、回放 `wal/`），因此本文第 2–4 节
的数据是在**互不重叠的进程**里被后续命令读到的。活跃事务内不允许检查点：

```sh
$ geekdb v1 ./shop -c "BEGIN" -c "CHECKPOINT"
transaction started
error: -c: invalid operation: CHECKPOINT cannot run inside an active transaction
exit=1
```

WAL 的自动收敛条件是「累计字节 > `wal_checkpoint_threshold_bytes`（默认 64 MiB）」，
由 COMMIT 路径触发；只读事务不写 WAL，不会触发。

## 6. 从 v0.1 目录迁移

```sh
$ geekdb --data-dir ./v0 --execute "CREATE TABLE notes (id BIGINT PRIMARY KEY, body TEXT)"
table created
exit=0
$ geekdb --data-dir ./v0 --execute "INSERT INTO notes (id, body) VALUES (1, 'from v0.1')"
1 row(s) affected
exit=0

$ geekdb v1 ./v0 -c "SELECT id FROM notes"
error: cannot open v1 database in './v0': legacy v0.1 format: ./v0/geekdb.wal exists but ./v0/data.gdb is missing; v0.1 data is not read as v1
exit=1

$ geekdb migrate ./v0 ./v1migrated
table notes: 1 rows
migrated 1 table(s), 1 row(s)
exit=0

$ geekdb v1 ./v1migrated -c "SELECT id, body FROM notes"
(1 row)
exit=0

$ geekdb migrate ./v0 ./v1migrated            # 目标目录已有 data.gdb → 拒绝
error: refusing to overwrite: './v1migrated' already contains a v1 database (data.gdb); migrate into an empty directory
exit=1
```

迁移是一次性、离线、**只读旧目录**的拷贝（不会删除 `./v0`）；格式细节与限制见
[format-and-migration.md](format-and-migration.md)。注意：v1 拒绝旧格式时已经在该目录里
创建了 `geekdb.lock`（0 字节）——这是门面级副作用，不是数据损坏。

## 7. 备份与恢复（离线整目录拷贝）

```sh
$ geekdb v1 ./shop -c "CHECKPOINT"        # 拷贝前先收敛 WAL
$ cp -a ./shop ./shop-backup
$ geekdb v1 ./shop-backup -c "SELECT id, amount FROM orders WHERE id = 5"
(1 row)
exit=0
$ geekdb v1 ./shop-backup -c "INSERT INTO orders VALUES (300, 'zip', 7)"   # 之后的提交只进 WAL
1 row(s) affected
exit=0

$ mkdir -p ./data-only && cp ./shop-backup/data.gdb ./data-only/data.gdb   # 只拷主文件
$ geekdb v1 ./shop-backup -c "SELECT id FROM orders WHERE id = 300"        # 整目录副本
(1 row)
exit=0
$ geekdb v1 ./data-only    -c "SELECT id FROM orders WHERE id = 300"       # 只拷 data.gdb
(0 rows)
exit=0
```

**实测结论：只拷 `data.gdb` 会丢掉最后一次检查点之后的提交**（上例的 `id=300`）；整目录
拷贝（`data.gdb` + `wal/`）才完整。备份、损坏页拒绝与恢复口径见
[backup-recovery.md](backup-recovery.md)。

## 8. 配置覆盖

```sh
$ geekdb v1 ./shop --config buffer_pool_bytes=1048576 -c "SELECT id FROM orders ORDER BY id LIMIT 1" --stats | head -1
config: buffer_pool_bytes=1048576 lock_timeout_ms=5000 wal_segment_bytes=16777216 wal_checkpoint_threshold_bytes=67108864

$ geekdb v1 ./shop --config buffer_pool_bytes=1024 -c "SELECT id FROM orders"
error: cannot open v1 database in './shop': invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096
exit=1

$ geekdb v1 ./shop --config nope=1 -c "SELECT id FROM orders"
error: unknown --config key nope (expected buffer_pool_bytes, lock_timeout, wal_segment_bytes or wal_checkpoint_threshold_bytes)
try `geekdb --help`
exit=2
```

四个键都可在 `--config` 里给；校验规则在 `Config::validate()`（`src/v1/mod.rs:64-77`）：
`buffer_pool_bytes` ≥ 1 MiB 且为 4096 的整数倍、`wal_segment_bytes` ≥ 4096。
这与冻结契约一致（`spec/v1/api.md:23` 写的就是“默认 16 MiB；≥4096”），
`wal_segment_bytes=4096..8192` 实测可用。轮转规则见
`spec/v1/wal-checkpoint.md:51`（当前段追加后超过 `wal_segment_bytes` 就轮转新段）。

## 9. 库用法与示例程序

面向应用的用法（`geekdb::v1`、prepare/bind、流式 `Rows`、`ExecStats`、`DatabaseBusy`）见
[api-examples.md](api-examples.md)。仓库内可直接跑通的端到端示例：

```sh
$ cargo run --release --example orders_inventory   # exit 0，实测 2.9 s
$ cargo run --release --example order_inventory    # exit 0，实测 2.9 s
```

`examples/` 目录下只有这两个文件：`orders_inventory.rs` 是真正的样例（契约
`spec/v1/api.md` §4 点名的就是它），`order_inventory.rs`（单数）是一层**薄壳**，
内容只有一句 `include!("orders_inventory.rs")` 加注释——两个入口跑的是同一份代码、同一批断言，
不是两份拷贝。

`orders_inventory` 的输出（`/tmp/docverify/04-example-orders.log`）覆盖：建表（PK / NOT NULL /
UNIQUE / CHECK / REFERENCES + 3 个索引）、600 行 prepare/bind 批量插入、第二个写事务在
`lock_timeout = 300 ms` 下被拦下（样例自己打印
`second writer blocked: LockTimeout after 300.060592ms`；库的 Display 文本是
`lock timeout: bounded wait exceeded`，见 [api-examples.md](api-examples.md) 第 5 节）、
并发读者重试 1 次后读到已提交库存 38、索引查找 `pages_read=2 rows_visited=1` 对全表扫描
`pages_read=26 rows_visited=600`、三表 JOIN + GROUP BY 流式报表（`pages_read=3 rows_visited=9`）、
超卖被 `CHECK \`stock>=0` violated on products` 拒绝并 `ROLLBACK`、以及关闭重开后
行数/索引/约束复核与显式 `checkpoint`。

## 10. 本文命令里能看到的“不支持”

下面每一条都是**实际执行过的拒绝**，不是推测：

| 写法 | 实测错误 | 退出码 |
| --- | --- | --- |
| `SELECT 1`（无 `FROM`） | `syntax error: expected keyword FROM` | 1 |
| `ORDER BY total`（引用 SELECT 别名） | `unknown column: total` | 1 |
| `SELECT id FROM orders WHERE id = ?`（CLI 无法绑定参数） | `parameter count mismatch: expected 1, found 0` | 1 |
| 相关 `EXISTS` / 相关 `IN` / `VALUES ((SELECT …))` | `unsupported: correlated subquery` | 1 |
| 活跃事务内 `CHECKPOINT` | `invalid operation: CHECKPOINT cannot run inside an active transaction` | 1 |
| 只读事务内写 | `read-only transaction: writes are not allowed` | 1 |
| `EXPLAIN INSERT …` / `EXPLAIN EXPLAIN …` | `unsupported: EXPLAIN currently requires a SELECT statement` / `syntax error: EXPLAIN cannot be nested` | 1 |
| 不存在的表 | `unknown table: nope` | 1 |
| 第二进程打开同一目录 | `database busy: another process holds the exclusive lock`（见 isolation-and-limits.md 第 5 节） | 1 |

参数化只在库层可用（`PreparedStatement::bind`）；`?` 是 v1 的位置占位符，**不是 `$1`**
（`$` 在 v1 词法里是非法字符）。完整限制清单见 [isolation-and-limits.md](isolation-and-limits.md)。
