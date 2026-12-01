# GeekDB v0.1 进度记录

- 文档基线：任务分支 `task/2722decaacf2`，起点提交 `fe1d40f`（等同当前 main，含 ARCH / SQL / STORE / WAL / ENGINE×2 / CLI×2 合入）。
- 本次更新由 DOC 任务编写，**只修改 `README.md`、`docs/quickstart.md` 与本文件**；`src/`、`tests/`、`spec/` 未改动，未合并、未推送。
- 与上一版（基线 `b20e490`）的区别：ENGINE 与 CLI 已合入，因此本文口径改为“功能面已可用、验收进行中”。本轮**复跑了既有验证命令**并逐条重新执行了 quickstart 的示例（结果见第 4 节）。
- 结论口径：GeekDB 已可从 CLI 建表、增删改查、显式事务/自动提交、重启恢复已提交状态；**独立验收尚未完成**——QA-SQL 与 QA-RECOVERY 的验收套件未交付，**故障验收（进程中断、截尾续写、日志损坏、故障态拒绝写入）仍进行中**，REVIEW / RELEASE 未开始。

## 1. 计划任务状态

| 编号 | 交付 | 状态 | 提交 / 证据 |
|---|---|---|---|
| ARCH | 语义契约、公共类型、模块骨架 | 已合入 | `0164828` + 返修 `cb3dfdd`（恢复判定顺序、脚本解析语义、故障回滚） |
| SQL | tokenizer、parser、脚本解析 | 已合入 | `ea83b99` + 返修 `8aa8288`（评审后新增 11 例回归） |
| STORE | Catalog / 内存表 / 约束检查 | 已合入 | `3d0ff64` |
| WAL | 帧编码、追加同步、恢复 | 已合入，**已被 engine 调用** | `10630ca`；`ece73b0` 追加 `failpoints` 模块（feature 门控） |
| ENGINE | 表达式求值、语句执行、事务与提交、恢复接线、故障态 | 已合入 | `dd93b44`（表达式 + 内存变更）、`ece73b0`（事务/恢复/WAL failpoint）；用例在 `src/engine.rs` 的 `#[cfg(test)] mod engine_sql / engine_txn` |
| CLI | 参数、SQL 输入、结果输出 | 已合入 | `7817c12` + 返修 `0adfc4a`（测试隔离到系统 temp，补仓库清洁断言） |
| QA-SQL | 独立 SQL 与事务验收 | **待交付** | `tests/acceptance_sql.rs`、`tests/transactions.rs` 不存在 |
| QA-RECOVERY | 重启/截断/校验失败/中断点验收 | **待交付（故障验收进行中）** | `tests/acceptance_recovery.rs`、`tests/recovery.rs` 不存在；现有覆盖见第 3 节 |
| REVIEW | 核心实现审查与修复 | 部分完成 | SQL（`8aa8288`）、CLI（`0adfc4a`）各一轮返修已合入；ENGINE / WAL 核心整体评审依赖两项 QA，待开始 |
| DOC | 用户手册、可执行例子、限制、验收记录 | 进行中（本任务） | 本文件 + `README.md` + `docs/quickstart.md` |
| RELEASE | 最终规定验证、版本说明 | 待开始 | 依赖全部任务合入 |

## 2. 模块入口

| 模块 | 文件 | 公开入口 | 状态 |
|---|---|---|---|
| value | `src/value.rs` | `DataType`、`Value`、`Value::{is_null, data_type}` | 已实现 |
| catalog | `src/catalog.rs` | `Row`、`Column`、`Schema::{column_index, pk_index}`、`Table`、`Catalog::{new, get, get_mut}` | 已实现 |
| ast | `src/ast.rs` | `ColumnDef`、`Projection`、`Assignment`、`Statement`、`Expr`、`BinaryOp`、`UnaryOp` | 已实现 |
| error | `src/error.rs` | `DbError`（15 变体）、`Result`、`Display`、`std::error::Error`、`From<io::Error>` | 已实现 |
| parser | `src/parser.rs` | `Token`、`tokenize`、`parse`、`parse_script` | 已实现 |
| storage | `src/storage.rs` | `schema_from_defs`、`Schema::validate`、`Table::{new, validate_row, insert, update_row, delete_rows, find_by_pk}`、`Catalog::create_table` | 已实现 |
| wal | `src/wal.rs` | 常量 `WAL_VERSION/FRAME_MAGIC/FRAME_HEADER_LEN/FRAME_CHECKSUM_LEN/MIN_FRAME_LEN`、`Wal::{open, append_commit, path}`、`CommitSnapshot`、`RecoveryOutcome`、`encode_frame`、`frame_checksum`、`encode_payload`、`decode_payload`、`recover`；`pub(crate) mod failpoints`（`is_active`、`crash`，`failpoints` feature 才编译） | 已实现并被 engine 调用 |
| engine | `src/engine.rs` | `ResultKind`、`QueryResult::{empty, select}`、`Engine::{open, execute, in_transaction, is_faulted, begin, commit, rollback, execute_mutation, persist}`、`apply_mutation`、`select`、`eval`、`is_true` | 已实现（`unimplemented!()` 占位已全部移除，`src/` 中已无该宏） |
| facade | `src/lib.rs` | `Database::{open, execute, execute_script, in_transaction, is_faulted}` + 各模块 re-export | 已接线，运行时可用 |
| cli | `src/main.rs` | `main`、`USAGE`；选项 `--data-dir` / `--execute` / `--file` / `-h` 与 `--help`（支持 `--flag=VALUE`），默认数据目录 `./geekdb-data`，日志 `<data-dir>/geekdb.wal` | 已实现 |

调用关系保持不变（`spec/interfaces.md` 第 1 节）：`CLI → Database → parser + Engine → storage / wal`；
parser 不依赖 storage/wal/engine，storage 不依赖 parser/wal/engine，wal 只依赖 catalog/value/error。

## 3. 测试与用例清单

用例数为对 `tests/*.rs` 与 `src/engine.rs` 中 `#[test]` 的静态计数；“本轮结果”列是 DOC 任务在
基线 `fe1d40f` 上的**实际执行结果**（见第 4.2 节）。

| 测试目标 | 用例数 | 覆盖要点 | 定向命令 |
|---|---|---|---|
| `tests/skeleton.rs` | 10 | 公共类型辅助、schema 查找、`QueryResult` 形状、`is_true`、`CommitSnapshot` JSON 往返、CRC-32 标准向量、帧原语、AST 构造、错误 `Display` | `cargo test --test skeleton` |
| `tests/sql_parser.rs` | 72 | 词法（大小写、`<>`/`!=`、`''` 转义、行注释、`i64` 边界、非法字符、未闭合字符串）、五种 DDL/DML + 事务控制、标识符小写化、保留字拒绝、表达式优先级与括号、元数检查、`parse` 单语句、`parse_script` 批式 all-or-nothing | `cargo test --test sql_parser` |
| `tests/storage.rs` | 11 | `schema_from_defs` 推导 nullable、`Schema::validate`、`validate_row`、主键 NULL、`insert`/`find_by_pk`、失败插入无副作用、`update_row` 排除自身、失败更新保数据、`delete_rows` 顺序、越界/重复下标、`create_table` 重名 | `cargo test --test storage` |
| `tests/wal.rs` | 22 | 快照编解码往返、`BTreeMap` 顺序确定性、帧字节布局、`Wal::open`/`path`、`append_commit` 帧序列、干净恢复、缺文件/空文件、尾帧截断后续写再恢复、<22 与 [22,26) 尾部、`frame_len` 损坏不得判为截断、校验和/magic/version/txn 不一致、非严格递增、中间帧损坏、payload JSON 损坏 | `cargo test --test wal` |
| `tests/cli.rs` | 21 | 新进程启动 `target/debug/geekdb`：`--help` 退出 0、三种输入源与 `--flag=VALUE`、多来源按序执行、跨进程持久化、未提交事务不恢复、`ROLLBACK`、输出格式（列名/NULL/TRUE-FALSE/affected/行数）、SQL 错误、脚本首错即停与语法错误整份拒绝、I/O 错误、损坏 WAL 打开失败、默认目录创建与复用、用法错误退出码 2。用例在系统 temp 的一次性目录里运行，结束后断言仓库无 `geekdb-data/` 与 `*.wal` | `cargo test --test cli` |
| lib 单元测试 `engine::engine_sql` | 10 | 比较的类型/NULL/顺序规则、三值真值表全覆盖、列绑定与 `IS [NOT] NULL`、CREATE/INSERT 的 schema 顺序与约束、SELECT 投影/重复列/只保留 TRUE、UPDATE 计数与行序保持、DELETE 顺序、多行更新主键冲突原子性、0 行仍校验列名、未知列与非变更语句拒绝 | `cargo test --lib` |
| lib 单元测试 `engine::engine_txn`（默认） | 6 | BEGIN/COMMIT/ROLLBACK 与读己之写、事务内语句错误只回滚该语句且事务保持活动、事务控制错误不改状态、自动提交语句失败原子性、COMMIT 落盘且恢复应用已提交状态、脚本批式解析与首错即停 | `cargo test --lib` |
| lib 单元测试 `engine::engine_txn`（failpoints） | +6 | 4 个中断点驱动 + 2 个子进程辅助：写帧中途崩溃（截尾、保留上一次提交）、`sync` 后应用前崩溃（事务被恢复）、响应前崩溃（事务被恢复）、`sync` 注入 I/O 错误进入故障态（`DatabaseFaulted` 拒绝写入、SELECT 只见已提交状态） | `cargo test --features failpoints --lib` |

合计：默认 `cargo test` 152 例；`cargo test --features failpoints` 158 例。

缺口（如实记录）：`tests/engine.rs`、`tests/transactions.rs`、`tests/recovery.rs`、
`tests/acceptance_sql.rs`、`tests/acceptance_recovery.rs` **均不存在**。
`spec/interfaces.md` 第 8 节列的 ENGINE / QA 字面命令现在无法执行：

```sh
$ cargo test --test engine
error: no test target named `engine` in default-run packages
```

影响：中断点与故障态目前只在 `--features failpoints` 门控的 lib 单元测试中覆盖，
不属于 QA-RECOVERY 的独立验收证据；默认 `cargo test`（不带 feature）不会执行这些用例。
处置建议（不在 DOC 权限内）：由 QA 按 `spec/interfaces.md` 第 8 节补独立验收套件，或由协调者
按第 9 节接口变更流程修订入口口径。

## 4. 验证证据

### 4.1 交付提交中的记录

| 提交 | 记录的结果 |
|---|---|
| `0164828` / `cb3dfdd`（ARCH） | `cargo check --all-targets`（clean）；`cargo test --test skeleton`（10 passed） |
| `ea83b99`（SQL） | `cargo test --test sql_parser` → 61 passed；另 40 万例畸形输入 fuzz（无 panic） |
| `8aa8288`（SQL 返修） | `cargo test --test sql_parser` → 72 passed |
| `3d0ff64`（STORE） | 提交信息**未记录**命令与结果 |
| `10630ca`（WAL） | 提交信息**未记录**命令与结果 |
| `dd93b44` / `ece73b0`（ENGINE） | 提交信息**未记录**命令与结果（仅有标题） |
| `7817c12`（CLI） | `cargo test --test cli` → 21 passed；`cargo check --all-targets` clean；`cargo test` → 16 lib + 21 cli + 10 skeleton + 72 sql_parser + 11 storage + 22 wal 全通过；quickstart 建表/事务示例（当时编号 §3–§4）在新 temp 目录执行 |
| `0adfc4a`（CLI 返修） | `cargo test --test cli` → 21 passed；单用例隔离运行且仓库无残留；`cargo check --all-targets`、`cargo test` 全量通过；quickstart 建表/事务示例复执行输出一致 |

### 4.2 本轮 DOC 复跑（基线 `fe1d40f`，rustc / cargo 1.100.1，Linux x86_64）

```sh
cargo build                                  # Finished，无告警
cargo check --all-targets                    # Finished，clean
cargo test                                   # 152 passed / 0 failed
                                             #   lib 16, cli 21, skeleton 10,
                                             #   sql_parser 72, storage 11, wal 22
cargo test --features failpoints             # 158 passed / 0 failed（lib 22）
cargo test --test cli                        # 21 passed
cargo test --test engine                     # 失败：no test target named `engine`（见第 3 节缺口）
```

`docs/quickstart.md` 中每一段命令与输出（含 `--help` 原文、建表/插入/更新/删除/查询表格、
`--file` 与 stdin 脚本、显式事务 COMMIT/ROLLBACK/读己之写/事务内语句错误、新进程重启恢复、
未提交事务不恢复、WAL 文件 5581 字节、各条错误消息与退出码 0/1/2、损坏 WAL 打开失败且不改动文件）
都在本轮重新执行并逐条比对一致；不支持的语法（聚合、`GROUP BY`、表别名/`.`、多行 `INSERT`、`AS`）
的报错文本也已实测。

DOC 任务只**复跑**了既有测试（包括 `--features failpoints` 下的 `src/engine.rs` 单元测试），
没有新增或执行 QA-RECOVERY 级别的 CLI 端到端中断验收；因此本文不含故障验收结论，
该结论仍归 QA-RECOVERY。

## 5. 已知限制

- **故障验收进行中**：进程中断三关键点、截尾续写、完整帧与中间帧损坏、故障态拒绝写入
  只有 `tests/wal.rs`（22 例）与 `--features failpoints` 门控的 `src/engine.rs` 单元测试；
  QA-RECOVERY 独立套件未交付。进程中断验证不等同于真实断电验证（断电不在 v0.1 范围）。
- QA-SQL 独立验收未交付；`tests/acceptance_sql.rs` 不存在。
- 单进程单会话：对一个数据目录同时只跑一个 `geekdb`，v0.1 无跨进程加锁协议。
- 无交互式 REPL：终端下既无 `--execute` 也无 `--file`、且 stdin 是终端时报用法错误（退出码 2）。
- WAL 每次提交写全量 Catalog 快照，无 checkpoint / 压缩，日志随提交单调增长。
- SQL 层限制（v0.1 设计内）：无 JOIN、聚合、子查询、`ORDER BY`、`LIMIT`、算术运算、
  多行 `INSERT`、块注释、引号标识符、反斜杠转义、隐式类型转换；`UPDATE`/`INSERT` 右值只允许字面量。
- `TEXT` 值原样打印：含换行的文本会跨行显示、破坏表格边框对齐。
- ENGINE 验收入口与 `spec/interfaces.md` 第 8 节字面命令不一致（第 3 节缺口条目）。

## 6. 下一步（依赖顺序 ARCH → SQL ∥ STORE → WAL → ENGINE → CLI → QA → REVIEW → DOC → RELEASE）

1. QA-SQL：新增 `tests/acceptance_sql.rs`（建表/增删改查、NULL、主键、类型、语句原子性、
   回滚/提交/自动提交/读己之写），预期一律取自 `spec/semantics.md`。
2. QA-RECOVERY：新增 `tests/acceptance_recovery.rs`、`tests/recovery.rs`，覆盖 CLI 级重启恢复、
   `wal_mid_write` / `after_wal_sync` / `before_commit_response` / `wal_sync_error` 四个故障注入点、
   截尾续写后再恢复、完整帧与中间帧损坏报错。
3. REVIEW：对 `dd93b44`、`ece73b0`、`10630ca` 绑定提交做核心实现审查与修复。
4. DOC 收尾：验收通过后把 QA 命令与结果补录进第 4 节，并把 `docs/quickstart.md` 第 6 节
   “故障验收进行中”的说明改为已验收结论。
5. RELEASE：在最新 main 上执行规定验证命令并出版本说明。
