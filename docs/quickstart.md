# GeekDB v0.1 快速上手（CLI）

本文的命令与输出都是在当前基线提交 `c7b1b1a`（v0.1 集成 main：`59c089f` = `652ba63`，含
ARCH / SQL / STORE / WAL / ENGINE / CLI / QA-SQL / QA-RECOVERY 八次合入与前两轮 DOC）上
**实际执行**得到的：rustc / cargo 1.100.1，Linux x86_64，`cargo build` 产出的
`target/debug/geekdb`（`c7b1b1a` 只改注释、`cfg` 门控与测试辅助，不改任何行为，因此下列 CLI
输出与 `50e6720` 的记录逐字一致）。RELEASE 阶段从全新数据目录、按本文顺序重放了全部示例
（14 组块级 `diff`，含四个中断 transcript），记录见 [final-validation.md](final-validation.md)。
示例数据目录用 `./quickstart-db`，建在临时工作目录里，结尾会删除；跑完后仓库内不会
留下 `geekdb-data/` 与 `*.wal`。

> 版本内容、内存与日志增长的实测数字、“提交结果未知”的客户端处理办法、以及已验证/未验证
> 的分界见 [`release-v0.1.md`](release-v0.1.md)。

> **请按章节顺序执行**：第 4 节起的所有示例共用同一个 `./quickstart-db`，后面的表格、
> 行数与 WAL 字节数都是这个顺序的实际结果；跳着执行会得到不同的行数。

> 本文覆盖的是**日常使用路径**：建表、增删改查、事务、重启恢复、错误与退出码。
> SQL 与事务语义（含三值逻辑、约束、语句原子性、提交/回滚/读己之写、重启可见性）
> 已由 QA-SQL 独立验收：`tests/acceptance_sql.rs` 11 例，结果与覆盖矩阵见
> [`acceptance.md`](acceptance.md)。
> **故障验收（进程中断、截断尾帧、日志损坏、故障态拒绝写入）已由 QA-RECOVERY 独立验收**：
> `tests/acceptance_recovery.rs` 以**真实 CLI 子进程** + `--features failpoints` 的真实触发点
> （`wal_mid_write` / `after_wal_sync` / `before_commit_response` / `wal_sync_error`）驱动，
> 11 例通过（不带 feature 时只编译运行 6 例非中断用例），证据与限制见
> [`recovery-acceptance.md`](recovery-acceptance.md)。
> 仍然成立的限制：**进程中断不等于真实断电**（`abort()` 后写入的字节仍由内核落盘），
> 且中断类用例必须带 `--features failpoints` 才会编译。详见第 8 节。

## 1. 构建

```sh
cargo build
./target/debug/geekdb --help   # 或 cargo run -- --help
```

## 2. 命令行接口

`geekdb --help` 把完整用法写到 stdout 并以 0 退出（共 43 行：前 19 行为用法与选项，
第 20 行空行，第 21–43 行是输入来源、输出格式与退出码说明）；debug、`--features failpoints` debug
与 release 三种构建的 `--help` 输出完全相同。开头局部如下（原文）：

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
  `--data-dir` 只能给一次，值不能为空。
- **三种输入**：`--execute SQL`（恰好一条语句，可带结尾 `;`）、`--file PATH`（脚本）、
  两者都不给且 stdin 不是终端时读取**整个 stdin 作为脚本**（空 stdin 是合法的空操作）。
  `--execute` 与 `--file` 可以重复并**按命令行顺序在同一个会话里执行**，
  后面的输入能看到前面的写入。
- 多条语句请放进 `--file` 或 stdin；`--execute` 传多条会按契约报 `syntax error`。
- 选项值可以分开写（`--file script.sql`）也可以附着写（`--file=script.sql`）。
  **值本身以 `-` 开头时必须用附着形式**，否则它会被当成上一条选项的值：

  ```sh
  $ $BIN --data-dir ./quickstart-db --execute --file
  error: --execute: syntax error: empty input: expected exactly one statement
  ```

  （`--file` 被当作 `--execute` 的 SQL，`--file` 是词法上的行注释，于是输入为空。）

## 3. SQL 支持范围

语法（`spec/semantics.md` 第 2 节，与实现一致）：

```
statement     := create_table | insert | select | update | delete | begin | commit | rollback  [";"]
create_table  := CREATE TABLE ident "(" column_def ("," column_def)* ")"
column_def    := ident type_name [PRIMARY KEY] [NOT NULL]        -- 约束顺序不限，各至多一次
type_name     := BIGINT | BOOLEAN | TEXT
insert        := INSERT INTO ident ["(" ident ("," ident)* ")"] VALUES "(" literal ("," literal)* ")"
select        := SELECT ("*" | ident ("," ident)*) FROM ident [WHERE expr]
update        := UPDATE ident SET ident "=" literal ("," ident "=" literal)* [WHERE expr]
delete        := DELETE FROM ident [WHERE expr]
expr          := 比较 / AND / OR / NOT / IS [NOT] NULL，优先级 OR < AND < NOT < 比较
literal       := integer | 'string' | TRUE | FALSE | NULL
```

- 关键字与标识符大小写不敏感，标识符规范化为小写；整数是 `i64` 十进制，可带前导负号；
  字符串用单引号，内部单引号写成两个连续单引号；`--` 起行注释；`<>` 与 `!=` 等价。
- 省略列清单时按 schema 顺序给出全部列；给出列清单时未覆盖的可空列写入 `NULL`。
- `UPDATE` / `INSERT` 的右值**只允许字面量**，不允许表达式。
- 不支持：`JOIN`、聚合、子查询、`ORDER BY`、`LIMIT`、`GROUP BY`、算术运算、多行 `INSERT`、
  块注释、引号标识符、反斜杠转义、隐式类型转换、别名 `AS`。

下面这段脚本用 `--file` 实际执行（`demo.sql`，数据目录 `./db` 全新）：

```sh
$ cat > demo.sql <<'EOF'
-- 行注释以两个连字符开头，到行尾结束
CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN);
-- 列清单只给部分列时，未给出的可空列写入 NULL
INSERT INTO users (id) VALUES (10);
-- 字符串里的单引号写成两个连续单引号；整数字面量可为负数
INSERT INTO users (id, name, active) VALUES (-3, 'O''Brien', TRUE);
SELECT * FROM users;
SELECT id, name FROM users WHERE id <> 10;
UPDATE users SET name = 'pen', active = FALSE WHERE id = -3;
SELECT * FROM users WHERE active IS NOT NULL;
DELETE FROM users WHERE id = 10;
EOF

$ $BIN --data-dir ./db --file demo.sql
table created
1 row(s) affected
1 row(s) affected
+----+---------+--------+
| id | name    | active |
+----+---------+--------+
| 10 | NULL    | NULL   |
| -3 | O'Brien | TRUE   |
+----+---------+--------+
(2 rows)
+----+---------+
| id | name    |
+----+---------+
| -3 | O'Brien |
+----+---------+
(1 row)
1 row(s) affected
+----+------+--------+
| id | name | active |
+----+------+--------+
| -3 | pen  | FALSE  |
+----+------+--------+
(1 row)
1 row(s) affected
```

（最后一条 `1 row(s) affected` 属于脚本结尾的 `DELETE FROM users WHERE id = 10;`。
`SELECT * FROM users` 的行序是物理插入顺序 `10, -3`，`UPDATE` 只原位替换不移行。）

不支持的写法会明确报错（每条都是新进程实测）：

```sh
$ $BIN --data-dir ./db --execute "SELECT COUNT(*) FROM users"
error: --execute: syntax error: expected keyword FROM
$ $BIN --data-dir ./db --execute "SELECT id FROM users WHERE id = 1 GROUP BY id"
error: --execute: syntax error: expected exactly one statement: found trailing input or additional statements
$ $BIN --data-dir ./db --execute "SELECT * FROM users u WHERE u.id = 1"
error: --execute: syntax error: illegal character: '.'
$ $BIN --data-dir ./db --execute "INSERT INTO users VALUES (20, 'a'), (21, 'b')"
error: --execute: syntax error: expected exactly one statement: found trailing input or additional statements
$ $BIN --data-dir ./db --execute "SELECT id AS x FROM users"
error: --execute: syntax error: expected keyword FROM
```

## 4. 建表、写入与查询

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

`SELECT` 也可以只取部分列、重复列名，并用主键等值过滤：

```sh
$ $BIN --data-dir ./quickstart-db --execute "SELECT id, name, id FROM users WHERE id = 2"
+----+------+----+
| id | name | id |
+----+------+----+
| 2  | NULL | 2  |
+----+------+----+
(1 row)
```

输出约定：

| 语句 | 输出 |
|---|---|
| `SELECT` | 列名表头 + 每行一格 + 结尾 `(N row)` / `(N rows)`；`NULL` 打印为 `NULL`，布尔打印为 `TRUE`/`FALSE`，`TEXT` 原样打印 |
| `INSERT` / `UPDATE` / `DELETE` | `N row(s) affected` |
| `CREATE TABLE` | `table created` |
| `BEGIN` / `COMMIT` / `ROLLBACK` | `transaction started` / `committed` / `rolled back` |

结果为空时仍然打印列名（实测 `SELECT * FROM users WHERE id = 999` → 表头 + `(0 rows)`）；
`UPDATE` 的 affected 是 WHERE 命中行数（新值等于旧值也计数）；行序就是物理插入顺序，
`UPDATE` 原位替换不移行、`DELETE` 保持其余行相对顺序（v0.1 无 `ORDER BY`）。

下面再补一行 `active` 为 `NULL` 的记录（列清单省略 `active`，该列可空 → 写入 `NULL`），
三值逻辑的例子基于这 4 行：

```sh
$ $BIN --data-dir ./quickstart-db --execute "INSERT INTO users (id, name) VALUES (4, 'carol')"
1 row(s) affected

$ $BIN --data-dir ./quickstart-db --execute "SELECT * FROM users"
+----+--------+--------+
| id | name   | active |
+----+--------+--------+
| 1  | alice! | TRUE   |
| 2  | NULL   | FALSE  |
| 3  | bob    | TRUE   |
| 4  | carol  | NULL   |
+----+--------+--------+
(4 rows)
```

三值逻辑：只有求值为 `TRUE` 的行才算命中，`FALSE` 与 `NULL` 都不命中。所以第 2 行
（`active = FALSE`）与第 4 行（`active = NULL`）都被排除：

```sh
$ $BIN --data-dir ./quickstart-db --execute "SELECT id, name FROM users WHERE active = TRUE"
+----+--------+
| id | name   |
+----+--------+
| 1  | alice! |
| 3  | bob    |
+----+--------+
(2 rows)
```

`OR` 也只是三值或，不会因为“不是 FALSE”就命中。下面这条查询**仍然不返回第 4 行**：
第 4 行的 `active = TRUE` 求值为 `NULL`，`name IS NULL` 求值为 `FALSE`，
`NULL OR FALSE = NULL` → 不命中。第 2 行则命中，因为它的 `name IS NULL` 为 `TRUE`：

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

（三值逻辑语义本身由 QA-SQL 的
`tests/acceptance_sql.rs::where_uses_three_valued_logic`（库 API 级，含 AND/OR/NOT 全真值表）
独立验收；上面是它在 CLI 上的可观察结果。）

BOOLEAN 不能参与大小比较：

```sh
$ $BIN --data-dir ./quickstart-db --execute "SELECT id FROM users WHERE active < TRUE"
error: --execute: invalid operation: Lt is not supported for BOOLEAN
note: the failed statement was fully rolled back; earlier statements in this session stay applied
```

## 5. 显式事务（一个会话内）

`BEGIN`/`COMMIT` 只有在同一个进程里才有意义，用多个 `--execute` 串起来
（第 4 节已经提交了 `id = 4`，这里插入新的 `id = 5`）：

```sh
$ $BIN --data-dir ./quickstart-db \
    --execute "BEGIN" \
    --execute "INSERT INTO users (id, name, active) VALUES (5, 'dave', NULL)" \
    --execute "SELECT id, name FROM users WHERE id = 5" \
    --execute "COMMIT"
transaction started
1 row(s) affected
+----+------+
| id | name |
+----+------+
| 5  | dave |
+----+------+
(1 row)
committed
```

- 事务内**读己之写**：上面的 `SELECT` 看到尚未提交的第 5 行。
- `ROLLBACK` 丢弃事务内的全部修改，只改内存、不写 WAL：

  ```sh
  $ $BIN --data-dir ./quickstart-db \
      --execute "BEGIN" --execute "DELETE FROM users WHERE id = 1" \
      --execute "ROLLBACK" --execute "SELECT id FROM users WHERE id = 1"
  transaction started
  1 row(s) affected
  rolled back
  +----+
  | id |
  +----+
  | 1  |
  +----+
  (1 row)
  ```

- 事务内某条语句出错，只回滚**该条语句**的修改，事务本身保持活动（契约见
  `spec/semantics.md` 第 6 节，用例
  `engine::engine_txn::engine_txn_statement_error_rolls_back_only_that_statement_and_keeps_transaction`）。
  注意 CLI 在第一条失败的语句处就不再处理后续输入（进程以 1 退出），因此“出错后继续在同一个
  事务里执行后续语句”只能通过库 API（`Database::execute`）观察：

  ```sh
  $ $BIN --data-dir ./quickstart-db \
      --execute "BEGIN" \
      --execute "INSERT INTO users (id, name, active) VALUES (1, 'dup', TRUE)" \
      --execute "COMMIT"
  transaction started
  error: --execute: primary key violation on users: duplicate key BigInt(1)
  note: the failed statement was fully rolled back; earlier statements in this session stay applied
  ```

  （`COMMIT` 未执行，因此没有 `committed` 输出，退出码 1；`users` 表的数据未被破坏，
  下一次进程的 `SELECT` 仍能看到原有 5 行 `1, 2, 3, 4, 5`，没有重复的 `id = 1`。）
- 没有活动事务时 `COMMIT`/`ROLLBACK` 报 `no active transaction`；事务里再 `BEGIN` 报
  `transaction already active`；两者都不改变状态。
- 不给 `BEGIN` 时每条变更语句自动提交（自成隐式事务），这是默认工作方式。

## 6. SQL 文件与重启恢复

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

重启后只能看到**已提交**的状态。进程 1 里 `BEGIN` + `INSERT` 而不 `COMMIT`，进程 2 看不到该行
（未闭合事务只存在于内存，从不写 WAL）：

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

数据目录里只有一个追加日志（到上面这一步共 11 次提交：第 4 节 6 次、第 5 节 1 次、
`load.sql` 4 次；帧大小随 Catalog 快照增长，不按顺序执行会得到不同的字节数。本文这一轮
实际是 6284 字节）：

```sh
$ ls -l quickstart-db
total 8
-rw------- 1 root root 6284 12月  1 17:58 geekdb.wal
```

日志帧格式见 `spec/interfaces.md` 第 5 节；每次提交写**全量 Catalog 快照**，
v0.1 没有 checkpoint / 压缩，日志单调增长，`DELETE` / `ROLLBACK` 都不会让文件变小。

日志体积随行数与**提交次数**平方级增长（同一张 `users` 表，1000 行数据的两种写法，
本轮实测）：

| 写法 | 帧数 | WAL 字节 | 末帧字节 |
|---|---|---|---|
| 建表 + 1000 条自动提交 `INSERT` | 1001 | 27,159,009 | 54,125 |
| 建表 + **一个事务**里 1000 条 `INSERT` 再 `COMMIT` | 2 | 54,459 | 54,122 |

差 **约 500 倍**。因此批量写入请放进尽量少的显式事务；空库建表的第一帧就有 337 字节
（26 字节帧头尾 + 该 schema 的 JSON），此后每多一行每帧约多 53 字节。
另注：打开数据库时 `wal::recover` 会把**整个日志文件**读进内存，所以恢复的耗时与内存
跟 WAL 总字节挂钩——上面那个 27 MB 的库，新进程打开 + `SELECT *` 峰值 RSS 28,944 kB、
墙钟 0.61 s（debug 构建；release 0.10 s），而 54 KB 日志的同数据量库只要 3,024 kB / 0.00 s。

**重启恢复的验收状态（如实说明）**：

- 已验证（独立验收）：上例这种干净关闭后的重启恢复、以及“只恢复已提交状态”的语义
  既有 `tests/cli.rs` 的 CLI 级用例
  （`committed_data_survives_new_processes`、
  `uncommitted_transaction_is_not_recovered_by_new_process`、`rollback_discards_changes_within_session`），
  也有 QA-SQL 的 `tests/acceptance_sql.rs::only_committed_state_is_visible_after_restart`、
  `deleting_all_rows_keeps_the_table_across_restart`（库 API 级：关闭并重新打开 `Database`）。
- 已验证（独立验收）：`BEGIN`/`COMMIT`/`ROLLBACK`、读己之写、事务内语句错误后事务仍可用、
  多行变更的语句原子性由 `tests/acceptance_sql.rs` 覆盖，记录在 `docs/acceptance.md`。
- 已验证（独立验收）：写帧中途崩溃留下的残缺尾帧被忽略并截去后能继续写入并再次恢复、
  `sync` 完成后应用前崩溃、应用后响应前崩溃（允许事务存在）、完整帧比特翻转报
  `WalCorrupted` 且不改动文件、中间帧损坏报错、`frame_len` 损坏不得误判为截尾——
  由 QA-RECOVERY 的 `tests/acceptance_recovery.rs` 以真实 CLI 子进程验收（11 例，
  `cargo test --test acceptance_recovery --features failpoints`），记录在
  `docs/recovery-acceptance.md`；模块级证据另有 `tests/wal.rs`（22 例）与
  `src/engine.rs` 的 `--features failpoints` 用例。
- 打开损坏日志时 CLI 的行为：帧头 magic 不匹配必须报错由 `tests/wal.rs::bad_magic_fails`
  覆盖（模块级），完整帧载荷比特翻转与中间帧损坏由 QA-RECOVERY 的 CLI 级用例覆盖；
  本轮 DOC 另在基线上手工复验过一次（报错后 `geekdb.wal` 仍是 64 字节，未截断也未重写）：

  ```sh
  $ mkdir -p broken-db && head -c 64 /dev/zero > broken-db/geekdb.wal
  $ $BIN --data-dir ./broken-db --execute "SELECT * FROM orders"
  error: cannot open database in './broken-db': WAL corrupted: bad frame magic 0x00000000, expected 0x4745454B
  $ echo $?
  1
  ```

- 进程中断验证不等于真实断电验证。

## 7. 错误与退出码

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
```

用法错误退出码为 2，并在错误行之后追加一行提示（原样输出，见下面示例的 `try` 行）：

```sh
$ $BIN --bogus
error: unknown option: --bogus
try `geekdb --help`
$ echo $?
2

$ $BIN --data-dir ./quickstart-db --data-dir ./other
error: --data-dir may only be given once
try `geekdb --help`
$ echo $?
2

$ $BIN --data-dir
error: option --data-dir requires a value
try `geekdb --help`
$ echo $?
2

$ $BIN --data-dir ./quickstart-db --execute "   "
error: --execute requires non-empty SQL
try `geekdb --help`
$ echo $?
2

$ $BIN --version
error: unknown option: --version
try `geekdb --help`
$ echo $?
2

$ $BIN --data-dir=x --file
error: option --file requires a value
try `geekdb --help`
$ echo $?
2
```

退出码：`0` 成功；`1` SQL 错误 / I/O 错误 / 打开或恢复数据库失败；`2` 命令行用法错误。
最后两个块是 RELEASE 最终验证新实测的解析路径：v0.1 **没有 `--version` 旗标**（第 1 节
“不提供”条目），它与“附着值后再给一个缺值选项”（`--data-dir=x --file`）都走用法错误 exit 2；
`--data-dir` 本身重复则是另一条 `--data-dir may only be given once`。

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

收尾删除示例产生的东西（数据目录、脚本文件），临时工作目录回到空（只剩 `.` 与 `..`）：

```sh
$ rm -rf ./quickstart-db ./broken-db ./db ./demo.sql ./load.sql
$ ls -a
.
..
```

## 8. 已知限制

### 8.1 内存

- 数据全部常驻内存，没有缓冲池、没有行数上限、没有内存上限与 OOM 保护。
- 引擎同时持有两份全量 Catalog（`Engine.committed` 与 `Engine.working`）；每条变更语句先
  `working.clone()` 作语句级快照，提交时再把整份 `working` 克隆进 `CommitSnapshot`
  并序列化成 JSON 帧缓冲 —— 提交瞬间约为数据内存占用的 3–4 倍 + 一份序列化缓冲。
- `SELECT` 结果全量物化（无 `LIMIT`、无游标），行宽 × 行数直接进内存。
- 恢复用 `fs::read` 读入整个 WAL（见第 6 节末的实测：27 MB 日志 → 峰值 RSS 28,944 kB）。
- 实测单事务提交量级（debug 构建，峰值 RSS / 墙钟）：2,000 行 5,108 kB / 0.32 s、
  5,000 行 9,308 kB / 1.86 s、10,000 行 16,236 kB / 7.25 s、20,000 行 30,412 kB / 29.77 s。
  主键唯一性与 `WHERE` 匹配都是线性扫描（无索引），所以单事务插入耗时随行数近似平方增长。
- 单个 WAL 帧的 `payload_len` 是 `u32`：序列化快照超过约 4 GiB 会报
  `internal error: WAL payload exceeds u32 length`（代码层面结论，未实测触发）。

### 8.2 日志增长

- 每次提交写全量 Catalog 快照，无 checkpoint / 压缩 / 增量日志：日志 ≈ Σ(每次提交时的全库快照)，
  即随行数 × 提交次数平方增长（第 6 节末表格给出 500 倍实测差）。
- 重开只会截掉最后的不完整帧，不会回收任何历史帧；v0.1 控制日志体积的唯一办法是
  减少提交次数（把变更打包进一个显式事务）。

### 8.3 提交结果未知（客户端必须按“未知”处理）

`COMMIT` 报错、进程被杀或回执缺失，都**不等于**该事务没提交：

| 中断点（failpoint） | 客户端看到 | 重开后 |
|---|---|---|
| `wal_mid_write` 写帧中途 | SIGABRT（退出码 134），无 `committed` | 事务**不存在**，残尾截回上一完整帧边界（实测 719 → 556 字节），可继续写 |
| `after_wal_sync` 同步后应用前 | SIGABRT，无 `committed` | 事务**存在** |
| `before_commit_response` 回执前 | SIGABRT；自动提交时连 `1 row(s) affected` 都没有 | 事务**存在** |
| `wal_sync_error` 注入的 sync 失败 | 退出码 1 + `I/O error`，无 `committed` | 事务**存在**（帧字节已 `flush` 进文件） |

前面错误示例里那句 `note: the failed statement was fully rolled back`（第 4、5、7 节）只描述
**当前进程内**的可见状态
（`working` 回退到 `committed`，故障态 `SELECT` 看不到未持久化的修改），不承诺 WAL 里没有这一帧。
正确用法：把这类提交当作结果未知，重开数据库（或新起 CLI 进程）按业务主键/幂等标记查询判定，
**不要盲目重放写事务** —— v0.1 没有事务令牌或幂等键。完整 transcript 与契约依据见
[`release-v0.1.md`](release-v0.1.md) 第 6 节与 [`recovery-acceptance.md`](recovery-acceptance.md) 第 6 节。

### 8.4 其它

- 单进程单会话：一次只对一个数据目录运行一个 `geekdb`，v0.1 没有跨进程加锁协议
  （`Wal::open` 只做 `append` 打开，无文件锁；并发行为未定义且未测试）。
- 没有交互式 REPL：终端里既不 `--execute` 也不 `--file`、又没有管道输入时，
  CLI 报用法错误（退出码 2）而不是等待输入。
- `TEXT` 值原样打印：包含换行的文本会跨行显示，破坏表格边框对齐
  （值本身不会被转义或截断；本轮实测过含换行的值，边框确实错位）。
- 无 `ORDER BY`/`LIMIT`/`JOIN`/聚合/子查询/算术运算/多行 `INSERT`（见 `spec/semantics.md` §0）。
  同理，MVCC、网络服务与复制也不在 v0.1，本文与 README 都不把它们当可用能力。
- 故障验收已由 QA-RECOVERY 交付：进程中断三个关键点、截尾续写、完整帧/中间帧损坏、
  `frame_len` 损坏与故障态拒绝写入均由 `tests/acceptance_recovery.rs`（11 例）+ `tests/wal.rs`
  覆盖，记录在 `docs/recovery-acceptance.md`；其已声明的限制仍成立：中断用 `abort()` 模拟、
  **不等于真实断电验证**；`wal_sync_error` 是注入的 sync 失败而非崩溃（重开后完整帧仍会恢复）；
  残尾 < 22 字节的用例是手写尾部字节（帧本体仍由 CLI 真实提交）；CLI 首错即停，所以“故障态后
  在同一会话继续发第二条语句”只能由库 API 子进程观察。
- QA-SQL / QA-RECOVERY 均已合入；REVIEW **部分完成**（SQL `8aa8288`、CLI `0adfc4a`、DOC 返修
  已合入，ENGINE / WAL 核心整体审查未完成）。RELEASE 的最终规定验证**已执行**（见
  [final-validation.md](final-validation.md)），过程中只修了三处代码侧遗留（`src/lib.rs` 的
  过期骨架注释与 crate 级 allow、`src/wal.rs` 的 failpoints 注释、`tests/acceptance_recovery.rs`
  的 dead-code 告警，均为 `c7b1b1a`），行为与本文输出未变。

## 9. 定向验证

RELEASE 最终验证在基线 `c7b1b1a` 上实际执行的命令与结果（完整记录见
[final-validation.md](final-validation.md)）：

```sh
cargo build                                  # 通过，无告警
cargo check --all-targets                    # clean，无告警
cargo check --all-targets --features failpoints   # clean，无告警
cargo test --all-targets                     # 180 passed：lib 16 + acceptance_sql 11 +
                                             #   acceptance_recovery 6 + cli 21 + public_api 11 +
                                             #   skeleton 10 + sql_parser 72 + storage 11 + wal 22
cargo test --all-targets --features failpoints   # **规定命令**：191 passed / 0 failed
                                             #   （lib 16→22：+6 例 engine_txn_failpoint_*；
                                             #    acceptance_recovery 6→11）
cargo build --release                        # **规定命令**：通过，无告警
cargo test --test cli                        # 21 passed
cargo test --test acceptance_sql             # 11 passed
cargo test --test acceptance_recovery --features failpoints    # 11 passed
cargo test --test public_api                 # 11 passed（spec/interfaces.md 冻结接口逐条回归）
```

不带 `--features failpoints` 时，`tests/acceptance_recovery.rs` 的中断类用例（5 例）与
`src/engine.rs` 的 `engine_txn_failpoint_*`（6 例）不参与编译，因此恢复验收必须带该 feature。

第 6 节与第 8.1 / 8.2 节的实测数字用下面这组命令产出（本轮实际执行，全部在系统临时
目录，数据目录命名 `db_<N>` / `txn1000`）：

```sh
# 自动提交：N 行 → N+1 帧（每帧一个全量快照）
python3 -c "n=1000;print('CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN);');
[print(f\"INSERT INTO users (id, name, active) VALUES ({i}, 'user-{i}', TRUE);\") for i in range(1,n+1)]" \
    > load_1000.sql
$BIN --data-dir db_1000 --file load_1000.sql >/dev/null
stat -c%s db_1000/geekdb.wal                     # 27159009
/usr/bin/time -f 'rss=%MkB wall=%es' $BIN --data-dir db_1000 --execute "SELECT * FROM users" >/dev/null

# 同样的 1000 行，装进一个事务
{ head -1 load_1000.sql; echo 'BEGIN;'; tail -n +2 load_1000.sql; echo 'COMMIT;'; } > big_txn.sql
$BIN --data-dir txn1000 --file big_txn.sql       # committed
stat -c%s txn1000/geekdb.wal                     # 54459
```

第 8.3 节的四个中断点用 `cargo build --features failpoints` 产出的二进制（下文记作 `$FB`）
+ `GEEKDB_FAILPOINT=<名>` 复现（例：`GEEKDB_FAILPOINT=wal_sync_error $FB --data-dir d1 \
--execute "BEGIN" --execute "INSERT ..." --execute "COMMIT"`，然后新进程 `SELECT` 观察该事务仍在）；
不带该 feature 构建的二进制会完全忽略 `GEEKDB_FAILPOINT`（已实测：注入名无效时仍正常提交、退出码 0）。
完整 transcript 见 [`release-v0.1.md`](release-v0.1.md) 第 6 节；QA 侧的正式用例是
`cargo test --test acceptance_recovery --features failpoints`。

`cargo check --all-targets`（不带 `failpoints`）原先报的 3 条 dead-code 告警已全部消除
（`c7b1b1a`）：它们来自 `tests/acceptance_recovery.rs` 里仅在
`#[cfg(feature = "failpoints")]` 用例中使用的辅方法与字段（`DataDir::wal_len`、
`CliRun::expect_crashed_at`、`PartialFrame` 的 `offset/txn_id/declared/available`）：前两者现在
也加了 `#[cfg(feature = "failpoints")]`，后者加了带注释的显式 `#[allow(dead_code)]`。
断言一字未改：两个入口的计数仍是 6 例（不带 feature）/ 11 例（带 feature）。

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

`spec/interfaces.md` 第 8 节列的两个 QA 入口（`acceptance_sql`、`acceptance_recovery`）现在都
可执行并通过；但中断类用例只在 `--features failpoints` 下编译，因此恢复验收必须带该 feature。
仍然缺失的是 ENGINE 的字面入口：

```sh
$ cargo test --test engine
error: no test target named `engine` in default-run packages
help: available test targets:
    acceptance_recovery
    acceptance_sql
    cli
    public_api
    skeleton
    sql_parser
    storage
    wal
```

另注：`spec/interfaces.md` 第 8 节为 ENGINE 写的
`cargo test --test engine --test transactions` 也执行不了：cargo 报
“no test target named `engine`”，并只列出上面那 8 个测试目标。
原因是 ENGINE 的用例交付在 `src/engine.rs` 的 `#[cfg(test)]` 模块里，
对应命令是 `cargo test --lib` 与 `cargo test --features failpoints --lib`。
`tests/recovery.rs` 从来不在契约里（QA 只要求 `acceptance_sql` 与 `acceptance_recovery`），
上一版文档把它列为“未交付”属误记，本版已删除该说法。
本轮新增的 `tests/public_api.rs` 不改变上述缺口（它不是 `spec/interfaces.md` 第 8 节列的入口），
但它从测试侧逐条守住了第 4 节的冻结签名，见
[final-validation.md](final-validation.md) 第 6 节。

其它模块入口见 `spec/interfaces.md` §8；全量回归：

```sh
cargo check --all-targets
cargo test
cargo test --features failpoints
```
