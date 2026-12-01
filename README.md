# GeekDB

Rust 单机关系型数据库，由多 Agent 团队协作开发，目标版本 v0.1。

> **当前状态：开发中，数据库尚不可用。**
> SQL 解析层、存储约束原语与 WAL 帧编解码/恢复已实现并带定向测试；
> 执行引擎（`src/engine.rs`）仍为 `unimplemented!()` 占位，
> 因此 `Database::open` / `Database::execute` / `Database::execute_script`
> 在运行时都会 panic，`cargo run` 只打印一行占位信息。
> 端到端行为（建表增删改查、事务、重启恢复）尚未实现，也未经验收。

进度、模块入口与已记录用例详见 [docs/progress.md](docs/progress.md)。

## v0.1 目标范围

- 单机单进程，一次一个活动事务，数据全部驻留内存。
- 类型：`BIGINT`、`BOOLEAN`、`TEXT`、`NULL`；单列主键非空且唯一。
- 语句：`CREATE TABLE`、`INSERT`、`SELECT`、`UPDATE`、`DELETE`、`BEGIN`、`COMMIT`、`ROLLBACK`。
- `SELECT` 支持列投影、`WHERE`、主键等值过滤；表达式支持比较、`AND`、`OR`、`NOT`、`IS NULL`，遵循三值逻辑。
- 显式事务 + 自动提交；日志先持久化再更新可见内存状态；支持重启恢复与截断尾帧处理。
- 不在 v0.1：JOIN、聚合、子查询、MVCC、网络服务、复制、分页存储、`ORDER BY`、`LIMIT`、算术运算、多行 `INSERT`。

## 模块进度

| 模块 | 文件 | 状态 |
|---|---|---|
| 语义/接口契约 | `spec/` | 已冻结（ARCH） |
| 公共类型 | `src/value.rs`、`src/catalog.rs`、`src/ast.rs`、`src/error.rs` | 已实现（ARCH） |
| SQL 解析 | `src/parser.rs` | 已实现，`tests/sql_parser.rs` 72 个用例 |
| 存储原语 | `src/storage.rs` | 已实现，`tests/storage.rs` 11 个用例 |
| WAL 帧/恢复 | `src/wal.rs` | 模块级已实现，`tests/wal.rs` 22 个用例；**尚未被 engine 调用**，端到端持久化与重启恢复未验证 |
| 执行引擎 | `src/engine.rs` | 待开发（占位 `unimplemented!()`） |
| facade 接线 | `src/lib.rs`（`Database`） | 代码已接线，依赖 engine，运行时 panic |
| CLI | `src/main.rs` | 待开发（仅打印占位信息） |
| QA 验收 | `tests/acceptance_*.rs`、`tests/transactions.rs`、`tests/recovery.rs` | 待开发（文件尚不存在） |

## 目录与入口

```
Cargo.toml            依赖：serde / serde_json / crc32fast（edition 2024）
DEVELOPMENT_PLAN.md   范围、模块顺序、交付规则、验收标准
spec/semantics.md     语义契约（词法、语法、三值逻辑、约束、事务、恢复、故障态）
spec/interfaces.md    接口契约（模块职责与调用关系、公共类型、签名、WAL 字节格式、文件写入范围）
docs/progress.md      进度记录：任务状态、模块入口、已运行用例与证据来源、已知限制
src/                  模块实现（见上表）
tests/                定向测试：skeleton / sql_parser / storage / wal
```

## 构建与定向验证

各模块的定向验证入口（测试文件已交付；本轮文档更新未执行这些命令，历史执行记录见 `docs/progress.md` 第 4 节）：

```sh
cargo check --all-targets          # ARCH 骨架与契约一致性
cargo test --test skeleton         # 公共类型与格式原语
cargo test --test sql_parser       # tokenizer / parse / parse_script
cargo test --test storage          # Schema/Table/Catalog 约束与变更原语
cargo test --test wal              # 帧编解码、追加同步、恢复、截断与损坏
```

尚未交付（对应模块未实现，测试文件不存在，现在执行会失败）：

```sh
cargo test --test engine --test transactions   # ENGINE
cargo test --test cli                          # CLI
cargo test --test acceptance_sql --test acceptance_recovery   # QA
```

`cargo run` 目前只输出 `GeekDB — database implementation pending`；CLI 参数（数据目录、标准输入、执行 SQL 文件）尚未实现，可执行示例待 ENGINE/CLI 合入后补充。

## 文档

- [DEVELOPMENT_PLAN.md](DEVELOPMENT_PLAN.md) — 范围与协作流程
- [spec/semantics.md](spec/semantics.md) — 语义契约
- [spec/interfaces.md](spec/interfaces.md) — 接口契约
- [docs/progress.md](docs/progress.md) — 进度与验证记录

采用 MIT 许可证（见 `LICENSE`）。团队监控控制台由独立私有仓库管理。
