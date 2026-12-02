# GeekDB v1 架构契约(冻结)

产品要求以 `spec/PRODUCT_REQUIREMENTS_V1.md` 为唯一依据,编号 R01–R16 不得删除、改号或
标记不适用。本目录是架构师冻结的实现契约;实现与契约冲突时以契约为准,变更流程见第 4 节。
v0.1 契约(`spec/interfaces.md`、`spec/semantics.md`)继续约束遗留原型代码,保留为历史回归。

## 1. 文件索引

| 文件 | 内容 |
|---|---|
| storage-format.md | 目录布局、进程独占锁、页格式、pager、buffer_pool、键编码 |
| btree.md | 持久化 B+Tree:查找/插入/删除/范围、分裂合并、页重用、统计 |
| wal-checkpoint.md | 增量 WAL 记录格式、提交协议、检查点四阶段、恢复判定、故障注入点 |
| transactions.md | session、全局读写闩、隔离级别声明、语句原子性、资源生命周期、故障态 |
| sql.md | v1 AST/语法、binder、类型与 NULL 语义、JOIN/聚合/子查询、planner/executor、EXPLAIN |
| api.md | 嵌入式 Rust API、Config、流式结果、错误分类、CLI 与样例契约 |
| acceptance-map.md | R01–R16 → 独立测试入口、命令、阈值、种子(当前全部未验证) |

## 2. 关键架构决策(冻结,不得在实现任务中私自更改)

1. **自研页式内核**:4 KiB 定长页 + 有界缓冲池 + 持久化 B+Tree + 页级增量 redo WAL +
   检查点。不包装任何第三方数据库;依赖仅限 serde/serde_json/crc32fast 与 std
   (进程锁用 `flock` 的直接 FFI 声明,不新增 crate)。
2. **提交时写 WAL(no-force / no-steal)**:事务修改只发生在缓冲池;未提交脏页被事务
   钉住,绝不写回数据文件。COMMIT 时把该事务全部脏页的整页后像编码为一条增量 WAL
   记录,write_all→flush→sync_all 后才可见。恢复是纯页级 redo,无逻辑重放、无 undo。
   每次提交只序列化脏页,不序列化整个 Catalog(R03)。
3. **隔离级别声明:serializable,串行写者**。进程内一把全局读写闩:写事务从 BEGIN 到
   COMMIT/ROLLBACK 持排他闩;读事务持共享闩期间已提交状态不可能变化,因此读事务天然
   快照一致。不存在 write skew(写者互斥且与读者互斥)。锁等待有界,超时报 `LockTimeout`,
   单闩无锁序,不可能死锁(R05/R06)。不实现 MVCC 版本链。
4. **单进程独占**:打开时对 `geekdb.lock` 做 `flock(LOCK_EX|LOCK_NB)`,第二进程打开
   报 `DatabaseBusy`;进程退出(含崩溃)由内核自动释放。跨进程多写者明确不支持。
5. **格式版本**:v1 数据文件 magic `GDB1`、format_version = 2、WAL version = 2。
   目录中只有 v0.1 `geekdb.wal` 而无 v1 数据文件时,v1 打开报 `LegacyFormat`,
   绝不静默按 v1 解读;迁移政策见 api.md 第 6 节(R16)。
6. **内存上界**:缓冲池按页数封顶(默认 8 MiB);未提交事务的脏页工作集不得超过池容量,
   超出报 `ResourceLimit` 并回滚该事务(有界错误,不是崩溃)。大批量写入必须分批提交,
   这是公开文档写明的使用约束(R01 验收按分批自动提交驱动)。
7. **SQL 表面**:BIGINT/BOOLEAN/TEXT/NULL;单列主键;UNIQUE/NOT NULL/CHECK/外键
   (仅 RESTRICT、立即检查);INNER/LEFT JOIN、别名、GROUP BY/HAVING、五个聚合、
   DISTINCT、多列 ORDER BY、LIMIT/OFFSET、非相关标量/IN/EXISTS 子查询、`?` 位置参数、
   EXPLAIN。相关子查询明确报 `Unsupported`。方言差异清单见 sql.md 第 8 节(R13 规避依据)。
8. **v0.1 保留**:本轮只新增 `src/v1/` 骨架与契约,不改 v0.1 任何行为;
   `cargo test` 全量既有测试必须继续通过。M3 门面切换时 v0.1 引擎整体保留为
   `geekdb::legacy`(机械改导入,不改断言),v0.1 测试作为历史回归继续运行。

## 3. 模块归属与写入范围

源码布局:新模块全部在 `src/v1/` 下;`src/lib.rs` 仅追加 `pub mod v1;`。
`src/error.rs` 由架构师追加新错误变体(只增不改既有变体)。

| 模块 | 文件 | 职责 | 岗位 |
|---|---|---|---|
| pager | src/v1/pager.rs | 页读写、文件扩展、fsync、页校验、进程锁 FFI | 常规(便宜模型) |
| buffer_pool | src/v1/buffer_pool.rs | 定容帧池、pin/unpin、clock 淘汰、脏页回写、读页计数 | 常规 |
| keycode | src/v1/keycode.rs | Value→保序字节键编码/解码 | 常规 |
| btree | src/v1/btree.rs | B+Tree 查找/插入/删除/范围游标、分裂合并、freelist | 核心 |
| wal_v1 | src/v1/wal_v1.rs | 记录编码、分段追加同步、扫描恢复原语 | 核心 |
| checkpoint | src/v1/checkpoint.rs | 四阶段检查点、段回收、open 恢复编排 | 核心 |
| lock | src/v1/lock.rs | ProcessLock(flock)、DbLatch(有界读写闩) | 核心 |
| undo | src/v1/undo.rs | 两级页前像日志、分配记录、语句/事务回滚原语 | 核心 |
| stats | src/v1/stats.rs | ExecStats 纯数据结构与计数口径 | 架构师 |
| session | src/v1/session.rs | 会话、事务状态机、语句 undo、提交编排、Shared 内核 | 核心 |
| catalog_v1 | src/v1/catalog_v1.rs | TableDef/IndexDef/约束持久化与缓存、DDL 原语 | 常规 |
| ast | src/v1/ast.rs | v1 语句/表达式 AST(纯数据,架构师已定义) | 架构师 |
| parser | src/v1/parser.rs | v1 tokenizer/parser(含参数占位符) | 常规 |
| binder | src/v1/binder.rs | 名字解析、类型检查、输出 schema、参数计数 | 常规 |
| planner | src/v1/planner.rs | 逻辑→物理计划、谓词/投影下推、索引选择、EXPLAIN | 核心 |
| executor | src/v1/executor.rs | 算子执行、流式 Rows、ExecStats、约束执行 | 核心 |
| facade | src/v1/mod.rs | v1::Database/Config 接线 | 核心(M3) |
| cli/tools/examples/docs | src/main.rs、src/bin/v1_load.rs、examples/、docs/ | v1 子命令、负载驱动、样例、文档 | 常规 |
| QA | tests/v1_*.rs | 从产品规格独立推导预期 | 独立 QA(不同模型) |

依赖方向(固定):`keycode/ast/stats` 无内部依赖;`pager` 只依赖 error;`buffer_pool`
依赖 pager;`undo` 依赖 buffer_pool/pager;`btree` 依赖 buffer_pool/keycode/undo/stats;
`wal_v1` 依赖 pager 常量/error;`checkpoint`
依赖 wal_v1/buffer_pool/pager;`catalog_v1` 依赖 btree/keycode/ast;`parser` 依赖 ast;
`binder` 依赖 ast/catalog_v1;`planner` 依赖 binder/catalog_v1;`executor` 依赖
planner/btree/catalog_v1/session 原语;`session` 组合 lock/checkpoint/wal_v1/executor。
禁止反向依赖与跨模块私有访问。

调用关系:

```
v1::Database::open ─> ProcessLock ─> checkpoint::recover(pager, wal) ─> Shared
Session::execute(sql) ─> parser::parse ─> binder::bind ─> planner::plan ─> executor
  写语句/事务控制 ─> session 事务状态机 ─> DbLatch ─> btree/catalog 修改(池内)
  COMMIT ─> wal_v1::append_commit(脏页后像) ─> sync ─> 发布可见 ─> (阈值触发 checkpoint)
  读语句 ─> 共享闩下 executor 流式扫描 ─> Rows
```

## 4. 变更流程与验证

- 公共签名/字节格式/语义需要变更:提交理由与受影响调用点,经协调者确认后先改本目录
  与骨架,再通知受影响岗位。产品规格 R01–R16 本身不可变更。
- 本轮(架构)定向验证:`cargo check --all-targets` 与既有 v0.1 全量测试不回归。
- 各实现任务只运行派单的定向检查(见 acceptance-map.md);M4 才运行完整矩阵。
- 骨架中 `todo!()` 仅表示"待实现任务",不是产品交付;M4 前所有生产路径必须落地,
  不允许以 TODO 充当完成(R16)。