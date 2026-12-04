# GeekDB v1 快速上手（内核 CLI）

- 验证基线：任务分支 `task/e6b2cdf97e08`，HEAD `1ca9d141603098d2b60fb0594b51abeccf6b00bf`。
  `git diff f16f7af HEAD --stat` 只有 README 与 docs 差异，`src/`、`tests/` 与旧文档
  声称的基线 `f16f7af` 完全一致。
- 子任务 7 复核（HEAD `d482681`，代码与上基线逐字节一致）：本文第 1–8、10 节关键命令
  已在恢复子任务 7 逐条重跑、退出码与输出一致，记录见 [progress.md](../progress.md)
  第 1.11 节（转录 `/tmp/opencode/docverify-7df10e13fc73/05-cli-walkthrough.log`）。
- 环境（实测）：Linux x86_64（内核 `6.14.0-37-generic`），rustc / cargo 1.100.1，
  28 逻辑 CPU，`MemTotal: 32539316 kB`（约 31 GiB）。验证日期 2026-12-03。
- **本文的命令与输出于 2026-12-03 在本工作区按顺序重新实际执行**（原始转录在仓库外
  `/tmp/opencode/docverify-e6b2cdf97e08/05-cli-walkthrough.log`、`06-cli-fixups.log`；
  仓库不保存运行时目录与日志）。输出逐字保留，stderr 已并入转录；
  `exit=` 是每条命令的真实退出码。旧版引用的
  `/tmp/docverify/16-qs3.log` 在本工作区不存在，其数值凡与本次实测不一致的均已改正。
- **第 12–15 节（R17 交互式 shell）于 2026-12-04 在本工作区 HEAD `10f4ff9` 复跑**：
  命令、退出码与逐字输出取自仓库外转写
  `/tmp/opencode/r17-docs-8d0bae643977/verify.log`（23 个编号步骤）与同一任务下
  的补充探针（第 15.7 节 step 24–29），不进 Git；第 1–11 节仍以 2026-12-03 的
  复跑为准。
- **v0.1 是历史原型**：`docs/quickstart.md` 记录的是 v0.1 演示引擎的 CLI 用法，只作回归
  基线。v1 的 R01–R16 状态一律以 [spec-matrix.md](spec-matrix.md) 为准，本文不对任何需求
  条目作“已验收”结论。
- 依赖边界（实测）：`Cargo.toml` 只有 `serde`、`serde_json`、`crc32fast`，**没有第三方数据库
  依赖**；`grep -rn "todo!\|unimplemented!" src/` 与 `grep -rn "TODO\|FIXME" src/` 均无命中
  （退出码 1）。
- **定向验证命令的真实结果见文末第 11 节**：派单字面命令
  `cargo test --test v1_api --test v1_cli` 在本工作区**失败（exit 101，目标不存在）**，
  如实记录，不以其它测试的通过冒充该命令通过。

## 0. 构建与入口

```sh
$ cargo build --release          # exit=0，实测 5.24s（依赖已缓存）
$ ls -l target/release/geekdb
-rwx------ 2 root root 1934928 12月  3 15:52 target/release/geekdb
```

（上面的字节数是 2026-12-03 基线 `1ca9d14`/`d482681` 的历史值；R17 shell 代码合入后，
2026-12-04 在 HEAD `10f4ff9` 实测为 **1,986,048** 字节，见第 15.7 节。）

一个二进制里有两个互不相通的门面（`src/lib.rs` + `src/main.rs`，cargo 自动发现目标，
`Cargo.toml` 未显式声明 `[lib]`/`[[bin]]`）：

| 入口 | 引擎 | 说明 |
| --- | --- | --- |
| `geekdb --data-dir DIR --execute SQL` | v0.1 历史原型 | 只有 `geekdb.wal`，没有页式存储 |
| `geekdb v1 DIR [选项]` | v1 内核（产品方向） | `data.gdb` + `wal/` + `geekdb.lock` |
| `geekdb migrate V0DIR V1DIR` | 一次性离线迁移 | 只读 v0.1 目录，写新的 v1 目录 |
| `geekdb checkpoint DIR` | v1 显式检查点 | 打印 `data.gdb` 与 WAL 的真实字节数 |
| `geekdb v1 DIR -i\|--shell`（终端无输入源时自动进入） | v1 交互式 shell（R17） | 点命令 `.help/.tables/.stats/.checkpoint/.quit`，第 12 / 15 节 |
| `geekdb shell DIR [--config k=v] [--stats]` | 同上，独立入口（R17） | 点命令 `.help/.tables/.read/.quit`，第 13 / 15 节 |

退出码（实测）：成功 `0`，执行期错误 `1`，用法错误 `2`（如 `geekdb v1` 不带目录，exit=2）。
两个 R17 shell 入口的退出码**不一样**：`geekdb shell` 只要有任何一条语句/点命令报错就
最终 exit 1，`geekdb v1 -i` 同样报错但仍 exit 0（第 15.5 节，差异背因见第 14 节）。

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
exit=0
$ xxd -l 32 ./shop/data.gdb
00000000: 0100 0000 0000 0000 0000 0000 e073 4176  .............sAv
00000010: 4744 4231 0200 0000 0010 0000 0000 0000  GDB1............
exit=0
```

- `data.gdb`：4 KiB 定长页，page 0 为 meta。**前 16 字节是页公共头**（page_type=1 即
  Meta、flags、page_lsn、checksum，`spec/v1/storage-format.md` §2），**不是魔数**；
  `GDB1` 魔数在偏移 16（`4744 4231`），`format_version=2` 在偏移 20（`0200`），
  `page_size=4096` 在偏移 24（`0010 0000`），见 `storage-format.md` §3.1。
  上面是建表后、检查点前的实测 dump：此时 `page_lsn=0`、`catalog_root=0`（建表提交
  只进 WAL，检查点才改写 `data.gdb`）。checksum 与 lsn 随内容/提交变化，不是固定值。
- `wal/wal-<seq>.log`：增量 WAL 段，默认段上限 16 MiB，超过滚动新段。
- `geekdb.lock`：`flock` 文件（0 字节），**同一目录同时只允许一个进程打开**。

## 2. 批量导入、查询与执行统计

`load.sql` 由下面这段脚本生成（本文实测所用，逐字可复现）：200 行装进一个事务，
`customer` 按 `["cy","dan","ada","bob"][id % 4]` 循环，`amount = id * 7`。

```sh
$ python3 - <<'EOF'
names = ['cy', 'dan', 'ada', 'bob']
rows = ', '.join(f"({i}, '{names[i % 4]}', {i * 7})" for i in range(1, 201))
open('load.sql', 'w').write(f'BEGIN;\nINSERT INTO orders VALUES {rows};\nCOMMIT;\n')
EOF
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
- 只读事务里写数据被拒绝（`items` 表不存在也没关系：只读检查先于名字绑定，
  `src/v1/session.rs:377-379`）：

```sh
$ geekdb v1 ./shop -c "BEGIN READ" -c "INSERT INTO items VALUES (9, 'x')"
read-only transaction started
error: -c: read-only transaction: writes are not allowed
note: the failed statement was fully rolled back; earlier statements in this session stay applied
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
exit=0

$ geekdb v1 ./shop --explain "SELECT id FROM orders WHERE amount > 1000 ORDER BY id"
Sort keys=[s0.c0 ASC]
  Project exprs=[s0.c0]
    Filter predicate=(s0.c2 > 1000)
      Scan table=orders columns=[0, 2]
exit=0
```

同一份第 2 节脚本生成的 200 行数据上实测的页数（下面三行是**完全同一条 SQL**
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
   不会比较两条路径的实际页数；二级索引上的**范围**谓词则走 `Scan`（实测
   `--explain "SELECT id FROM orders WHERE customer >= 'bob' ORDER BY id"` 在
   `customer_idx` 存在时仍输出 `Scan table=orders`）。`DROP INDEX` 后同一查询回到 7 页，
   证明路径切换完全由索引存在与否驱动。
3. v1 **没有 `USE INDEX` / `FORCE INDEX` 语法**（`grep -rn "USE INDEX" src/ tests/ spec/`
   无命中，exit 1）；要拿到全扫对照，就写一个索引服务不了的谓词或干脆不带 `WHERE`
   （测试与压测用的正是 `SELECT id FROM perf_kv`）。

## 5. 显式检查点与重启可见性

```sh
$ geekdb v1 ./shop -c "CHECKPOINT"
checkpoint complete
exit=0
$ geekdb checkpoint ./shop
checkpoint complete
data.gdb: 49152 bytes
wal: 98640 bytes in 1 segment(s)
exit=0
```

（字节数是本文第 1–5 节操作序列的实测值；WAL 大小随提交历史增长，操作序列不同数值
不同。旧版文档的 `78100` 来自另一套未保留的操作序列，已按本次实测改正。）

每次新的进程执行 `geekdb v1 ./shop` 都会先恢复（读 `data.gdb`、回放 `wal/`），因此本文第 2–4 节
的数据是在**互不重叠的进程**里被后续命令读到的。活跃事务内不允许检查点：

```sh
$ geekdb v1 ./shop -c "BEGIN" -c "CHECKPOINT"
transaction started
error: -c: invalid operation: CHECKPOINT cannot run inside an active transaction
note: the failed statement was fully rolled back; earlier statements in this session stay applied
exit=1
```

WAL 的自动收敛条件是「累计字节 > `wal_checkpoint_threshold_bytes`（默认 64 MiB）」，
由 COMMIT 路径触发（`src/v1/session.rs:495-504`）；只读事务不写 WAL，不会触发。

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
+----+-----------+
| id | body      |
+----+-----------+
| 1  | from v0.1 |
+----+-----------+
(1 row)
exit=0

$ geekdb migrate ./v0 ./v1migrated            # 目标目录已有 data.gdb → 拒绝
error: refusing to overwrite: './v1migrated' already contains a v1 database (data.gdb); migrate into an empty directory
exit=1
```

迁移是一次性、离线、**只读旧目录**的拷贝（不会删除 `./v0`）；格式细节与限制见
[format-and-migration.md](format-and-migration.md)。注意：v1 拒绝旧格式时已经在该目录里
创建了 `geekdb.lock`（0 字节，实测 `ls -a ./v0` 只剩 `geekdb.wal` 与 `geekdb.lock`）——
这是门面级副作用，不是数据损坏。

## 7. 备份与恢复（离线整目录拷贝）

```sh
$ geekdb v1 ./shop -c "CHECKPOINT"        # 拷贝前先收敛 WAL
checkpoint complete
exit=0
$ cp -a ./shop ./shop-backup
$ geekdb v1 ./shop-backup -c "SELECT id, amount FROM orders WHERE id = 5"
+----+--------+
| id | amount |
+----+--------+
| 5  | 35     |
+----+--------+
(1 row)
exit=0
$ geekdb v1 ./shop-backup -c "INSERT INTO orders VALUES (300, 'zip', 7)"   # 之后的提交只进 WAL
1 row(s) affected
exit=0

$ mkdir -p ./data-only && cp ./shop-backup/data.gdb ./data-only/data.gdb   # 只拷主文件
$ geekdb v1 ./shop-backup -c "SELECT id FROM orders WHERE id = 300"        # 整目录副本
+-----+
| id  |
+-----+
| 300 |
+-----+
(1 row)
exit=0
$ geekdb v1 ./data-only    -c "SELECT id FROM orders WHERE id = 300"       # 只拷 data.gdb
+----+
| id |
+----+
(0 rows)
exit=0
```

**实测结论：只拷 `data.gdb` 会丢掉最后一次检查点之后的提交**（上例的 `id=300`）；整目录
拷贝（`data.gdb` + `wal/`）才完整。备份口径的冻结契约在 `spec/v1/api.md` §5
（关闭进程或显式 checkpoint 后整目录复制；不支持在线热拷贝）。完整备份恢复流程、
完整性边界与损坏/残尾/kill -9 实测见 [backup-recovery.md](backup-recovery.md)
（子任务 5 补建并实测，子任务 7 复核可复现）；崩溃恢复边界（仅进程中断验证、
未做真实掉电验证）见 [isolation-and-limits.md](isolation-and-limits.md) 第 8 节与
`spec/v1/acceptance-map.md` 的 R04 条目。

## 8. 配置覆盖

```sh
$ geekdb v1 ./shop --config buffer_pool_bytes=1048576 -c "SELECT id FROM orders ORDER BY id LIMIT 1" --stats
config: buffer_pool_bytes=1048576 lock_timeout_ms=5000 wal_segment_bytes=16777216 wal_checkpoint_threshold_bytes=67108864
+----+
| id |
+----+
| 1  |
+----+
(1 row)
stats: pages_read=7 rows_visited=200 rows_returned=1
exit=0

$ geekdb v1 ./shop --config buffer_pool_bytes=1024 -c "SELECT id FROM orders"
error: cannot open v1 database in './shop': invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096
exit=1

$ geekdb v1 ./shop --config nope=1 -c "SELECT id FROM orders"
error: unknown --config key nope (expected buffer_pool_bytes, lock_timeout, wal_segment_bytes or wal_checkpoint_threshold_bytes)
try `geekdb --help`
exit=2
```

（旧版命令带 `| head -1`；实测 CLI 向已被 head 关闭的 stdout 继续写结果会报
`error: cannot write result to stdout: Broken pipe (os error 32)`，且管道退出码是 head 的 0，
不能反映 CLI 本身，故本文不再用管道截断。）

四个键都可在 `--config` 里给；校验规则在 `Config::validate()`（`src/v1/mod.rs:62-77`）：
`buffer_pool_bytes` ≥ 1 MiB 且为 4096 的整数倍、`wal_segment_bytes` ≥ 4096。
这与冻结契约一致（`spec/v1/api.md:23` 写的就是“默认 16 MiB；≥4096”）。
实测 `wal_segment_bytes=4096` 与 `8192` 可正常建表写入（exit 0），`4095` 报
`invalid config: wal_segment_bytes must be >= 4096`（exit 1）。轮转规则见
`spec/v1/wal-checkpoint.md:51`（当前段追加后超过 `wal_segment_bytes` 就轮转新段）。

## 9. 库用法与示例程序

面向应用的用法（`geekdb::v1`、prepare/bind、流式 `Rows`、`ExecStats`、`DatabaseBusy`）见
[api-examples.md](api-examples.md)。仓库内可直接跑通的端到端示例（本次实测）：

```sh
$ cargo run --example orders_inventory            # exit 0（debug，含编译墙钟 8.52s）
$ cargo run --release --example orders_inventory  # exit 0，实测墙钟 2.88s
$ cargo run --release --example order_inventory   # exit 0，实测墙钟 2.88s
```

`examples/` 目录下只有这两个文件：`orders_inventory.rs` 是真正的样例（契约
`spec/v1/api.md` §4 点名的就是它），`order_inventory.rs`（单数）是一层**薄壳**，
内容只有一句 `include!("orders_inventory.rs")` 加注释——两个入口跑的是同一份代码、同一批断言，
不是两份拷贝。

本次 release 运行的输出（转录 `/tmp/opencode/docverify-e6b2cdf97e08/03-example-orders-release.log`）
覆盖：建表（PK / NOT NULL / UNIQUE / CHECK / REFERENCES + 3 个索引）、600 行 prepare/bind
批量插入、第二个写事务在 `lock_timeout = 300 ms` 下被拦下（样例打印
`second writer blocked: LockTimeout after 300.085386ms`，毫秒数随调度浮动；库的 Display
文本是 `lock timeout: bounded wait exceeded`，见 [api-examples.md](api-examples.md) 第 5 节）、
并发读者重试后读到已提交库存 38（本次 1 次尝试；样例只断言 ≥1 次且读到的不是未提交值）、
索引查找 `pages_read=2 rows_visited=1` 对全表扫描 `pages_read=26 rows_visited=600`、
三表 JOIN + GROUP BY 流式报表（`pages_read=3 rows_visited=9 rows_returned=1`）、
超卖被 ``CHECK `stock>=0` violated on products`` 拒绝并 `ROLLBACK`、以及关闭重开后
行数/索引/约束复核与显式 `checkpoint`。

## 10. 本文命令里能看到的“不支持”

下面每一条都是**本次实际执行过的拒绝**（转录见第 11 节），不是推测：

| 写法 | 实测错误 | 退出码 |
| --- | --- | --- |
| `SELECT 1`（无 `FROM`） | `syntax error: expected keyword FROM` | 1 |
| `ORDER BY total`（引用 SELECT 别名） | `unknown column: total` | 1 |
| `SELECT id FROM orders WHERE id = ?`（CLI 无法绑定参数） | `parameter count mismatch: expected 1, found 0` | 1 |
| `WHERE id = $1` | `syntax error: illegal character: '$'` | 1 |
| 相关 `EXISTS` / 相关 `IN` | `unsupported: correlated subquery` | 1 |
| `VALUES (…, (SELECT …))`（**相关与否都拒绝**） | `unsupported: subquery in VALUES` | 1 |
| 活跃事务内 `CHECKPOINT` | `invalid operation: CHECKPOINT cannot run inside an active transaction` | 1 |
| 只读事务内写 | `read-only transaction: writes are not allowed` | 1 |
| `EXPLAIN INSERT …` / `EXPLAIN EXPLAIN …` | `unsupported: EXPLAIN currently requires a SELECT statement` / `syntax error: EXPLAIN cannot be nested` | 1 |
| 不存在的表 | `unknown table: nope` | 1 |
| 第二进程打开同一目录（`flock -x ./shop/geekdb.lock -c 'sleep 2' &` 后开库） | `database busy: another process holds the exclusive lock`（见 isolation-and-limits.md 第 4 节） | 1 |

对照实测：SELECT 投影里的**非相关**标量子查询可用
（`SELECT (SELECT MAX(amount) FROM orders) AS m FROM orders WHERE id = 5` 返回 1400，exit 0）。
旧版把 `VALUES ((SELECT …))` 的错误写成 `correlated subquery`，与实测不符，已改正。

参数化只在库层可用（`PreparedStatement::bind`）；`?` 是 v1 的位置占位符，**不是 `$1`**
（`$` 在 v1 词法里是非法字符）。完整限制清单见 [isolation-and-limits.md](isolation-and-limits.md)。

上表的 `?` / `SELECT 1` 拒绝在两个 R17 shell 入口同样成立（2026-12-04 实测：入口 B
exit 1、入口 A exit 0，错误文本一致），shell 自己额外的不支持项（无行编辑/历史/补全、
无 `.mode`/`.schema`/`.dump`、非 TTY 无提示符等）见第 15.6 节。

## 11. 验证记录（2026-12-03，本工作区实测）

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build --release` | 0 | Finished，5.24s |
| `cargo test --test v1_api --test v1_cli`（派单字面命令） | **101** | **失败**：``error: no test target named `v1_api` in default-run packages``。`tests/v1_api.rs`、`tests/v1_cli.rs` 在本工作区**不存在**（名字来自 DEVELOPMENT_PLAN C1/C2 与 `spec/v1/api.md` §4，对应文件未交付）。这是交付缺口，如实记录 |
| `cargo test --test v1_public_api --test v1_application --test cli`（实际存在的最近目标） | 0 | 33 + 13 + 21 passed，0 failed。**这不是上一条字面命令的通过记录** |
| `cargo run --example orders_inventory` | 0 | debug，含编译墙钟 8.52s，输出 `orders_inventory example OK` |
| `cargo run --release --example orders_inventory` | 0 | 墙钟 2.88s |
| `cargo run --release --example order_inventory` | 0 | 墙钟 2.88s |
| 第 1–8、10 节全部 CLI 命令 | 逐条标注 | 在仓库外临时目录按序执行；转录 `05-cli-walkthrough.log`、`06-cli-fixups.log` |
| `grep -rn "todo!\|unimplemented!" src/`；`grep -rn "TODO\|FIXME" src/`；`grep -rn "USE INDEX" src/ tests/ spec/` | 均 1 | 无命中 |

原始转录与探针程序都在仓库外 `/tmp/opencode/docverify-e6b2cdf97e08/`，不进 Git。
R01–R16 的最终验收状态以 [spec-matrix.md](spec-matrix.md) 与
`spec/v1/acceptance-map.md` 为准；本文只证明所列命令在当前 HEAD 可复现。

## 12. 交互式 shell 与 `Database::table_names`（R17，2026-12-04 本工作区实测）

R17 新增需求：不存在的目录可直接打开（自动创建），且终端里不给输入源时弹出
sqlite 风格的交互式 shell。实现位置 `src/cli/v1.rs`（`-i/--shell`；tty 无输入源
自动进入），公开 API 侧新增 `geekdb::v1::Database::table_names()`（附录草案待
协调者确认，见 progress.md 第 1.12 节；`spec/v1/api.md` 本文任务未改动）。

以下输出为 release 二进制（`cargo build --release`，exit 0）在
`/tmp/opencode/r17-doc-1108024` 的逐字转录；为可脚本化经管道喂入（`--shell`），
行为与 tty 自动进入同一代码路径（tty 分支用 `script` 伪终端单独实测，见下）。

```text
$ printf 'CREATE TABLE orders (id BIGINT PRIMARY KEY, customer TEXT NOT NULL);\n\
CREATE TABLE customers (id BIGINT PRIMARY KEY, name TEXT UNIQUE);\n.tables\n\
SELECT id FROM customers;\nINSERT INTO customers VALUES (1, '"'"'ann;'"'"');\n\
.tables\n.checkpoint\n.quit\n' | ./target/release/geekdb v1 $D/shop --shell
geekdb> table created
geekdb> table created
geekdb> customers
orders
geekdb> +----+
| id |
+----+
(0 rows)
geekdb> 1 row(s) affected
geekdb> customers
orders
geekdb> checkpoint complete
geekdb> exit=0
$ ls $D/shop          # $D/shop 此前不存在 → 直接创建
data.gdb  geekdb.lock  wal
exit=0
```

要点（均已按上例与 `tests/v1_shell.rs` 实测）：

- 入口：`geekdb v1 <不存在的目录> -i`；`-c/--file` 输入会先执行再进入 shell；
  `--explain` 与 `-i` 互斥（exit 2）。
- 语句逐行累积，条目在**字符串字面量与 `--` 注释之外**的 `;` 处执行一次（sqlite3
  的词法判定，见 12.1；一次一条语句；`TEXT` 值内与注释内的 `;` 不影响判定，见上例
  `'ann;'` 一次插入成功）；续行提示 `   ...> `。
- 语句错误打印到 stderr（`error: statement: …` + `note:`），shell 继续可用，
  会话保持；`.quit`/`.exit`/EOF 退出码 0。
- 点命令：`.help`、`.tables`（`Database::table_names()`，字典序、一行一个，
  空库无输出，索引不出现）、`.stats [on|off]`、`.checkpoint`。
- 历史行为不变：管道 stdin 且不带 `-i` 仍按批式脚本执行（首错即停、语法错整批
  拒绝、无提示符）；`tests/cli.rs`（v0.1 默认引擎）不受影响，21 例通过。

tty 自动进入分支的伪终端实测（`script -qec … /dev/null`，exit 0，目录
`$D/auto` 自动创建）：

```text
CREATE TABLE tty_probe (id BIGINT PRIMARY KEY);
.tables
.quit
geekdb> table created
geekdb> tty_probe
geekdb>
```

`Database::table_names` 的库侧行为（空库空 `Vec`、建表后有序、DROP 后消失、
多会话/多线程可见、与 SQL 可见性一致、跨重开持久）由
`cargo test --test v1_public_api`（2026-12-04 实测 35 passed）覆盖。

### 12.1 条目完成的词法判定（评审返修，2026-12-04 本工作区实测）

评审指出：首版把「行尾字符是 `;`」当作条目结束，不看字符串/注释状态，因此
`INSERT INTO t VALUES (1, 'a;` 换行 `b');` 会在值内的 `;` 处被截断（两条
`error: statement: syntax error: unterminated string literal`，该行从未插入），
`SELECT id -- pick;` 换行 `FROM t;` 会被拆成两条错误。修复后的判定与内核
tokenizer（`src/v1/parser.rs`）同一套词法：`'…'`（`''` 为转义引号，可跨行）与
`--`（到行尾）内的 `;` 不算结束；条目只在字面量与注释之外的 `;` 处执行。返修前
复现（debug 二进制，本机实测；`error:` 行走 stderr，故在捕获里排在末尾）：

```text
$ printf "CREATE TABLE t (id BIGINT PRIMARY KEY, note TEXT);\nINSERT INTO t VALUES (1, 'a;\nb');\nSELECT note FROM t;\nSELECT id -- pick;\nFROM t;\n.quit\n" | ./target/debug/geekdb v1 $D/db --shell
geekdb> table created
geekdb> geekdb> geekdb> +------+
| note |
+------+
(0 rows)
geekdb> geekdb> geekdb> exit=0
error: statement: syntax error: unterminated string literal
error: statement: syntax error: unterminated string literal
error: statement: syntax error: expected keyword FROM
error: statement: syntax error: unexpected keyword FROM at start of statement
```

修复后的 release 二进制（`cargo build --release`，exit 0）跑同样形状的用例（跨行
TEXT 值的行尾 `;` + 语句中途 `--` 注释内的 `;`）：

```text
$ printf "CREATE TABLE notes (id BIGINT PRIMARY KEY, body TEXT NOT NULL);\nINSERT INTO notes VALUES (1, 'line one;\nline two');\nSELECT id, body FROM notes;\nSELECT id -- a comment with ; inside\nFROM notes;\n.quit\n" | ./target/release/geekdb v1 $D/shop --shell
geekdb> table created
geekdb>    ...> 1 row(s) affected
geekdb> +----+--------------------+
| id | body               |
+----+--------------------+
| 1  | line one;
line two |
+----+--------------------+
(1 row)
geekdb>    ...> +----+
| id |
+----+
| 1  |
+----+
(1 row)
geekdb> exit=0
```

即：跨行 TEXT 值（含行尾 `;`）一次录入、一次插入，`--` 注释里的 `;` 不再截断语句；
多行值的空行与缩进按原样保留（续行不再被 `trim`），`''` 转义引号、`;` 后的尾随注释
（`SELECT 1; -- done` 立即执行）与空条目 `;`（no-op）同样按词法处理。

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `cargo build` / `cargo build --release` | 0 / 0 | Finished，无新告警 |
| `cargo test --bin geekdb` | 0 | 3 passed：`statement_terminator` 词法单测（字面量/`''` 转义/注释/尾随注释/裸 `;`） |
| `cargo test --test v1_shell` | 0 | 7 passed（新增 `semicolon_inside_literal_or_comment_does_not_split_the_entry`，含与 `-c` 批式路径的取值一致性断言），0 failed |
| `cargo test --test v1_public_api` / `--test cli` | 0 / 0 | 35 passed / 21 passed，回归不变 |
| `cargo test --test v1_catalog --test v1_transactions` | 0 | 17 + 10 passed |
| `cargo check --all-targets` | 0 | 仅 `tests/v1_storage_acceptance.rs`、`tests/v1_recovery.rs` 既有告警；本次改动文件 0 告警 |

原始转录在仓库外 `/tmp/opencode/r17-fix-*`，不进 Git。

## 13. 独立 `geekdb shell` 入口（R17，2026-12-04 本工作区实测）

第 12 节记录的是 `geekdb v1 ... -i/--shell`。R17 另有独立入口
`geekdb shell <data_dir> [--config k=v] [--stats]`（实现 `src/cli/shell.rs`），
同样打开 v1 库；缺目录直接创建，普通文件路径拒绝且不覆盖，v0.1 目录报
`LegacyFormat`，第二进程报 `DatabaseBusy`（均 exit 1）。

```text
$ printf 'CREATE TABLE notes (id BIGINT PRIMARY KEY, body TEXT NOT NULL);\nINSERT INTO notes VALUES (1, '"'"'line one; line two'"'"');\nSELECT id, body FROM notes;\n.tables\n.quit\n' | ./target/release/geekdb shell $D/newdb --stats
config: buffer_pool_bytes=8388608 lock_timeout_ms=5000 wal_segment_bytes=16777216 wal_checkpoint_threshold_bytes=67108864
table created
stats: pages_read=0 rows_visited=0 rows_returned=0
1 row(s) affected
stats: pages_read=0 rows_visited=0 rows_returned=0
+----+--------------------+
| id | body               |
+----+--------------------+
| 1  | line one; line two |
+----+--------------------+
(1 row)
stats: pages_read=1 rows_visited=1 rows_returned=1
notes
exit=0
$ ls $D/newdb          # $D/newdb 此前不存在 → 直接创建
data.gdb  geekdb.lock  wal
exit=0
```

管道输入没有横幅/提示符（上面是逐字 stdout）；真实终端（`script` 伪终端）会显示
横幅和 `geekdb> ` 提示符：

```text
$ printf 'CREATE TABLE tty_probe (id BIGINT PRIMARY KEY);\n.tables\n.quit\n' | script -qec "./target/release/geekdb shell $D/ttydb" /dev/null
CREATE TABLE tty_probe (id BIGINT PRIMARY KEY);
.tables
.quit
GeekDB v1 interactive shell (R17)
Type .help for dot commands; end SQL statements with ';', .quit to exit.
geekdb> table created
geekdb> tty_probe
geekdb> exit=0
```

点命令与 `.read`（真实 release 转录）：

```text
$ cat $D/load.sql
CREATE TABLE loaded (id BIGINT PRIMARY KEY);
INSERT INTO loaded VALUES (7);
SELECT COUNT(id) FROM loaded;
$ printf '.help\n.read %s/load.sql\n.tables\n' "$D" | ./target/release/geekdb shell $D/db
dot commands:
  .help                show this summary
  .tables              list table names, sorted, one per line
  .read FILE           execute a ';' separated SQL script from FILE
  .quit / .exit        leave the shell (EOF/Ctrl-D does the same)
SQL statements are accumulated line by line and execute at the ';' that ends
the statement outside single-quoted strings ('it''s' escapes a quote) and
'--' comments; an error is reported and the shell stays usable.
table created
1 row(s) affected
+-----------+
| count(id) |
+-----------+
| 1         |
+-----------+
(1 row)
loaded
exit=0
```

错误继续与退出码（同一 release，`error:` 在 stderr）：

```text
$ printf 'CREATE TABLE keep (id BIGINT PRIMARY KEY);\nSELECT * FROM nope;\nINSERT INTO keep VALUES (1);\n.quit\n' | ./target/release/geekdb shell $D/err
# stdout: table created / 1 row(s) affected
# stderr: error: statement: unknown table: nope
#         note: the failed statement was fully rolled back; earlier statements in this session stay applied
exit=1
```

- 语句在顶层 `;` 处逐条执行；字符串 `'…'`（`''` 转义）与 `--` 注释内的 `;`
  不结束语句。多行语句在 TTY 上显示 `   ...> ` 续行提示。
- 任一语句/点命令失败 → exit 1（继续执行后续输入）；全部成功 → exit 0；用法
  错误（缺 `<data_dir>`、未知选项）→ exit 2。EOF / `.quit` / `.exit` 正常退出，
  未提交事务回滚。
- 自动化断言：`cargo test --test v1_shell`（15 例，其中 8 例覆盖本独立入口）、
  `cargo test --bin geekdb`（8 例：本入口 5 + v1 词法 3）；v0.1 `tests/cli.rs` 21 例
  未改动并通过。

## 14. `geekdb v1` 的 tty 分支与独立 shell 的关系（R17 核对，2026-12-04 本工作区实测）

第 12 节（`geekdb v1 … -i/--shell`，`src/cli/v1.rs::interactive`）与第 13 节
（`geekdb shell`，`src/cli/shell.rs::read_eval_loop`）目前是**两份**行循环实现。
有派发要求把「无输入源且 stdin 为终端」分支从用法错误（exit 2）改为复用第 13 节的
同一循环；核对结果是**该分支早已不是用法错误**（`src/cli/v1.rs:147-153` 置
`opts.shell = true` 后进入 `interactive()`），R17 的两点在 tty 与管道上均已成立，
所以剩下的差异只是「两份循环去重」。

去重会改变已文档化的 CLI 行为，故属 `spec/v1/api.md` §3 的契约变更，须先经协调者
确认（见 [docs/progress.md](../progress.md) 第 1.14 节，含 §3 附录草案）。当前未获批，
因此**代码零改动**，本文只如实记录可观察差异（release 二进制，同一输入
`CREATE TABLE keep (id BIGINT PRIMARY KEY);` / `THIS IS NOT SQL;` /
`SELECT 1; SELECT 2;` / `.stats` / `.read /dev/null` / `.quit`）：

| 观察点 | `geekdb v1 … -i/--shell` | `geekdb shell` |
|---|---|---|
| 提示符 | 一律显示（管道也显示） | 仅终端显示 |
| 一行多个顶层 `;` | 整段作一条提交 → 1 条语法错误 | 逐条执行 → 2 条错误 |
| 语句报错后退出码 | 0 | 1 |
| `.stats` / `.checkpoint` | 支持 | unknown dot command |
| `.read FILE` | unknown dot command | 支持 |

验证命令与结果（2026-12-04，rustc/cargo 1.100.1，仓库外临时目录）：

```sh
cargo test --test v1_shell            # exit 0，15 passed（未增删用例）
cargo test --bin geekdb               # exit 0，8 passed
cargo test --test cli                 # exit 0，21 passed（v0.1 回归未动）
T=$(mktemp -d)
printf 'CREATE TABLE t (id BIGINT PRIMARY KEY);\n' | ./target/release/geekdb v1 $T/piped
# exit 0，输出 table created，无 geekdb> —— 非 TTY 批式路径不变
./target/release/geekdb v1 $T/null </dev/null
# exit 0，无输出 —— 空 stdin 仍是 no-op（并直建目录）
printf '.quit\n' | script -qec "./target/release/geekdb v1 $T/tty" /dev/null
# stdin 是伪终端且无输入源：出现 geekdb> 提示符，$T/tty 直接创建出
# data.gdb / geekdb.lock / wal，exit 0（不是 exit 2 用法错误）
rm -rf $T
```

> 本节只登记**差异**与待裁决项；入口用法、点命令清单、多行/分号规则、退出码约定、
> 目录语义与限制清单的**单一参考页**是第 15 节（2026-12-04 在 HEAD `10f4ff9` 复跑，
> 命令与退出码见第 15.7 节）。

## 15. R17 交互式 shell 参考（汇总章节，2026-12-04 在 HEAD `10f4ff9` 复跑）

本节是 R17 的**单一参考页**：入口用法、点命令清单、多行/分号规则、退出码约定、
"数据库是目录"的自动创建语义与限制清单。逐字长转录仍留在第 12 节
（`geekdb v1 … -i/--shell`）与第 13 节（独立 `geekdb shell`），两入口差异与
待裁决项在第 14 节；本节不新增断言，只把已在 2026-12-04 实测过的口径集中一处，
命令与退出码全部可在第 15.7 节复现。

统一约定：`BIN=./target/release/geekdb`，`$D=$(mktemp -d)`（仓库外临时目录，
本文不保存运行时目录）。本节转录里的绝对路径（如 `/tmp/r17-verify-IFiU4C`）是本轮
`$D` 的实名，逐字保留以便复现时可比对；这些运行时目录在仓库外、不进 Git。

### 15.1 入口用法

```sh
# 入口 A：v1 子命令的 shell 模式（src/cli/v1.rs::interactive）
$BIN v1 DIR                          # stdin 是终端且无输入源 → 自动进入 shell
$BIN v1 DIR -i                       # 显式进入（非 TTY 也进入）；--shell 同义
$BIN v1 DIR -c "CREATE TABLE t (id BIGINT PRIMARY KEY)"   # 批式：不进 shell（历史契约，第 2 节）
$BIN v1 DIR --file script.sql        # 批式：整段脚本一次性提交
$BIN v1 DIR < script.sql             # 批式：无 -i 时整段作一条提交、首错即停（第 2 节 + 第 12 节末的历史行为说明）
$BIN v1 DIR -c "CREATE TABLE t (id BIGINT PRIMARY KEY)" -i   # 先执行 -c，再进 shell（实测 exit 0）
$BIN v1 DIR -i --stats --config buffer_pool_bytes=2097152
$BIN v1 DIR --explain "SELECT 1" -i  # exit 2：--explain 不与 -c/--file/--shell 共存

# 入口 B：独立 shell 子命令（src/cli/shell.rs::run）
$BIN shell DIR                        # 总是进入交互循环
$BIN shell DIR --stats --config lock_timeout=250
$BIN shell --help                     # exit 0，打印 usage
$BIN shell                            # exit 2：缺 <data_dir>
$BIN shell --bogus DIR                # exit 2：未知选项
```

| 项 | 入口 A `geekdb v1 -i` | 入口 B `geekdb shell` |
|---|---|---|
| 进入条件 | `-i/--shell`，或"无输入源 + stdin 是 TTY"自动进入（`src/cli/v1.rs:147-153`） | 无条件进入 |
| 横幅 | 无 | 仅 TTY：`GeekDB v1 interactive shell (R17)` |
| 提示符 | `geekdb> ` 一律显示（管道也显示） | 仅 TTY 显示；管道无提示符 |
| 选项 | `-c/--file/--explain/-i/--stats/--config/--help` | `--stats/--config/--help` |
| 与其它输入源混用 | `-c/--file` 先执行；`--explain` 冲突 exit 2 | 无 SQL 选项，只接受目录 |

### 15.2 自动创建目录语义：数据库是**目录**，不是单文件

v1 的一个数据库 = 一个目录，目录里至少有 `data.gdb`（4 KiB 定长页）、
`wal/wal-0000NN.log`（增量 WAL）与 `geekdb.lock`（0 字节 `flock` 文件）。
**不存在"打开某个 .db 文件"的用法**；把路径指向文件是错误用法（见下）。

- **不存在的路径直接创建**，包含多级父目录，两个入口一致（本轮实测 step 1/2）。
  建库由 `Database::open_with_config` 完成（`src/v1/mod.rs:88` → `create_dir_all` 在
  `src/v1/mod.rs:95`）；shell 入口自己不 `mkdir`（`grep -n create_dir src/cli/v1.rs` 无命中，
  `src/cli/shell.rs` 只在注释里提到 `create_dir_all`）。
- 已存在的**普通文件**拒绝，且不写不删原内容。
- **v0.1 目录**（有 `geekdb.wal` 无 `data.gdb`）拒绝为 `legacy v0.1 format`；
  注意 `geekdb v1 … -i` 可能在失败前已经建出 0 字节 `geekdb.lock`（实测），
  原始 `geekdb.wal` 的 md5 不变。
- **同一目录的第二个进程**被 `geekdb.lock` 拒绝为 `database busy`（R06 边界，
  另见 [isolation-and-limits.md](isolation-and-limits.md)）。
- 配置非法时**打开前**判定，目录不会被创建（实测 `$D/cfg*` 目录数 0）。

```sh
$ printf 'CREATE TABLE t (id BIGINT PRIMARY KEY, note TEXT);\nINSERT INTO t VALUES (1, '"'"'ok'"'"');\n.tables\n.quit\n' | $BIN shell $D/a/nested/db
table created
1 row(s) affected
t
exit=0
$ find $D/a | sort
/tmp/r17-verify-IFiU4C/a
/tmp/r17-verify-IFiU4C/a/nested
/tmp/r17-verify-IFiU4C/a/nested/db
/tmp/r17-verify-IFiU4C/a/nested/db/data.gdb
/tmp/r17-verify-IFiU4C/a/nested/db/geekdb.lock
/tmp/r17-verify-IFiU4C/a/nested/db/wal
/tmp/r17-verify-IFiU4C/a/nested/db/wal/wal-000001.log
$ stat -c '%n %s' $D/a/nested/db/data.gdb $D/a/nested/db/geekdb.lock $D/a/nested/db/wal/*.log
/tmp/r17-verify-IFiU4C/a/nested/db/data.gdb 12288
/tmp/r17-verify-IFiU4C/a/nested/db/geekdb.lock 0
/tmp/r17-verify-IFiU4C/a/nested/db/wal/wal-000001.log 16480

$ echo 'SENTINEL-NOT-A-DATABASE' > $D/afile; md5sum $D/afile
73925dec2766d43dcb32f3fbc93376b9  /tmp/r17-verify-IFiU4C/afile
$ printf '.quit\n' | $BIN shell $D/afile; md5sum $D/afile
error: cannot open v1 database in '/tmp/r17-verify-IFiU4C/afile': path exists but is not a directory; refusing to overwrite it
exit=1
73925dec2766d43dcb32f3fbc93376b9  /tmp/r17-verify-IFiU4C/afile     # 内容未变
$ printf '.quit\n' | $BIN v1 $D/afile -i
error: cannot open v1 database in '/tmp/r17-verify-IFiU4C/afile': I/O error: File exists (os error 17)
v1 exit=1        # 同样 exit 1，但文案不如 shell 入口精确（已知现状，见 15.6）

$ printf '.quit\n' | $BIN shell $D/legacy      # 该目录由 geekdb --data-dir 造出（v0.1）
error: cannot open v1 database in '/tmp/r17-verify-IFiU4C/legacy': legacy v0.1 format: /tmp/r17-verify-IFiU4C/legacy/geekdb.wal exists but /tmp/r17-verify-IFiU4C/legacy/data.gdb is missing; v0.1 data is not read as v1
exit=1

$ printf '.quit\n' | $BIN shell $D/busydb      # 另一进程已持锁
error: cannot open v1 database in '/tmp/r17-verify-IFiU4C/busydb': database busy: another process holds the exclusive lock
second shell exit=1
```

### 15.3 点命令清单（逐字取自己实现的 `--help` 与 `.help` 输出）

| 点命令 | 入口 A `geekdb v1 -i` | 入口 B `geekdb shell` | 实测行为 |
|---|---|---|---|
| `.help` | ✅ | ✅ | 打印点命令摘要 + 分号规则说明（英文原文，见第 12/13 节转录） |
| `.tables` | ✅ | ✅ | 每行一个表名、字典序；空库无输出且 exit 0；**索引名不出现**；走 `Database::table_names()`（见 [api-examples.md](api-examples.md) 第 15 节） |
| `.stats [on\|off]` | ✅ | ❌ unknown dot command | 无参 → 打印当前状态（`stats: off` / `stats: on`）；`on`/`off` **静默**切换，其后每条语句（含 DDL）都打印 `stats: pages_read=… rows_visited=… rows_returned=…`（实测，见 15.7 step 27） |
| `.checkpoint` | ✅ | ❌ unknown dot command | 成功打印 `checkpoint complete`（等价 `geekdb checkpoint DIR`，第 5 节） |
| `.read FILE` | ❌ unknown dot command | ✅ | 执行 `;` 分隔脚本；文件不存在 → `error: .read: cannot read '/nope/missing.sql': No such file or directory (os error 2)`（exit 1）；脚本内含语法错误时**整段先拒绝、一条都不执行**（与批式 `--file` 同口径） |
| `.quit` / `.exit` | ✅ | ✅ | exit 0；未提交事务回滚；EOF（Ctrl-D）等价 |
| 其它（`.schema`、`.dump`、`.mode`、`.headers`、`.timer`、`.open`、`.backup` 等 sqlite 命令） | ❌ | ❌ | `error: unknown dot command: .xxx (try .help)`；该报错打到 **stderr**（实测） |

关键差异：`.stats`/`.checkpoint` 只在入口 A 有，`.read` 只在入口 B 有 —— 未知点命令
在入口 A **不影响退出码**（exit 0），在入口 B 会让进程最终 exit 1（实测）。

`--stats`（启动即开启统计，两个入口都支持）在会话开始时先打印一行生效配置
`config: buffer_pool_bytes=8388608 lock_timeout_ms=5000 wal_segment_bytes=16777216
wal_checkpoint_threshold_bytes=67108864`，之后每条语句后打印 `stats: …`（本轮实测，
两个入口输出一致；`--config` 单独使用不会打印这两行）。

### 15.4 多行与分号规则

两个入口是**同一套规则、两份实现**（`src/cli/v1.rs::statement_terminator`、
`src/cli/shell.rs::next_statement_terminator`；这正是第 14 节"循环未去重"的一部分），
规则与内核 tokenizer（`src/v1/parser.rs`）一致：

1. 条目**逐行累积**，直到出现"顶层 `;`"才提交执行。
2. 单引号字符串字面量内的 `;` **不算**结束；`''` 是转义单引号，字面量可以跨行。
3. `--` 行注释内的 `;` **不算**结束（`SELECT id -- a comment with ; inside` 会等下一行）。
4. 语句结束后的**尾随注释**不会把条目吊住：`SELECT s FROM q; -- trailing comment` 立即执行。
5. 裸 `;`（空条目）是 no-op，不报错。
6. 续行提示符是 `   ...> `（仅 TTY 可见）；续行内容按原样入缓冲，因此多行 TEXT 值里的
   空行与缩进被保真保留。
7. EOF 时**未完成**的条目直接丢弃、不报错（实测：未闭合字面量的 `INSERT` 到 EOF，
   exit 0 且表里 0 行）。
8. 一行内多个顶层 `;` 的处理**两入口不同**：入口 B 逐条执行（`SELECT 1; SELECT 2;` →
   两条各自报错 → exit 1）；入口 A 把整行当**一条**提交（→ 1 条语法错误 → exit 0）。

```text
# 规则 2/3/4 的同一条实测序列（入口 B，逐字转录，exit=0）
$ printf "CREATE TABLE notes (id BIGINT PRIMARY KEY, body TEXT NOT NULL);\nINSERT INTO notes VALUES (1, 'line one;\nline two');\nSELECT id, body FROM notes;\nSELECT id -- a comment with ; inside\nFROM notes;\n.quit\n" | $BIN shell $D/semi
table created
1 row(s) affected
+----+--------------------+
| id | body               |
+----+--------------------+
| 1  | line one;
line two |
+----+--------------------+
(1 row)
+----+
| id |
+----+
| 1  |
+----+
(1 row)
exit=0
```

`body` 值原样含 `;` 与换行（一次录入、一次插入），`SELECT id -- a comment with ; inside`
后的注释没有把条目吊在第二行之前——条目在 `FROM notes;` 的顶层 `;` 处结束。
规则 5（裸 `;`）与规则 7（EOF 丢弃未完成条目）的转录见第 15.7 节 step 11 / step 14。

### 15.5 退出码约定

| 退出码 | 触发（实测） |
|---|---|
| `0` | 全部语句与点命令成功；`.quit`/`.exit`/EOF 正常结束；`.tables` 在空库上无输出；未提交事务在退出时被回滚（`BEGIN;`+`INSERT` 后 EOF，重开 `SELECT COUNT(id)` = 0，两个入口一致）；入口 A 的"语句报错"（见下行） |
| `1` | 任一语句或点命令报错——**只有入口 B 会因此置 1**（`error:` 与 `note:` 打到 stderr，会话继续到 `.quit`/EOF）；打开失败：普通文件、v0.1 目录、`database busy`、非法 `--config` 取值；`.read` 文件缺失/脚本语法错误；无行编辑导致的非法字符；无参数绑定的 `?` |
| `2` | 用法错误：缺 `<data_dir>`、未知选项、`--config` 未知键、`--explain` 与 `-c/--file/-i` 共存、`v1` 不带目录 |

```sh
# 本轮 step 12（stdout 与 stderr 分开采集后顺序拼接；下面 error:/note: 两行实际在 stderr）
$ printf 'CREATE TABLE keep (id BIGINT PRIMARY KEY);\nSELECT * FROM nope;\nINSERT INTO keep VALUES (1);\n.quit\n' \
    | $BIN shell $D/err > $D/12.out 2> $D/12.err; echo "shell exit=$?"; cat $D/12.out $D/12.err
shell exit=1
table created
1 row(s) affected
error: statement: unknown table: nope
note: the failed statement was fully rolled back; earlier statements in this session stay applied

$ printf 'CREATE TABLE keep2 (id BIGINT PRIMARY KEY);\nSELECT * FROM nope;\n.quit\n' \
    | $BIN v1 $D/err2 -i > $D/12b.out 2> $D/12b.err; echo "v1 exit=$?"; cat $D/12b.out $D/12b.err
v1 exit=0
geekdb> table created
geekdb> geekdb> error: statement: unknown table: nope
note: the failed statement was fully rolled back; earlier statements in this session stay applied
```

入口 B 的 `shell exit=1` 意味着"报错后会话继续、但进程终态是 1"：stdout 里唯一的
`1 row(s) affected` 属于报错**之后**那条 `INSERT INTO keep VALUES (1)`（`CREATE TABLE`
只打印 `table created`），本轮随后重开进程 `SELECT COUNT(id) FROM keep` 得 `1` 证实了
这一点。同一输入在入口 A 上报错文案完全一致，但终态是 `v1 exit=0`（差异见第 14 节）。

### 15.6 限制清单（R17，逐条有触发与实测）

| 限制 | 触发与实测 | 说明 / 替代路径 |
|---|---|---|
| **无行编辑 / 无历史 / 无补全** | `printf 'SELECT\x1b[C 1;\n.quit\n' \| $BIN shell $D/esc` → exit 1，`error: statement: syntax error: illegal character: '\u{1b}'` | 输入是 `BufRead::read_line`；方向键/Tab/Ctrl-R 的转义字节按普通字符进语句。想要编辑体验请用外部工具生成脚本后 `--file`/`.read` |
| **无交互参数绑定** | `SELECT id FROM q WHERE id = ?;` → `error: statement: parameter count mismatch: expected 1, found 0`（入口 B exit 1、入口 A exit 0、`-c` 批式同样报错） | `prepare`/`bind` 只在 Rust API（[api-examples.md](api-examples.md) 第 2 节）；CLI 里写 `?` 无意义（`$1` 还会先撞 `illegal character: '$'`） |
| **单会话（一个进程一个 Session）** | 每个 shell 进程只 `db.session()` 一次（`src/cli/shell.rs::run`、`src/cli/v1.rs::run`）；同目录第二进程 → `database busy` exit 1（15.2） | 没有 `.sessions`/切库/多连接点命令；多会话并发请走库 API 或 `BEGIN READ` 快照（[isolation-and-limits.md](isolation-and-limits.md)） |
| **`.tables` 不参与闩与快照** | `BEGIN;` + `CREATE TABLE pending_t(…)` 后 `.tables` 立即列出 `pending_t`，`ROLLBACK;` 后消失（exit 0）；库侧探针同口径，且另一会话的 SQL 读取报 `lock timeout: bounded wait exceeded`（[api-examples.md](api-examples.md) 第 15 节） | 不能把 `.tables` 当"已提交表清单"的一致性检查；确认持久性请重开进程或 `.checkpoint` 后再看 |
| **两入口不是同一循环** | 第 14 节差异表（提示符、一行多语句、报错后退出码、`.stats`/`.checkpoint`/`.read` 集合） | 去重属 `spec/v1/api.md` §3 契约变更，**未获协调者批准**，当前代码零改动 |
| **入口 A 对普通文件的报错文案不精确** | `$BIN v1 $D/afile -i` → `I/O error: File exists (os error 17)`，未说明"这是文件不是目录" | 需要清晰诊断时用 `$BIN shell <file>`（`path exists but is not a directory; refusing to overwrite it`） |
| **TTY 外观只有人工验证** | 第 15.7 节 `script -qec … /dev/null` 两条（exit 0，见 15.7 说明） | `tests/v1_shell.rs` 15 例**全部走管道**（CI 无伪终端）；真机终端的各 `TERM`、窗口 resize、Ctrl-C/SIGINT 行为**未验证** |
| **无事务/会话状态点命令、无 CSV/JSON 输出模式** | `.mode`/`.headers`/`.timer`/`.dump`/`.schema` 均 `unknown dot command`（实测集合外） | 结果只有一种 ASCII 网格；导出请走 API 或自行格式化 |
| **R17 不在冻结验收名单** | `spec/PRODUCT_REQUIREMENTS_V1.md` / `spec/v1/acceptance-map.md` 无 R17 行（本任务未改动，入册权在协调者） | 无独立 QA 入口 → 状态**未验证**；现有测试全部是实现岗自测 |

### 15.7 本节验证记录（2026-12-04，本工作区 HEAD `10f4ff9` 实测）

环境：Linux x86_64（内核 `6.14.0-37-generic`）、rustc / cargo 1.100.1、28 逻辑 CPU。
`cargo build --release` → exit 0，`target/release/geekdb` **1,986,048** 字节；
第 0 节保留的 1,934,928 是历史基线 `1ca9d14`/`d482681` 的值，本轮不再重复。

下表 **step 1–23 与 `verify.log` 的分节编号一一对应**（逐字转写在仓库外
`/tmp/opencode/r17-docs-8d0bae643977/verify.log`，不进 Git）；step 24–29 是同轮的
补充探针（`.read` 缺文件、`.read` 坏脚本、空库 `.tables`、`.stats on/off`、
`--stats` vs `--config` 启动行、索引不出现在 `.tables`），单独跑在 `/tmp/r17-extra`、
`/tmp/r17-txn` 等临时目录。正文里引用的 "step N" 都指本表编号。
表中"命令"列是真实调用的形态，`…` 省略了 SQL / 点命令正文（完整行见 `verify.log`
对应分节）；退出码与关键输出逐字取自该转写。

| # | 命令 | 退出码 | 结果（实测） |
|---|---|---|---|
| 1 | `printf '…\n.quit\n' \| $BIN shell $D/a/nested/db` | 0 | 多级缺失目录直建；`data.gdb` 12,288 B、`wal-000001.log` 16,480 B、`geekdb.lock` 0 B；`.tables` 输出 `t` |
| 2 | `printf '…\n.quit\n' \| $BIN v1 $D/v1auto -i` | 0 | 同上，且带 `geekdb> ` 提示符；`.checkpoint` → `checkpoint complete` |
| 3 | `printf '.quit\n' \| $BIN shell $D/afile` / `$BIN v1 $D/afile -i` | 1 / 1 | 普通文件拒开，md5 前后一致（`73925dec…`）；文案差异见 15.6 |
| 4 | `printf '.quit\n' \| $BIN shell $D/legacy` | 1 | `legacy v0.1 format …`；`geekdb.wal` md5 不变，目录多出 0 字节 `geekdb.lock` |
| 5 | 持锁后台进程 + `printf '.quit\n' \| $BIN shell $D/busydb` / `v1 … -i` | 1 / 1 | 均 `database busy: another process holds the exclusive lock` |
| 6 | `printf '.help\n.read $D/load.sql\n.tables\n' \| $BIN shell $D/dotdb` | 0 | 点命令全链路（`.read` 建表 + 插入 + `COUNT(id)=1`，`.tables` → `loaded`） |
| 7 | `printf '.help\n.stats\n.checkpoint\n.tables\n.quit\n' \| $BIN v1 $D/v1dot -i` | 0 | `stats: off` / `checkpoint complete` |
| 8 | `printf '.stats\n.checkpoint\n.read …\n.quit\n' \| $BIN shell` / `printf '.read …\n.quit\n' \| $BIN v1 -i` | **1** / **0** | 互不支持：`error: unknown dot command: .stats`（B 置 1）；`unknown dot command: .read`（A 不置 1） |
| 9 | 多行条目（值内 `;` + 注释内 `;`）`\| $BIN shell $D/semi` | 0 | 一次录入、一次插入；`SELECT` 输出含 `line one;` 换行 `line two` |
| 10 | `printf 'SELECT 1; SELECT 2;\n.quit\n'` → 入口 B / 入口 A | **1** / **0** | B 两条错误（逐条执行）；A 一条错误（整段一条） |
| 11 | 转义引号 + 尾随注释 + 裸 `;` | 0 | `it''s; fine` 存为 `it's; fine`；裸 `;` 无输出无报错 |
| 12 | 语句报错后会话继续 | 1 / 0 | B exit 1、A exit 0（见 15.5）；`note: … rolled back …` 均出现 |
| 13 | `printf 'BEGIN;\nINSERT INTO keep VALUES (99);\n' \| $BIN shell $D/err` 后重开 `COUNT(id)` | 0 / 0 | EOF 回滚未提交事务（`COUNT(id)` 仍为 1） |
| 14 | 未闭合字面量到 EOF | 0 | 条目丢弃、无报错；重开 `COUNT(id) FROM u` = 0 |
| 15 | 用法/配置错误：`shell`（缺参）、`shell --bogus`、`v1`（缺参）、`--explain … -i`、`--config bogus=1` | 2 | 全部 exit 2 |
| 15b | `--config buffer_pool_bytes=1024`（两个入口） | 1 / 1 | `invalid config: buffer_pool_bytes must be >= 1 MiB and a multiple of 4096`；`ls -d $D/cfg* \| wc -l` = **0**（不建目录） |
| 16 | `$BIN shell $D/quote --stats --config buffer_pool_bytes=2097152` | 0 | 打印生效配置行 + `stats: pages_read=1 rows_visited=1 rows_returned=1` |
| 17 | `SELECT␛[C 1;` | 1 | `illegal character: '\u{1b}'` → 无行编辑 |
| 18 | `WHERE id = ?`（入口 B / 入口 A / `-c` 批式） | 1 / 0 / 1 | `parameter count mismatch: expected 1, found 0` → 无交互绑定 |
| 19 | `printf '…' \| script -qec "$BIN shell $D/tty1" /dev/null` | 0 | **伪终端人工核对**：横幅 `GeekDB v1 interactive shell (R17)`、`geekdb> `、续行 `   ...> `、`.tables` → `tty1`、缺目录直建 |
| 20 | `printf '…' \| script -qec "$BIN v1 $D/tty2" /dev/null` | 0 | TTY 无输入源**自动进入** shell（只有 `geekdb> ` 提示符，无横幅），`.checkpoint` 可用，缺目录直建 |
| 21 | `$BIN v1 $D/order -c "CREATE TABLE first (…)" -i </dev/null` | 0 | `-c` 先执行（`table created`），随后出现 `geekdb> ` |
| 22 | `printf 'CREATE…;THIS IS NOT SQL;CREATE…;\n' \| $BIN v1 $D/batch`（无 `-i`） | 1 | 批式历史契约不变：`error: stdin: syntax error … the whole script was rejected before execution (no statement ran)` |
| 23 | `$BIN shell --help` / `$BIN v1 --help` / `$BIN --help` | 0 | usage 里已列出 `geekdb shell <data_dir> [--config k=v] [--stats]`（legacy 帮助第 9 行同样列出） |
| 24 | `printf '.read /nope/missing.sql\n.quit\n' \| $BIN shell $D/rd` | 1 | 错误只走 stderr：`error: .read: cannot read '/nope/missing.sql': No such file or directory (os error 2)`（stdout 0 字节） |
| 25 | `printf '.read $D/bad.sql\n.quit\n' \| $BIN shell $D/rd2`，随后 `SELECT COUNT(id) FROM ok1` | 1 / 1 | `the whole script was rejected before execution (no statement ran)`；重开会话查 `ok1` 报 unknown table → 证实首条 `CREATE TABLE ok1` **没有**执行 |
| 26 | `printf '.tables\n.quit\n' \| $BIN shell $D/empty` | 0 | 空库：stdout 0 字节、无报错（不是 "no tables" 文案） |
| 27 | `…\n.stats on\nSELECT id FROM s;\n.stats\n.quit\n` \| `$BIN v1 $D/sta -i` | 0 | `.stats on` 无回显；其后语句打印 `stats: pages_read=1 rows_visited=1 rows_returned=1`；裸 `.stats` → `stats: on` |
| 28 | `$BIN shell $D/x --stats` 与 `$BIN v1 $D/y -i --stats`（对照 `--config` 单独使用） | 0 / 0 / 0 | `--stats` 会先打印一行 `config: buffer_pool_bytes=8388608 …`，`--config` 单独使用不打印该两行 |
| 29 | `CREATE INDEX beta_x ON beta(x);` 后 `.tables`（入口 B） | 0 | 只输出 `beta`；DDL 回显 `index created`；**索引名不出现在 `.tables`** |

自动化测试入口（实现岗自测，非独立 QA）：

```sh
cargo test --test v1_shell        # exit 0，15 passed / 0 failed（0.08 s）
cargo test --bin geekdb           # exit 0，8 passed（shell.rs 5 + v1.rs 词法 3，0.00 s）
cargo test --test cli             # exit 0，21 passed / 0 failed（0.02 s，v0.1 回归无退化）
cargo test --test v1_public_api   # exit 0，35 passed / 0 failed（1.17 s，含 table_names 2 例）
```

第 19/20 两条是**人工伪终端核对**：把命令写在 `script(1)` 下运行并保存转录，
观察横幅/提示符/续行提示；`tests/v1_shell.rs` 里没有伪终端用例，真机终端
（不同 `TERM`、resize、Ctrl-C/SIGINT）**未验证**。
