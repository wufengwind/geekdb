# GeekDB 开发计划(v1 产品轮)

产品规格:`spec/PRODUCT_REQUIREMENTS_V1.md`(协调者冻结,R01–R16 不可删除、改号、
标记不适用或降级)。架构契约:`spec/v1/`(本轮冻结)。验收映射:`spec/v1/acceptance-map.md`。

**v0.1 定位:已完成的教学原型。** 原计划归档于 `docs/history/v0.1-plan.md`,其
"数据全驻内存、无 JOIN/索引/并发" 等范围限制自本轮起不再约束产品;但 v0.1 的
代码、测试与验收记录作为历史回归保留,任何任务不得破坏其既有可验证行为。
v0.1 完成不等于本产品完成;产品完成以 R01–R16 全部真实执行通过为准。

## 完成定义

面向单机应用的 Rust 嵌入式关系型数据库:稳定 Rust API 打开数据库、多会话、
参数化 SQL、事务、流式结果;CLI 仅为调试入口。自研页式内核(不包装第三方数据库),
单进程独占锁。M4 独立产品验收全部通过、完整测试与 release 构建通过、控制器核对
名单/退出码/SHA 后,才标记产品验收通过。

## 冻结架构(摘要,详见 spec/v1/)

4 KiB 页 + 有界缓冲池(no-steal)+ 持久化 B+Tree + 提交时页级增量 redo WAL +
四阶段检查点;serializable 隔离、串行写者、全局有界读写闩;flock 单进程独占;
格式版本 GDB1/2,v0.1 目录显式拒绝并提供 migrate 工具。模块:
pager、buffer_pool、btree、wal_v1、checkpoint、session、catalog_v1、binder、
planner、executor(辅以 keycode、lock、undo、stats、ast、parser、facade)。

## 任务分解与协作顺序

岗位:常规 = 便宜模型(页 IO/DDL/解析扩展/工具/样例/常规测试/文档);
核心 = 专家模型(B+Tree、WAL/检查点、并发事务、查询执行/优化);
QA = 独立测试岗(不同模型,从产品规格推导预期);评审使用与实现不同的模型。

| 任务 | 交付 | 前置 | 岗位 | 定向验证 |
|---|---|---|---|---|
| A1 | pager、页校验、ProcessLock、Meta 助手、负载驱动 src/bin/v1_load.rs | 本轮契约 | 常规 | cargo test --test v1_pager |
| A2 | buffer_pool(定容、pin、clock 淘汰、no-steal) | A1 | 常规 | cargo test --test v1_buffer_pool |
| A3 | keycode 保序编码 | 本轮契约 | 常规 | cargo test --test v1_keycode |
| A4 | btree + undo(分裂/删除/重用/范围/换根/两级前像) | A2,A3 | 核心 | cargo test --test v1_btree |
| A5 | wal_v1(记录编码、分段、追加同步、扫描原语) | A1 | 核心 | cargo test --test v1_wal |
| A6 | checkpoint 四阶段 + recover 恢复编排 | A4,A5 | 核心 | cargo test --test v1_checkpoint --test v1_recovery --features failpoints |
| A7 | M1 独立存储验收(R01/R02/R03 存储级) | A6 | QA | cargo test --release --test v1_storage_acceptance |
| B1 | catalog_v1、DDL、约束执行(PK/UNIQUE/NOT NULL/CHECK/FK) | A7 | 常规(核心评审) | cargo test --test v1_catalog --test v1_constraints |
| B2 | parser v1(全语法、参数占位) | 本轮契约 | 常规 | cargo test --test v1_parser |
| B3 | binder(名字/类型/分组/子查询校验) | B1,B2 | 常规 | cargo test --test v1_binder |
| B4 | lock、session、事务状态机、提交编排、故障态 | A6 | 核心 | cargo test --test v1_session --test v1_isolation --test v1_concurrency |
| B5 | planner、executor、EXPLAIN、ExecStats、流式 Rows 内核 | B3,B4 | 核心 | cargo test --test v1_query --test v1_join --test v1_aggregate --test v1_subquery --test v1_explain |
| B6 | 独立 SQL 差分(≥1000 固定种子 vs python sqlite3) | B5 | QA | cargo test --test v1_diff_sql |
| B7 | 状态机(≥10000 步)与并发历史检验 | B5 | QA | cargo test --test v1_state_machine --test v1_isolation_history |
| C1 | v1 门面接线、prepare/bind、流式 API、错误分类完整 | B5 | 核心 | cargo test --test v1_api |
| C2 | CLI v1 子命令、migrate、checkpoint 工具 | C1 | 常规 | cargo test --test v1_cli |
| C3 | examples/orders_inventory.rs(公开 API 真实事务/索引/重启) | C1 | 常规 | cargo run --example orders_inventory |
| C4 | 文档:README、迁移政策、隔离/崩溃/格式/备份、限制清单 | C1–C3 | 常规 | 文档引用命令可复现 |
| D1 | R15 性能与资源基线(release,≥3 轮,实测记录) | C1–C4 | QA | cargo test --release --test v1_perf -- --ignored --nocapture |
| D2 | R16 发布验收(空目录构建、样例/重开、迁移/备份实测) | C1–C4 | QA | cargo test --test v1_release |
| D3 | 完整矩阵 + release 构建 + 名单/SHA 核对 → 产品验收 | 全部 | 集成控制器 | acceptance-map.md 全表 |

并行规则:A1/A3/B2 可并行;A2→A4 与 A5 可并行;B1/B2/B3 与 B4 可并行;
每轮最多两个执行任务,各任务独立 worktree/分支,依赖完成后从最新 main 开始。
本轮架构交付只新增契约与 `src/v1/` 编译骨架,不改 v0.1 行为。

## 交付规则

1. 开工前读取本计划、AGENTS.md、spec/PRODUCT_REQUIREMENTS_V1.md 与 spec/v1/ 相关契约。
2. 只实现派发任务;公共接口/字节格式变更须先经协调者确认并改契约(README 第 4 节),
   不得私改他人模块公共定义;R01–R16 产品要求本身不可变更。
3. 每项交付包含 Git 提交、实际运行的定向验证命令与退出码、剩余限制。
4. 测试预期从产品规格与契约推导;严禁删断言、缩输入、降阈值、忽略错误或把失败
   伪装通过。失败测试保留并提交,由编排器派核心开发返修(最多两轮,仍失败交协调者)。
5. 每项交付只运行派单定向检查;完整矩阵仅在 M4 运行。评审绑定确切提交。
6. 文档只引用可复现记录;缺证据标"未验证"。不得以新增 TODO 充当产品交付;
   M4 前生产路径必须全部落地。
7. 不读取或提交凭据、原始 CSV、环境文件、运行时数据库、agent 日志。
8. 合入由集成控制器串行执行;发布与产品验收标记归编排器/控制器,开发 Agent
   不操作 main、不推送。

## 验收

以 `spec/v1/acceptance-map.md` 为唯一名单:R01–R16 每项独立 QA 代码、真实命令、
退出码;R01/R02/R03 资源阈值为硬门槛;R04 每边界 ≥20 固定种子;R13 ≥1000 条差分;
R14 ≥10000 步;R15 release 实测 ≥3 轮。进程中断验证不等同真实掉电验证,文档如实声明。