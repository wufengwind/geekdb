# R01–R16 验收映射(冻结)

产品要求见 `spec/PRODUCT_REQUIREMENTS_V1.md`。本表把每个编号映射到独立 QA 测试、
真实命令与判定阈值。**当前状态:全部未验证**(本轮仅交付契约与编译骨架);
状态只能由真实命令+退出码更新,禁止纯文档声明通过。QA 预期从产品规格推导,
不得抄实现结果。失败测试保留并提交,交编排器派核心开发修复;不得删断言、
缩输入、降阈值或忽略失败。

测试文件全部位于 `tests/`,命名 `v1_*.rs`;负载驱动子进程为 `src/bin/v1_load.rs`
(仅做数据库操作;数据生成在测试父进程,R01 口径)。

| 编号 | 独立测试入口 | 定向命令 | 判定阈值/口径 | 状态 |
|---|---|---|---|---|
| R01 | tests/v1_storage_acceptance.rs + src/bin/v1_load.rs | `cargo test --release --test v1_storage_acceptance` | 父进程预生成 ≥256 MiB 用户载荷 SQL;子进程 8 MiB 池分批插入;父进程轮询 /proc/<pid>/status VmHWM ≤128 MiB;随后分页扫描逐行校验全部行;子进程不得整库常驻内存 | 未验证 |
| R02 | tests/v1_btree.rs, tests/v1_storage_acceptance.rs | `cargo test --test v1_btree && cargo test --release --test v1_storage_acceptance` | 建索引/唯一索引/分裂/删除重用/范围/重启一致;10 万行主键查找 ExecStats.pages_read < 全表扫描 pages_read 的 5%(同一口径,sql.md 第 7 节) | 未验证 |
| R03 | tests/v1_wal.rs, tests/v1_checkpoint.rs, tests/v1_storage_acceptance.rs | `cargo test --test v1_wal --test v1_checkpoint && cargo test --release --test v1_storage_acceptance` | 100 MiB 基线+检查点后更新一行,新增 WAL 字节 <1 MiB;反复检查点回收旧段、重启数据完整;提交记录只含脏页(禁止全 Catalog 序列化,代码评审+字节断言) | 未验证 |
| R04 | tests/v1_recovery.rs | `cargo test --test v1_recovery --features failpoints` | 6 个边界(v1_wal_mid_write/v1_wal_after_sync/v1_pager_mid_flush/v1_checkpoint_after_flush/v1_checkpoint_after_publish/v1_checkpoint_before_delete)× 每边界 ≥20 固定种子,独立子进程 abort;重启后已确认提交全可见、未提交不可见、可续写再恢复;完整页/记录比特翻转 → PageCorrupted/WalCorrupted 明确失败;文档注明非真实掉电 | 未验证 |
| R05 | tests/v1_isolation.rs, tests/v1_concurrency.rs | `cargo test --test v1_isolation --test v1_concurrency` | 单进程 ≥8 会话真实多线程;声明 serializable 串行写者(transactions.md 第 1 节);断言无脏读、无丢失更新;活动读者在另一会话 BEGIN(等待/超时)期间继续可读 | 未验证 |
| R06 | tests/v1_session.rs, tests/v1_concurrency.rs | `cargo test --test v1_session --test v1_concurrency` | 锁等待 ≤lock_timeout 报 LockTimeout 不死锁;会话 Drop/事务关闭回滚;第二进程 open → DatabaseBusy;约束/资源错误后同会话后续事务正常 | 未验证 |
| R07 | tests/v1_catalog.rs, tests/v1_constraints.rs | `cargo test --test v1_catalog --test v1_constraints` | 四类型/单列 PK/UNIQUE/NOT NULL/CHECK/FK;CREATE/DROP TABLE、CREATE/DROP INDEX;多行语句违反约束整条原子回滚(前后状态逐行相等) | 未验证 |
| R08 | tests/v1_join.rs | `cargo test --test v1_join` | INNER/LEFT、别名、ON/WHERE、重复列名消歧、NULL 外连接语义;≥3 个三表联结独立手写预期 | 未验证 |
| R09 | tests/v1_aggregate.rs | `cargo test --test v1_aggregate` | 五聚合/GROUP BY/HAVING/DISTINCT/多列 ORDER BY ASC DESC/LIMIT OFFSET;空集、NULL、SUM 溢出、AVG 取整返回类型按 sql.md 第 4.3 节独立预期 | 未验证 |
| R10 | tests/v1_subquery.rs, tests/v1_binder.rs | `cargo test --test v1_subquery --test v1_binder` | 标量/IN/EXISTS 非相关子查询、三值布尔、整数算术与错误、? 参数表达式;相关子查询 → Unsupported | 未验证 |
| R11 | tests/v1_explain.rs | `cargo test --test v1_explain` | EXPLAIN 文本含 Scan/IndexScan/Filter/Join/Sort/Aggregate 与所选索引;谓词/投影下推可观察;索引场景 ExecStats.pages_read 显著小于全扫描(断言比值) | 未验证 |
| R12 | tests/v1_api.rs, examples/orders_inventory.rs | `cargo test --test v1_api && cargo run --example orders_inventory` | 公开 API 多会话/prepare/bind/execute/query 流式/错误分类;样例完成订单库存事务、索引查询、跨重启恢复;测试与样例不得调用私有函数(评审检查) | 未验证 |
| R13 | tests/v1_diff_sql.rs | `cargo test --test v1_diff_sql`(需 python3) | 固定主种子生成 ≥1000 条受支持 SQL,与 Python sqlite3 对比结果/错误类别;规避清单 D1–D10(sql.md 第 8 节)随测试保存;失败输出最小可复现种子并判失败,不允许忽略不一致 | 未验证 |
| R14 | tests/v1_state_machine.rs, tests/v1_isolation_history.rs | `cargo test --test v1_state_machine --test v1_isolation_history` | ≥10000 步事务/更新/回滚/重启对照内存模型,固定种子可重放;并发历史记录并按承诺隔离语义检验(串行等价/无脏读/无丢失更新),不仅查不崩溃 | 未验证 |
| R15 | tests/v1_perf.rs(#[ignore],显式运行) | `cargo test --release --test v1_perf -- --ignored --nocapture` | release;10 万行固定负载;批量写/随机主键读/范围扫描/JOIN 聚合/8 并发会话各 ≥3 轮;记录机器、提交 SHA、数据量、p50/p95、吞吐、RSS、DB/WAL 大小到 docs/v1/perf-baseline.md;实测,不得写死;R01/R02/R03 阈值在 release 下复断言 | 未验证 |
| R16 | tests/v1_release.rs, tests/v1_cli.rs, docs/ | `cargo test --test v1_release --test v1_cli` | 空目录全新构建;样例与数据重开实际执行;v0.1 目录 → LegacyFormat 拒绝;migrate 工具往返一致;备份恢复流程实测;文档含迁移政策/隔离限制/崩溃边界/格式版本/备份流程;生产路径无 todo!()(评审+grep 检查) | 未验证 |

## 分阶段门禁

| 阶段 | 必须通过的定向集合 |
|---|---|
| M1 存储基础 | v1_pager, v1_buffer_pool, v1_keycode, v1_btree, v1_wal, v1_checkpoint, v1_recovery(failpoints), v1_storage_acceptance(R01/R02/R03 存储级) |
| M2 数据库语义 | v1_catalog, v1_constraints, v1_parser, v1_binder, v1_session, v1_isolation, v1_concurrency, v1_query, v1_join, v1_aggregate, v1_subquery, v1_explain, v1_diff_sql, v1_state_machine, v1_isolation_history |
| M3 产品接入 | v1_api, v1_cli, v1_release(样例/迁移/备份部分), examples 真实运行 |
| M4 产品验收 | 上表全部 + v1_perf + 既有 v0.1 全量回归 + `cargo build --release`;控制器核对名单、退出码、SHA 后才标记通过 |

## v0.1 历史回归(不得破坏)

`cargo test`(全量既有测试:acceptance_sql、acceptance_recovery(--features failpoints)、
cli、public_api、skeleton、sql_parser、storage、wal)。本轮架构交付的定向验证:
`cargo check --all-targets` + 上述全量回归不回归。

## 模块级定向测试(实现任务派单用)

| 任务模块 | 命令 |
|---|---|
| pager/lock | `cargo test --test v1_pager` |
| buffer_pool | `cargo test --test v1_buffer_pool` |
| keycode | `cargo test --test v1_keycode` |
| btree | `cargo test --test v1_btree` |
| wal_v1 | `cargo test --test v1_wal` |
| checkpoint/recover | `cargo test --test v1_checkpoint --test v1_recovery --features failpoints` |
| catalog_v1/DDL/约束 | `cargo test --test v1_catalog --test v1_constraints` |
| parser/binder | `cargo test --test v1_parser --test v1_binder` |
| session/lock/undo | `cargo test --test v1_session --test v1_isolation --test v1_concurrency` |
| planner/executor | `cargo test --test v1_query --test v1_join --test v1_aggregate --test v1_subquery --test v1_explain` |
| facade/API/样例 | `cargo test --test v1_api && cargo run --example orders_inventory` |
| CLI/migrate | `cargo test --test v1_cli` |