# QA-SQL 验收记录（`tests/acceptance_sql.rs`）

## 1. 范围与依据

本任务只验收 v0.1 的 SQL 与事务语义，预期结果一律由以下冻结契约推导，不参照
`src/` 内部实现：

- `spec/semantics.md`：第 2、3、4、5、6、7、9 节。
- `spec/interfaces.md`：第 3、4.4、6、7、8 节。
- `DEVELOPMENT_PLAN.md`：验收项“NULL、主键、类型检查、语句原子性”“显式回滚、
  提交、自动提交、读己之写”“重启恢复”。

派单范围仅新增 `tests/acceptance_sql.rs` 与本文档；本任务未改动任何 `src/` 文件。

## 2. 定向验证

```sh
cargo test --test acceptance_sql
```

结果（本任务实际执行）：

```text
running 11 tests
... all passed ...
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

测试使用系统临时目录下的独立数据目录，用例结束递归删除，不在仓库留下运行时数据库。

## 3. 覆盖矩阵

| 契约要求 | 用例 | 关键断言 |
|---|---|---|
| BIGINT / BOOLEAN / TEXT / NULL、NOT NULL、主键隐式非空、列清单省略列取 NULL、类型不符、BOOLEAN 排序非法 | `types_and_null_constraints_follow_the_schema` | 三类值与 NULL 往返；重复/空主键报 `NotNullViolation`；错误类型报 `TypeMismatch`（含 `expected`/`found`）；`BOOLEAN >` 报 `InvalidOperation`；失败语句不改变可见行 |
| NULL 三值逻辑与 WHERE 只保留 TRUE | `where_uses_three_valued_logic` | AND/OR/NOT 真值表（含 U）；`= NULL` 不命中；`IS NULL` / `IS NOT NULL`；`(flag = TRUE) IS NULL`；`WHERE NULL`、`WHERE NOT NULL` 均不命中 |
| 表达式优先级 OR < AND < NOT < 比较 | `expression_precedence_matches_the_contract` | `a=1 OR a=2 AND b=2` 与括号版本结果不同；`NOT a = 1 AND b = 1`；多层混合优先级；负整数比较 |
| 主键非空且唯一（INSERT / UPDATE） | `primary_key_is_non_null_and_unique_across_insert_and_update` | 重复 INSERT、UPDATE 移到已占用键均报 `PrimaryKeyViolation{table,key}`；更新为主键自身值允许；释放旧键后可重新插入 |
| UPDATE 只改指定列、affected 计命中数（含 no-op）、无命中返回空结果 | `update_changes_only_the_named_columns` | 单列/多列赋值后其余列不变；`affected` 等于 WHERE 命中行数；无命中为 0 且 `columns`/`rows` 为空 |
| 多行变更语句原子性（自动提交与显式事务） | `multi_row_mutation_failure_is_statement_atomic` | 多行改主键冲突时整条语句回滚；类型错误不部分生效；事务内失败后既有修改仍保留且事务可回滚 |
| 显式事务语句/控制错误后仍可用 | `explicit_transaction_remains_usable_after_statement_and_control_errors` | 无事务 COMMIT/ROLLBACK 报 `NoActiveTransaction`；事务内 BEGIN 报 `TransactionAlreadyActive` 且状态不变；语句错误后事务仍活动、可继续写入并提交 |
| 自动提交、显式提交/回滚、读己之写 | `autocommit_commit_rollback_and_read_your_writes` | 自动提交即时可见；事务内 SELECT 读到自己未提交的 INSERT/UPDATE/DELETE；ROLLBACK 恢复提交态；COMMIT 后持久生效 |
| 重启可见性：仅恢复已提交状态，未提交事务不恢复 | `only_committed_state_is_visible_after_restart` | 关闭时活动事务的插入不出现；已提交 UPDATE/DELETE/INSERT 重启后保持；回滚的事务不出现；恢复后继续写入并再次重启可见 |
| 标识符大小写不敏感、投影允许重复列 | `identifiers_are_case_insensitive_and_projection_may_repeat` | `Users`/`USERS`、`ID`/`id` 等价；重复投影按请求顺序返回 |
| 删除全部行后表仍持久存在、可继续写入 | `deleting_all_rows_keeps_the_table_across_restart` | `DELETE` 无 WHERE 删除全部且 `affected` 正确；重启后表仍存在（空行集），可继续 INSERT 并再次恢复 |

## 4. 已确认缺陷与修复

本任务未确认到实现缺陷：上述 11 个用例在首次运行即全部通过，未删除、跳过或放宽任何
断言，因此没有对应的 `src/` 修复。

验收期间重点排查过以下高风险点，均符合契约：

- 多行 UPDATE 的主键冲突是否整条语句回滚（`engine::apply_mutation` 使用私有表副本）。
- 事务内语句错误是否只回滚该语句且事务保持活动（`Engine::execute_mutation` 语句前快照）。
- 自动提交持久化失败/成功路径是否保持“日志先行、再更新可见状态”（`Engine::persist`）。
- 重启时 `next_txn_id` 是否延续，避免新帧 txn_id 回退导致恢复失败。
- BETWEEN/`NOT`/`IS NULL` 与 AND/OR 的优先级是否按契约结合。

后续若发现缺陷，应在此记录“最小复现 SQL → 期望行为 → 实际行为 → 修复模块”，并保留
独立断言重新验证。

## 5. 剩余限制

- 本文件只覆盖 SQL 与事务语义。WAL 截断、校验损坏、故障态注入与三个进程中断点属于
  QA-RECOVERY，不在本任务范围。
- “重启”通过关闭并重新打开 `Database`（同一进程）模拟，验证的是 WAL 恢复路径；
  不等同于真实断电或操作系统崩溃验证。
- 按 v0.1 范围，未覆盖 JOIN、聚合、子查询、ORDER BY、LIMIT、算术、多行 INSERT 等
  明确排除的能力。
- 测试不读取或写入仓库外的凭据/配置，仅使用系统临时目录内的一次性数据目录。