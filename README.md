# GeekDB

Rust 单机嵌入式关系型数据库，由多 Agent 团队协作开发。`Cargo.toml` 仍为
`version = "0.1.0"`（版本号未随 v1 产品轮提升），MIT 许可证见 `LICENSE`。

> **当前状态（任务分支 `task/7df10e13fc73`，起点 HEAD `d482681`，已继承 main
> `f16f7af` 与 WIP `a502bad`；恢复子任务 1–6 已依次修订 README / spec-matrix /
> quickstart / api-examples / format-and-migration / isolation-and-limits /
> backup-recovery / perf-baseline，本轮为恢复子任务 7：最终文档验收，统一各文档
> 链接、命令、证据与状态口径，验证记录见 [docs/progress.md](docs/progress.md)
> 第 1.11 节；`src/`、`tests/`、`spec/`、`Cargo.toml` 与 `a502bad` 逐字节一致）：**
>
> - **v0.1 是已完成的教学原型 / 历史回归基线，不是本产品。** 它的“数据全驻内存、
>   无 JOIN/索引/并发”等范围限制自 v1 轮起不再约束产品（`DEVELOPMENT_PLAN.md`），
>   但其代码、测试与验收记录保留并继续运行（本轮 180 / 191 例全通过，无退化）。
> - **v1 内核与产品接入已实现并合入**：页式存储 + 有界缓冲池 + 持久化 B+Tree +
>   增量 WAL/四阶段检查点 + 多会话事务 + 完整关系查询 + `geekdb::v1::Database`
>   门面；CLI `geekdb v1` / `geekdb migrate` / `geekdb checkpoint`
>   （`src/cli/`）与样例 `examples/orders_inventory.rs` 均已交付并本轮实跑。
>   `src/` 内无 `todo!()` / `unimplemented!()` / TODO / FIXME（本轮 grep 0 命中）。
> - **已实现 ≠ 已验收。** `spec/v1/acceptance-map.md` 与
>   `spec/v1/independent-acceptance.md` 的 R01–R16 状态列冻结为**全部「未验证」**，
>   本轮未改动、也不会由本文改成「通过」。最终产品验收（M4 完整矩阵 + 名单/
>   退出码/SHA 核对）由集成控制器/编排器执行；开发自测与性能测量记录不等于
>   独立 QA，更不等于验收标记。
> - **独立 QA 证据已大量存在，但冻结字面入口仍有缺口**：存储/恢复/并发/SQL/
>   应用/性能 QA 套件已交付并有真实通过记录（第 2、6 节）；而验收矩阵点名的
>   13 个目标名（`v1_isolation`、`v1_concurrency`、`v1_session`、`v1_join`、
>   `v1_aggregate`、`v1_explain`、`v1_query`、`v1_api`、`v1_cli`、`v1_release`、
>   `v1_diff_sql`、`v1_state_machine`、`v1_isolation_history`）在仓库中不存在，
>   本轮逐条复跑均 **exit 101**。实际 QA 文件与冻结入口的命名偏差、以及 R01
>   负载子进程载体偏差（`src/bin/v1_load.rs` 不存在），已登记待控制器裁决
>   （第 8 节），本文不自行认定等价。
> - **R17 是轮内新增需求，不在冻结名单里**：「不存在的文件可以直接创建，可以弹出类似
>   sqlite 的交互式 shell」由派单追加，`spec/PRODUCT_REQUIREMENTS_V1.md` 与
>   `spec/v1/acceptance-map.md` 的 R01–R16 编号、阈值与状态列本轮**未改动**（新增需求
>   的入册权在协调者）。实现（`geekdb v1 -i` 与 `geekdb shell`）已合入并有实现岗自测，
>   文档口径见第 1.2 节、复跑记录见第 6.5 节、独立 QA 入口**不存在 → R17 未验证**。

## 0. 先读这七条口径

1. **不是包装第三方数据库。** 内核全部自研于 `src/v1/`，依赖仅
   `serde`/`serde_json`/`crc32fast` 与 `std`（进程锁是直接 FFI 的 `flock`，未新增
   crate）。Python `sqlite3` 只作 R13 差分对照，不是内核。v0.1 引擎
   （`src/engine.rs`、`src/wal.rs`）与新内核共存但完全独立，仅作历史回归。
2. **v0.1 历史回归继续有效。** 本轮实跑 v0.1 全部目标：默认 **180 passed**、带
   `--features failpoints` **191 passed**（逐目标计数见第 6.3 节），与
   [docs/final-validation.md](docs/final-validation.md) 第 2.1 节一致，无退化。
3. **已实现 ≠ 已自测 ≠ 已独立验收 ≠ 已标记通过。** 本文「已实现」指代码已合入；
   「已自测/已有 QA 证据」指列出的命令真实跑过并给出退出码；R01–R16 的验收
   标记只能由控制器/编排器依据冻结名单更新。阈值类证据（R01 RSS、R02 页读取
   比例、R03 WAL 字节、R04 每边界 ≥20 种子、R13 ≥1000 差分、R14 ≥10000 步、
   R15 release ≥3 轮）已有实测记录，但**记录不等于验收通过**。
4. **隔离级别是 serializable + 串行写者**（第 3 节逐字声明），不是 MVCC；实现是
   一把真实的全局读写闩（`src/v1/lock.rs`，128 行），由真实多线程用例驱动。
5. **崩溃恢复只有进程中断证据。** R04 的 6 个注入边界 × 20 固定种子 = 120 次
   独立子进程 `SIGABRT` 已实跑（`tests/v1_recovery.rs`，`--features failpoints`），
   但**进程中断不等于真实掉电**（page cache 仍存活），该声明必须随证据保留。
6. **格式版本已落地**：`data.gdb`（4 KiB 页，page 0 meta，magic `GDB1`、
   `format_version = 2`）+ `wal/wal-0000NN.log`（magic `GWAL`、`version = 2`）+
   `geekdb.lock`（`flock`）。v1 打开只含 v0.1 `geekdb.wal` 的目录报 `LegacyFormat`，
   副作用分两级（第 4.3 节）：门面级会留下 0 字节 `geekdb.lock`，组件级
   `detect_format` 一个文件都不建。**反向不成立**：v0.1 引擎不拒绝 v1 目录，
   会在同一目录另建 `geekdb.wal` 各写各的（本轮复测仍在，缺陷未闭合，第 4.4 节）。
7. **内存是有界的**：缓冲池按页数封顶（默认 8 MiB，下限 1 MiB 且须为 4096 倍数），
   未提交脏页 no-steal 钉住；排序/分组/DISTINCT 等阻塞算子共享一条确定性工作区
   预算，上限**等于配置的 `buffer_pool_bytes`**（`src/v1/executor.rs:355,386`）且
   **不落盘**（超限报 `ResourceLimit`）。R01 的 256 MiB 载荷 / 8 MiB 池 / 峰值
   RSS ≤128 MiB 已有 release 实测（本轮复跑子进程峰值 29,996 KiB，第 6.2 节），
   验收标记仍待控制器。

## 1. 现在能用什么（入口与快速上手）

产品面是 **Rust API（`geekdb::v1::*`）**；CLI 是调试入口。同一个 `geekdb`
二进制里有两个互不相通的引擎门面和三个 v1 工具（`src/main.rs` 分发，
`src/cli/{legacy,v1,shell,tools}.rs`）：

```text
geekdb --data-dir DIR [--execute SQL | --file PATH]   v0.1 历史引擎（行为不变）
geekdb v1 <data_dir> [-c SQL | --file PATH] [-i] [--stats] [--explain SQL] [--config k=v]
geekdb shell <data_dir> [--config k=v] [--stats]     独立 v1 交互式 shell（R17）
geekdb migrate <v0_dir> <v1_dir>                      v0.1 catalog → 新建 v1 库
geekdb checkpoint <data_dir>                          显式 v1 四阶段检查点
```

### 1.1 构建（本轮实跑）

```sh
cargo build              # exit 0，0 告警
cargo build --release    # exit 0，target/release/geekdb 1,934,928 字节
                         #（该字节数是历史基线 a502bad 的记录；R17 CLI 代码合入后
                         #  本轮 HEAD 10f4ff9 实测为 1,986,048 字节，见第 6.5 节）
```

### 1.2 v1 CLI（本轮用 release 二进制在临时目录实跑，各条 exit 0）

```sh
BIN=./target/release/geekdb
$BIN v1 /tmp/db -c "CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL, qty BIGINT CHECK (qty >= 0))"
$BIN v1 /tmp/db -c "INSERT INTO probe VALUES (1,'a',1),(2,'b',2)"
$BIN v1 /tmp/db -c "CREATE INDEX probe_tag ON probe(tag)"
$BIN v1 /tmp/db -c "SELECT id, tag FROM probe WHERE tag='b' ORDER BY id" --stats
$BIN checkpoint /tmp/db        # 输出 data.gdb / wal 字节数与段数
```

目录布局：`data.gdb` + `geekdb.lock` + `wal/wal-000001.log`（第 4 节）。
退出码：`0` 成功、`1` SQL/IO/打开恢复失败、`2` 用法错误。

R17（轮内新增需求，**不在 `spec/v1/acceptance-map.md` 冻结名单内**，状态见第 6.5 节）：
不存在的文件可以直接创建，并可弹出类似 sqlite 的交互式 shell。v1 有两个 shell 入口，
行为逐项不同（2026-12-04 在 HEAD `10f4ff9` 的 release 二进制上实测，命令与退出码见
第 6.5 节，逐字转录见 [docs/v1/quickstart.md](docs/v1/quickstart.md) 第 12–15 节）：

| 入口 | 实现 | 进入方式 | 点命令 | 横幅 / 提示符 | 一行多个顶层 `;` | 报错后的退出码 |
|---|---|---|---|---|---|---|
| `geekdb v1 <data_dir> [-c SQL\| --file PATH] [-i] [--stats] [--config k=v] [--explain SQL]` | `src/cli/v1.rs::interactive` | `-i/--shell` 强制进入；无输入源且 stdin 是终端时自动进入（`src/cli/v1.rs:147-153`）；`-c/--file` 先执行再进 shell | `.help` `.tables` `.stats [on\|off]` `.checkpoint` `.quit`/`.exit` | 无横幅；`geekdb> ` 一律显示（管道也显示） | 整段作**一条**提交 → 1 条语法错误 | `0`（报完错仍 exit 0） |
| `geekdb shell <data_dir> [--config k=v] [--stats]` | `src/cli/shell.rs::read_eval_loop` | 总是进入 | `.help` `.tables` `.read FILE` `.quit`/`.exit` | 仅终端显示横幅 `GeekDB v1 interactive shell (R17)` 与提示符；管道两者都没有 | **逐条**执行 → 每条各自报错 | `1`（全成功才 `0`） |

**目录语义（数据库是目录，不是单文件）**：`<data_dir>` 是目录，内含
`data.gdb` + `wal/wal-0000NN.log` + `geekdb.lock`（第 4 节），**没有"单个 .db 文件"**
可以打开。不存在的路径由 `Database::open_with_config` 直接创建，多级父目录同样创建：
本轮实测 `$BIN shell $D/a/nested/db`（`$D/a` 原本不存在）exit 0，随后
`data.gdb` 12,288 B、`wal/wal-000001.log` 16,480 B、`geekdb.lock` 0 B。三类路径本轮
实测均 exit 1 且**不破坏既有内容**：已存在的普通文件（`geekdb shell` 在打开前拒绝、
md5 前后一致；`geekdb v1 -i` 只有 `I/O error: File exists (os error 17)`）、
v0.1 目录（`legacy v0.1 format …`，`geekdb.wal` 字节不变、新增 0 字节 `geekdb.lock`，
第 4.3 节）、被第二进程占用（`database busy: another process holds the exclusive lock`）。
`--config` 的取值非法在打开前判定，**连目录都不建**（实测 `buffer_pool_bytes=1024`
→ exit 1、`$D/cfg*` 目录数 0）；未知键 exit 2。

```text
$ printf '.help\n.read %s/load.sql\n.tables\n' "$D" | $BIN shell $D/dotdb   # $D/dotdb 原本不存在 → 直建（本轮 step 6 逐字）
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

**多行 / 分号规则（两入口同一套规则、两份实现）**：条目逐行累积，只在字符串字面量
（`'…'`，`''` 是转义引号、可跨行）与 `--` 注释**之外**的顶层 `;` 处结束执行
（与内核 tokenizer `src/v1/parser.rs` 同规则；判定函数
`src/cli/v1.rs::statement_terminator` / `src/cli/shell.rs::next_statement_terminator`）。
值内的 `;` 不截断条目（实测 `INSERT INTO notes VALUES (1, 'line one;\nline two');`
跨三行一次录入、一次插入）；续行提示 `   ...> `，续行按原样入缓冲（多行 TEXT 值里的
空行与缩进保真）；`SELECT 1; -- done` 的尾随注释不会挂起条目；裸 `;` 是 no-op；
EOF 时未完成的条目（未闭合字面量）丢弃且不报错（实测 exit 0、表内 0 行）。

**退出码约定（实测）**：`0` 全部成功——含 EOF / `.quit` / `.exit`，且未提交事务在退出时
回滚（实测 `BEGIN;` + `INSERT` 后 EOF，重开 `SELECT COUNT(id)` 为 0，两个入口一致）；
`1` 任一语句或点命令报错（**只有 `geekdb shell`**：`error:` + `note:` 打到 stderr 后会话
继续、进程最终 exit 1；`geekdb v1 -i` 同样继续但 exit 0），以及打开/恢复失败
（普通文件、v0.1 目录、锁占用、非法 `--config` 值）；`2` 用法错误（缺 `<data_dir>`、
未知选项、`--config` 未知键、`--explain` 与 `-c/--file/-i` 冲突）。

真实终端用 `script -qec … /dev/null` 伪终端核对（两条均 exit 0）：`geekdb shell`
显示横幅 + `geekdb> ` + 续行 `   ...> `；`geekdb v1 <不存在的目录>` 无输入源时自动进入
shell（出现提示符，不是 exit 2 用法错误）并直接建出 `data.gdb`/`geekdb.lock`/`wal`。

**R17 限制清单（如实）**：

1. **没有行编辑、没有历史、没有补全**：输入是 `BufRead::read_line`，方向键 / Tab /
   Ctrl-R 的原始转义字节会当作语句内容——实测
   `printf 'SELECT\x1b[C 1;\n.quit\n' | $BIN shell $D/esc` 报
   `syntax error: illegal character: '\u{1b}'`（exit 1）。
2. **没有交互参数绑定**：`?` 占位符实测报
   `error: statement: parameter count mismatch: expected 1, found 0`（两个 shell 入口与
   `-c` 批式路径同样），`prepare`/`bind` 只在 Rust API 侧（第 1.5 节）。
3. **单会话**：每个 shell 进程只有一个 `Database` + 一个 `Session`
   （`src/cli/shell.rs::run`、`src/cli/v1.rs::run`），会话内不能再开会话、没有
   `.sessions` 之类的点命令；同目录第二进程被 `geekdb.lock` 拒绝（实测 exit 1）。
   多会话/多线程并发请走库 API（第 3 节）。
4. **TTY 外观只有人工验证**：横幅与提示符分支只在 `script` 伪终端下人工核对并记录
   转录；`tests/v1_shell.rs` 的 15 例全部走管道（CI 无 pty），**真机终端
   （各 TERM、窗口 resize、Ctrl-C/SIGINT）未验证**。
5. **`.tables` / `Database::table_names()` 不参与闩与快照**：实测显式事务内尚未提交的
   `CREATE TABLE` 会立刻出现在 `.tables` 里、`ROLLBACK` 后消失；库侧探针同样观测到
   事务期间 `table_names()` 含未提交表而另一会话的 SQL 读取因持锁写者报
   `lock timeout: bounded wait exceeded`（[docs/v1/api-examples.md](docs/v1/api-examples.md)
   第 15 节）。因此 `.tables` 不是隔离一致性读取，且只列表名（索引不出现）。
6. **两份循环未去重，且 `spec/v1/api.md` 一字未改**：上述差异（点命令集合、提示符
   条件、一行多语句、报错后的退出码）是当前实现的事实。把两入口统一为同一循环属
   `spec/v1/api.md` §3 的契约变更，而 `grep -rn "协调者" --include="*.md" .` 与提交
   `aef1274` 的说明都显示**没有任何批准记录**（只有
   [docs/progress.md](docs/progress.md) 第 1.12.1 / 1.14.3 的**待批附录草案**）；
   按派单「仅按协调者已确认结果落文字」，已确认集合为空 → 本任务**未改动 `spec/`**
   （`git diff --name-only -- spec/` 为空），现状只写进用户文档：本节、第 6.5 节、
   [docs/v1/quickstart.md](docs/v1/quickstart.md) 第 14 / 15 节、
   [docs/v1/api-examples.md](docs/v1/api-examples.md) 第 15 节、
   [docs/v1/spec-matrix.md](docs/v1/spec-matrix.md) 第 20 节。
7. **R17 没有独立 QA 入口**：`spec/v1/acceptance-map.md` 无 R17 行（冻结名单只有
   R01–R16，本任务未改动），现有断言全部是实现岗自测：`tests/v1_shell.rs` 15 例
   子进程 + `src/cli/shell.rs` 5 例 + `src/cli/v1.rs` 3 例词法单测（`cargo test --bin geekdb`）。
   `tests/cli.rs`（v0.1）21 例不受影响。第 6.5 节是本任务的复跑记录，**不等于验收**。

### 1.3 v0.1 → v1 迁移（本轮实跑，往返一致）

```sh
$BIN --data-dir /tmp/v01 --execute "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
$BIN --data-dir /tmp/v01 --execute "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
$BIN --data-dir /tmp/v01 --execute "BEGIN" --execute "UPDATE users SET name = 'alice!' WHERE id = 1" --execute "COMMIT"
$BIN migrate /tmp/v01 /tmp/migrated     # 本轮输出：migrated 1 table(s), 1 row(s)，exit 0
$BIN v1 /tmp/migrated -c "SELECT * FROM users"   # 本轮返回更新后的 'alice!'，exit 0
```

迁移政策与字节级核对见 [docs/v1/format-and-migration.md](docs/v1/format-and-migration.md)
第 7 节。**一个数据目录只属于一个引擎版本，绝不混用**（第 4.4 节缺陷）。

### 1.4 v0.1 legacy CLI（历史保留，本轮复跑 exit 0）

```sh
$BIN --data-dir ./demo-db --execute "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
$BIN --data-dir ./demo-db --execute "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
$BIN --data-dir ./demo-db --execute "SELECT * FROM users"
$BIN --data-dir ./demo-db --file load.sql    # 或从 stdin 读 ';' 分隔脚本
```

`--data-dir` 省略时默认 `./geekdb-data`，日志固定 `<data-dir>/geekdb.wal`；
本轮实测目录内**只生成 `geekdb.wal`**，无 `data.gdb`/`wal/`/`geekdb.lock`。
逐条会话记录见 [docs/quickstart.md](docs/quickstart.md)（只描述 v0.1 引擎）。

### 1.5 样例与库 API

```sh
cargo run --example orders_inventory    # 本轮 exit 0（真实事务/索引/跨重启恢复）
cargo run --example order_inventory     # 同一代码的 include! 别名入口
```

```rust
use geekdb::v1::{Config, Database};

let db = Database::open("/tmp/geekdb-v1-demo")?;   // 独占 flock + recover
let mut s = db.session()?;                          // 每线程一个 Session
s.execute("CREATE TABLE probe (id BIGINT PRIMARY KEY, tag TEXT NOT NULL)")?;
s.execute("INSERT INTO probe VALUES (1,'a'),(2,'b')")?;   // 自动提交
let out = s.execute("SELECT id, tag FROM probe WHERE tag = 'b' ORDER BY id")?;
// out.rows / out.affected / out.stats(pages_read, rows_visited, rows_returned) / out.explain
db.checkpoint()?;                                   // 显式四阶段检查点
```

prepare/bind、流式 `Rows`、错误分类、`Config` 覆盖等可编译示例见
[docs/v1/api-examples.md](docs/v1/api-examples.md)；v1 CLI 逐条转录见
[docs/v1/quickstart.md](docs/v1/quickstart.md)。

## 2. R01–R16 对照：实现 / 证据 / 冻结验收状态

冻结名单唯一来源是 [spec/v1/acceptance-map.md](spec/v1/acceptance-map.md)（状态列
全部「未验证」，只能由控制器用真实命令+退出码更新）。下表「已有证据」是本轮实跑
或已提交记录，**不构成验收通过**；「缺口」含冻结字面入口与命名偏差，待控制器裁决。
本轮环境：Linux x86_64（kernel 6.14.0-37-generic），rustc/cargo 1.100.1，28 逻辑 CPU。

| 编号 | 冻结定向命令 | 已有证据（命令 → 结果） | 冻结状态 | 缺口 / 待裁决 |
|---|---|---|---|---|
| R01 有界内存页式存储 | `cargo test --release --test v1_storage_acceptance` | 本轮 release：**10 passed / exit 0**（344.39 s）；`v1_perf` 复断言 `EVIDENCE R01`：载荷 270,000,000 B、8 MiB 池、子进程峰值 RSS **29,996 KiB** < 131,072 KiB | 未验证 | 冻结入口要求的 `src/bin/v1_load.rs` **不存在**；实际子进程载体是测试二进制自重执行（`acc_bulk_child`，`tests/v1_storage_acceptance.rs:990/1397`）。偏差登记：[docs/v1-storage.md](docs/v1-storage.md) 第 11 节、[docs/progress.md](docs/progress.md) 第 1.7 节（R01 入口偏差），待控制器裁决 |
| R02 持久化 B+Tree 索引 | `cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance` | 本轮 `v1_btree` 13 passed / exit 0；release 存储验收 10 passed；`EVIDENCE R02`：1000 次点查 min 3 / max 4 页，全表扫描 5074 页，比值 **0.079%** < 5% | 未验证 | 无实现缺口；标记待控制器 |
| R03 增量 WAL + 检查点 + 回收 | `cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance` | 本轮 `v1_wal` 69（failpoints 72）、`v1_checkpoint` 9（failpoints 14）均 exit 0；`EVIDENCE R03`：105,000,000 B 基线 + 检查点后单行更新 WAL 增量 **4140 B** < 1 MiB，回收后重启复核 | 未验证 | 无实现缺口；标记待控制器 |
| R04 崩溃与损坏恢复 | `cargo test --test v1_recovery --features failpoints` | 本轮：**3 passed / exit 0**（40.17 s）；6 边界 × 20 固定种子 = 120 次真实子进程 `SIGABRT`，损坏比特翻转 → `PageCorrupted`/`WalCorrupted` | 未验证 | **进程中断 ≠ 真实掉电**声明必须保留；标记待控制器 |
| R05 并发会话与隔离 | `cargo test --test v1_isolation --test v1_concurrency` | 两目标名**不存在（本轮 exit 101）**。实际独立 QA：`cargo test --test v1_concurrency_acceptance` 本轮 **16 passed / exit 0**（87.86 s），其中 R05 5 例：8 会话真实多线程、无脏读/丢失更新/write skew、活动读者不被等待写者拒绝、serializable 历史审计（种子 `0x05050005`） | 未验证 | 冻结入口名与实际 QA 文件不一致（`tests/v1_concurrency_acceptance.rs` 头部已声明偏差），待控制器裁决 |
| R06 冲突与资源生命周期 | `cargo test --test v1_session --test v1_concurrency` | 两目标名**不存在（exit 101）**。实际：`v1_concurrency_acceptance` R06 8 例（有界锁等待实测区间、零超时立即失败、真实第二进程 `DatabaseBusy`、Drop/回滚/弃游标释放闩、15 类错误后同会话可用、1 MiB 池 `ResourceLimit` 回滚不污染、≥1000 op 8 会话无死锁压力）；release 存储验收含 `r06_lock_timeout_session_lifecycle_and_busy` | 未验证 | 同上命名偏差；`DatabaseFaulted` 故障态**仍无门面级 Io 注入用例**（grep 仅命中分类辅助函数 `tests/v1_concurrency_acceptance.rs:187`） |
| R07 表结构与约束 | `cargo test --test v1_catalog --test v1_constraints` | 本轮 17 / 10 passed（实现岗交付）；独立预期另见 `v1_sql_acceptance::r07_schema_constraints_and_atomic_rollback`（本轮套件 7 passed / exit 0） | 未验证 | 冻结目标用例出自实现岗；独立 QA 在 `v1_sql_acceptance`（非冻结名），待控制器裁决 |
| R08 关系查询 | `cargo test --test v1_join` | 目标名**不存在（exit 101）**。实际：`v1_sql_acceptance::r08_join_semantics_and_three_table_expected_rows`（≥3 表联结手写预期，本轮通过） | 未验证 | 命名偏差待裁决 |
| R09 分组与结果整理 | `cargo test --test v1_aggregate` | 目标名**不存在（exit 101）**。实际：`v1_sql_acceptance::r09_grouping_aggregates_distinct_ordering_and_limits`（五聚合/HAVING/DISTINCT/多列 ORDER BY/LIMIT-OFFSET/空集/NULL/溢出/AVG 类型，本轮通过） | 未验证 | 命名偏差待裁决 |
| R10 子查询与表达式 | `cargo test --test v1_subquery --test v1_binder` | 本轮 9 / 46 passed（实现岗交付）；独立预期 `v1_sql_acceptance::r10_subqueries_expressions_parameters_and_errors`（本轮通过）；相关子查询/`VALUES` 内子查询 → `Unsupported` | 未验证 | 同 R07 |
| R11 可观察优化器 | `cargo test --test v1_explain` | 目标名**不存在（exit 101）**。实际：`v1_sql_acceptance::r11_explain_access_paths_stats_and_pushdown` + 开发侧 `v1_planner` 3 passed（索引路径真实 IO 比值断言） | 未验证 | 命名偏差待裁决 |
| R12 可用嵌入式 API | `cargo test --test v1_api && cargo run --example orders_inventory` | `v1_api` **不存在（exit 101）**；样例本轮 **exit 0**；独立应用级 QA `cargo test --test v1_application` 本轮 **13 passed / exit 0**（只走公开 API：订单库存事务/索引/并发转账/重启恢复/损坏文件）；另有 `v1_sql_acceptance::r12` 与开发侧契约套件 `v1_public_api` 33 passed | 未验证 | `v1_api` 冻结名缺失；`v1_application` 是否等价待控制器裁决 |
| R13 独立 SQL 差分 | `cargo test --test v1_diff_sql`（需 python3） | 目标名**不存在（exit 101）**。实际：`v1_sql_acceptance::r13_fixed_seed_differential_against_python_sqlite3`（本轮通过；断言 ≥1000 固定种子、D1–D10 方言规避清单、结果/错误类别逐条对比、失败输出最小可复现种子；本机 python3 3.12.3） | 未验证 | 命名偏差待裁决 |
| R14 状态机与并发历史 | `cargo test --test v1_state_machine --test v1_isolation_history` | 两目标名**不存在（exit 101）**。实际：`v1_concurrency_acceptance::r14_long_deterministic_state_machine_with_restarts`（恰好 10000 步对照测试侧内存模型，≥2000 写/≥1000 读/≥500 回滚/≥20 重启，固定种子重放轨迹哈希一致）与 `r14_fixed_seeds_revalidate_three_concurrency_histories`（3 个固定历史按 serializable 校验），本轮通过 | 未验证 | 命名偏差待裁决 |
| R15 性能与资源基线 | `cargo test --release --test v1_perf -- --ignored --nocapture` | 子任务 1 复跑：**4 passed / 0 ignored / exit 0**（152.99 s）；子任务 6 在 HEAD `9b383a7` 按冻结字面命令重测（`v1_perf` 151.59s / `v1_resource_acceptance` 151.14s，均 exit 0），10 万行 × 5 类负载 × 3 轮 + R01/R02/R03 同轮复断言。测量表（机器/SHA/p50/p95/吞吐/RSS/DB/WAL 字节）见 [docs/v1/perf-baseline.md](docs/v1/perf-baseline.md) 第 1–6 节（本轮实测 `9b383a7`），历史值（`cbde6d8`/`f295040`/`1dc529f`）逐条标注于第 7 节；代码一致（`git diff cbde6d8 HEAD -- src/ tests/ Cargo.toml` 为空） | 未验证 | 测量记录 ≠ 验收标记；标记待控制器 |
| R16 发布与使用文档 | `cargo test --test v1_release --test v1_cli` | 两目标名**不存在（子任务 7 字面复跑 exit 101）**。已实现并冒烟：`geekdb v1/migrate/checkpoint`（第 1 节，exit 0）、v0.1 目录 → `LegacyFormat` 拒绝（第 4.3 节）。文档已交付并统一（`docs/v1/`：quickstart/api-examples/format-and-migration/isolation-and-limits/backup-recovery/perf-baseline/spec-matrix，子任务 2–6 修订，子任务 7 复核命令可复现，见 [docs/progress.md](docs/progress.md) 第 1.11 节）。样例与数据重开由 `v1_application`/样例覆盖 | 未验证 | 无 `v1_cli`/`v1_release` QA 入口；`tests/` 内**没有**覆盖 v1 子命令/migrate 的自动化用例（`tests/cli.rs` 仅 v0.1）；**v0.1 反向不拒绝 v1 目录**（第 4.4 节，未修） |

## 3. 真实隔离语义（对外声明，与 `spec/v1/transactions.md` 第 1 节一致）

**serializable，串行写者。** 进程内一把全局读写闩（`DbLatch`，`src/v1/lock.rs`）：

- 写事务（`BEGIN` 或自动提交写语句）从开始到 COMMIT/ROLLBACK 持**排他闩**；同一
  时刻至多一个写事务，写事务与任何读事务互斥。
- 读事务（`begin_read()` / `BEGIN READ`、自动提交 SELECT、流式 `Rows`）持**共享闩**，
  看到持闩时刻的一致快照。**不实现 MVCC 版本链。**
- 构造上**不存在脏读、丢失更新、write skew**（未提交修改只在写者钉住的池帧内）。
- **活动读者不因另一会话 `BEGIN` 被拒绝**：写者等待共享闩，超 `config.lock_timeout`
  （默认 5000 ms，0 = 不等待）报 `LockTimeout`；有写者等待时新共享请求排在其后
  （写者优先）。单闩、无升级、无嵌套 → 构造上无死锁。
- 故障态：写侧（`src/v1/session.rs:114/136/375`）报 `DatabaseFaulted`，读侧仍可见
  最后已提交状态（`begin_read()` 不做故障检查）；只读事务内写语句报
  `ReadOnlyTransaction`（`src/v1/session.rs:378`）；`CHECKPOINT` 在活动事务内报
  `InvalidOperation`；流式 `query` 只接受 SELECT。
- 跨进程：**单进程独占**（`geekdb.lock` 上 `flock(LOCK_EX|LOCK_NB)`），第二进程
  open 报 `DatabaseBusy`；跨进程多写者、网络服务、复制、高可用**不支持**。

**证据边界**：上述行为有开发侧用例（`v1_transactions` 10 例、`v1_public_api` 33 例）
与独立 QA（`v1_concurrency_acceptance` R05/R06 共 13 例，本轮 16 passed 套件内）
支撑；但 R05/R06 的冻结字面入口不存在（第 2 节），`DatabaseFaulted` 仍无门面级
Io 注入用例。因此隔离级别口径是「**已实现、已自测、已有独立 QA 证据、未标记验收**」。

## 4. 存储格式、配置与 v0.1 兼容

冻结定义：[spec/v1/storage-format.md](spec/v1/storage-format.md)、
[spec/v1/wal-checkpoint.md](spec/v1/wal-checkpoint.md)；契约 ↔ 实现 ↔ 实测字节三方
对照见 [docs/v1/format-and-migration.md](docs/v1/format-and-migration.md)。

### 4.1 目录布局

```
<data_dir>/
  geekdb.lock      进程独占锁（flock LOCK_EX|LOCK_NB，src/v1/pager.rs:485）；
                   Database::open 取锁在格式判定之前（src/v1/mod.rs:95-97），
                   因此 LegacyFormat 失败路径也会留下该文件（第 4.3 节）
  data.gdb         页式数据文件：4 KiB 定长页，page 0 = meta；偏移 = page_id * 4096
  wal/
    wal-000001.log WAL 段，6 位十进制序号，从 1 开始，超过 wal_segment_bytes 轮转
```

- 页公共头 16 字节（`page_type/flags/reserved/page_lsn/checksum`）；页类型
  1=Meta 2=Free 3=BTreeInternal 4=BTreeLeaf 5=Overflow；crc32fast 校验覆盖除自身外
  整页，读页强制校验 → 失败 `PageCorrupted`。Meta：magic `GDB1`、
  `format_version = 2`、`page_size = 4096`、catalog_root、freelist、next_table_id、
  last_checkpoint_lsn、total_pages。
- WAL 记录（小端，头 32 B）：magic `GWAL`、`version = 2`、type 1=Commit /
  2=Checkpoint；Commit payload = `page_count u32 + N × (page_id u32 + 4 KiB 整页
  后像)`，**只含本事务脏页**（R03 禁止全 Catalog 序列化）。
- 段回收在门面级已接线：检查点第 4 阶段调用 `WalV1::delete_segments_below`
  （`src/v1/checkpoint.rs:339-342` → `src/v1/wal_v1.rs:617-641`），只删“非当前段且
  段内记录 lsn ≤ checkpoint_lsn”，保留边界 Checkpoint 段；当前段永不删。
- 尺寸限制只有：`MAX_KEY_LEN = 1024`（`src/v1/keycode.rs:4`）、
  `MAX_INLINE_ROW = 2048`（`src/v1/pager.rs:19`，超过走 Overflow 链）、行值
  `u32::MAX` 字节（`src/v1/btree.rs:414-415`）。代码与规格中**没有**值长度
  65535 / 页内 cell 数 256 / 每表行数 100 万这类常量（本轮 grep 0 命中）。
- 仅支持 Unix（`flock` 直接 FFI）。

### 4.2 默认配置（`Config`，`src/v1/mod.rs`）

| 项 | 默认值 | 约束 |
|---|---|---|
| `buffer_pool_bytes` | 8 MiB | ≥ 1 MiB 且为 4096 倍数，否则 `InvalidConfig`（先判定后 IO，不建锁文件） |
| `lock_timeout` | 5000 ms | 0 = 不等待直接 `LockTimeout` |
| `wal_segment_bytes` | 16 MiB | ≥ 4096 |
| `wal_checkpoint_threshold_bytes` | 64 MiB | 0 = 关闭自动检查点；超阈值检查点在提交返回前、同一排他闩内执行 |

单事务未提交脏页工作集受池容量约束，**大批量写入必须分批提交**（超出报
`ResourceLimit` 并回滚该事务）。同一个 `buffer_pool_bytes` 也是阻塞查询算子的
工作区预算（第 0 节第 7 条）。CLI 可用 `--config k=v` 覆盖（本轮 `--stats` 输出
`config: buffer_pool_bytes=8388608 lock_timeout_ms=5000 wal_segment_bytes=16777216
wal_checkpoint_threshold_bytes=67108864`）。

### 4.3 v1 拒绝 v0.1 目录：副作用分两级（本轮探针复验）

1. **门面级** `geekdb::v1::Database::open` / `geekdb v1`（目录只有 `geekdb.wal`）：
   报 `LegacyFormat`，**不建 `data.gdb`、不建 `wal/`、`geekdb.wal` 字节不变**，但
   **新增 0 字节 `geekdb.lock`**。原因：`open_with_config` 固定顺序
   `create_dir_all` → `ProcessLock::acquire` → `checkpoint::recover`
   （`src/v1/mod.rs:95-97`），取锁在格式判定之前，且 `ProcessLock::acquire` 用
   `OpenOptions::create(true)`（`src/v1/pager.rs:485-490`）；格式判定在
   `checkpoint::recover` → `Pager::open_or_create_dir`（`src/v1/pager.rs:299-305`
   → `detect_format` `src/v1/pager.rs:228-242`）才报错。本轮实测：1108 字节
   `geekdb.wal` 前后不变，目录新增 `geekdb.lock`(0 B)，CLI exit 1。
   入库证据（均不断言锁文件）：`v1_transactions::open_rejects_legacy_without_touching_source`、
   `v1_public_api::legacy_v01_directory_is_refused_without_modification`。
2. **组件级** `detect_format` / `Pager::open_or_create_dir`：同样报 `LegacyFormat`，
   **一个文件都不建**（入库用例
   `v1_pager::v01_directory_is_explicitly_rejected_without_creating_v1_files`）。

与冻结契约一致：`spec/v1/api.md` 第 1 节 open 顺序即「独占锁 → 格式判定」；
「open 失败,不改动」指不改动已有 v0.1 数据，不是“不建锁文件”。

### 4.4 已知缺陷：v0.1 不拒绝 v1 目录（未闭合，本轮复测仍在）

- 触发：对已有 v1 库（含 `data.gdb`）的目录走 legacy 入口
  （`geekdb --data-dir <v1 目录> --execute …` 或 `geekdb::Database::open`）。
  v0.1 不持 `geekdb.lock`，可与 v1 进程同时打开同一目录。
- 本轮实测（release 二进制，临时目录）：legacy open 成功；`SELECT * FROM probe`
  报 `unknown table: probe`（exit 1）；随后 `CREATE TABLE late …` **exit 0** 并在
  同一目录另建 `geekdb.wal`；v1 再查 `late` 仍报 unknown table——两套数据互不可见、
  互不报错。
- 期望：按 R16「不得静默误读」，任一侧都应拒绝或明确告警；迁移只能走显式
  `geekdb migrate`。**状态：缺陷保留、未修**（本轮只改文档）。当前唯一安全做法：
  **一个数据目录只属于一个引擎版本，绝不混用**。

## 5. 限制与已知缺口（如实清单）

- **进程中断 ≠ 真实掉电**：R04 全部证据是 failpoint `abort()`（page cache 存活）；
  真实掉电需要 dm-flakecow/QEMU 电源故障类注入，不在本轮证据内。
- **阻塞算子不落盘**：排序/分组/DISTINCT/物化子查询共享工作区预算 =
  `buffer_pool_bytes`，超限报 `ResourceLimit`，不是可恢复的大查询能力。
- **B+Tree 无合并/再平衡**（本轮 `grep -c merge src/v1/btree.rs` → 0）：大量删除后
  低占用页不回收（仅整树 `free_tree` 与 freelist 重用），与 `spec/v1/btree.md`
  “非根页允许低占用”一致，对页读取比例是长期风险。
- **相关子查询与 `VALUES (SELECT …)` 报 `Unsupported`**（`v1_binder` 用例固定）。
- **单进程独占、仅 Unix**；跨进程多写者/网络/复制/高可用不支持。
- **`DatabaseFaulted` 无门面级 Io 注入用例**（第 2 节 R06 行）。
- **v1 CLI/migrate/checkpoint 无自动化测试**：`tests/` 内没有覆盖这些子命令的
  用例；现有证据是冒烟转录（第 1 节）与 `docs/v1/` 文档逐条实测（子任务 7 复核，
  [docs/progress.md](docs/progress.md) 第 1.11 节）。
- **文档断链已闭合（子任务 2–6），冻结 QA 入口缺口仍在**：旧 WIP 引用的
  `docs/v1/spec-matrix.md` 已由子任务 2 补建、`docs/v1/backup-recovery.md` 已由
  子任务 5 补建并实测；`examples/alias_relations.rs`、`examples/sql_cli_demo.rs`
  的失效引用已由子任务 3 从 api-examples 删除（`examples/` 实际只有
  `orders_inventory.rs` 与薄壳别名 `order_inventory.rs`）。**仍缺**的是
  `v1_cli`/`v1_release` 等 13 个冻结 QA 目标与 `src/bin/v1_load.rs`（第 2、8 节）。
- **R17 交互式 shell 的能力边界（本轮实测）**：两个入口都是**行编辑无关**的
  `read_line` 循环——无行编辑 / 无历史 / 无补全（转义字节按原文进入语句）、
  无交互参数绑定（`?` 报 `parameter count mismatch`）、单进程单会话（第二进程
  `DatabaseBusy`）、`.tables` 不参与闩与快照（事务内未提交 DDL 立即可见）；
  真机终端外观（TERM / resize / Ctrl-C）**未验证**，只有 `script` 伪终端人工核对。
  逐条与触发条件见第 1.2 节「R17 限制清单」与
  [docs/v1/quickstart.md](docs/v1/quickstart.md) 第 15 节；R17 不在冻结验收名单内，
  无独立 QA 入口 → 状态未验证。
- **完整测试矩阵未在本轮运行**：dev profile 下重负载验收目标耗时很长（已提交记录
  `cargo test --test v1_storage_acceptance --features failpoints` 实测 2641 s，
  [docs/final-validation.md](docs/final-validation.md) 第 11.5 节）；按
  `DEVELOPMENT_PLAN.md` 交付规则 5，完整矩阵仅在 M4 运行。旧 README 的
  「527 / 548 passed」是基线 `56dc809`（QA 套件合入前）的数字，**已过期作废**。

## 6. 构建与定向验证（子任务 1 在 HEAD `a502bad` 实跑；子任务 7 在 `d482681` 复核关键命令，见 [docs/progress.md](docs/progress.md) 第 1.11 节）

子任务 1 只改 README；起跑前 `git status --short` 为空。环境：Linux x86_64
（kernel 6.14.0-37-generic），rustc/cargo 1.100.1，28 逻辑 CPU；`[profile.dev]`/
`[profile.test]` 为 `opt-level = 2`（保留 debug-assertions 与 overflow-checks，
`793d292` 引入），release 为 cargo 默认。下列计数为子任务 1 实测；代码与子任务 7
HEAD 逐字节一致（`git diff a502bad HEAD -- src/ tests/ spec/ Cargo.toml` 为空）。

### 6.1 构建与静态检查

```sh
cargo build                                    # exit 0，0 告警
cargo build --release                          # exit 0，target/release/geekdb 1,934,928 字节
cargo check --all-targets                      # exit 0，19 条告警（全部在 tests/v1_storage_acceptance.rs
                                               #   与 tests/v1_recovery.rs：dead-code/unused 类；src/ 0 告警）
cargo check --all-targets --features failpoints  # exit 0，15 条告警（同两个文件）
grep -rn 'todo!\|unimplemented!\|TODO\|FIXME' src/   # 0 命中（exit 1）
```

旧 README 的「check 0 告警」已过期：QA 套件合入后上述两个测试文件带有
dead-code 告警（未压 lint、未改断言）。

### 6.2 v1 目标（本轮逐条实跑）

```sh
# 组件层（默认 / 带 --features failpoints）
cargo test --test v1_pager                     # exit 0，8 passed
cargo test --test v1_buffer_pool               # exit 0，9 passed（v1_buffer 同一套用例，勿重复计数）
cargo test --test v1_keycode                   # exit 0，9 passed
cargo test --test v1_btree                     # exit 0，13 passed
cargo test --test v1_wal                       # exit 0，69 passed；failpoints → 72
cargo test --test v1_checkpoint                # exit 0，9 passed；failpoints → 14
cargo test --test v1_storage_core              # exit 0，20 passed；failpoints → 22
cargo test --test v1_recovery --features failpoints  # exit 0，3 passed（40.17 s；不带 feature → 2 passed）

# SQL / 事务 / 门面层
cargo test --test v1_parser                    # exit 0，55 passed
cargo test --test v1_binder                    # exit 0，46 passed
cargo test --test v1_catalog                   # exit 0，17 passed
cargo test --test v1_constraints               # exit 0，10 passed
cargo test --test v1_transactions              # exit 0，10 passed
cargo test --test v1_executor                  # exit 0，10 passed
cargo test --test v1_grouping                  # exit 0，8 passed
cargo test --test v1_subquery                  # exit 0，9 passed
cargo test --test v1_planner                   # exit 0，3 passed
cargo test --test v1_public_api                # exit 0，33 passed（开发侧公开 API 契约套件，非冻结验收入口）

# 独立 QA 套件（预期从冻结规格推导；文件头声明了与冻结入口的命名偏差）
cargo test --test v1_concurrency_acceptance    # exit 0，16 passed（87.86 s；R05/R06/R14）
cargo test --test v1_sql_acceptance            # exit 0，7 passed（R07–R13，含 ≥1000 种子 sqlite 差分；需 python3）
cargo test --test v1_application               # exit 0，13 passed（R12 应用级，只走公开 API）

# release 冻结命令（本轮实跑）
cargo test --release --test v1_storage_acceptance          # exit 0，10 passed / 0 ignored（344.39 s）
cargo test --release --test v1_perf -- --ignored --nocapture  # exit 0，4 passed / 0 ignored（152.99 s）
cargo run --example orders_inventory                       # exit 0

# 资源验收（子任务 6 在 HEAD 9b383a7 按冻结字面命令重跑；代码与 cbde6d8 一致）
cargo test --release --test v1_resource_acceptance -- --test-threads=1 --nocapture
#   → 6 passed / exit 0（151.14 s，docs/v1/perf-baseline.md 第 2/4.2 节；历史 cbde6d8 值见第 7 节）
```

### 6.3 v0.1 历史回归（本轮实跑，无退化）

lib 单测 16（failpoints 22）、`skeleton` 10、`sql_parser` 72、`storage` 11、
`wal` 22、`public_api` 11、`acceptance_sql` 11、`acceptance_recovery` 6
（failpoints 11）、`cli` 21 —— 全部 exit 0，合计 **180 / 191**，与
[docs/final-validation.md](docs/final-validation.md) 第 2.1 节一致。

### 6.4 冻结字面入口缺口（本轮逐条实跑失败，不是跳过）

```sh
for t in v1_isolation v1_concurrency v1_session v1_join v1_aggregate v1_explain v1_query \
         v1_api v1_cli v1_release v1_diff_sql v1_state_machine v1_isolation_history; do
  cargo test --test "$t"        # 每一条均 exit 101：no test target named …
done
cargo test --test v1_release --test v1_cli   # R16 字面命令，exit 101
```

`src/bin/`（含冻结名单要求的 `v1_load.rs`）不存在。CLI/迁移/样例冒烟见第 1 节
（各条 exit 0；跨版本缺陷复测见第 4.4 节）。

### 6.5 R17 交互式 shell（本任务于 HEAD `10f4ff9` 实跑，2026-12-04）

环境：Linux x86_64（内核 `6.14.0-37-generic`）、rustc / cargo 1.100.1、28 逻辑 CPU；
`cargo build --release` → exit 0，`target/release/geekdb` 1,986,048 字节。
下列命令均在仓库外临时目录执行（逐字转写 `/tmp/opencode/r17-docs-8d0bae643977/verify.log`，
不进 Git），`BIN=./target/release/geekdb`：

```sh
# 回归入口（均为实现岗自测，**不是**独立 QA）
cargo test --test v1_shell      # exit 0，15 passed / 0 failed（0.08 s）
cargo test --bin geekdb         # exit 0，8 passed（src/cli/shell.rs 5 + src/cli/v1.rs 3 词法单测）
cargo test --test cli           # exit 0，21 passed（v0.1 历史回归无退化）
cargo test --test v1_public_api # exit 0，35 passed（含 2 例 table_names；第 6.2 节的 33 是历史基线）

# 行为实测（每行标注对应 docs/v1/quickstart.md 第 15.7 节的 step 编号；
# 命令形态取自本轮真实调用，省略号“…”处是省掉的 SQL/点命令，完整行见
# verify.log 与 15.4 / 15.7）
printf '.quit\n' | $BIN shell $D/a/nested/db       # step 1 exit 0：不存在的多级目录直建（data.gdb 12,288 B / wal-000001.log 16,480 B / geekdb.lock 0 B）
printf '.quit\n' | $BIN v1 $D/v1auto -i            # step 2 exit 0：同上，且管道模式仍打印 geekdb> 提示符
printf '.quit\n' | $BIN shell $D/afile             # step 3 exit 1：普通文件拒开、拒覆盖（md5 前后一致）；同输入 $BIN v1 $D/afile -i 也 exit 1，但文案是 I/O error: File exists
printf '.quit\n' | $BIN shell $D/legacy            # step 4 exit 1：legacy v0.1 format（geekdb.wal 字节不变，目录多出 0 字节 geekdb.lock）
printf '.quit\n' | $BIN shell $D/busydb            # step 5 exit 1：第二进程持锁 → database busy（$BIN v1 … -i 同样 exit 1）
printf '.help\n.read %s/load.sql\n.tables\n' "$D" | $BIN shell $D/dotdb   # step 6 exit 0：仅此入口支持 .read
printf '.stats\n.checkpoint\n.read %s/load.sql\n.quit\n' "$D" | $BIN shell $D/dotcross  # step 8 exit 1：此入口不认 .stats / .checkpoint
printf '.read %s/load.sql\n.quit\n' "$D" | $BIN v1 $D/v1cross -i          # step 8 exit 0：此入口不认 .read，但报错不改变终态
printf "INSERT INTO notes VALUES (1, 'line one;\nline two');\n…\n" | $BIN shell $D/semi   # step 9 exit 0：值内 ; 与 -- 注释内 ; 不结束条目
printf 'SELECT 1; SELECT 2;\n.quit\n' | $BIN shell $D/multi   # step 10 exit 1：一行多语句逐条执行（2 条错误）
printf 'SELECT 1; SELECT 2;\n.quit\n' | $BIN v1 $D/multi2 -i  # step 10 exit 0：整行作一条提交（1 条错误）
printf 'CREATE TABLE keep (…);\nSELECT * FROM nope;\nINSERT INTO keep VALUES (1);\n.quit\n' | $BIN shell $D/err   # step 12 exit 1：报错后会话继续（INSERT 仍生效）
printf 'CREATE TABLE keep2 (…);\nSELECT * FROM nope;\n.quit\n' | $BIN v1 $D/err2 -i  # step 12 exit 0：同样报错，但该入口不置 1
printf 'BEGIN;\nINSERT INTO keep VALUES (99);\n' | $BIN shell $D/err    # step 13 exit 0：EOF 回滚未提交事务（重开 COUNT(id) 仍是已提交的 1 行）
printf 'BEGIN;\nINSERT INTO k VALUES (5);\n' | $BIN v1 $D/vv -i         # exit 0：同口径（重开 SELECT COUNT(id) FROM k = 0，本轮复验）
$BIN shell                                            # step 15 exit 2：缺 <data_dir>
$BIN v1                                               # step 15 exit 2：缺目录
printf '.quit\n' | $BIN v1 $D/exp --explain "SELECT 1" -i   # step 15 exit 2：--explain 与 -i 冲突
printf '.quit\n' | $BIN shell $D/cfgk --config bogus=1       # step 15 exit 2：未知 --config 键
printf '.quit\n' | $BIN shell $D/cfgv --config buffer_pool_bytes=1024  # step 15 exit 1：取值非法，且 ls -d $D/cfg* | wc -l = 0（不建目录）
printf 'SELECT\x1b[C 1;\n.quit\n' | $BIN shell $D/esc       # step 17 exit 1：无行编辑（转义字节按非法字符）
printf 'SELECT id FROM q WHERE id = ?;\n.quit\n' | $BIN shell $D/quote  # step 18 exit 1：无交互参数绑定
printf 'CREATE TABLE tty1 (id BIGINT PRIMARY KEY);\n…\n.quit\n' | script -qec "$BIN shell $D/tty1" /dev/null   # step 19 exit 0：伪终端有横幅 + geekdb> + `   ...> `
printf 'CREATE TABLE tty2 (id BIGINT PRIMARY KEY);\n…\n.quit\n' | script -qec "$BIN v1 $D/tty2" /dev/null      # step 20 exit 0：TTY 无输入源自动进入 shell（仅提示符、无横幅）
```

结论：第 1.2 节表格与限制清单的每条行为都是本轮实跑所得，无推断项。
仍存的两项已知现状（本轮不改代码）：真机终端（各 TERM / resize / Ctrl-C）
**未验证**；`geekdb v1 <普通文件> -i` 的报错文本不够精确（只报
`I/O error: File exists (os error 17)`，`geekdb shell` 则明确拒覆盖）。
R17 无独立 QA 入口 → 状态仍为未验证，第 6.4 节的冻结入口缺口不因此改变。
库侧 `Database::table_names()` 与 `.tables` 的事务内可见性探针见
[docs/v1/api-examples.md](docs/v1/api-examples.md) 第 15 节。

## 7. 文档索引（按时效标注）

| 文件 | 内容 | 时效 |
|---|---|---|
| [DEVELOPMENT_PLAN.md](DEVELOPMENT_PLAN.md) | v1 轮任务分解、岗位、定向验证、交付规则 | 现行 |
| [spec/PRODUCT_REQUIREMENTS_V1.md](spec/PRODUCT_REQUIREMENTS_V1.md) | R01–R16 产品要求（冻结，不可删改降级） | 现行 |
| [spec/v1/](spec/v1/) | 冻结架构契约 + [acceptance-map.md](spec/v1/acceptance-map.md)（状态列全「未验证」）+ [independent-acceptance.md](spec/v1/independent-acceptance.md) | 现行（冻结） |
| [docs/v1/perf-baseline.md](docs/v1/perf-baseline.md) | R15 release 实测记录（机器/SHA/p50/p95/吞吐/RSS/字节）+ R01/R02/R03 硬门槛 | 测量记录（子任务 6 本轮 `9b383a7`，第 1–6 节；历史 `cbde6d8`/`f295040`/`1dc529f` 第 7 节），非验收标记 |
| [docs/final-validation.md](docs/final-validation.md) | v0.1 最终规定验证（第 1–9 节）+ v1 存储/恢复冻结命令多轮重跑（第 10–13 节） | 逐节标注基线 |
| [docs/progress.md](docs/progress.md) | v1 轮进度与逐条实测（第一部分）+ v0.1 历史（第二部分） | **混合时效**：第一部分头部基线 `56dc809` 是历史记录；第 1.7 节（R01 入口偏差）、**第 1.11 节（子任务 7 最终文档验收与命令复现）**、**第 1.15 节（R17 shell 文档与复跑）** 为后补。当前状态以本 README 与第 1.15 节为准 |
| [docs/v1-storage.md](docs/v1-storage.md) | v1 存储层导读（M1 基线 `53760ed` 历史）+ 第 11 节 R01 入口偏差登记（`1e6c58f`） | 历史 + 偏差登记 |
| [docs/v1-storage-core-qa.md](docs/v1-storage-core-qa.md) | M1 组件组合独立 QA（含 F-1 缺陷证据，修复 `123fb06`） | 历史 |
| [docs/v1/spec-matrix.md](docs/v1/spec-matrix.md) | R01–R16 真实入口/证据/缺口/状态矩阵 + §18 入口偏差登记 + **§20 R17（轮内新增需求，不在冻结名单）** | 子任务 2 补建（`1ca9d14`），子任务 7 统一口径；R01–R16 状态全「未验证」，R17 见 §20 |
| [docs/v1/quickstart.md](docs/v1/quickstart.md) | v1 CLI 快速上手（构建/目录/事务/索引/检查点/迁移/备份/配置）；第 12–13 节两个 R17 shell 入口逐字转录、第 14 节差异实测（待裁决）、**第 15 节 R17 shell 参考（入口/点命令/分号规则/退出码/目录语义/限制清单/验证记录）** | 子任务 3 修订（`1340fa4`），命令本轮可复现；shell 章节 2026-12-04 复跑（HEAD `10f4ff9`） |
| [docs/v1/api-examples.md](docs/v1/api-examples.md) | v1 公开 API 可编译示例与错误分类；**第 15 节 `Database::table_names()`（R17）** | 子任务 3 修订（`1340fa4`）；失效的 alias_relations/sql_cli_demo 引用已删除；第 15 节 2026-12-04 探针实测 |
| [docs/v1/format-and-migration.md](docs/v1/format-and-migration.md) | 格式版本 ↔ 实现 ↔ 实测字节对照、迁移政策 | 子任务 4 修订（`761c31a`），字节/迁移本轮可复现 |
| [docs/v1/isolation-and-limits.md](docs/v1/isolation-and-limits.md) | 隔离声明、会话模型、单进程独占、配置与 SQL 边界 | 子任务 5 修订（`9b383a7`），探针/CLI 本轮可复现；§8 补 R17 shell 会话边界（2026-12-04） |
| [docs/v1/backup-recovery.md](docs/v1/backup-recovery.md) | 备份恢复流程、完整性边界（只拷 data.gdb 丢提交警告）、崩溃边界 | 子任务 5 补建并实测（`9b383a7`），本轮可复现 |
| [docs/quickstart.md](docs/quickstart.md) | v0.1 legacy CLI 快速上手 | v0.1 历史 |
| [docs/release-v0.1.md](docs/release-v0.1.md) | v0.1 版本说明与限制实测（内存/日志增长/提交结果未知） | v0.1 历史 |
| [docs/acceptance.md](docs/acceptance.md) / [docs/recovery-acceptance.md](docs/recovery-acceptance.md) | v0.1 QA-SQL / QA-RECOVERY 验收记录 | v0.1 历史 |
| [docs/history/v0.1-plan.md](docs/history/v0.1-plan.md) | 已归档的 v0.1 计划 | 历史 |

## 8. 剩余验收与待控制器裁决项（开发 Agent 不操作 main、不推送）

1. **入口偏差裁决**：R05/R06/R14（`v1_concurrency_acceptance`）、R07–R13
   （`v1_sql_acceptance`）、R12（`v1_application` + 样例）的实际 QA 文件与冻结
   目标名不一致；R01 负载子进程载体为测试二进制自重执行而非 `src/bin/v1_load.rs`。
   是否认可等价入口或要求补交冻结名文件，由集成控制器/编排器决定；本文与
   `spec/v1/acceptance-map.md` 均不自行改状态。
2. **R16 闭环**：补 `v1_cli`/`v1_release`（或控制器认可的等价入口）与 v1
   子命令/migrate 的自动化用例；修复第 4.4 节 legacy 反向不拒绝缺陷。
   文档侧断链已闭合（spec-matrix.md、backup-recovery.md 已补建，alias_relations/
   sql_cli_demo 失效引用已删除），备份恢复实测记录已入库（backup-recovery.md，
   子任务 7 复核可复现）；**剩余的是冻结 QA 入口与跨版本缺陷，不是文档断链**。
3. **M4 产品验收**：完整矩阵 + release 构建 + 名单/退出码/SHA 核对，由控制器
   执行、编排器标记。R01–R16 一条未删、未改号、未标记不适用、未降阈值。
4. **本轮交付边界（恢复子任务 7）**：最终文档验收——统一 README 与 `docs/v1/`
   各文档的链接/命令/证据/状态口径，逐条复现关键命令并把真实退出码写入
   [docs/progress.md](docs/progress.md) 第 1.11 节；`spec/`、`tests/`、`src/`、
   `Cargo.toml` 未改动（与 `a502bad` 逐字节一致）。子任务 1–6 已依次修订
   README/spec-matrix/quickstart/api-examples/format-and-migration/
   isolation-and-limits/backup-recovery/perf-baseline。**R01–R16 未验收**。
5. **R17（轮内新增）待裁决项**：（a）`spec/v1/api.md` §1/§3 的 shell 与
   `Database::table_names()` 附录**未落稿**——派单口径是「仅按协调者已确认结果落文字」，
   而核对结果是**没有任何批准记录**（草案仍在
   [docs/progress.md](docs/progress.md) 第 1.12.1 / 1.14.3），故 `spec/` 一字未改；
   是否批准附录、或派实现任务去重 `src/cli/v1.rs::interactive` 与
   `src/cli/shell.rs::read_eval_loop`，由协调者决定；（b）R17 本身是否入册
   `spec/PRODUCT_REQUIREMENTS_V1.md` / `spec/v1/acceptance-map.md`，以及独立 QA
   入口（现只有实现岗自测 `tests/v1_shell.rs`）由协调者/控制器安排；（c）本任务
   未改 `src/`、`tests/`、R01–R16 与冻结验收名单，也不得由本任务标记验收。

采用 MIT 许可证（见 `LICENSE`）。团队监控控制台由独立私有仓库管理。