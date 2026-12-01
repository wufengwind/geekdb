# GeekDB v0.1 语义契约 (semantics.md)

本文件是 SQL、STORE、WAL、ENGINE、CLI、QA 各岗位的共同语义依据。接口签名与文件写入范围见
`spec/interfaces.md`。凡本文件与实现冲突,以本文件为准;需要变更语义时,先改本文件并通知协调者。

状态:ARCH 契约已固定;除标注“已实现”的纯类型辅助函数外,其余逻辑由各岗位按契约实现。

## 0. 范围与总原则

- 单机单进程,一次最多一个活动事务;全部数据驻留内存。
- 类型只有 `BIGINT`(i64)、`BOOLEAN`(bool)、`TEXT`(UTF-8 字符串),外加 `NULL`。
- 单列主键:非空且唯一;一张表至多一个主键列,也可以没有主键。
- 语句:CREATE TABLE、INSERT、SELECT、UPDATE、DELETE、BEGIN、COMMIT、ROLLBACK。
- 表达式:比较、AND、OR、NOT、IS NULL / IS NOT NULL,遵循 SQL 三值逻辑。
- 持久化:先写日志并同步,再更新可见内存状态,再返回成功。
- 不在 v0.1:JOIN、聚合、子查询、MVCC、网络、复制、分页存储、ORDER BY、LIMIT、算术运算、多行 INSERT。

## 1. 词法与标识符

- 关键字大小写不敏感;标识符大小写不敏感,解析后统一规范化为小写。
- 标识符文法:`[A-Za-z_][A-Za-z0-9_]*`。不支持引号标识符。
- 保留字(不能作为标识符):CREATE TABLE INSERT INTO VALUES SELECT FROM WHERE UPDATE SET
  DELETE BEGIN COMMIT ROLLBACK AND OR NOT IS NULL TRUE FALSE PRIMARY KEY BIGINT BOOLEAN TEXT。
- 整数字面量:十进制,可带前导负号,范围 `i64`;溢出报 `Syntax`。负号在 parser 折叠进字面量,
  AST 不引入一元负号运算。不支持十六进制、浮点、科学计数。
- 字符串字面量:单引号包裹,内部用两个连续单引号 `''` 表示一个单引号;不支持反斜杠转义。
- 布尔字面量:TRUE / FALSE。空值字面量:NULL。
- 注释:`--` 起至行尾;不支持块注释。
- 语句以 `;` 结束;`parse` 接受恰好一条语句(可带一个结尾 `;`),`parse_script` 接受多条。
- `<>` 与 `!=` 等价,均解析为 `BinaryOp::Ne`。

## 2. SQL 语法 (EBNF)

```
script        := statement*
statement     := (create_table | insert | select | update | delete | begin | commit | rollback) ";"?
create_table  := CREATE TABLE ident "(" column_def ("," column_def)* ")"
column_def    := ident type_name constraint*
constraint    := PRIMARY KEY | NOT NULL          -- 顺序不限,各至多出现一次
type_name     := BIGINT | BOOLEAN | TEXT
insert        := INSERT INTO ident ["(" ident ("," ident)* ")"] VALUES "(" literal ("," literal)* ")"
select        := SELECT ("*" | ident ("," ident)*) FROM ident [WHERE expr]
update        := UPDATE ident SET assignment ("," assignment)* [WHERE expr]
assignment    := ident "=" literal
delete        := DELETE FROM ident [WHERE expr]
begin         := BEGIN
commit        := COMMIT
rollback      := ROLLBACK
expr          := or_expr
or_expr       := and_expr (OR and_expr)*
and_expr      := not_expr (AND not_expr)*
not_expr      := NOT not_expr | predicate
predicate     := primary_expr [IS [NOT] NULL | cmp_op primary_expr]
primary_expr  := literal | ident | "(" expr ")"
cmp_op        := "=" | "!=" | "<>" | "<" | "<=" | ">" | ">="
literal       := integer | string | TRUE | FALSE | NULL
```

优先级(低到高):OR < AND < NOT < 比较 / IS NULL。`NOT a = b` 解析为 `NOT (a = b)`。
比较结果再参与 IS NULL 需用括号:`(a = b) IS NULL`。

### 语句语义

- CREATE TABLE:至少一列;列名唯一;至多一个 PRIMARY KEY。声明 PRIMARY KEY 的列隐式 NOT NULL
  (`Column.nullable = false`)。表名已存在报 `TableAlreadyExists`。
- INSERT:单行。省略列清单时按 schema 顺序提供全部列;给出列清单时列名唯一且必须存在于 schema,
  值的个数必须与列数一致(个数/重复列名错误由 parser 报 `Syntax`,未知列由 ENGINE 报 `UnknownColumn`)。
  v0.1 的 VALUES 只允许字面量(含 NULL),不允许表达式。
- SELECT:`*` 按 schema 顺序展开;投影列名必须存在,允许重复列名。WHERE 可选。
- UPDATE:赋值右值只允许字面量;同一列重复赋值报 `Syntax`。可更新主键列,但须满足约束。
- DELETE:删除 WHERE 匹配的所有行。
- BEGIN / COMMIT / ROLLBACK:见第 7 节。

## 3. 类型、NULL 与三值逻辑

- 无隐式类型转换。INSERT/UPDATE 的值类型必须与列类型一致;NULL 仅可赋给可空列。
- `Value::Null` 参与比较运算(`= != < <= > >=`)结果为 `NULL`(未知),不报错。
- 比较的类型规则:
  - `=` / `!=` 可用于 BIGINT、BOOLEAN、TEXT(两侧类型须一致,否则 `TypeMismatch`)。
  - `< <= > >=` 仅用于 BIGINT 与 TEXT;对 BOOLEAN 使用报 `InvalidOperation`。
  - BIGINT 按数值比较;TEXT 按字节序(Rust `String` 的 `Ord`)比较。
- AND / OR / NOT 的操作数须为 BOOLEAN 或 NULL;出现其它类型报 `TypeMismatch{expected: Boolean, ..}`。
- 三值逻辑真值表(NULL 记为 U):

  AND | T U F        OR | T U F        NOT
  ----+------        ---+------       -----
   T  | T U F         T | T T T        T -> F
   U  | U U F         U | T U U        F -> T
   F  | F F F         F | T U F        U -> U

- `IS NULL` / `IS NOT NULL` 对任意类型操作数都返回 BOOLEAN(绝不返回 NULL),不做类型检查。
- WHERE / UPDATE / DELETE 的过滤:仅当表达式求值为 `Boolean(true)` 时保留/命中该行;
  `Boolean(false)` 与 `NULL` 都视为不命中。判定辅助函数 `engine::is_true`(已实现)。
- 列引用在求值时按 schema 查下标;未知列报 `UnknownColumn`。

## 4. 约束与校验

- 行校验(`Table::validate_row`):长度等于列数;每个非 NULL 值类型与列一致;NOT NULL 列不得为 NULL。
  违反分别报 `TypeMismatch` / `NotNullViolation`。
- 主键唯一(`Table::insert` / `update_row`):主键值非 NULL 且不与已有行重复。
  `update_row` 排除被修改行自身。重复报 `PrimaryKeyViolation{table, key}`。
- schema 校验(`Schema::validate` / `schema_from_defs`):至少一列、列名唯一、至多一个主键。
  违反报 `InvalidSchema`。
- 约束检查在每次行级写入前执行。语句级原子性由 ENGINE 快照保证(第 6 节),因此存储原语
  可以“先检查后修改”,失败时由 ENGINE 丢弃整份快照。

## 5. 查询结果与行序

- `QueryResult { kind, columns, rows, affected }`:
  - SELECT:`columns` = 投影列名,`rows` = 结果行,`affected = 0`(行数用 `rows.len()`)。
  - INSERT / UPDATE / DELETE:`columns`、`rows` 为空,`affected` = 受影响行数。
  - CREATE TABLE / BEGIN / COMMIT / ROLLBACK:三者皆空/0。
- 行序:按物理插入顺序。UPDATE 原位替换不改变位置;DELETE 删除后保持其余行相对顺序。
  恢复后的快照保持同样顺序(`Vec<Row>`)。v0.1 无 ORDER BY,结果顺序即物理顺序。
- UPDATE / DELETE 的 WHERE 对每行只求值一次,使用该行修改前的值;按物理顺序逐行处理。
- UPDATE 的 `affected` = WHERE 命中行数(即使新值与旧值相同也计数)。

## 6. 错误语义与语句原子性

- 错误类型见 `src/error.rs` 与 interfaces.md 第 6 节。
- 语句原子性:任何变更语句(CREATE/INSERT/UPDATE/DELETE)若返回 `Err`,其可见状态或事务私有
  状态必须与执行前完全一致,包括自动提交时 WAL 写入/同步的 `Io` 失败。
  实现机制:ENGINE 在变更前克隆 `working` 快照,出错即恢复。
- 事务内语句错误:仅回滚该语句的修改,事务仍活动、可继续执行后续语句。
- 解析错误(`Syntax`):不触及任何状态。
- 事务控制错误:`BEGIN` 时已有活动事务报 `TransactionAlreadyActive`;`COMMIT`/`ROLLBACK`
  无活动事务报 `NoActiveTransaction`。两者都不改变状态。
- 故障态错误:同步失败后进入故障态,后续写入报 `DatabaseFaulted`(第 10 节)。
- `Internal` 仅用于不变量被破坏(理论上不应出现),不得用来吞掉真实错误。

## 7. 事务语义

- 自动提交:无活动事务时,每条变更语句自成隐式事务——分配 txn_id、应用到 working 克隆、
  写 WAL 并同步、成功后置 `committed = working`。
- BEGIN:分配并预留 txn_id,置活动事务;`working` 即可见 `committed` 的副本。
- 事务内读己之写:SELECT 读 `working`,可见未提交修改。
- 事务内变更:只改 `working`,不写 WAL;语句错误按第 6 节恢复快照,事务保持活动。
- COMMIT:将 `working` 的完整快照写 WAL 并同步;成功后 `committed = working`、清除活动事务。
  同步失败则进入故障态,`working` 回退到 `committed` 并丢弃该事务(见第 10 节)。
- ROLLBACK:`working = committed`,清除活动事务,不写任何 WAL 记录。
- txn_id 为 `u64`,在 BEGIN 或自动提交语句开始时分配并自增;回滚可留下编号空洞。
  WAL 中 txn_id 必须严格递增(允许空洞)。恢复后 `next_txn_id = 最后 txn_id + 1`。
- 崩溃语义:只有 COMMIT 帧进入 WAL。同步完成前崩溃→恢复后该事务不存在;
  同步完成后、响应前崩溃→恢复后该事务存在(允许)。

## 8. 日志与持久化语义

- 单文件追加日志 `data_dir/geekdb.wal`。提交顺序固定:编码帧→write_all→flush→sync_all→
  更新可见状态→返回成功。
- 每次提交写入完整 Catalog 快照(全量),不做增量。帧格式含长度、版本、事务编号、校验和,
  字节级定义见 interfaces.md 第 5 节。
- 校验和用 CRC-32(IEEE),固定辅助函数 `wal::frame_checksum`(已实现,内部 `crc32fast`);
  标准向量 `crc32fast::hash(b"123456789") == 0xCBF43926`。
- v0.1 不做 checkpoint / 压缩,日志随提交单调增长(已知限制)。

## 9. 恢复语义

`wal::recover` 顺序扫描帧,判定顺序固定(与 interfaces.md 第 5 节一致):

- 完整且校验通过的帧:应用其快照(全量,最后一帧生效),记录最大 txn_id。
- 物理截断仅限两种情形:剩余字节 < 22(头部不可读);或头部一致性校验通过但
  剩余字节 < 头部声明的 frame_len(文件是该帧的合法前缀,对应写帧中途崩溃)。
  此时忽略并截去残缺尾部,恢复成功,返回 `truncated_bytes`。
  截断后文件落在最后一完整帧边界,可继续追加。
- 剩余字节 ≥ 22(头部可读)时,必须先做头部一致性校验(magic、version、
  frame_len ≥ 26、frame_len == 26 + payload_len),再判截尾。frame_len 不在
  校验和覆盖区内,若先判“剩余 < frame_len”,长度损坏会被误判为物理截断,
  静默丢弃已同步提交的事务。
- 头部一致性失败、完整帧校验失败、版本不符、txn_id 非严格递增、或中间帧损坏:
  报 `WalCorrupted`,打开失败,不改动文件。此类错误不得静默忽略,也不得用截断掩盖。
- 空文件或无文件:返回空 Catalog,`next_txn_id = 1`。
- 恢复须区分“物理截断”与“损坏”:前者截断忽略,后者明确报错;
  头部可读时一致性校验优先于截尾判定。

QA-RECOVERY 关键中断点:
1. 写帧中途崩溃(部分字节,文件是帧的合法前缀)→ 截尾,先前提交完整。
2. write+sync 完成、应用前崩溃 → 帧完整,事务被恢复。
3. 应用后、响应前崩溃 → 同 2。
4. 完整帧比特翻转(含 frame_len 字段翻转致其大于文件剩余字节)→ 打开报
   `WalCorrupted`,不改动文件,不得判为截尾。
5. 中间帧损坏(即便后续帧完整)→ 打开报 `WalCorrupted`。

## 10. 故障态

- 触发:WAL 追加/同步过程中的任何 `Io` 错误。
- 效果:`faulted = true`;此后所有变更语句与 BEGIN/COMMIT 报 `DatabaseFaulted`。
  SELECT 仍可读最后可见的已提交状态:进入故障态时 `working` 必须回退
  (自动提交语句回语句前快照,COMMIT 回 `committed`,见 interfaces.md 第 7 节),
  不得让故障态 SELECT 读到未持久化的修改。COMMIT 同步失败会清除活动事务。
- v0.1 不自动解除故障;需重新打开数据库。

## 11. 验收映射

| 计划验收项 | 语义节 | 定向测试入口 |
|---|---|---|
| 建表/增删改查 | 2,5 | tests/engine.rs |
| NULL/主键/类型/语句原子性 | 3,4,6 | tests/storage.rs, tests/engine.rs |
| 回滚/提交/自动提交/读己之写 | 7 | tests/transactions.rs |
| 重启恢复、未提交不恢复 | 9 | tests/recovery.rs |
| 写中/同步后/响应前中断 | 9 | tests/recovery.rs |
| 截尾后可续写再恢复、完整帧损坏报错 | 9 | tests/wal.rs, tests/recovery.rs |