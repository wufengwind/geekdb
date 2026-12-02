# v1 事务、会话与隔离契约(冻结)

依据:R05、R06、R04、R07。源码 `src/v1/lock.rs`、`src/v1/session.rs`、`src/v1/undo.rs`、
`src/v1/stats.rs`(lock/session 核心岗位;undo/stats 纯数据结构,核心评审)。

## 1. 隔离级别声明(对外文档必须逐字一致)

**serializable,串行写者。** 进程内一把全局读写闩(DbLatch):

- 写事务(`BEGIN` 或自动提交写语句)从开始到 COMMIT/ROLLBACK 持**排他闩**;
  同一时刻至多一个写事务,写事务与任何读事务互斥。
- 读事务(`begin_read()` 或自动提交 SELECT/流式 Rows)持**共享闩**;持闩期间
  已提交状态不可能变化,因此读事务看到 BEGIN 时刻的一致快照。
- 不存在脏读(未提交修改只在写者私有池帧中,且读者被闩排除)、不存在丢失更新
  (写者串行)、不存在 write skew(写者互斥且与读者互斥)。不实现 MVCC 版本链。
- **活动读者不因另一个会话 BEGIN 被拒绝**:写者 BEGIN 等待共享闩释放,超过
  `config.lock_timeout`(默认 5000 ms)报 `DbError::LockTimeout`,读者不受影响。
- 公平性:有写者等待时,新共享请求排在其后(同样有界超时),避免写者饿死。
  单闩、无锁升级、无嵌套获取 → 构造上不可能死锁。
- 跨进程:单进程独占锁,第二进程打开报 `DatabaseBusy`(storage-format.md 第 1 节);
  跨进程多写者明确不支持。

## 2. 闩与进程锁签名(src/v1/lock.rs)

```rust
pub struct DbLatch { /* inner: Arc<Mutex<Inner> + Condvar,写者优先计数 */ }
impl DbLatch {
    pub fn new() -> Self;
    pub fn shared(&self, timeout: Duration) -> Result<SharedGuard>;    // 超时 LockTimeout
    pub fn exclusive(&self, timeout: Duration) -> Result<ExclusiveGuard>;
}
pub struct SharedGuard { /* 持有 inner Arc;Drop 释放 */ }
pub struct ExclusiveGuard { /* 同上 */ }
```

RAII:guard 为自持有类型(内部 Arc,无生命周期参数),可存入事务状态;
被丢弃即释放闩,保证 panic/提前 drop 不泄漏闩。

## 3. 会话与事务状态机(src/v1/session.rs)

```rust
pub struct Shared {  // Arc 内核,Database 持有
    pub latch: DbLatch,
    pub pool: SharedPool,              // Arc<Mutex<BufferPool>>
    pub wal: Mutex<WalV1>,
    pub catalog: Mutex<CatalogCache>,
    pub state: Mutex<KernelState>,     // faulted、next_txn_id
    pub config: Config,
    _lock: ProcessLock,
}
pub struct KernelState { pub faulted: bool, pub next_txn_id: TxnId }
pub struct Session { /* Arc<Shared> + Option<TxnState>;Send,!Sync */ }
enum TxnState {
    Read  { guard: SharedGuard },
    Write { guard: ExclusiveGuard, owner: TxnId, undo: UndoLog },
}
impl Session {
    pub fn begin(&mut self) -> Result<()>;        // 排他写事务;已有事务 → TransactionAlreadyActive
    pub fn begin_read(&mut self) -> Result<()>;   // 共享读事务;内部写 → ReadOnlyTransaction
    pub fn commit(&mut self) -> Result<()>;       // 无事务 → NoActiveTransaction
    pub fn rollback(&mut self) -> Result<()>;
    pub fn in_transaction(&self) -> bool;
    pub fn execute(&mut self, sql: &str) -> Result<ExecOutcome>;
    pub fn query(&mut self, sql: &str) -> Result<Rows<'_>>;      // api.md
    pub fn prepare(&mut self, sql: &str) -> Result<PreparedStatement>;
}
impl Drop for Session { /* 活动事务 → rollback;释放闩 */ }
```

状态迁移(冻结):

```
Idle ─BEGIN─> Write(排他闩,分配 txn_id) ─COMMIT─> WAL 同步协议 ─> Idle
Idle ─begin_read─> Read(共享闩) ─COMMIT/ROLLBACK─> Idle(只读,无 WAL)
Idle ─写语句─> 隐式 Write ─执行─成功─> 自动 COMMIT ─> Idle
                          └─失败─> rollback_txn ─> Idle(错误上抛)
Idle ─读语句/流式─> 隐式 Read(语句/流期间持共享闩)─结束─> Idle
Write ─语句错误─> rollback_statement ─> Write(事务保持活动,可继续)
Write ─ResourceLimit/Io─> rollback_txn(+Io 置故障态)─> Idle
任意 ─Session drop─> 活动事务 rollback
```

- 读己之写:写事务内 SELECT 读同一池(排他闩下无其他访问者),可见本事务修改。
- 读事务内禁止写(报 `ReadOnlyTransaction`);不提供共享→排他升级(避免死锁)。
- txn_id 单调递增允许空洞(回滚);恢复后 next_txn_id = 最后提交 txn_id + 1。
- 故障态下:写/BEGIN/COMMIT 报 `DatabaseFaulted`;读仍可见最后已提交状态
  (已提交脏帧保留在池中);不自动解除,需重新打开(与 v0.1 一致)。

## 4. 语句原子性与回滚(src/v1/undo.rs,两级前像日志)

```rust
pub struct PreImage { pub image: Box<[u8; PAGE_SIZE]>, pub was_dirty: bool, pub prior_lsn: u64 }
pub struct UndoLog { /* txn 层与 stmt 层 HashMap<PageId, PreImage>、分配清单、语句前文件页数 */ }
impl UndoLog {
    pub fn new() -> Self;
    pub fn begin_statement(&mut self, pool: &BufferPool);  // 清 stmt 层,记录当前文件页数
    pub fn capture(&mut self, pool: &mut BufferPool, id: PageId, owner: TxnId) -> Result<()>;
    pub fn allocate(&mut self, pool: &mut BufferPool) -> Result<PageId>; // 分配+记录+fetch_new
    pub fn rollback_statement(&mut self, pool: &mut BufferPool) -> Result<()>;
    pub fn rollback_txn(&mut self, pool: &mut BufferPool) -> Result<()>;
    pub fn commit_clear(&mut self);                        // 提交成功后丢弃前像
}
```

规则(冻结):
1. 任何页首次被本事务修改前 `capture`:记录整页前像与先前脏状态/LSN,然后
   `mark_dirty(owner)`。stmt 层在每条语句开始时重置;txn 层持续到事务结束。
2. 语句错误 → `rollback_statement`:按 stmt 前像 restore(逆序),丢弃 stmt 新分配帧,
   文件截断回语句前页数;事务保持活动。多行 INSERT/UPDATE/DELETE 违反约束时
   整条语句原子回滚(R07)。
3. 事务回滚/提交失败 → `rollback_txn`:按 txn 前像 restore;新分配页 drop_frame,
   文件截断到 `pager.durable_pages()`。**不得从磁盘 reload 旧页**——磁盘可能落后于
   "已提交未刷盘"状态,前像才是正确来源。
4. 内存上界:事务钉住的脏页 ≤ 池容量,故 txn 前像 ≤ 池容量 × 4096;stmt 前像 ⊆ txn。
   默认 8 MiB 池 → undo ≤ 8 MiB(R01 总预算内)。
5. 池满且无可用帧 → `ResourceLimit`,回滚整个事务;后续事务不受影响(R06)。
   文档写明:单事务未提交工作集受池容量约束,大批量写入应分批提交。

## 5. 提交编排(session,持排他闩)

```
commit():
  rec = CommitRecord{ txn_id, lsn: wal.next_lsn(), pages: pool.dirty_of(owner) 的整页后像 }
  wal.append_commit(rec)            // Io 失败 → faulted=true;rollback_txn;上抛
  pool 各脏页 release_owner(lsn);pager.set_durable_pages(...)
  catalog 缓存发布(DDL 时);undo.commit_clear();guard 释放
  if wal.total_bytes() > threshold: run_checkpoint(pool, wal)   // 失败同样置故障态
```

## 6. 错误与资源生命周期验收口径(R06)

- 锁等待:唯一等待点是 DbLatch,超时 `LockTimeout`(有界、可配置);无死锁。
- 会话丢弃:Drop 回滚活动事务并释放闩;流式 Rows 丢弃等同语句结束(释放共享闩)。
- 第二进程:`DatabaseBusy`,原进程不受影响。
- 任何约束/类型/语法错误后,同一会话后续事务必须可正常 BEGIN/COMMIT(独立 QA 断言)。
- `Internal` 仅用于不变量破坏,不得吞错。

定向测试:`cargo test --test v1_session --test v1_isolation --test v1_concurrency`。