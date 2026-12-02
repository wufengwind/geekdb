# v1 嵌入式 API 契约(冻结)

依据:R12、R16、R05、R06。源码 `src/v1/mod.rs`(门面接线,核心,M3)、
`src/v1/session.rs`;错误分类在 `src/error.rs`(架构师追加,只增不改)。
公开 API 是唯一产品入口;样例与验收不得调用私有函数(R12)。

## 1. 公开表面(geekdb::v1)

```rust
pub struct Database { /* Arc<Shared> */ }
impl Database {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Database>;
    pub fn open_with_config(data_dir: impl AsRef<Path>, config: Config) -> Result<Database>;
    pub fn session(&self) -> Result<Session>;      // 多线程各自持有,Send
    pub fn checkpoint(&self) -> Result<()>;        // 显式检查点(排他闩内)
    pub fn config(&self) -> &Config;
}
impl Drop for Database { /* 最后一个 Arc 释放时关闭锁/文件 */ }

pub struct Config {
    pub buffer_pool_bytes: usize,             // 默认 8 MiB;≥1 MiB 且为 4096 倍数,否则 InvalidConfig
    pub lock_timeout: Duration,               // 默认 5000 ms;0 = 立即失败不等待
    pub wal_segment_bytes: u64,               // 默认 16 MiB;≥4096
    pub wal_checkpoint_threshold_bytes: u64,  // 默认 64 MiB;0 = 关闭自动检查点
}
impl Default for Config;

impl Session {
    pub fn execute(&mut self, sql: &str) -> Result<ExecOutcome>;   // 单语句;事务控制走此入口
    pub fn execute_script(&mut self, sql: &str) -> Result<Vec<ExecOutcome>>; // 批式解析,首错即停
    pub fn query(&mut self, sql: &str) -> Result<Rows<'_>>;        // 流式 SELECT
    pub fn prepare(&mut self, sql: &str) -> Result<PreparedStatement>;
    pub fn begin(&mut self) -> Result<()>;
    pub fn begin_read(&mut self) -> Result<()>;
    pub fn commit(&mut self) -> Result<()>;
    pub fn rollback(&mut self) -> Result<()>;
    pub fn in_transaction(&self) -> bool;
}

pub struct PreparedStatement { /* 绑定计划 + 参数槽 */ }
impl PreparedStatement {
    pub fn param_count(&self) -> usize;
    pub fn columns(&self) -> &[OutputColumn];
    pub fn bind(&mut self, params: &[Value]) -> Result<()>;  // 个数不符 ParameterCount
    pub fn execute(&mut self, session: &mut Session) -> Result<ExecOutcome>;
    pub fn query<'s>(&mut self, session: &'s mut Session) -> Result<Rows<'s>>;
}

pub struct Rows<'s> { /* 借会话;持共享闩至耗尽/丢弃 */ }
impl Iterator for Rows<'_> { type Item = Result<Row>; }
impl Rows<'_> {
    pub fn columns(&self) -> &[OutputColumn];
    pub fn stats(&self) -> ExecStats;   // 耗尽或丢弃后为最终值
}
```

语义要点:
- `Database::open` 流程:独占锁 → 格式判定(v0.1 目录 → `LegacyFormat`)→
  `checkpoint::recover` → 内核就绪。同一进程对同一目录的第二次独立 open
  (不同 fd)同样报 `DatabaseBusy`;多线程应共享同一个 `Database` 值(Arc 语义),
  `session()` 可并发调用。
- `Rows` 存活期间会话被独占借用,不能执行其他语句;丢弃 Rows = 语句结束,
  释放共享闩;迭代中的错误终止流,后续事务不受影响。
- 自动提交:无活动事务时每条语句自成事务(写走 WAL 协议,读持共享闩)。
- `execute_script`:整份解析失败 → 零执行;执行期首错即停,之前语句保持生效
  (与 v0.1 批式契约一致);事务控制语句可出现在脚本中。
- 错误分类稳定:DbError 变体只增不改不删;分类表见第 3 节。

## 2. 错误分类(新增变体,追加到 src/error.rs)

| 变体 | 触发 | 状态影响 |
|---|---|---|
| DatabaseBusy | 第二进程/第二次独立 open 同一目录 | 无 |
| LockTimeout | 闩等待超过 lock_timeout | 无,事务未开始 |
| LegacyFormat(String) | 目录含 v0.1 数据而无 v1 数据文件 | open 失败,不改动 |
| PageCorrupted(String) | 数据页/meta checksum 或结构校验失败 | open/读失败 |
| InvalidConfig(String) | Config 非法 | open 失败 |
| ResourceLimit(String) | 池满/键超长/单事务工作集超限 | 回滚当前事务 |
| UniqueViolation{table,index,key} | 唯一索引重复(非 NULL) | 语句回滚 |
| CheckViolation{table,expr} | CHECK 求值为 false | 语句回滚 |
| ForeignKeyViolation{table,column,parent} | 外键引用缺失/被引用删除 | 语句回滚 |
| NumericOverflow(String) | 算术/SUM/取负溢出 | 语句回滚 |
| DivisionByZero | / 或 % 右操作数 0 | 语句回滚 |
| AmbiguousColumn(String) | 未限定列名多表歧义 | 绑定失败,无执行 |
| GroupByViolation(String) | 分组查询裸列非法 | 绑定失败 |
| Unsupported(String) | 相关子查询等明确不支持 | 绑定失败 |
| ParameterCount{expected,found} | 绑定参数个数不符 | 无 |
| IndexAlreadyExists(String) | 索引重名 | 语句回滚 |
| UnknownIndex(String) | DROP INDEX 未知名字 | 无 |
| ReadOnlyTransaction | begin_read 事务内写 | 语句拒绝,事务保持 |

既有 v0.1 变体全部保留,语义不变(Syntax/UnknownTable/…/Io/Internal)。
`Io` 仍触发故障态;`WalCorrupted` 仍用于 WAL 损坏。

## 3. CLI 与工具(M3,常规岗位)

- 现有 CLI 默认行为与 tests/cli.rs 保持不动(v0.1 历史回归)。
- 新增子命令 `geekdb v1 <data_dir> [--config k=v...]`:v1 引擎调试入口,
  支持 stdin/SQL 文件/`-c` 单语句;输出含 affected 与 `--stats` 执行统计;
  `geekdb v1 <dir> --explain "<sql>"` 输出计划。
- 新增 `geekdb migrate <v0_dir> <v1_dir>`:用遗留引擎只读打开 v0.1 库,
  导出 schema+数据为 SQL,在 v1 新库重放;目标目录已存在 v1 数据 → 拒绝。
  迁移不修改源目录。
- 新增 `geekdb checkpoint <dir>`:打开、显式检查点、关闭(备份流程用)。

## 4. 样例(R12,M3,必须真实运行)

`examples/orders_inventory.rs`:仅用公开 API 完成——
1. 打开库,建 customers/products/orders/order_items(含 PK/FK/CHECK/UNIQUE);
2. 多会话:一个写会话执行"下单扣库存"事务(并发读会话验证隔离);
3. prepare/bind 参数化插入与索引查询,打印 ExecStats 证明索引减少页访问;
4. 流式 query 读取订单报表(JOIN+GROUP BY+ORDER BY);
5. 关闭数据库、重新打开,断言数据与索引一致(跨重启恢复)。
运行:`cargo run --example orders_inventory`。验收测试 tests/v1_api.rs 独立复现。

## 5. 文档与发布契约(R16)

必须写明且与实现一致:
- 隔离声明(transactions.md 第 1 节逐字)、串行写者、lock_timeout 行为;
- 单进程独占与 DatabaseBusy;不支持跨进程多写者/网络/复制;
- 崩溃边界:仅进程中断验证,未做真实掉电验证;故障态需重开;
- 格式版本:magic GDB1 / format_version 2 / WAL version 2;未知版本拒绝;
- 内存约束:单事务未提交工作集 ≤ 缓冲池;大批量分批提交;
- v0.1 迁移政策:v1 显式拒绝 v0.1 目录(LegacyFormat),提供 migrate 工具;
- 备份恢复流程:关闭进程(或显式 checkpoint 后关闭)→ 复制 data.gdb 与 wal/
  整体 → 恢复到空目录打开;不支持在线热拷贝;只拷 data.gdb 会丢失最后检查点
  之后的提交,文档必须警告;
- 已知限制:排序/分组不 spill、无连接重排、无相关子查询、RESTRICT 外键、
  非根页允许低占用;
- 所有验收记录引用真实命令与退出码;缺证据标"未验证"。

## 6. v0.1 兼容与门面切换(M3)

- 本轮:v0.1 门面/引擎/测试原样保留;`src/lib.rs` 仅追加 `pub mod v1;`。
- M3:`geekdb::v1::Database` 为产品门面;v0.1 引擎保留为 `geekdb::legacy`
  (机械移动/重导出,不改行为与断言),v0.1 测试改为引用 legacy 路径后继续全量运行。
  该切换由控制器协调,任何断言不得削弱。