# GeekDB v0.1 快速上手（CLI）

本文所有命令与输出都是在 `main` 分支的当前提交上**实际执行**得到的（Rust 1.100.1，
Linux x86_64，`cargo build` 产出的 `target/debug/geekdb`）。示例数据目录用
`./quickstart-db`，建在临时工作目录里，结尾会删除。

## 1. 构建

```sh
cargo build
./target/debug/geekdb --help   # 或 cargo run -- --help
```

## 2. 命令行接口

`geekdb --help` 把完整用法写到 stdout 并以 0 退出；开头局部如下（原文）：

```
GeekDB v0.1 - single-node relational database

Usage:
  geekdb [OPTIONS]
  geekdb [OPTIONS] --execute SQL [--execute SQL ...]
  geekdb [OPTIONS] --file PATH [--file PATH ...]
  geekdb [OPTIONS] < script.sql

Options:
  --data-dir PATH   Directory holding geekdb.wal. Created if missing.
                    Default: './geekdb-data' relative to the current
                    working directory.
  --execute SQL     Execute exactly one statement (optional trailing ';').
  --file PATH       Execute a ';' separated SQL script read from a file.
  -h, --help        Print this help and exit 0.

Values may be attached (`--file=script.sql`) or separate (`--file script.sql`).
Use the attached form when a value starts with '-', otherwise the next option
is taken as the value.
```

余下部分逐条说明输入来源规则、输出格式与退出码，与本文下面几节一致。

要点：

- **数据目录**：`--data-dir PATH`，目录不存在会自动创建，日志固定为 `PATH/geekdb.wal`。
  不给这个选项时使用**默认目录 `./geekdb-data`**（相对当前工作目录），不是隐藏内存模式。
- **三种输入**：`--execute SQL`（恰好一条语句，可带结尾 `;`）、`--file PATH`（脚本）、
  两者都不给且 stdin 不是终端时读取**整个 stdin 作为脚本**（空 stdin 是合法的空操作）。
  `--execute` 与 `--file` 可以重复并**按命令行顺序在同一个会话里执行**，
  后面的输入能看到前面的写入。
- 多条语句请放进 `--file` 或 stdin；`--execute` 传多条会按契约报 `syntax error`。

## 3. 建表、写入与查询

```sh
$ BIN=./target/debug/geekdb
$ $BIN --data-dir ./quickstart-db --execute \
    "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
table created

$ $BIN --data-dir ./quickstart-db --execute \
    "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
1 row(s) affected

$ $BIN --data-dir ./quickstart-db --execute \
    "INSERT INTO users VALUES (2, NULL, FALSE)"
1 row(s) affected

$ printf "INSERT INTO users (id, name, active) VALUES (3, 'bob', TRUE);\n\
          UPDATE users SET name = 'alice!' WHERE id = 1;\n\
          SELECT * FROM users;\n" | $BIN --data-dir ./quickstart-db
1 row(s) affected
1 row(s) affected
+----+--------+--------+
| id | name   | active |
+----+--------+--------+
| 1  | alice! | TRUE   |
| 2  | NULL   | FALSE  |
| 3  | bob    | TRUE   |
+----+--------+--------+
(3 rows)
```

输出约定：

| 语句 | 输出 |
|---|---|
| `SELECT` | 列名表头 + 每行一格 + 结尾 `(N row)` / `(N rows)`；`NULL` 打印为 `NULL`，布尔打印为 `TRUE`/`FALSE`，`TEXT` 原样打印 |
| `INSERT` / `UPDATE` / `DELETE` | `N row(s) affected` |
| `CREATE TABLE` | `table created` |
| `BEGIN` / `COMMIT` / `ROLLBACK` | `transaction started` / `committed` / `rolled back` |

结果为空时仍然打印列名，例如 `(0 rows)`；`UPDATE` 的 affected 是 WHERE 命中行数
（新值等于旧值也计数）；行序就是物理插入顺序（v0.1 无 `ORDER BY`）。

## 4. 显式事务（一个会话内）

`BEGIN`/`COMMIT` 只有在同一个进程里才有意义，用多个 `--execute` 串起来：

```sh
$ $BIN --data-dir ./quickstart-db \
    --execute "BEGIN" \
    --execute "INSERT INTO users (id, name, active) VALUES (4, 'carol', NULL)" \
    --execute "SELECT id, name FROM users WHERE id = 4" \
    --execute "COMMIT"
transaction started
1 row(s) affected
+----+-------+
| id | name  |
+----+-------+
| 4  | carol |
+----+-------+
(1 row)
committed
```

事务内可读己之写；把最后一个 `--execute "COMMIT"` 换成 `--execute "ROLLBACK"`
则输出 `rolled back`，该行不会进入 WAL，也不会被后续进程看到。

三值逻辑示例：第 4 行 `active IS NULL`，因此下面这条查询不返回它
（`active = TRUE` 求值为 `NULL`，视为不命中）：

```sh
$ $BIN --data-dir ./quickstart-db \
    --execute "SELECT id, name FROM users WHERE active = TRUE OR name IS NULL"
+----+--------+
| id | name   |
+----+--------+
| 1  | alice! |
| 2  | NULL   |
| 3  | bob    |
+----+--------+
(3 rows)
```

## 5. SQL 文件与持久化（新进程恢复）

```sh
$ cat > load.sql <<'EOF'
CREATE TABLE orders (id BIGINT PRIMARY KEY, item TEXT);
INSERT INTO orders (id, item) VALUES (1, 'book');
INSERT INTO orders (id, item) VALUES (2, 'pen');
DELETE FROM orders WHERE id = 2;
EOF

$ $BIN --data-dir ./quickstart-db --file load.sql
table created
1 row(s) affected
1 row(s) affected
1 row(s) affected

$ $BIN --data-dir ./quickstart-db --execute "SELECT * FROM orders"   # 完全新的进程
+----+------+
| id | item |
+----+------+
| 1  | book |
+----+------+
(1 row)
```

未提交的事务不会被恢复：进程 1 里 `BEGIN` + `INSERT` 而不 `COMMIT`，
进程 2 看不到该行（`ROLLBACK` 或未闭合事务都只在内存里）：

```sh
$ $BIN --data-dir ./quickstart-db \
    --execute "BEGIN" --execute "INSERT INTO orders (id, item) VALUES (9, 'ghost')"
transaction started
1 row(s) affected

$ $BIN --data-dir ./quickstart-db --execute "SELECT * FROM orders"
+----+------+
| id | item |
+----+------+
| 1  | book |
+----+------+
(1 row)
```

数据目录里只有一个追加日志（字节数随提交次数变化）：

```sh
$ ls -l quickstart-db
total 8
-rw------- 1 root root 5581 12月  1 17:33 geekdb.wal
```

清理示例目录：`rm -rf ./quickstart-db ./load.sql`。

## 6. 错误与退出码

SQL 错误与 I/O 错误一律写 stderr 并以非零码退出（不会被静默跳过）：

```sh
$ $BIN --data-dir ./quickstart-db --execute "INSERT INTO orders (id, item) VALUES ('x', 'y')"
error: --execute: type mismatch: expected BIGINT, found TEXT
note: the failed statement was fully rolled back; earlier statements in this session stay applied
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --execute "INSERT INTO orders (id, item) VALUES (1, 'dup')"
error: --execute: primary key violation on orders: duplicate key BigInt(1)
note: the failed statement was fully rolled back; earlier statements in this session stay applied
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --execute "SELCT * FROM orders"
error: --execute: syntax error: unexpected keyword SELCT at start of statement
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --execute "SELECT * FROM nope"
error: --execute: unknown table: nope
note: the failed statement was fully rolled back; earlier statements in this session stay applied
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --execute "SELECT id FROM orders; SELECT id FROM orders"
error: --execute: syntax error: expected exactly one statement: found trailing input or additional statements
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --file missing.sql
error: cannot read SQL file 'missing.sql': No such file or directory (os error 2)
$ echo $?
1

$ $BIN --bogus
error: unknown option: --bogus
try `geekdb --help`
$ echo $?
2
```

退出码：`0` 成功；`1` SQL 错误 / I/O 错误 / 打开或恢复数据库失败；`2` 命令行用法错误。

脚本（`--file`、stdin）遇到运行时错误时**首错即停**，只打印错误；此前成功的语句保持生效。
若脚本里存在语法错误，整份脚本会在执行前被拒绝，一条语句都不会运行：

```sh
$ printf 'CREATE TABLE never_created (id BIGINT PRIMARY KEY);\nTHIS IS NOT SQL;\n' \
    | $BIN --data-dir ./quickstart-db
error: stdin: syntax error: unexpected keyword THIS at start of statement
note: the whole script was rejected before execution (no statement ran): unexpected keyword THIS at start of statement
$ echo $?
1

$ $BIN --data-dir ./quickstart-db --execute "SELECT * FROM never_created"
error: --execute: unknown table: never_created
note: the failed statement was fully rolled back; earlier statements in this session stay applied
$ echo $?
1
```

WAL 损坏时打开失败并报错（不会用截断掩盖已提交事务）：

```sh
$ mkdir -p broken-db && head -c 64 /dev/zero > broken-db/geekdb.wal
$ $BIN --data-dir ./broken-db --execute "SELECT 1"
error: cannot open database in './broken-db': WAL corrupted: bad frame magic 0x00000000, expected 0x4745454B
$ echo $?
1
```

## 7. 已知限制

- 单进程单会话：一次只对一个数据目录运行一个 `geekdb`，v0.1 没有跨进程加锁协议。
- 没有交互式 REPL：终端里既不 `--execute` 也不 `--file`、又没有管道输入时，
  CLI 报用法错误（退出码 2）而不是等待输入。
- `TEXT` 值原样打印：包含换行的文本会跨行显示，破坏表格边框对齐
  （值本身不会被转义或截断）。
- 无 `ORDER BY`/`LIMIT`/`JOIN`/聚合/子查询/算术运算/多行 `INSERT`（见 `spec/semantics.md` §0）。
- WAL 每次提交写全量 Catalog 快照，无 checkpoint/压缩。
- 进程中断/截尾恢复的验证不等于真实断电验证。

## 8. 定向验证

```sh
cargo test --test cli
```

`tests/cli.rs` 为每个用例在系统临时目录（`std::env::temp_dir()`）下建独立工作区，
并把它作为子进程的当前目录，因此即使用例不传 `--data-dir`，默认目录 `geekdb-data`
也只会建在 temp 下；每个用例结束后递归删除，并在子进程退出后断言仓库根目录既没有
`geekdb-data/` 也没有 `geekdb.wal`（运行测试不会在工作区留下运行时数据库）。
以**新进程**启动 `target/debug/geekdb`，覆盖：`--help` 正常退出、`--execute`/`--file`/stdin
三种输入与 `--flag=VALUE` 形式、多来源按顺序执行、跨进程持久化与未提交事务不恢复、
`ROLLBACK`、列名/NULL/布尔/affected/行数输出格式、SQL 错误（类型、主键、NOT NULL、
未知表、重复表名、`--execute` 多语句）、脚本首错即停与语法错误整份拒绝、
缺失/目录/非 UTF-8 脚本文件的 I/O 错误、损坏 WAL 打开失败、默认数据目录 `./geekdb-data`
的创建与复用、用法错误退出码 2。

其它模块入口见 `spec/interfaces.md` §8；全量回归：

```sh
cargo check --all-targets
cargo test
```
