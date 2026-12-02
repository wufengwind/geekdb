# GeekDB v0.1 — RELEASE 最终规定验证记录

> **第 1–9 节是 v0.1 轮的历史记录，原样保留。**v1 产品轮最终验收的重跑结果追加在
> **第 10 节**（任务分支 `task/e347b53e61a2`，恢复子任务 4），两者口径互不覆盖。

> 执行岗位：RELEASE 返修（任务分支 `task/042d31d5bc49`）。本文只记录**实际执行过的命令、退出码与
> 观测结果**；未运行的检查一律不写成“已通过”。基线：`59c089f`（main = `652ba63`），
> 验证对象树：将上轮有效交付 `60254cb`（含代码修复 `c7b1b1a`、验证记录 `1704137` 与其文档修正）
> 合并进本分支后的树。本轮仅修正 `docs/quickstart.md`、`docs/final-validation.md`、
> `docs/progress.md`、`docs/release-v0.1.md` 的失实验证记载（`--help` 第 21–43 行实为输入来源、
> 输出格式与退出码说明，而非“数据隐私说明”；`wal.rs` failpoints 行号 27–51；`c7b1b1a` 尚未合入
> main），不改任何源码与测试。上轮在 `cargo clean` 后的完整记录见第 2 节，本轮复验见第 2.2 节。
> 环境：rustc / cargo 1.100.1，Linux x86_64，`TMPDIR=/tmp`。所有 CLI 示例都在
> `mktemp -d` 出来的临时目录里执行，仓库工作树执行前后均无 `geekdb-data/` 与 `*.wal` 残留。

规定验证的两条命令：

```sh
cargo test --all-targets --features failpoints
cargo build --release
```

上轮在 `cargo clean` 之后的干净树上执行过，结果见第 2 节；本轮返修（未 `cargo clean`）重新执行
两条规定命令与 `docs/quickstart.md` 命令示例的结果见第 2.2 节。此外还按要求逐条实跑了
`docs/quickstart.md` 的全部命令示例（第 4 节）、检查了 `src/` 的占位/未实现残留（第 5 节）、
逐条核对了 `spec/interfaces.md` 的冻结公开接口并补了回归测试（第 6 节）。

**结论：v0.1 计划范围内的功能与文档描述一致，两条规定命令与 release 构建全部通过，
quickstart 的 14 组示例输出逐字节一致。**验证中发现的三处代码侧遗留与一处接口缺口已在
`c7b1b1a` 修复（第 7 节）；残留限制见第 8 节。本文不是正式发布说明：发布提交与 tag 由协调者
打，`docs/release-v0.1.md` 第 10 节的“改为正式发布说明”一步不在本任务权限内。

---

## 1. 验证对象

| 项 | 值 |
|---|---|
| 分支 | `task/042d31d5bc49`（未合并、未推送） |
| 起点 | `59c089f`（合并 `652ba63` Docs: finalize v0.1 documentation and add release notes） |
| 基线交付 | 上轮有效交付 `60254cb`（含 `c7b1b1a` 代码清理/新增 `tests/public_api.rs`、`1704137` 验证记录、`60254cb` 失实记载修正），已合并进本分支 |
| 本轮改动 | 仅修正 `docs/quickstart.md`、`docs/final-validation.md`、`docs/progress.md`、`docs/release-v0.1.md` 的失实验证记载；`src/` 与 `tests/` 不变，仍与 `c7b1b1a` 一致 |
| 源码规模 | `src/` 10 个文件共 3,201 行；`tests/` 8 个文件 |
| Cargo.toml | `version = "0.1.0"`，可选 feature `failpoints`（默认关闭），无 vendored 依赖改动 |

## 2. 规定命令与配套检查

全部命令在仓库根目录执行，先 `cargo clean`（清掉 562.4 MiB 旧产物）再跑，日志留档在 `/tmp/fv/`。

| 命令 | 退出码 | 结果 |
|---|---|---|
| `cargo clean` | 0 | `Removed 2749 files, 562.4MiB total` |
| **`cargo build --release`** | **0** | `Finished release profile`，**无告警**；产物 `target/release/geekdb`（850,352 字节） |
| **`cargo test --all-targets --features failpoints`** | **0** | **191 passed / 0 failed / 0 ignored**（见 2.1 分解） |
| `cargo test --all-targets`（默认 feature） | 0 | 180 passed / 0 failed |
| `cargo test --features failpoints` | 0 | 191 passed + Doc-tests 0 例（库无 doc 示例） |
| `cargo test` | 0 | 180 passed + Doc-tests 0 例 |
| `cargo check --all-targets` | 0 | **clean，0 告警**（修复前有 3 条 dead-code 告警，见第 7 节） |
| `cargo check --all-targets --features failpoints` | 0 | clean，0 告警 |
| `cargo build`（debug） | 0 | 无告警 |

### 2.1 `cargo test --all-targets --features failpoints` 分解（191 例）

| 目标 | 通过 |
|---|---|
| unittests `src/lib.rs`（engine_sql 10 + engine_txn 12） | 22 |
| unittests `src/main.rs` | 0 |
| `tests/acceptance_recovery.rs`（QA-RECOVERY） | 11 |
| `tests/acceptance_sql.rs`（QA-SQL） | 11 |
| `tests/cli.rs` | 21 |
| `tests/public_api.rs`（本任务新增，见第 6 节） | 11 |
| `tests/skeleton.rs` | 10 |
| `tests/sql_parser.rs` | 72 |
| `tests/storage.rs` | 11 |
| `tests/wal.rs` | 22 |

不带 `failpoints` 时同样命令为 180 例：lib 22→16（`engine_txn_failpoint_*` 6 例不编译）、
`acceptance_recovery` 11→6（中断类用例不编译）。两条 acceptance_recovery 入口的既有结论未变
（不带 feature 6 例、带 feature 11 例）。

### 2.2 返修轮复验（分支 `task/042d31d5bc49`，未 `cargo clean`，直接在当前树上执行）

| 命令 | 退出码 | 结果 |
|---|---|---|
| **`cargo test --all-targets --features failpoints`** | **0** | **191 passed / 0 failed**，各目标计数与 §2.1 一致（lib 22 / acceptance_recovery 11 / acceptance_sql 11 / cli 21 / public_api 11 / skeleton 10 / sql_parser 72 / storage 11 / wal 22） |
| **`cargo build --release`** | **0** | 无告警；`target/release/geekdb` 850,352 字节 |
| `cargo build`（debug） | 0 | 无告警 |
| `cargo build --features failpoints`（debug） | 0 | 无告警 |
| `./target/debug/geekdb --help` | 0 | 43 行；第 21–43 行为输入来源、输出格式与退出码说明 |
| `diff <(./target/debug/geekdb --help) <(./target/release/geekdb --help)` | 0 | debug 与 release 的 `--help` 输出无差异 |
| `grep -rnE 'todo!|unimplemented!|TODO|FIXME|XXX' src/` | 1 | 无匹配 |
| `grep -rn 'panic!("not implemented' src/` | 1 | 无匹配 |

`docs/quickstart.md` 命令示例在本轮用临时目录按文档顺序重放（debug 二进制，§3 `demo.sql` 与五条
不支持语法、§4 建表/写入/三值逻辑、§5 事务四类结果、§6 `--file` + 跨进程重启 + 未提交事务不恢复 +
WAL 恰 6,284 字节 + 64 字节损坏 WAL 报错且文件不变、§7 错误与退出码 0/1/2、stdin 脚本整体拒绝、
§2 附着形式 `--execute --file`、终端无输入源经 pty 复核为用法错误 exit 2），输出与退出码均与文档
一致。§8.3 四个 failpoint transcript 用 `--features failpoints` 二进制重放：`wal_mid_write` 退出
134、无 `committed`、重开仅见已提交事务且残尾截回上一完整帧边界；`after_wal_sync` 与
`before_commit_response` 退出 134、重开事务存在；`wal_sync_error` 退出 1 + `I/O error`、无
`committed` 回执、重开事务存在。不带 feature 的二进制完整忽略 `GEEKDB_FAILPOINT`（退出 0、正常提交）。

## 3. 交付分支上的既有验收入口

| 命令 | 退出码 | 结果 |
|---|---|---|
| `cargo test --test acceptance_sql` | 0 | 11 passed |
| `cargo test --test acceptance_recovery --features failpoints` | 0 | 11 passed |
| `cargo test --test acceptance_recovery` | 0 | 6 passed（中断类不编译） |
| `cargo test --test engine` | 101 | `error: no test target named \`engine\``——`spec/interfaces.md` 第 8 节的字面命令仍不可执行，缺口按第 6 节口径处置，未自行改 spec |

## 4. `docs/quickstart.md` 示例逐条实跑

一次性重放脚本留在会话目录（`/tmp/fv/quickstart_replay.sh`，未入库），期望输出**逐字抄自
`docs/quickstart.md`**，每组用 `diff -u` 比对整块输出与退出码。调试构建（含 failpoints 构建）
与 release 构建分别跑了一遍：

| 块 | quickstart 章节 | 内容 | debug | release |
|---|---|---|---|---|
| `2-help-head` | §2 | `--help` 前 19 行原文 | PASS | PASS |
| `2-help-exit` | §2 | `--help` 退出码 0 | PASS | PASS |
| `2-attached-form` | §2 | `--execute --file` 附着形式 → `--execute: syntax error: empty input…`，exit 1 | PASS | PASS |
| `2-default-data-dir` | §2 / §7 | 不传 `--data-dir` 时在 cwd 下创建 `./geekdb-data/geekdb.wal` | PASS | PASS |
| `3-demo` | §3 | 整份 `demo.sql`（注释、列清单、`''` 转义、负数、`<>`、`IS NOT NULL`、表格边框） | PASS | PASS |
| `3-unsupported` | §3 | 聚合 / `GROUP BY` / 表别名与 `.` / 多行 INSERT / `AS` 五条报错原文 | PASS | PASS |
| `4-basics-and-3vl` | §4 / §4.1 | 建表、两种 INSERT、管道 stdin、重复列名、缺列补 NULL、投影、`active = TRUE`、`active = TRUE OR name IS NULL`、BOOLEAN 大小比较报错、空结果 `(0 rows)` | PASS | PASS |
| `5-transactions` | §5 | 多 `--execute` 提交事务、回滚事务、事务内主键冲突、提交后全表 | PASS | PASS |
| `6-file-restart-frames` | §6 | `--file` 脚本 4 行、新进程重启可见、未提交事务不恢复、WAL 帧扫描 `11` 帧 / `6284` 字节 | PASS | PASS |
| `6-broken-wal` | §6 | 64 字节全零 WAL → `WAL corrupted: bad frame magic 0x00000000, expected 0x4745454B`，exit 1，文件仍是 64 字节 | PASS | PASS |
| `6-wal-growth-numbers` | §6 / release §4 | 1000 条自动提交 = 27,159,009 字节 / 1001 帧 / 末帧 54,125；同一千行单事务 = 54,459 字节 / 2 帧 / 末帧 54,122 | PASS | PASS |
| `7-errors-exit-codes` | §7 | 类型错 / 主键冲突 / 语法错 / 未知表 / 单条多语句 / 文件不存在 / 未知选项 / 重复 `--data-dir` / 缺值 / 空 `--execute`（退出码 0/1/2） | PASS | PASS |
| `7-script-rejected-wholesale` | §7 | stdin 脚本语法错整体拒绝，且后一张表未被创建 | PASS | PASS |
| `8.3-failpoint-transcripts` | §8.3 / release §6 | 四个中断点的客户端可见 transcript | PASS | n/a（release 构建不含 feature） |

debug 构建 14/14 通过、release 构建 13/13 通过，脚本整体退出码 0。除上述块外还实跑了：

- `COMMIT` / `ROLLBACK` 在无活动事务时 → `error: --execute: no active transaction`，
  随后一行 `note: the failed statement was fully rolled back; earlier statements in this session stay applied`，
  exit **1**（与 `docs/quickstart.md` 第 5 节、`spec/semantics.md` 第 6 节一致；`src/main.rs` 没有
  `+ OK` 输出，也不存在“幂等回执”语义）；
- `BEGIN` 之后第二个 `BEGIN` → `error: --execute: transaction already active`（同带 note 行），
  exit **1**；第一个事务不受影响；
- 空 stdin → 无输出、exit 0；终端下无任何输入源 → 用法错误 exit 2；
- `SELECT * FROM users WHERE id = 1 OR name = 7`：`id` 为 BIGINT、`name` 为 TEXT，`OR` 无短路、
  先求值两侧操作数，`name = 7` 把 TEXT 与 BIGINT 比较 →
  `error: --execute: type mismatch: expected TEXT, found BIGINT`，exit 1（含 1 行 `id = 1` 的表上实测）；
  同一查询在空表上（行扫描不进入求值）→ 表头 + `(0 rows)`，exit 0。唯一产生
  `invalid operation: Lt is not supported for BOOLEAN` 的是 `active < TRUE` 这类**同类型 BOOLEAN
  排序比较**（`Gt`/`Le`/`Ge` 同型时会报同名错误，仅操作符不同）；
- `WHERE id IS NOT NULL` 正常返回全部非 NULL 行；
- 未实现选项 `--data-dir=x --file` → `option --file requires a value`，exit 2；
  `--version` → `error: unknown option: --version`，exit 2（v0.1 无版本旗标）。

## 5. `src/` 占位与未实现检查

```sh
grep -rnE 'todo!|unimplemented!|TODO|FIXME|XXX' src/    # 无匹配（退出码 1）
grep -rn 'panic!("not implemented' src/                 # 无匹配
```

- **无 `todo!()` / `unimplemented!()` / `TODO` / `FIXME` / `XXX` 残留**（修复前 `src/lib.rs:1`
  有 1 条过期 `TODO(ARCH)` 注释，见第 7 节）。
- 冻结接口无 `todo!` 型骨架：第 6 节的接口回归测试全部通过，即每个公开条目都有真实实现路径。
- `src/lib.rs` 不再有 crate 级 `allow(dead_code)` / `allow(unused_variables)`；去掉后
  `src/` 本身在两种 feature 组合下都是 0 告警。

## 6. 冻结公开接口逐条核对（`spec/interfaces.md` 第 3–7 节 / `spec/semantics.md`）

核对方式：`tests/public_api.rs`（新增，11 例，仅用公开接口，不新增任何公开接口）。
每个测试在注释里标注对应的 spec 小节；接口若被删除或改签名，该文件直接编译失败。
下表按 `src/` 与 `spec/interfaces.md` 的**实际条目**逐条核对（`interfaces.md` 结构为
§3 公共类型、§4.1 parser、§4.2 storage、§4.3 wal、§4.4 engine、§5 WAL 字节格式、
§6 错误类型、§7 执行流程；无 `error`/`ast` 独立小节，也无 `Literal`/`CompareOp`/`parse_expr`/
`Tokens`/`Span`/`ColumnSchema`/`TableSchema`/`list`/`Record`/`LogSequence` 等条目）。

| spec 小节 | `tests/public_api.rs` 实际覆盖内容 | 结果 |
|---|---|---|
| §3 公共类型 | `DataType` 3 变体、`Value` 4 变体与 `is_null`/`data_type`；`Row`/`Column`/`Schema`/`Table`/`Catalog` 与 `column_index`/`pk_index`/`new`/`get`/`get_mut`/`create_table` | 通过 |
| §4.1 parser | `Token` 15 变体；`tokenize`/`parse`/`parse_script`；`parse_script` 批式契约（任一语法错误整体 `Err`）；`Statement`/`Expr` 等 AST 变体构造 | 通过 |
| §4.2 storage | `schema_from_defs`、`Schema::validate`、`Table::{new,validate_row,insert,update_row,delete_rows,find_by_pk}`、`Catalog::create_table`；主键隐式 NOT NULL、`update_row` 排除自身主键 | 通过 |
| §4.3 wal / §5 字节格式 | 5 个常量 `WAL_VERSION`/`FRAME_MAGIC`/`FRAME_HEADER_LEN`/`FRAME_CHECKSUM_LEN`/`MIN_FRAME_LEN`；`Wal::{open,append_commit,path}`；自由函数 `encode_frame`/`frame_checksum`/`encode_payload`/`decode_payload`/`recover`；CRC-32(IEEE) 标准向量、帧头 22 + payload + 4 校验和布局 | 通过 |
| §4.3 / semantics §9 | `recover` 四种结局：无文件空态（`next_txn_id = 1`）、完整帧套用最后一帧、合法截尾且 truncate 后仍可续写、损坏报 `WalCorrupted` 且文件不改动 | 通过 |
| §4.4 engine + facade | `Engine::{open,execute,in_transaction,is_faulted}`（契约即公开这四项；`begin`/`commit`/`rollback` 在 `src/engine.rs` 为私有）；自由函数 `apply_mutation`/`select`/`eval`/`is_true`；`ResultKind`(8)/`QueryResult::{empty,select}`；`Database::{open,execute,execute_script,in_transaction,is_faulted}` 真实流程 | 通过 |
| §6 错误类型 | `DbError` 共 **15** 个变体均可构造、`Display` 非空、实现 `std::error::Error`、`From<std::io::Error>` | 通过 |
| §7 执行流程 / semantics §3–§6 | `eval` 三值逻辑与 NULL 比较、`select` 只保留 TRUE 行、`apply_mutation` 纯内存且非变更语句报 `Internal`、未知列/列下标越界 → `UnknownColumn` | 通过 |

补充观测（不在 spec 字面里，因此只记录不判为缺陷）：`Table::insert(&mut self, row: Row)` 与
`Table::update_row(&mut self, index: usize, row: Row)` 的 `Row` 即 `catalog::Row = Vec<Value>`、
`Catalog::get_mut` 返回 `&mut Table`、`Database::open` 返回 `Result<Self>`（即 `Result<Self, Error>`）。

**仍存的口径问题**：`spec/interfaces.md` 第 8 节给 ENGINE 的字面命令 `cargo test --test engine
--test transactions` 依旧无法执行（`tests/engine.rs`、`tests/transactions.rs` 不存在，相关用例
以 `src/engine.rs` 的 `#[cfg(test)]` 模块交付）。按任务约束未擅自改 spec，处置建议见
`docs/progress.md` 第 3 节；本节新增的 `tests/public_api.rs` 从测试侧补上了“逐条核对接口”的能力。

## 7. 发现的问题与修复

| # | 问题（触发方式） | 期望行为 | 处置 |
|---|---|---|---|
| 1 | `src/lib.rs:1` 残留 `// TODO(ARCH): skeleton phase allows; …` 以及 crate 级 `#![allow(dead_code)]`、`#![allow(unused_variables)]`（`grep TODO src/`）——各模块均已实现并被调用，两条 allow 会掩盖后续真实的未使用代码告警 | 生产代码无过期占位标记，不用 crate 级 lint 压制 | `c7b1b1a` 删除；随后 `cargo check --all-targets`（两种 feature）均 0 告警，全部测试仍通过 |
| 2 | `src/wal.rs` failpoints 模块注释写“These are compiled only when the `failpoints` feature is enabled”，与实际不符：模块始终编译，只有 `active()` 被 `cfg` 门控 | 注释与 cfg 结构一致 | `c7b1b1a` 修正注释；并用未带 feature 的构建实测确认 `GEEKDB_FAILPOINT=wal_sync_error` 完全不触发（第 4 节 transcript 最后一行：正常提交、exit 0） |
| 3 | `cargo check --all-targets`（**不带** feature）有 3 条 dead-code 告警，均来自 `tests/acceptance_recovery.rs` 的 `DataDir::wal_len`、`CliRun::expect_crashed_at`、`PartialFrame` 的 4 个未读字段——它们只在 `#[cfg(feature = "failpoints")]` 用例里被使用 | 默认构建也是 clean 的 | `c7b1b1a`：前两者改为 `#[cfg(feature = "failpoints")]`，`PartialFrame` 变体加显式 `#[allow(dead_code)]` 并注明原因。**未改任何断言**：`acceptance_recovery` 仍是 6 例 / 11 例通过 |
| 4 | `spec/interfaces.md` 第 4 节的公开接口没有任何逐条回归测试：`--lib` 单测与 `wal.rs` 的 round-trip 只覆盖部分行为，`cargo test --test engine` 不存在 | 接口冻结后应有一个测试目标能守住签名 | `c7b1b1a` 新增 `tests/public_api.rs`（11 例，见第 6 节） |
| 5 | `docs/quickstart.md` §2 与本文 §7 把 `geekdb --help` 第 21–43 行描述为“数据隐私说明”（评审发现）：实际为输入来源规则、输出格式与退出码说明 | 与实际 `--help` 输出一致 | 本轮返修改为“输入来源、输出格式与退出码说明”，并同步修正 `docs/progress.md` 的 failpoints 行号 27–51 与 `c7b1b1a` “尚未合入 main”口径、`docs/release-v0.1.md` 同口径；复验见 §2.2 |

功能性缺陷：**无**。quickstart 的每一个示例（表格、行数、报错文本、退出码、WAL 字节数
6,284 / 27,159,009 / 54,459、四个中断 transcript、`--help` 文本）都与文档逐字节一致；
`--help` 输出在 debug、`--features failpoints` debug 与 release 三种构建下完全相同
（`diff` 无差异，共 43 行：前 19 行为用法/选项，第 21 行起为输入来源、输出格式与退出码说明）；4.2 GiB `payload_len`
上限按文档口径未实测。

## 8. 残留限制（不在本次修复范围）

1. **进程中断 ≠ 真实断电**：failpoint 用 `abort()`/注入 sync 失败模拟，写入字节仍由内核落盘；
   真实掉电行为不在 v0.1 范围（`docs/release-v0.1.md` 第 6 节）。
2. **中断类用例必须带 `--features failpoints`**：不带 feature 时 `GEEKDB_FAILPOINT` 无效，
   第 4 节的 14 个块里只有 `8.3-failpoint-transcripts` 必须用带 feature 的二进制。
3. **debug 与 release 行为一致、性能不同**：两者跑同一套 quickstart 都通过，但恢复耗时不同
   （27 MB 日志：debug ≈ 3.6 s，release ≈ 0.1 s）。本文的 CLI 结论以 debug 二进制为主，
   release 二进制复跑了除 failpoint 之外的全部块。
4. **REVIEW 未闭合**：`docs/progress.md` 第 5 节列的 ENGINE / WAL 核心整体审查仍未做；
   本任务只处理其中三处代码侧遗留（第 7 节 1–3）。
5. **ENGINE 验收入口口径**：`spec/interfaces.md` 第 8 节字面命令仍不可执行（第 6 节末）。
6. 内存/日志增长类限制（全量快照式 WAL、无 checkpoint、单帧 < ~4 GiB、单事务写入近似平方增长、
   单进程单会话无文件锁）按 `docs/release-v0.1.md` 第 4–5 节保持原样，本次验证未观察到新问题。
7. 验证日志与临时目录在会话机 `/tmp/fv/`、`/tmp/geekdb_quickstart_*`，未入库（遵守“不要把
   运行产物/日志提交进 git”的约定）。

## 9. 复现步骤

```sh
git rev-parse HEAD              # 本轮返修文档提交；src/ 与 tests/ 内容仍与 c7b1b1a 相同
OLD=$(pwd)                      # 仓库根目录，下面的二进制路径都相对它
cargo clean
cargo build --release                                   # 期望：exit 0，无告警
cargo test --all-targets --features failpoints          # 期望：exit 0，191 passed / 0 failed
cargo test --all-targets                                # 期望：exit 0，180 passed / 0 failed
cargo check --all-targets                               # 期望：exit 0，clean
grep -rnE 'todo!|unimplemented!|TODO|FIXME|XXX' src/     # 期望：无匹配（exit 1）

# quickstart 示例（§3–§7 的完整复放脚本见本文作者会话；手工最小版）：
cargo build                       # 或 cargo build --features failpoints 以复跑 §8.3
d=$(mktemp -d); cd "$d"
cat > demo.sql <<'SQL'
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
SQL
"$OLD/target/debug/geekdb" --data-dir ./db --file demo.sql   # 输出与 docs/quickstart.md §3 逐行一致
rm -rf "$d"
```

`tests/public_api.rs` 的 11 例只读公开接口，可在任意工作目录独立运行：
`cargo test --test public_api`（带/不带 `--features failpoints` 均 11 例通过）。

---

## 10. v1 最终验收重跑（恢复子任务 4 · 任务分支 `task/e347b53e61a2`）

> 执行岗位：存储与恢复测试工程师。第 1–9 节是 **v0.1** 的规定验证记录，本节是 **v1 原任务**
> 最终验收的两条规定命令重跑记录，二者互不覆盖。本轮**只跑与记录**，未改 `src/`、`tests/`、
> `spec/` 任何文件，未操作 main、未推送、未读取凭据。

### 10.1 验证对象与环境

| 项 | 值 |
|---|---|
| 分支 / HEAD | `task/e347b53e61a2` / 重跑起点 `3cd1f77`（本轮仅追加本节文档） |
| 被测内容 | `src/` + `tests/` 与 `1e6c58f` 逐字节一致（`3cd1f77` 只改 `docs/progress.md`、`docs/v1-storage.md`） |
| 工作树 | 重跑前 `git status` → 干净（`nothing to commit`） |
| 工具链 | `cargo 1.100.1 (3acc79c0c 2026-11-05)`、`rustc 1.100.1 (20ddd0171 2026-11-25)` |
| 系统 | `uname -mr` → `6.14.0-37-generic x86_64`，28 核（与 `docs/v1-storage.md` §11.4 同一台机器） |
| 构建 | 工作区为新签出，`target/` 内无遗留产物：日志里 10 个依赖全部重新编译，`Finished release profile [optimized] target(s) in 7.83s`；未显式执行 `cargo clean` |
| 日志 | 原始终出重定向到 `target/qa-rerun/*.log`（`.gitignore` 含 `/target/`，**未入库**） |

每条规定命令各跑 **2 次**，R01 的 `VmHWM` 证据另取 **3 次**样本（见 10.4）——这是重跑，
不是替代前述三个恢复子任务的验收。

### 10.2 规定命令一：`cargo test --release --test v1_storage_acceptance`

| 次 | 退出码 | 结果行（原文） |
|---|---|---|
| 1 | **0** | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 346.31s` |
| 2 | **0** | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 348.85s` |

两次运行的用例名逐条一致（日志顺序相同），全部 `ok`，无 `ignored`、无 `FAILED`：

```
acc_bulk_child                                                 ok
acc_r06_child                                                  ok
r04_recovery::acc_r04_child                                    ok
r02_sql_quote_single_quotes_roundtrip_and_restart              ok
r03_auto_checkpoint_keeps_wal_bounded                          ok
r04_recovery::r04_explicit_corruption_failures                 ok
r03_incremental_wal_checkpoint_and_reclaim                     ok
r06_lock_timeout_session_lifecycle_and_busy                    ok
r01_larger_than_memory_bounded_buffer_pool                     ok
r02_persistent_btree_indexes_and_reuse                         ok   (单例 >60 s)
```

构建侧告警（原样记录，未压 lint、未加 `allow`）：`warning: geekdb (test "v1_storage_acceptance")
generated 19 warnings`（未使用 import/函数、`unused_assignments`、`non_upper_case_globals`）。

### 10.3 规定命令二：`cargo test --test v1_recovery --features failpoints`

| 次 | 退出码 | 结果行（原文） |
|---|---|---|
| 1 | **0** | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 47.83s` |
| 2 | **0** | `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 48.03s` |

用例名（两次一致）：`acc_r04_child`、`r04_crash_boundary_recovery_matrix`、
`r04_explicit_corruption_failures`。该目标 `generated 1 warning`（`tests/v1_recovery.rs` 的
dead-code：`R04Rec` 未读字段、`R04Child`/`r04_child_test_name`/`r04_env`/`run_r04_child`
只在别处使用）。注意这条命令按派单字面执行，是 **debug（unoptimized+debuginfo）** 构建；
R04 崩溃矩阵的 6 个边界 × ≥20 固定种子在两次运行内都实跑（无 `#[ignore]`、无跳过）。

### 10.4 R01 峰值 RSS 证据（只取测试自身打印的 VmHWM）

规定命令默认会**捕获**通过用例的 stdout，10.2 的日志里因此看不到 `EVIDENCE` 行。为拿到
测试自己打印的数字，用同一份构建、同一套阈值与断言补跑单用例并加 `--nocapture`
（`--exact` 过滤，`9 filtered out`）；**没有改动任何断言、阈值、种子或数据量**。

`cargo test --release --test v1_storage_acceptance -- --nocapture r01_larger_than_memory_bounded_buffer_pool --exact`

| 次 | 退出码 | 结果行 | 峰值 RSS（KiB） | 父进程采样数 | 子进程自报 VmHWM（KiB） |
|---|---|---|---|---|---|
| A | **0** | `1 passed; 0 failed; 0 ignored; … finished in 48.39s` | **45056** | 2873 | 45056 |
| B | **0** | `1 passed; 0 failed; 0 ignored; … finished in 48.61s` | **45816** | 2896 | 44476 |
| C | **0** | `1 passed; 0 failed; 0 ignored; … finished in 48.82s` | **45796** | 2897 | 44712 |

`EVIDENCE` 原文（样本 A / 样本 C，未删减；样本 B 仅 `peak_rss_kib`、`samples`、
`child_self_reported_kib` 三个字段不同）：

```
EVIDENCE R01 generated sql_file=273329047 bytes payload=270000000 bytes batches=900
EVIDENCE R01 rows=180000 user_payload=270000000 data.gdb=741937152 wal_segments=4 wal_total=53872500 pool=8MiB batches=900 keyset_pages=91 max_pages_read_per_page=179629 total_pages_read=8173395 peak_rss_kib=45056 (limit 131072 KiB, ratio 0.34) samples=2873 child_self_reported_kib=45056
```

- **结论：R01 峰值 RSS 3 次全在阈值内**——最大 45816 KiB < 上限 **131072 KiB**，
  余量 85256 KiB（ratio 0.35，即阈值的 35%）；样本数 2873 / 2896 / 2897，均远大于用例
  自身要求的 ≥ 20（`tests/v1_storage_acceptance.rs:1526`）。
- 载荷量未被下调：`payload=270000000` 字节 ≥ 冻结的 256 MiB 下限，缓冲池仍为 8 MiB
  （`pool=8MiB`），`data.gdb=741937152` 字节 ≫ 池容量，即数据确实不常驻内存。
- 这个数字的**唯一来源**是测试进程打印的 `VmHWM`：父进程按 10 ms 轮询
  `/proc/<子进程 pid>/status:VmHWM`，与子进程自读值取较大者（`read_vm_hwm_kib`，
  `tests/v1_storage_acceptance.rs:1004`/`:1192`/`:1260`）。本 Agent 未用文件工具或 shell
  读取 `/proc`、`/sys` 或任何工作区外路径来产生、补齐或核对这条内存证据。
- 10.2 两次完整跑同样通过了 R01 内部的 `peak_rss_kib < 131072` 断言（`tests/v1_storage_acceptance.rs:1530-1531`），故阈值
  在完整套件里也成立；只是 stdout 被捕获，具体数字未打印——按“只取测试自身打印值”的
  要求，本节只引用上表 A/B/C 三次 `--nocapture` 打印的原文。

### 10.5 与评审基线的差异（如实记录，未掩盖）

| 项 | 评审基线 | 本轮实测 | 差异原因 |
|---|---|---|---|
| `cargo test --release --test v1_storage_acceptance` | 9 passed | **10 passed / 0 failed / 0 ignored，exit 0** | 提交 `5920e6d`（QA-02 修复）**新增** 1 个用例 `r02_sql_quote_single_quotes_roundtrip_and_restart`；未删除、未 `#[ignore]`、未弱化任何既有用例。构成：本文件 `#[test]` 由 7（`git show 7f0bb1c:tests/v1_storage_acceptance.rs`）增至 8（HEAD），另加 `#[path = "v1_recovery.rs"] mod r04_recovery;`（`tests/v1_storage_acceptance.rs:3622`）带入的 2 个非 failpoint 用例 → 7+2=9 变 8+2=10 |
| `cargo test --test v1_recovery --features failpoints` | 3 passed | **3 passed / 0 failed / 0 ignored，exit 0** | 与基线一致 |
| R01 峰值 RSS | < 131072 KiB | 45056 / 45816 / 45796 KiB（3 次） | 一致，未越界 |

即：**唯一偏离是用例数 +1，方向更严（多做一项检查），不是少做**。两条命令仍满足
「exit 0、0 failed、0 ignored」。

### 10.6 未断言之事与残留限制

1. **本节不是“R01–R16 产品验收通过”的声明。** `spec/v1/acceptance-map.md` 与
   `spec/v1/independent-acceptance.md` 的状态列由控制器 / 编排器填写，本轮未改动冻结文件；
   R01 在冻结表里仍为「未验证」。
2. **R01 子进程载体仍与冻结字面入口不同**：`src/bin/v1_load.rs` 不存在，实际载体是测试
   二进制自重执行的 `acc_bulk_child`（`tests/v1_storage_acceptance.rs:1397`）。逐条论证与
   口径更严的理由见 [`v1-storage.md`](v1-storage.md) 第 11 节，本轮未改动，遗留待控制器裁决。
3. **进程中断 ≠ 真实掉电**：R04 用 failpoint `abort()`，page cache 仍存活
   （`tests/v1_storage_acceptance.rs` 文件头、`docs/release-v0.1.md` 第 6 节同一口径）。
4. 本节两条命令**只覆盖 R01/R02/R03/R04/R06 的存储与恢复验收入口**；R05、R07–R16 的独立
   验收不在本任务范围，`spec/PRODUCT_REQUIREMENTS_V1.md` 的 R01–R16 一条未删、未改号、
   未标记不适用。
5. 复现：`git checkout task/e347b53e61a2` 后依次执行
   `cargo test --release --test v1_storage_acceptance`（预期 exit 0、10 passed、0 failed、
   0 ignored，约 5.8 分钟）、`cargo test --test v1_recovery --features failpoints`
   （预期 exit 0、3 passed，约 48 秒）、以及 10.4 的 `--nocapture` 单用例命令读取
   `EVIDENCE R01` 行。测试自身在 `std::env::temp_dir()` 下建临时库目录并在用例结束时
   `remove_dir_all`；仓库工作树执行前后均无数据目录残留（`git status` 干净）。
6. 环境观察的坦白记录：本轮开头为确认磁盘与内存余量执行过 `df -h / /tmp`、`free -m`、
   `nproc` 这类通用系统命令（`free` 内部会读 `/proc/meminfo`）。它们只用于确认“跑得动
   270 MiB 载荷”的机器前提，**没有**参与、也没有被用来替代 10.4 的 R01 内存证据；
   如需严格零外部读取口径，可忽略该行，R01 数字仍只来自测试打印的 VmHWM。
