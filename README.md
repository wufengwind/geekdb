# GeekDB

Rust 单机关系型数据库，由多 Agent 团队协作开发，目标版本 v0.1。

> **当前状态：v0.1 功能面与两项独立验收已合入。**
> ARCH / SQL / STORE / WAL / ENGINE / CLI / QA-SQL / QA-RECOVERY 八个交付已合入
> （基线提交 `50e6720`）：可以从 CLI 建表、增删改查、使用显式事务与自动提交，
> 并在进程结束后重启恢复已提交状态。
> SQL 与事务语义（类型/NULL/主键/语句原子性/回滚提交/读己之写/重启可见性）已由 QA-SQL
> 独立验收（`tests/acceptance_sql.rs` 11 例，结果见 [docs/acceptance.md](docs/acceptance.md)）。
> 故障面（进程中断三关键点、截尾续写、完整帧/中间帧损坏、故障态拒绝写入）已由 QA-RECOVERY
> 以**真实 CLI 子进程 + failpoint 触发点**独立验收
> （`tests/acceptance_recovery.rs` 11 例，证据与限制见
> [docs/recovery-acceptance.md](docs/recovery-acceptance.md)）。
> **尚未完成的是 REVIEW（核心实现审查）与 RELEASE。**
> 真实断电验证不在 v0.1 范围，进程中断验证不等于断电验证。

可复制执行的完整会话见 [docs/quickstart.md](docs/quickstart.md)（文中每条命令与输出都在
基线提交上实际执行过）；进度、用例清单与验证证据见 [docs/progress.md](docs/progress.md)。

## v0.1 目标范围

- 单机单进程，一次一个活动事务，数据全部驻留内存。
- 类型：`BIGINT`、`BOOLEAN`、`TEXT`、`NULL`；单列主键非空且唯一。
- 语句：`CREATE TABLE`、`INSERT`、`SELECT`、`UPDATE`、`DELETE`、`BEGIN`、`COMMIT`、`ROLLBACK`。
- `SELECT` 支持列投影、`WHERE`、主键等值过滤；表达式支持比较、`AND`、`OR`、`NOT`、`IS NULL`，遵循三值逻辑。
- 显式事务 + 自动提交；事务内读己之写；普通语句错误只回滚该条语句。
- 日志先行（编码帧 → `write_all` → `flush` → `sync_all` → 更新可见内存状态 → 返回成功）；
  支持重启恢复、截断尾帧忽略并截去、损坏明确报错；同步失败后进入故障态拒绝写入。
- 不在 v0.1：JOIN、聚合、子查询、MVCC、网络服务、复制、分页存储、`ORDER BY`、`LIMIT`、
  算术运算、多行 `INSERT`、块注释、引号标识符、反斜杠转义、隐式类型转换。

## 快速上手

```sh
cargo build
BIN=./target/debug/geekdb

$BIN --data-dir ./demo-db --execute "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)"
$BIN --data-dir ./demo-db --execute "INSERT INTO users (id, name, active) VALUES (1, 'alice', TRUE)"
$BIN --data-dir ./demo-db --execute "SELECT * FROM users"
$BIN --data-dir ./demo-db --execute "BEGIN" \
    --execute "UPDATE users SET name = 'alice!' WHERE id = 1" \
    --execute "COMMIT"
$BIN --data-dir ./demo-db --file load.sql          # 执行 ';' 分隔的脚本
printf 'DELETE FROM users WHERE id = 1;\n' | $BIN --data-dir ./demo-db   # 或从 stdin 读脚本
```

`--data-dir` 省略时使用默认目录 `./geekdb-data`（相对当前工作目录），日志固定为
`<data-dir>/geekdb.wal`；上面 `load.sql` 只是一个普通脚本文件（内容见
[docs/quickstart.md](docs/quickstart.md) 第 6 节）。退出码：`0` 成功、
`1` SQL/IO/打开恢复失败、`2` 命令行用法错误。

## 模块进度

| 模块 | 文件 | 状态 |
|---|---|---|
| 语义/接口契约 | `spec/` | 已冻结（ARCH `0164828` + 返修 `cb3dfdd`） |
| 公共类型 | `src/value.rs`、`src/catalog.rs`、`src/ast.rs`、`src/error.rs` | 已实现（ARCH） |
| SQL 解析 | `src/parser.rs` | 已实现（`ea83b99` + 返修 `8aa8288`），`tests/sql_parser.rs` 72 例 |
| 存储原语 | `src/storage.rs` | 已实现（`3d0ff64`），`tests/storage.rs` 11 例 |
| WAL 帧/恢复 | `src/wal.rs` | 已实现并被 engine 调用（`10630ca`、`ece73b0` 加 failpoint），`tests/wal.rs` 22 例 |
| 执行引擎 | `src/engine.rs` | 已实现（`dd93b44` 表达式与变更、`ece73b0` 事务/恢复/故障态）；用例以 `--lib` 单元测试交付（默认 16 例，`--features failpoints` 22 例） |
| facade 接线 | `src/lib.rs`（`Database`） | 已接线，`Database::{open, execute, execute_script}` 可用 |
| CLI | `src/main.rs` | 已实现（`7817c12` + 返修 `0adfc4a`），`tests/cli.rs` 21 例 |
| QA-SQL 验收 | `tests/acceptance_sql.rs` | **已合入**（`4854667`）：SQL、约束、三值逻辑、事务与重启可见性 11 例独立验收通过，记录见 `docs/acceptance.md` |
| QA-RECOVERY 验收 | `tests/acceptance_recovery.rs` | **已合入**（`01b30bc`）：真实 CLI 子进程驱动四个中断点、截尾续写、损坏日志与故障态拒绝写入，带 `--features failpoints` 11 例（不带时 6 例）通过，记录见 `docs/recovery-acceptance.md` |

## 目录与入口

```
Cargo.toml            依赖：serde / serde_json / crc32fast；可选 feature `failpoints`（edition 2024）
DEVELOPMENT_PLAN.md   范围、模块顺序、交付规则、验收标准
spec/semantics.md     语义契约（词法、语法、三值逻辑、约束、事务、恢复、故障态）
spec/interfaces.md    接口契约（模块职责与调用关系、公共类型、签名、WAL 字节格式、文件写入范围）
docs/acceptance.md    QA-SQL 验收记录（覆盖矩阵、已确认缺陷、剩余限制）
docs/recovery-acceptance.md  QA-RECOVERY 验收记录（中断点、变异测试、限制）
docs/quickstart.md    CLI 快速上手（参数、建表/CRUD/事务/重启、错误与退出码，全部实际执行）
docs/progress.md      进度记录：任务状态、模块入口、已运行用例与证据来源、已知限制
src/                  模块实现（见上表）
tests/                定向测试：acceptance_recovery / acceptance_sql / skeleton /
                    sql_parser / storage / wal / cli
```

调用关系（`spec/interfaces.md` 第 1 节）：`CLI → Database → parser + Engine → storage / wal`。

## 构建与定向验证

在基线提交 `50e6720` 上实测通过（rustc / cargo 1.100.1，Linux x86_64）：

```sh
cargo build                                  # 通过
cargo check --all-targets                    # 3 条 dead-code 告警（均来自 QA-RECOVERY 测试文件）
cargo check --all-targets --features failpoints   # clean，无告警
cargo test                                   # 169 例通过：lib 16 + acceptance_recovery 6
                                              #        + acceptance_sql 11 + cli 21
                                              #        + skeleton 10 + sql_parser 72
                                              #        + storage 11 + wal 22
cargo test --features failpoints             # 180 例通过：lib 22（多出的 6 例为崩溃注入
                                              #        驱动 4 个中断点 + 2 个子进程辅助）、
                                              #        acceptance_recovery 11，其余同上
cargo test --test acceptance_sql             # 11 例通过（QA-SQL）
cargo test --test acceptance_recovery --features failpoints   # 11 例通过（QA-RECOVERY）
```

不带 `--features failpoints` 时 QA-RECOVERY 的中断类用例不参与编译（默认只跑 6 例），
因此恢复验收必须带该 feature；上面 3 条告警是 `tests/acceptance_recovery.rs` 里只在
feature 门控用例中使用的辅助方法/字段被判定为 never used（`src/` 本身无告警），
已记入 `docs/progress.md` 第 5 节供 REVIEW 处理。

注意：`spec/interfaces.md` 第 8 节为 ENGINE 列出的字面命令 `cargo test --test engine
--test transactions` 目前不可执行——ENGINE 的事务/恢复用例以 `src/engine.rs` 内的
`#[cfg(test)]` 模块（`engine_sql`、`engine_txn`）交付，`tests/engine.rs`、
`tests/transactions.rs` 均未创建（现有测试目标只有 acceptance_recovery / acceptance_sql /
cli / skeleton / sql_parser / storage / wal；QA 契约本身并不要求 `tests/recovery.rs`）。
差异与影响记录在 `docs/progress.md` 第 3 节，交由 REVIEW / 集成控制器处置，文档不做粉饰。

## 已验收但仍有边界的场景

- **真实断电不在 v0.1 范围**：QA-RECOVERY 的崩溃类用例用 `std::process::abort()` 模拟进程被杀，
  写入的字节仍由内核落盘；未验证脏页在断电时的丢失顺序。
- `wal_sync_error` 是注入的 sync 失败而非崩溃：`write_all + flush` 已成功，整帧字节已在文件中。
  因此该会话进入故障态并拒绝后续写入（`spec/semantics.md` 第 10 节），但重新打开后按第 9 节
  “完整且校验通过的帧必须恢复”，该事务仍会可见。这是已记录的行为；若要收紧为“同步失败的
  事务重开后必须消失”，需要修订契约并改 WAL/ENGINE（见 `docs/recovery-acceptance.md` 第 6 节）。
- 残尾 < 22 字节的场景无法由现有触发点精确构造：QA-RECOVERY 在真实提交的日志尾部手写了
  7 个字节（帧本体仍由 CLI 真实提交产生）。
- CLI 首错即停（`src/main.rs`），“故障态之后仍拒绝写入”无法在同一 CLI 进程里发第二条语句观察，
  该断言由真实子进程 `helper_wal_sync_error_child_session`（走公共 `Database` API）承担。
- 中断类用例带 `#[cfg(feature = "failpoints")]`：不带该 feature 时不编译，因此恢复验收必须
  用 `cargo test --test acceptance_recovery --features failpoints`（不带时只跑 6 例）。
- QA-SQL 的“重启”是同进程内重新 `Database::open`（WAL 恢复路径）；CLI 级跨进程重启由
  `tests/cli.rs`（21 例）与 QA-RECOVERY 覆盖。
- WAL 无 checkpoint / 压缩，每次提交写全量 Catalog 快照，日志单调增长。
- REVIEW（ENGINE / WAL 核心实现审查）尚未开始；`src/wal.rs` 的 failpoints 模块注释与实现不符、
  `tests/acceptance_recovery.rs` 的 3 条 dead-code 告警已列入 `docs/progress.md` 第 5 节。

## 文档

- [DEVELOPMENT_PLAN.md](DEVELOPMENT_PLAN.md) — 范围与协作流程
- [spec/semantics.md](spec/semantics.md) — 语义契约
- [spec/interfaces.md](spec/interfaces.md) — 接口契约
- [docs/quickstart.md](docs/quickstart.md) — CLI 快速上手（实际执行过的示例）
- [docs/acceptance.md](docs/acceptance.md) — QA-SQL 验收记录
- [docs/recovery-acceptance.md](docs/recovery-acceptance.md) — QA-RECOVERY 验收记录
- [docs/progress.md](docs/progress.md) — 进度与验证记录

采用 MIT 许可证（见 `LICENSE`）。团队监控控制台由独立私有仓库管理。
