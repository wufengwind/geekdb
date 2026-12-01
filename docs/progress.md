# GeekDB v0.1 进度记录

- 文档基线：任务分支 `task/44a3175a553a`，起点提交 `b20e490`（等同当前 main，含 ARCH / STORE / SQL / WAL 四次合并）。
- 本次更新由 DOC 任务编写，**只修改 `README.md` 与 `docs/progress.md`，未运行任何 `cargo` 构建或测试命令**。
- 结论口径：**GeekDB 目前不是可用的数据库**。解析层与两个底层模块（storage、wal）已实现并带模块级用例；执行引擎、事务、CLI 与全部端到端验收尚待开发。

## 1. 计划任务状态

| 编号 | 交付 | 状态 | 提交 / 证据 |
|---|---|---|---|
| ARCH | 语义契约、公共类型、模块骨架 | 已合入 | `0164828` + 返修 `cb3dfdd`（恢复判定顺序、脚本解析语义、故障回滚） |
| SQL | tokenizer、parser、脚本解析 | 已合入 | `ea83b99` + 返修 `8aa8288` |
| STORE | Catalog / 内存表 / 约束检查 | 已合入 | `3d0ff64` |
| WAL | 帧编码、追加同步、恢复 | 模块级已合入，**未接线使用** | `10630ca` |
| ENGINE | 表达式求值、语句执行、事务与提交 | **待开发** | `src/engine.rs` 10 处 `unimplemented!()` |
| CLI | 参数、SQL 输入、结果输出 | **待开发** | `src/main.rs` 仅打印占位信息 |
| QA-SQL | 独立 SQL 与事务验收 | 待开发 | `tests/acceptance_sql.rs`、`tests/transactions.rs` 不存在 |
| QA-RECOVERY | 重启/截断/校验失败/中断点验收 | 待开发 | `tests/acceptance_recovery.rs`、`tests/recovery.rs` 不存在 |
| REVIEW | 核心实现审查与修复 | 待开始 | 依赖两项 QA |
| DOC | 用户手册、可执行例子、限制、验收记录 | 进行中（本文件 + README 状态更新） | 本任务 |
| RELEASE | 最终规定验证、版本说明 | 待开始 | 依赖全部任务合入 |

WAL 说明：帧格式、`append_commit`（write_all → flush → sync_all）与 `recover`（头部一致性校验先于截尾判定、截断后回落到最后一完整帧边界）已按 `spec/interfaces.md` 第 5 节、`spec/semantics.md` 第 9 节实现，并配有 `tests/wal.rs` 的模块级用例。但调用方 `Engine::persist` / `Engine::open` 仍是占位实现，因此：

- 提交后落盘的时序（日志先行→可见内存状态→返回成功）只在单元层验证，未在真实执行路径上验证；
- “写帧中途崩溃 / 同步后应用前崩溃 / 响应前崩溃”三个中断点、以及 `Database::open` 重启恢复，均未实现、未验证；
- 故障态（`semantics.md` 第 10 节）依赖 engine 置位 `faulted`，尚未存在。

## 2. 模块入口

| 模块 | 文件 | 公开入口 | 状态 |
|---|---|---|---|
| value | `src/value.rs` | `DataType`（含 `DataType::name`）、`Value`、`Value::is_null`、`Value::data_type` | 已实现 |
| catalog | `src/catalog.rs` | `Row`、`Column`、`Schema::{column_index, pk_index}`、`Table`、`Catalog::{new, get, get_mut}` | 已实现 |
| ast | `src/ast.rs` | `ColumnDef`、`Projection`、`Assignment`、`Statement`、`Expr`、`BinaryOp`、`UnaryOp` | 已实现 |
| error | `src/error.rs` | `DbError`（15 变体）、`Result`、`Display`、`std::error::Error`、`From<io::Error>` | 已实现 |
| parser | `src/parser.rs` | `Token`、`tokenize`、`parse`、`parse_script`（内部 `Parser`、`is_reserved`） | 已实现 |
| storage | `src/storage.rs` | `schema_from_defs`、`Schema::validate`、`Table::{new, validate_row, insert, update_row, delete_rows, find_by_pk}`、`Catalog::create_table` | 已实现 |
| wal | `src/wal.rs` | 常量 `WAL_VERSION/FRAME_MAGIC/FRAME_HEADER_LEN/FRAME_CHECKSUM_LEN/MIN_FRAME_LEN`、`Wal::{open, append_commit, path}`、`CommitSnapshot`、`RecoveryOutcome`、`encode_frame`、`frame_checksum`、`encode_payload`、`decode_payload`、`recover` | 已实现（无调用方） |
| engine | `src/engine.rs` | 已实现：`is_true`、`Engine::{in_transaction, is_faulted}`、`QueryResult::{empty, select}`；占位：`Engine::open`、`Engine::execute`、`begin`、`commit`、`rollback`、`execute_mutation`、`persist`、`apply_mutation`、`select`、`eval` | **待开发** |
| facade | `src/lib.rs` | `Database::{open, execute, execute_script, in_transaction, is_faulted}` + 各模块 re-export | 代码已接线，运行时依赖 engine 占位 → panic |
| cli | `src/main.rs` | `main` | **待开发** |

调用关系保持不变（`spec/interfaces.md` 第 1 节）：`CLI → Database → parser + Engine → storage / wal`；parser 不依赖 storage/wal/engine，storage 不依赖 parser/wal/engine，wal 只依赖 catalog/value/error。

## 3. 测试与用例清单

用例数为文档编写时对 `tests/*.rs` 中 `#[test]` 的静态计数，**非本次执行结果**。

| 测试文件 | 用例数 | 覆盖要点 | 定向命令 |
|---|---|---|---|
| `tests/skeleton.rs` | 10 | 公共类型辅助函数、schema 查找、`QueryResult` 形状、`is_true` 三值过滤、`CommitSnapshot` JSON 往返、CRC-32 标准向量 `0xCBF43926`、帧原语、AST 可构造、错误 `Display` 非空 | `cargo test --test skeleton` |
| `tests/sql_parser.rs` | 72 | 词法（大小写、`<>`/`!=`、字符串内连续两个单引号转义、行注释、`i64` 边界与溢出、非法字符、未闭合字符串）、五种 DDL/DML + 事务控制语句、标识符小写规范化、保留字拒绝、表达式优先级（OR<AND<NOT<比较/IS NULL）与括号、元数检查（INSERT 列值个数、重复列名/赋值）、`parse` 单语句约束、`parse_script` 全量解析与 all-or-nothing | `cargo test --test sql_parser` |
| `tests/storage.rs` | 11 | `schema_from_defs` 推导 `nullable`、`Schema::validate`（空表/重复列/多主键）、`validate_row`（长度/类型/NOT NULL）、主键为 NULL 的畸形 schema、`insert` 追加与 `find_by_pk`、失败插入不留副作用、`update_row` 原位替换且排除自身主键、失败更新保数据、`delete_rows` 保持相对顺序、越界/重复下标拒绝、`create_table` 重名与原子性 | `cargo test --test storage` |
| `tests/wal.rs` | 22 | 真实数据快照编解码往返（多表、NULL、BOOLEAN、Unicode）、`BTreeMap` 顺序确定性、帧字节布局、`Wal::open` 建文件与 `path`、`append_commit` 帧序列、干净恢复取最后一帧、文件缺失/空文件 → 空 Catalog、尾帧截断后可续写再恢复、<22 字节尾部、[22,26) 且头部一致的尾部、`frame_len` 损坏不得判为截断、`frame_len` 过小/与 `payload_len` 不一致、完整帧校验和翻转、magic、version、payload/header `txn_id` 不一致、`txn_id` 非严格递增、中间帧损坏（后续帧完整也报错）、payload JSON 损坏、单帧截断后得到空日志 | `cargo test --test wal` |

`tests/engine.rs`、`tests/transactions.rs`、`tests/cli.rs`、`tests/acceptance_sql.rs`、`tests/acceptance_recovery.rs`、`tests/recovery.rs` 尚未创建。

## 4. 已记录的验证证据（来源：交付提交信息）

| 提交 | 记录的结果 |
|---|---|
| `0164828`（ARCH）、`cb3dfdd`（ARCH 返修） | `cargo check --all-targets`（clean）；`cargo test --test skeleton`（10 passed） |
| `ea83b99`（SQL） | `cargo test --test sql_parser` → 61 passed；另对畸形输入做 40 万例 fuzz（无 panic） |
| `8aa8288`（SQL 返修，新增 11 例） | `cargo test --test sql_parser` → 72 passed |
| `3d0ff64`（STORE） | 提交信息**未记录**定向验证命令与结果（用例已交付，见上表） |
| `10630ca`（WAL） | 提交信息**未记录**定向验证命令与结果（用例已交付，见上表） |

缺口：STORE 与 WAL 两次交付缺少可回溯的验证记录。DOC 任务按派单要求不运行代码测试，因此未代为执行；建议由后续任务或集成控制器在最新 main 上执行并补录：

```sh
cargo check --all-targets
cargo test --test skeleton --test sql_parser --test storage --test wal
```

## 5. 已知限制

- 数据库不可从 CLI 或 API 使用：`Database::*` 会 panic（engine 占位），`cargo run` 仅输出提示信息；无数据目录参数、无标准输入 / SQL 文件执行、无结果表格输出。
- 无端到端持久化验证：`data_dir/geekdb.wal` 的写入路径、重启恢复、截断续写、损坏报错目前只在 `wal` 模块单元层覆盖。
- 事务语义未实现：BEGIN/COMMIT/ROLLBACK、读己之写、语句级原子性、故障态拒绝写入均依赖 ENGINE。
- SQL 层限制（v0.1 设计内）：无 JOIN、聚合、子查询、`ORDER BY`、`LIMIT`、算术运算、多行 `INSERT`、块注释、引号标识符、反斜杠转义、隐式类型转换；`UPDATE`/`INSERT` 右值只允许字面量。
- WAL 无 checkpoint / 压缩，日志随每次全量 Catalog 快照提交单调增长。
- 文档中的 SQL 示例尚未实际执行（ ENGINE/CLI 未合入）；真实断电验证不在 v0.1 范围，进程中断验证不等于断电验证。

## 6. 下一步（依赖顺序 ARCH → SQL ∥ STORE → WAL → ENGINE → CLI → QA）

1. ENGINE：`Engine::{open, execute, begin, commit, rollback, execute_mutation, persist}` 与 `apply_mutation` / `select` / `eval`，按 `spec/interfaces.md` 第 4.4 与 7 节；新增 `tests/engine.rs`、`tests/transactions.rs`。
2. CLI：参数（数据目录）、标准输入与 SQL 文件执行、结果输出；新增 `tests/cli.rs`。
3. QA：`tests/acceptance_sql.rs`、`tests/acceptance_recovery.rs`（含三个进程中断点、截尾续写、完整帧损坏）。
4. DOC 收尾：验收通过后补用户手册与**实际执行过**的可运行示例，并把本轮命令结果补录进第 4 节。
