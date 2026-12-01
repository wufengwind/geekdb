# GeekDB v0.1 接口契约 (interfaces.md)

语义规则见 `spec/semantics.md`。本文件固定模块职责、公共类型、函数签名、调用关系、
WAL 字节格式、各岗位文件写入范围与定向测试入口。签名以本文件与 `src/` 骨架为准;
实现不得擅改公共签名,变更流程见第 9 节。

## 1. 模块职责与调用关系

| 模块 | 文件 | 职责 | 负责岗位 |
|---|---|---|---|
| facade | src/lib.rs | `Database` 公共 API、re-export | ARCH(ENGINE 接线) |
| value | src/value.rs | `DataType`、`Value` 及纯辅助函数 | ARCH |
| catalog | src/catalog.rs | `Row/Column/Schema/Table/Catalog` 数据结构与纯查找 | ARCH |
| ast | src/ast.rs | 语句与表达式 AST | ARCH |
| error | src/error.rs | `DbError`、`Result` | ARCH |
| parser | src/parser.rs | tokenizer、单语句/脚本解析 | SQL |
| storage | src/storage.rs | schema/行/主键约束、表级变更原语 | STORE |
| wal | src/wal.rs | 帧编码、追加同步、恢复 | WAL |
| engine | src/engine.rs | 表达式求值、语句执行、事务与提交 | ENGINE |
| cli | src/main.rs | 参数、输入、输出 | CLI |

调用关系(固定):

```
CLI(main) ─> Database::execute / execute_script
              ├─> parser::parse / parse_script ─> Statement
              └─> Engine::execute
                    ├─ Begin/Commit/Rollback ─> Engine::{begin,commit,rollback}
                    │        └─ commit ─> Engine::persist ─> Wal::append_commit ─> encode_frame
                    ├─ Select ─> engine::select ─> engine::eval ─> engine::is_true
                    └─ 变更 ─> Engine::execute_mutation
                             ├─ engine::apply_mutation ─> storage(Catalog/Table 约束原语)
                             └─ 自动提交 ─> Engine::persist ─> Wal::append_commit
Database::open ─> Engine::open ─> fs::create_dir_all ─> wal::recover ─> Wal::open
```

约束:parser 不依赖 storage/wal/engine;storage 不依赖 parser/wal/engine;
wal 只依赖 catalog/value/error;engine 组合全部模块。不引入泛型框架或插件系统。

## 2. 文件写入范围

| 岗位 | 允许写入 | 禁止改动 |
|---|---|---|
| SQL | src/parser.rs(可拆 src/parser/ 子模块)、tests/sql_parser.rs | ast/value/catalog/error 的公共定义 |
| STORE | src/storage.rs、tests/storage.rs | catalog.rs 字段定义、ast、wal |
| WAL | src/wal.rs、tests/wal.rs | catalog/value 的 serde 结构 |
| ENGINE | src/engine.rs、src/lib.rs(仅接线)、tests/engine.rs、tests/transactions.rs | parser/storage/wal 内部实现 |
| CLI | src/main.rs、tests/cli.rs | lib 公共 API |
| QA | tests/acceptance_sql.rs、tests/acceptance_recovery.rs(新增) | 任何 src/ |

依赖顺序:ARCH → (SQL ∥ STORE) → WAL → ENGINE → CLI → QA。各任务从最新 main 开独立分支。

## 3. 公共类型(已固定,见对应源文件)

```rust
// value.rs
pub enum DataType { BigInt, Boolean, Text }            // serde, Copy, Eq, Hash
pub enum Value { Null, BigInt(i64), Boolean(bool), Text(String) }  // serde, Eq, Hash
impl Value { pub fn is_null(&self) -> bool; pub fn data_type(&self) -> Option<DataType>; } // 已实现

// catalog.rs
pub type Row = Vec<Value>;
pub struct Column { pub name: String, pub data_type: DataType, pub nullable: bool, pub primary_key: bool }
pub struct Schema { pub columns: Vec<Column> }
impl Schema { pub fn column_index(&self, name: &str) -> Option<usize>;   // 已实现
              pub fn pk_index(&self) -> Option<usize>; }                 // 已实现
pub struct Table { pub name: String, pub schema: Schema, pub rows: Vec<Row> }
pub struct Catalog { pub tables: BTreeMap<String, Table> }               // serde, Default
impl Catalog { pub fn new() -> Self; pub fn get(&self, name: &str) -> Option<&Table>;
               pub fn get_mut(&mut self, name: &str) -> Option<&mut Table>; } // 已实现

// ast.rs
pub struct ColumnDef { pub name: String, pub data_type: DataType, pub primary_key: bool, pub not_null: bool }
pub enum Projection { All, Columns(Vec<String>) }
pub struct Assignment { pub column: String, pub value: Value }
pub enum Statement {
    CreateTable { table: String, columns: Vec<ColumnDef> },
    Insert { table: String, columns: Option<Vec<String>>, values: Vec<Value> },
    Select { table: String, projection: Projection, filter: Option<Expr> },
    Update { table: String, assignments: Vec<Assignment>, filter: Option<Expr> },
    Delete { table: String, filter: Option<Expr> },
    Begin, Commit, Rollback,
}
pub enum Expr {
    Literal(Value),
    Column(String),
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr> },
    Unary { op: UnaryOp, operand: Box<Expr> },
    IsNull { operand: Box<Expr>, negated: bool },
}
pub enum BinaryOp { Eq, Ne, Lt, Le, Gt, Ge, And, Or }
pub enum UnaryOp { Not }

// wal.rs
pub type TxnId = u64;
pub struct CommitSnapshot { pub txn_id: TxnId, pub catalog: Catalog }    // serde
pub struct RecoveryOutcome { pub catalog: Catalog, pub next_txn_id: TxnId, pub truncated_bytes: u64 }

// engine.rs
pub enum ResultKind { Select, CreateTable, Insert, Update, Delete, Begin, Commit, Rollback }
pub struct QueryResult { pub kind: ResultKind, pub columns: Vec<String>, pub rows: Vec<Row>, pub affected: u64 }
```

标识符一律小写规范化(parser 负责);`Column.nullable` 对主键列恒为 false。
Catalog 用 `BTreeMap` 保证快照序列化顺序确定,从而校验和稳定。

## 4. 模块签名与实现契约

### 4.1 parser(SQL)

```rust
pub enum Token { Word(String), Int(i64), Text(String), LParen, RParen, Comma, Semi, Star,
                 Eq, Ne, Lt, Le, Gt, Ge, Eof }
pub fn tokenize(sql: &str) -> Result<Vec<Token>>;
pub fn parse(sql: &str) -> Result<Statement>;
pub fn parse_script(sql: &str) -> Result<Vec<Statement>>;
```

- `tokenize`:按 semantics.md 第 1 节;`Word` 保留原文,关键字判定在 parser 内大小写不敏感;
  输出以 `Eof` 结尾;非法字符/未闭合字符串/整数溢出报 `Syntax`。
- `parse`:恰好一条语句,允许一个结尾 `;`;空输入、多语句、尾随垃圾报 `Syntax`。
  负责结构元数检查:INSERT 列/值个数一致、列清单与赋值列不重复。
- `parse_script`:按 `;` 切分多条,整份解析;空脚本返回 `Ok(vec![])`。
  任一语句语法错误 → 整个调用返回 `Err(Syntax)`,不产出部分语句列表
  (`execute_script` 依赖此批式契约实现零执行,见 4.4)。
- 负整数折叠为 `Value::BigInt(负值)`;`<>`→`Ne`;`IS NOT NULL`→`IsNull{negated:true}`。
- 定向测试:`cargo test --test sql_parser`(建表/各语句/表达式优先级/字面量/错误用例)。

### 4.2 storage(STORE)

```rust
pub fn schema_from_defs(defs: &[ColumnDef]) -> Result<Schema>;
impl Schema { pub fn validate(&self) -> Result<()>; }
impl Table {
    pub fn new(name: String, schema: Schema) -> Result<Table>;
    pub fn validate_row(&self, row: &Row) -> Result<()>;
    pub fn insert(&mut self, row: Row) -> Result<()>;
    pub fn update_row(&mut self, index: usize, row: Row) -> Result<()>;
    pub fn delete_rows(&mut self, indices: &[usize]) -> Result<()>;
    pub fn find_by_pk(&self, key: &Value) -> Option<usize>;
}
impl Catalog { pub fn create_table(&mut self, name: &str, schema: Schema) -> Result<()>; }
```

- `schema_from_defs`:ColumnDef→Column,`nullable = !not_null && !primary_key`,随后 `validate`。
- `validate`:至少一列、列名唯一、至多一主键,否则 `InvalidSchema`。
- `validate_row`:长度、类型、NOT NULL(semantics.md 第 4 节);错误带表名/列名。
- `insert`:validate_row + 主键唯一 + 追加到 `rows` 尾部。
- `update_row`:validate_row + 主键唯一(排除 index 自身)+ 原位替换;index 越界报 `Internal`。
- `delete_rows`:按给定下标删除,保持其余行相对顺序;下标越界/重复报 `Internal`。
- `find_by_pk`:返回主键等于 key 的行下标;key 为 NULL 或无主键返回 None。
- `create_table`:重名报 `TableAlreadyExists`,validate 后插入。
- 存储原语不做语句级快照;原子性由 ENGINE 负责(第 7 节)。允许在 Table 内加私有索引字段,
  但不得改动公共字段。
- 定向测试:`cargo test --test storage`(类型/NOT NULL/主键唯一/更新自身排除/多行删除顺序)。

### 4.3 wal(WAL)

```rust
pub const WAL_VERSION: u16 = 1;
pub const FRAME_MAGIC: u32 = 0x4745_454B;
pub const FRAME_HEADER_LEN: usize = 22;
pub const FRAME_CHECKSUM_LEN: usize = 4;
pub const MIN_FRAME_LEN: usize = 26;
pub struct Wal { path: PathBuf /* 实现可加私有文件句柄 */ }
impl Wal {
    pub fn open(path: impl AsRef<Path>) -> Result<Wal>;      // 打开或创建,追加模式,不做恢复
    pub fn append_commit(&mut self, snapshot: &CommitSnapshot) -> Result<()>;
    pub fn path(&self) -> &Path;                              // 已实现
}
pub fn encode_frame(snapshot: &CommitSnapshot) -> Result<Vec<u8>>;
pub fn recover(path: impl AsRef<Path>) -> Result<RecoveryOutcome>;
// 已实现的格式原语(WAL 组合使用,固定算法/编码):
pub fn frame_checksum(bytes: &[u8]) -> u32;                 // crc32fast::hash
pub fn encode_payload(snapshot: &CommitSnapshot) -> Result<Vec<u8>>;  // serde_json
pub fn decode_payload(bytes: &[u8]) -> Result<CommitSnapshot>;        // serde_json
```

- `append_commit`:`encode_frame`→`write_all`→`flush`→`sync_all`;任一步 `Io` 错误原样上抛,
  由 ENGINE 置故障态。成功后文件偏移落在帧尾。
- `recover`:按 semantics.md 第 9 节与本文件第 5 节的固定判定顺序
  (头部可读时先做头部一致性校验,再判截尾);成功时把文件截断到最后一完整帧边界;
  文件不存在返回空状态。校验失败/头部一致性失败/中间损坏报 `WalCorrupted` 且不改动文件。
- 帧字节格式见第 5 节;payload 用已实现的 `encode_payload` / `decode_payload`
  (serde_json 序列化 `CommitSnapshot`),校验和用 `frame_checksum`。
- 定向测试:`cargo test --test wal`(编解码往返、校验和、截尾、中间损坏、版本/txn 校验)。

### 4.4 engine(ENGINE)与 facade

```rust
pub struct Engine { committed: Catalog, working: Catalog, active_txn: Option<TxnId>,
                    wal: Wal, next_txn_id: TxnId, faulted: bool }
impl Engine {
    pub fn open(data_dir: &Path) -> Result<Engine>;
    pub fn execute(&mut self, stmt: &Statement) -> Result<QueryResult>;
    pub fn in_transaction(&self) -> bool;   // 已实现
    pub fn is_faulted(&self) -> bool;       // 已实现
    fn begin(&mut self) -> Result<QueryResult>;
    fn commit(&mut self) -> Result<QueryResult>;
    fn rollback(&mut self) -> Result<QueryResult>;
    fn execute_mutation(&mut self, stmt: &Statement) -> Result<QueryResult>;
    fn persist(&mut self, txn_id: TxnId) -> Result<()>;
}
pub fn apply_mutation(stmt: &Statement, catalog: &mut Catalog) -> Result<u64>;
pub fn select(table: &str, projection: &Projection, filter: Option<&Expr>, catalog: &Catalog) -> Result<QueryResult>;
pub fn eval(expr: &Expr, row: &Row, schema: &Schema) -> Result<Value>;
pub fn is_true(value: &Value) -> bool;      // 已实现

// lib.rs
pub struct Database { engine: Engine }
impl Database {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Database>;   // 已接线
    pub fn execute(&mut self, sql: &str) -> Result<QueryResult>;   // 已接线:parse + execute
    pub fn execute_script(&mut self, sql: &str) -> Result<Vec<QueryResult>>; // 已接线
    pub fn in_transaction(&self) -> bool;
    pub fn is_faulted(&self) -> bool;
}
```

- `eval`:三值逻辑与类型规则见 semantics.md 第 3 节;返回 `Value`(逻辑未知返回 `Value::Null`)。
- `apply_mutation`:纯内存应用 CreateTable/Insert/Update/Delete 到给定 catalog,返回 affected;
  不做 IO、不做快照;传入其它语句报 `Internal`。
- `select`:扫描 `catalog` 中表,逐行 `eval` 过滤(`is_true` 命中),投影输出;未知表/列报错。
- `execute_mutation`:克隆 working→`apply_mutation`→出错恢复快照;事务内到此为止;
  自动提交则分配 txn_id 并 `persist`,persist 失败时 working 回退到语句前快照(第 7 节)。
- `persist`:`CommitSnapshot{txn_id, catalog: working.clone()}`→`wal.append_commit`→
  成功后 `committed = working.clone()`;`Io` 错误置 `faulted = true` 并上抛,不改 `committed`。
  调用方负责回退 `working`:自动提交语句回退到语句前快照,COMMIT 回退到 `committed`
  (第 7 节伪代码),保证故障态下 SELECT 仍只见最后已提交状态(semantics.md 第 6/10 节)。
- `execute_script` 语义(固定为批式,与 src/lib.rs 接线一致):先经 `parse_script`
  整份解析,任何位置的语法错误都在执行前检出,整个脚本零执行、零状态变化
  (semantics.md 第 6 节“解析错误不触及任何状态”);解析成功后才逐条执行,
  首错即停,之前成功的语句保持生效(不回滚)。不采用边解析边执行的增量语义。
- 定向测试:`cargo test --test engine --test transactions`。

## 5. WAL 帧字节格式(小端)

| 偏移 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 0 | frame_len | u32 | 整帧总字节数(含本字段),= 26 + payload_len |
| 4 | magic | u32 | 0x4745454B |
| 8 | version | u16 | = 1 |
| 10 | txn_id | u64 | 提交事务编号,严格递增 |
| 18 | payload_len | u32 | payload 字节数 |
| 22 | payload | bytes | serde_json(CommitSnapshot) |
| 22+payload_len | checksum | u32 | crc32fast(bytes[4 .. frame_len-4]) |

- 校验和覆盖 magic..payload(不含 frame_len 与 checksum 自身)。
- 解码一致性检查:frame_len == 26 + payload_len、magic、version、
  payload 内 txn_id == 头部 txn_id;任一不符报 `WalCorrupted`。
- 恢复判定(顺序固定,不得交换;与 semantics.md 第 9 节一致):
  1. 剩余字节 == 0:扫描正常结束。
  2. 剩余字节 < 22(`FRAME_HEADER_LEN`,头部不可读):物理截断,截尾忽略。
  3. 剩余字节 ≥ 22:先做头部一致性校验——magic、version、frame_len ≥ 26、
     frame_len == 26 + payload_len;任一不符报 `WalCorrupted`,打开失败,不改动文件。
     frame_len 不在校验和覆盖区内而 payload_len 在,单 bit 翻转 frame_len 必使
     交叉检查失败;此步必须先于第 4 步,否则损坏的长度会伪装成截断,
     静默丢弃已同步提交的事务(违反 semantics.md 第 9 节“不得用截断掩盖”)。
  4. 头部一致但剩余字节 < frame_len:物理截断(真实中途崩溃,文件是该帧的合法前缀),
     截尾忽略。剩余字节在 [22, 26) 且头部一致时也走本步(frame_len ≥ 26 > 剩余)。
  5. 剩余字节 ≥ frame_len:读取整帧,校验 checksum、解码 payload、
     payload 内 txn_id == 头部 txn_id、txn_id 严格递增;任一失败报 `WalCorrupted`,
     不改动文件;全部通过则应用快照,偏移前进 frame_len,继续扫描。
  仅第 2、4 步允许截尾;头部可读时的任何一致性/校验失败都必须报错,不得用截断掩盖。
- payload JSON 示例:

```json
{"txn_id":3,"catalog":{"tables":{"users":{"name":"users",
  "schema":{"columns":[{"name":"id","data_type":"BigInt","nullable":false,"primary_key":true}]},
  "rows":[[{"BigInt":1}]]}}}}
```

## 6. 错误类型(固定)

| 变体 | 触发 | 状态影响 |
|---|---|---|
| Syntax(String) | 词法/语法/元数错误、整数溢出 | 无 |
| UnknownTable(String) | 表不存在 | 无 |
| TableAlreadyExists(String) | 建表重名 | 无 |
| UnknownColumn(String) | 列不存在(含求值期列引用) | 语句回滚 |
| InvalidSchema(String) | 空表/重复列/多主键 | 无 |
| TypeMismatch{expected,found} | 值与列类型不符、运算类型不符 | 语句回滚 |
| NotNullViolation{table,column} | NOT NULL/主键列赋 NULL | 语句回滚 |
| PrimaryKeyViolation{table,key} | 主键重复 | 语句回滚 |
| InvalidOperation(String) | BOOLEAN 排序比较等 | 语句回滚 |
| TransactionAlreadyActive | 事务内 BEGIN | 无 |
| NoActiveTransaction | 无事务 COMMIT/ROLLBACK | 无 |
| DatabaseFaulted | 故障态下写入/BEGIN/COMMIT | 无 |
| WalCorrupted(String) | 恢复期校验/一致性失败 | open 失败 |
| Io(String) | WAL 写入/同步失败 | 置故障态 |
| Internal(String) | 不变量破坏 | 视调用点 |

`DbError` 实现 `Display`、`std::error::Error`、`From<std::io::Error>`(已实现)。

## 7. 执行流程契约(伪代码)

```
execute(stmt):
  if faulted && stmt 是变更/BEGIN/COMMIT: return DatabaseFaulted
  match stmt:
    Begin    -> begin()
    Commit   -> commit()
    Rollback -> rollback()
    Select   -> select(..., &working)
    变更      -> execute_mutation(stmt)

execute_mutation(stmt):
  before = working.clone()
  match apply_mutation(stmt, &mut working):
    Err(e) -> working = before; return Err(e)      // 事务内:事务保持活动
    Ok(n)  -> if active_txn.is_none():
                id = next_txn_id; next_txn_id += 1
                match persist(id):               // 失败已在 persist 内置故障态
                  Err(e) -> working = before; return Err(e)
                            // 回退到语句前快照,故障态 SELECT 只见已提交状态;
                            // next_txn_id 不回退(允许编号空洞,semantics.md 第 7 节)
                  Ok(()) -> ()
              return QueryResult{affected: n, ..}

commit():
  id = active_txn.ok_or(NoActiveTransaction)?
  match persist(id):                             // WAL 先行
    Err(e) -> working = committed.clone(); active_txn = None; return Err(e)
              // Io 失败:故障态已在 persist 内置位;回退到已提交状态并清除事务
    Ok(()) -> ()
  active_txn = None; return empty(Commit)

rollback():
  active_txn.ok_or(NoActiveTransaction)?
  working = committed.clone(); active_txn = None; return empty(Rollback)

open(data_dir):
  create_dir_all(data_dir)
  outcome = wal::recover(data_dir/geekdb.wal)
  wal = Wal::open(同一路径)
  Engine{ committed: outcome.catalog.clone(), working: outcome.catalog,
          next_txn_id: outcome.next_txn_id, .. }
```

## 8. 定向验证入口

| 岗位 | 命令 |
|---|---|
| ARCH | `cargo check --all-targets && cargo test --test skeleton` |
| SQL | `cargo test --test sql_parser` |
| STORE | `cargo test --test storage` |
| WAL | `cargo test --test wal` |
| ENGINE | `cargo test --test engine --test transactions` |
| CLI | `cargo test --test cli` |
| QA | `cargo test --test acceptance_sql --test acceptance_recovery` |

测试预期一律取自 semantics.md;禁止为通过而删减断言或忽略错误。

## 9. 接口变更流程

公共类型/签名需要变更时:提交理由、受影响调用点清单,经协调者确认后先改本文件与骨架,
再通知受影响岗位。各岗位不得在实现任务中私自修改他人模块的公共定义。