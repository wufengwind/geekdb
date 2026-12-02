# v1 SQL 语义与查询处理契约(冻结)

依据:R07–R11、R13。源码:`src/v1/ast.rs`(架构师已定义)、`src/v1/parser.rs`、
`src/v1/binder.rs`(常规岗位)、`src/v1/catalog_v1.rs`(常规)、`src/v1/planner.rs`、
`src/v1/executor.rs`(核心)。类型/NULL/三值逻辑继承 v0.1 semantics.md 第 3 节,
本文件只写增量与差异;冲突处以本文件为准。

## 1. 语法(EBNF,v1 全量)

```
script        := statement*
statement     := (ddl | insert | select | update | delete | txn | explain | checkpoint) ";"?
ddl           := create_table | drop_table | create_index | drop_index
create_table  := CREATE TABLE ident "(" column_def ("," column_def)* ")"
column_def    := ident type_name col_constraint*
col_constraint:= PRIMARY KEY | NOT NULL | UNIQUE | CHECK "(" expr ")"
               | REFERENCES ident "(" ident ")"
type_name     := BIGINT | BOOLEAN | TEXT
drop_table    := DROP TABLE ident
create_index  := CREATE [UNIQUE] INDEX ident ON ident "(" ident ")"
drop_index    := DROP INDEX ident
insert        := INSERT INTO ident ["(" ident ("," ident)* ")"]
                 VALUES "(" expr ("," expr)* ")" ("," "(" expr ("," expr)* ")")*
select        := SELECT [DISTINCT] select_item ("," select_item)*
                 FROM table_ref (join_clause)*
                 [WHERE expr] [GROUP BY expr ("," expr)*] [HAVING expr]
                 [ORDER BY order_item ("," order_item)*]
                 [LIMIT expr [OFFSET expr]]
select_item   := "*" | ident "." "*" | expr [AS ident]
table_ref     := ident [AS ident]
join_clause   := [INNER | LEFT [OUTER]] JOIN table_ref ON expr
order_item    := expr [ASC | DESC]
update        := UPDATE ident SET ident "=" expr ("," ident "=" expr)* [WHERE expr]
delete        := DELETE FROM ident [WHERE expr]
txn           := BEGIN | BEGIN READ | COMMIT | ROLLBACK
explain       := EXPLAIN statement          -- 不含 EXPLAIN 嵌套
checkpoint    := CHECKPOINT
expr          := or_expr
or_expr       := and_expr (OR and_expr)*
and_expr      := not_expr (AND not_expr)*
not_expr      := NOT not_expr | predicate
predicate     := additive [IS [NOT] NULL
                          | [NOT] IN "(" (expr ("," expr)* | select) ")"
                          | cmp_op additive]
additive      := multiplicative (("+" | "-") multiplicative)*
multiplicative:= unary (("*" | "/" | "%") unary)*
unary         := ("-" | "+") unary | primary
primary       := literal | "?" | column_ref | "(" expr ")" | "(" select ")"
               | EXISTS "(" select ")" | agg_call
column_ref    := [ident "."] ident
agg_call      := (COUNT | SUM | AVG | MIN | MAX) "(" ["DISTINCT"] ("*" | expr) ")"
cmp_op        := "=" | "!=" | "<>" | "<" | "<=" | ">" | ">="
literal       := integer | string | TRUE | FALSE | NULL
```

- 词法沿用 v0.1(关键字/标识符大小写不敏感、标识符规范化小写、`''` 转义、`--` 注释、
  `<>`≡`!=`);新增保留字:DROP INDEX ON UNIQUE CHECK REFERENCES AS INNER LEFT OUTER
  JOIN GROUP BY HAVING ORDER ASC DESC LIMIT OFFSET DISTINCT COUNT SUM AVG MIN MAX
  EXPLAIN EXISTS IN READ CHECKPOINT。
- `?` 为位置参数占位符,按出现顺序 1 起编号;`COUNT(*)` 的 `*` 仅在聚合参数位置合法。
- 优先级(低→高):OR < AND < NOT < 比较/IS NULL/IN < + - < * / % < 一元 - +。
- 负号为一元运算 `UnaryOp::Neg`(不再折叠进字面量);整数字面量溢出 i64 报 `Syntax`。
- parser 签名:`pub fn parse(sql: &str) -> Result<Statement>`、
  `pub fn parse_script(sql: &str) -> Result<Vec<Statement>>`(批式契约同 v0.1:
  任一语法错误 → 整份拒绝、零执行)。元数检查(INSERT 列/值个数、重复列名、
  OFFSET 无 LIMIT、EXPLAIN 嵌套)在 parser 报 `Syntax`。

## 2. AST

完整定义见 `src/v1/ast.rs`(本轮已冻结为可编译纯数据类型):Statement/SelectStmt/
SelectItem/TableRef/Join/JoinKind/OrderItem/ColumnDefV1/ReferenceDef/Expr/BinaryOp
(含 Add/Sub/Mul/Div/Mod)/UnaryOp(Not/Neg)/AggFunc/AssignmentV1。
`Expr::Param(usize)` 为 1 起位置参数;`Expr::Column{qualifier,name}` 支持限定名。

## 3. binder(src/v1/binder.rs)

```rust
pub struct OutputColumn { pub label: String, pub data_type: Option<DataType> }
pub struct BoundStatement { pub output: Vec<OutputColumn>, pub param_count: usize,
                            pub kind: BoundKind }
pub enum BoundKind { Query(BoundQuery), Insert{..}, Update{..}, Delete{..},
                     CreateTable(TableDef), DropTable{..}, CreateIndex{..}, DropIndex{..},
                     Begin, BeginRead, Commit, Rollback, Explain(Box<BoundStatement>), Checkpoint }
pub struct BoundQuery { /* sources/projection/filter/group_by/having/order_by/
                           limit/offset/distinct/subqueries,见 src/v1/binder.rs */ }
pub enum BoundExpr { /* 列解析为 (source 下标,列下标);子查询以 id 引用
                        BoundQuery.subqueries;见 src/v1/binder.rs */ }
pub fn bind(stmt: &Statement, catalog: &CatalogCache) -> Result<BoundStatement>;
```

职责(冻结):
1. 名字解析:表/别名/列 → 槽位;未知表 `UnknownTable`、未知列 `UnknownColumn`、
   未限定且多表同名 `AmbiguousColumn`;输出 label:有 AS 用别名,否则列名/表达式文本
   (小写);`*` 按 FROM/JOIN 顺序展开,允许重复 label(表达式里必须用限定名消歧)。
2. 类型检查:继承 v0.1 规则;算术仅 BIGINT(BOOLEAN/TEXT 参与 → `TypeMismatch`);
   聚合参数类型见第 4 节;INSERT/UPDATE 字面量与列类型不符 → `TypeMismatch`
   (参数与非常量表达式在执行期检查)。
3. 参数计数与编号;DDL 中出现参数 → `Syntax`。
4. 子查询:非相关校验——子查询内引用外层任何列 → `Unsupported("correlated subquery")`
   (R10 明确拒绝);标量子查询输出必须单列(多列 → `InvalidOperation`)。
5. 分组校验:有 GROUP BY 或聚合时,SELECT/HAVING/ORDER BY 中裸列必须与某个
   GROUP BY 表达式结构一致或位于聚合内,否则 `GroupByViolation`。
6. VALUES 行内子查询 → `Unsupported`;LIMIT/OFFSET 必须可求值为非负 BIGINT
   (执行期校验,NULL/负数/非整数 → `InvalidOperation`)。

## 4. 执行语义(冻结)

### 4.1 表达式与算术
- 比较/AND/OR/NOT/IS NULL:完全沿用 v0.1 三值逻辑与类型规则
  (BOOLEAN 的 `< <= > >=` 仍报 `InvalidOperation`)。
- `+ - * / %`:仅 BIGINT;NULL  operand → NULL;溢出 → `NumericOverflow`;
  `/`、`%` 右操作数 0 → `DivisionByZero`;`Neg(i64::MIN)` → `NumericOverflow`。
- WHERE/ON/HAVING 命中判定:仅 `Boolean(true)`(同 v0.1 is_true)。

### 4.2 JOIN(R08)
- INNER/LEFT JOIN,左深、按书写顺序;ON 三值判定,仅 true 匹配。
- LEFT:右表无匹配 → 右表所有列补 NULL;WHERE 在连接之后求值
  (对补 NULL 行的右表列谓词按三值逻辑自然过滤)。
- 至少支持三表联结;别名贯穿 ON/WHERE/投影;重复列名用 `alias.col` 消歧。
- 无 ORDER BY 时连接/分组结果行序**不保证**(文档写明;R13 差分按排序比较)。

### 4.3 聚合与分组(R09)
- COUNT(*) 计行;COUNT(expr) 计非 NULL;SUM/AVG/MIN/MAX 忽略 NULL。
- 空集:COUNT → 0;SUM/AVG/MIN/MAX → NULL。无 GROUP BY 但有聚合 → 全表一组,
  空表也返回一行。
- 返回类型:COUNT/SUM/AVG → BIGINT;MIN/MAX → 参数类型。
  **AVG = trunc(SUM/COUNT) 向零取整**(无浮点类型;与 SQLite 的 REAL 不同,列入规避清单)。
- SUM 溢出 → `NumericOverflow`(语句原子回滚)。
- GROUP BY 按值相等分组,NULL 与 NULL 同组;HAVING 逐组三值判定。
- 聚合内 DISTINCT:按值去重(NULL 不计入 SUM/AVG/COUNT(expr))。
- MIN/MAX/ORDER BY 使用全序:Null < False < True < BigInt(数值) < Text(字节序),
  与 keycode 一致;ORDER BY 多列字典序,ASC 默认,NULL ASC 最先/DESC 最后。
  排序允许 BOOLEAN(排序不是比较运算,不触发 InvalidOperation)。
- DISTINCT:对投影整行按值去重(NULL 视为相等)。
- LIMIT/OFFSET:非负 BIGINT;OFFSET 跳过前 n 行;LIMIT 0 → 空结果。

### 4.4 子查询(R10)
- 标量非相关:0 行 → NULL;>1 行 → `InvalidOperation`;执行前一次性物化。
- IN (subquery):子查询单列; operand 为 NULL → NULL(空集 → false);
  无匹配且集合含 NULL → NULL;否则 false/true。NOT IN 取三值否定。
- EXISTS:≥1 行 → true,否则 false;NOT EXISTS 取反。
- 相关子查询一律 `Unsupported`(binder 期拒绝,不执行)。

### 4.5 参数(R10/R12)
- `?` 按序绑定 `&[Value]`;个数不符 → `ParameterCount{expected,found}`;
  类型不符 → `TypeMismatch`;参数可用于表达式、VALUES、LIMIT/OFFSET。
- 每次 execute 使用当次绑定值;prepare 不缓存参数值。

### 4.6 写语句与约束(R07)
- INSERT 多行:逐行校验(类型/NOT NULL/PK/UNIQUE/CHECK/FK),整条语句原子
  (undo 前像);任一行失败 → 全部回滚,事务保持活动。
- UPDATE:赋值表达式按修改前行求值;WHERE 每行一次、用修改前值;
  affected = 命中行数;先收集命中行键再应用(避免 Halloween);
  修改 PK/UNIQUE/FK 列重新检查约束并维护索引(旧条目删、新条目插)。
- DELETE:维护全部索引;FK 被引用时拒绝(见下)。
- CHECK:求值为 `Boolean(false)` 才违反(NULL 通过,与 SQLite 一致);
  违反 → `CheckViolation{table, expr}`。
- UNIQUE:允许多个 NULL(NULL 不建索引条目);非 NULL 重复 →
  `UniqueViolation{table, index, key}`;PK 重复仍报 `PrimaryKeyViolation`。
- 外键(仅 RESTRICT、立即检查):父列必须是 PK 或 UNIQUE(DDL 期校验,否则
  `InvalidSchema`);子表插入/更新非 NULL FK 值 → 父行必须存在;
  父表删除/更新被引用键 → 存在引用子行即拒绝;违反 →
  `ForeignKeyViolation{table, column, parent}`。NULL FK 恒通过;允许自引用。
- DROP TABLE:先释放行树/索引树/溢出链页(free_tree),再删 catalog 条目;
  被其他表 FK 引用 → `ForeignKeyViolation`。DROP INDEX:未知名字 `UnknownIndex`;
  释放索引树页。CREATE INDEX:扫描既有行建树,发现重复 → `UniqueViolation`
  且整条 DDL 原子回滚。DDL 可在写事务内执行并随事务提交/回滚。

## 5. catalog_v1(src/v1/catalog_v1.rs)

```rust
#[derive(Serialize, Deserialize)]
pub struct TableDef {
    pub name: String, pub table_id: u64,
    pub columns: Vec<ColumnSpec>, pub pk_column: Option<usize>,
    pub row_root: PageId, pub next_rowid: i64,
    pub indexes: Vec<IndexDef>, pub foreign_keys: Vec<ForeignKeyDef>,
}
pub struct ColumnSpec { pub name: String, pub data_type: DataType, pub nullable: bool,
                        pub primary_key: bool, pub unique: bool, pub check_sql: Option<String> }
pub struct IndexDef { pub name: String, pub column: usize, pub unique: bool, pub root: PageId }
pub struct ForeignKeyDef { pub column: usize, pub parent_table: String, pub parent_column: String }
pub struct CatalogCache { /* BTreeMap<String, TableDef> + 索引名→表名 */ }
impl CatalogCache {
    pub fn load(pool: &SharedPool, catalog_root: PageId) -> Result<CatalogCache>;
    pub fn get(&self, name: &str) -> Option<&TableDef>;
    // DDL 原语在写事务内调用,经 btree+undo 修改 catalog 树并更新 Meta:
    pub fn create_table(&mut self, pool: &mut BufferPool, meta: &mut Meta,
                        def: TableDef, owner: TxnId, undo: &mut UndoLog) -> Result<()>;
    pub fn drop_table(&mut self, ...) -> Result<()>;
    pub fn create_index(&mut self, ...) -> Result<()>;
    pub fn drop_index(&mut self, ...) -> Result<()>;
    pub fn persist_table(&mut self, ...) -> Result<()>;  // 行根/next_rowid 变更写回
}
```

- catalog 树:键 = `encode_key([Text(表名)])`,值 = `serde_json(TableDef)`;
  根在 meta.catalog_root。**catalog 变更就是普通脏页**,随增量 WAL 提交(R03)。
- CHECK 以 SQL 文本存储,DDL 时 parse+bind 校验合法性,运行期用缓存的绑定表达式。
- 索引名全库唯一;索引键:非唯一 = `encode_key([列值]) ++ row_key`,值空;
  唯一 = `encode_key([列值])`,值 = row_key;NULL 不建唯一索引条目。
  row_key = PK 编码或 rowid 编码。索引回表:取 row_key 查行树。
- Meta 读写助手(`Meta` 结构 + read_meta/write_meta)在 pager.rs,字段见
  storage-format.md 第 3.1 节;DDL/分配经 undo.capture 修改 meta 页。
- CatalogCache 在 open/恢复后 load;DDL 提交时发布;排他闩保证无并发修改。

## 6. planner(src/v1/planner.rs,核心)

```rust
pub enum Plan {
    Scan { table: String, alias: Option<String>, columns: Vec<usize> },
    IndexScan { table: String, index: IndexChoice, range: KeyRange, columns: Vec<usize> },
    Filter { input: Box<Plan>, predicate: BoundExpr },
    Project { input: Box<Plan>, exprs: Vec<BoundExpr> },
    Join { kind: JoinKind, left: Box<Plan>, right: Box<Plan>, on: BoundExpr },
    Sort { input: Box<Plan>, keys: Vec<(BoundExpr, bool)> },
    Aggregate { input: Box<Plan>, group_by: Vec<BoundExpr>, aggs: Vec<AggSpec>,
                having: Option<BoundExpr> },
    Distinct { input: Box<Plan> },
    Limit { input: Box<Plan>, limit: u64, offset: u64 },
}
pub enum IndexChoice { PrimaryKey, Secondary(String) }
pub struct KeyRange { pub start: Bound<Vec<u8>>, pub end: Bound<Vec<u8>> }
pub fn plan(bound: &BoundStatement, catalog: &CatalogCache) -> Result<Plan>;
pub fn explain(plan: &Plan) -> String;   // 确定性多行文本,每算子一行,缩进表层级
```

规则(冻结,R11):
1. 谓词下推:WHERE 合取项下推到只引用单表的最深位置;连接 ON 保留在 Join。
2. 索引选择:PK 等值 → IndexScan 点查;PK 比较范围 → 键范围;二级索引列等值 →
   该索引扫描+回表;优先级 PK > 唯一二级 > 非唯一二级;无可用索引 → Scan。
   EXPLAIN 必须显示所选访问路径与索引名。
3. 投影下推:Scan/IndexScan 携带所需列集合,中间结果只携带下游需要的列。
4. 连接顺序 = 书写顺序(左深),v1 不做连接重排(文档写明)。
5. Aggregate 用哈希分组;Sort 为内存排序(ORDER BY/DISTINCT 可借助排序);
   v1 排序/分组不 spill 到磁盘(已知限制,文档写明)。
6. EXPLAIN 只生成计划文本,不执行、不改变状态;算子名固定:
   Scan/IndexScan/Filter/Project/Join/Sort/Aggregate/Distinct/Limit。

## 7. executor(src/v1/executor.rs,核心)与统计

```rust
// stats.rs
pub struct ExecStats { pub pages_read: u64, pub rows_visited: u64, pub rows_returned: u64 }
// executor.rs
pub enum OutcomeKind { Select, Insert, Update, Delete, CreateTable, DropTable,
                       CreateIndex, DropIndex, Begin, BeginRead, Commit, Rollback,
                       Explain, Checkpoint }
pub struct ExecOutcome { pub kind: OutcomeKind, pub columns: Vec<OutputColumn>,
                         pub rows: Vec<Row>, pub affected: u64,
                         pub stats: ExecStats, pub explain: Option<String> }
pub fn execute(bound: &BoundStatement, plan: &Plan, ctx: &mut ExecContext) -> Result<ExecOutcome>;
pub struct Rows<'s> { /* 流式;持有会话共享闩直到耗尽/丢弃 */ }
impl Iterator for Rows<'_> { type Item = Result<Row>; }
impl Rows<'_> { pub fn columns(&self) -> &[OutputColumn]; pub fn stats(&self) -> ExecStats; }
```

- 火山模型:内部算子 `next() -> Result<Option<Row>>`;流式 Rows 逐行拉取,
  不预先物化全结果(R12);`execute` 对 SELECT 物化(兼容 CLI),`query` 流式。
- 统计口径(R02/R11/R15 统一):pages_read = 本语句 btree/executor 发起的
  fetch/fetch_new 次数(逻辑页访问);rows_visited = 扫描/连接检查的行数;
  rows_returned = 输出行数。每语句独立计数,与并发无关。
- 写路径:约束检查 → btree 修改(经 undo)→ 索引维护 → affected 计数;
  错误 → session.rollback_statement。
- 子查询物化在语句开始时一次完成,结果供表达式求值复用。

## 8. 方言差异规避清单(R13 差分依据,冻结)

差分生成器必须规避或归一化以下差异;清单随测试保存,不得为通过而扩大规避范围:

| # | 差异 | GeekDB | SQLite | 处理 |
|---|---|---|---|---|
| D1 | AVG 返回类型 | BIGINT 向零取整 | REAL | 差分对 sqlite AVG 结果同法取整后比较 |
| D2 | 除零 | DivisionByZero 错误 | NULL | 生成器排除除零,或映射错误类别 |
| D3 | BOOLEAN 序比较 | InvalidOperation | 按 0/1 比较 | 生成器排除 |
| D4 | GROUP BY 裸列 | GroupByViolation | 任取一行 | 生成器排除 |
| D5 | 类型亲和 | 严格类型,无隐式转换 | 亲和转换 | 只生成类型正确 SQL |
| D6 | 整数溢出 | NumericOverflow | 提升 REAL | 生成器限制 operand 范围 |
| D7 | 标识符/label 大小写 | 一律小写 | 保留原样 | 比较前 label 归一化小写 |
| D8 | 无 ORDER BY 行序 | 不保证 | 不保证 | 差分两侧排序后比较 |
| D9 | LIKE/||/字符串函数 | 不支持 | 支持 | 生成器排除 |
| D10 | CHECK NULL | 通过 | 通过 | 一致,无需规避 |

错误类别映射(差分比较类别而非消息):
`Ok(rows)` / `Syntax`↔sqlite3 语法 OperationalError / `Constraint`↔IntegrityError
(PK/UNIQUE/NOT NULL/CHECK/FK)/ `Type`↔OperationalError(类型)/ `Unsupported`↔生成器
不应产生 / 其余 OperationalError 按消息归入 `Other` 并记录人工复核。

定向测试:`cargo test --test v1_parser --test v1_binder --test v1_catalog
--test v1_query --test v1_join --test v1_aggregate --test v1_subquery --test v1_explain`。