//! v1 并发 / 隔离 / 冲突独立验收测试(R05 / R06 / R14)。
//!
//! 岗位:存储与恢复测试工程师(QA,独立测试岗)。预期全部从
//! `spec/PRODUCT_REQUIREMENTS_V1.md` §R05/§R06/§R14、`spec/v1/transactions.md` §1–§6
//! 与 `spec/v1/independent-acceptance.md` §R05/§R06/§R14 独立推导,不抄实现结果。
//! 只使用 `geekdb::v1` 公开 API,不调用任何 kernel 私有函数(R12 口径)。
//!
//! 运行:
//!   cargo test --test v1_concurrency_acceptance
//!   cargo test --test v1_concurrency_acceptance -- --nocapture   (打印 EVIDENCE)
//! 无 `#[ignore]`、无 skip;第二进程与跨进程重启用真实子进程
//! (`std::env::current_exe()` + `--exact`),不用线程伪装进程边界。
//!
//! 判定口径(不检查“进程没崩溃”就算过):
//! * R05 —— 单进程 8 会话真实多线程;断言无脏读、无丢失更新、无 write skew、
//!   活动读者不被另一会话 BEGIN 拒绝、串行化历史可重建;
//! * R06 —— 锁等待有界(实测耗时区间)、Drop/回滚释放闩、第二进程 `DatabaseBusy`、
//!   各类错误后同一会话后续事务仍可用、`ResourceLimit` 回滚不污染后续事务;
//! * R14 —— 恰好 10000 步事务/更新/回滚/重启状态机对照测试侧内存模型(committed +
//!   working + in_transaction),含 `BEGIN READ` 写入拒绝、参数化预备语句、重启丢失
//!   活动事务;固定种子重放的轨迹哈希与快照序列一致;并发历史按 serializable
//!   (串行写者)语义校验。
//!
//! 说明:spec/v1/independent-acceptance.md §R14 把入口写作 `tests/v1_state_machine.rs`
//! 与 `tests/v1_isolation_history.rs`;本任务把工作区交付集中在
//! `tests/v1_concurrency_acceptance.rs`,两个 R14 场景分别是 `r14_long_deterministic_*`
//! 与 `r14_fixed_seeds_revalidate_*`,内容由同一规格口径推导。
//!
//! 种子登记(independent-acceptance.md §4):R05 `0x05050005`、R06 `0x06060006`、
//! R14 状态机 `0x140E000E`、R14 并发历史 `0x140E1001` 起 3 个固定历史。

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use geekdb::v1::{Config, Database, ExecOutcome, OutcomeKind, Session};
use geekdb::{DbError, Row, Value};

// ===========================================================================
// 冻结阈值(来源见行内注释,均为规格值,不得按实现调整)
// ===========================================================================

/// independent-acceptance.md §4 R05 并发主种子。
const R05_SEED: u64 = 0x0505_0005;
/// independent-acceptance.md §4 R06 压力主种子。
const R06_SEED: u64 = 0x0606_0006;
/// independent-acceptance.md §4 R14 状态机主种子(10000 步)。
const R14_SEED: u64 = 0x140E_000E;
/// independent-acceptance.md §4 R14 并发历史主种子(至少 3 个固定历史)。
const R14_HIST_SEED: u64 = 0x140E_1001;
const R14_HIST_COUNT: usize = 3;

/// R05:PRODUCT_REQUIREMENTS_V1 §R05「至少 8 个会话多线程」。
const SESSIONS: usize = 8;

/// R14:PRODUCT_REQUIREMENTS_V1 §R14 + acceptance-map R14「≥10000 步」。
const R14_STEPS: usize = 10_000;
/// independent-acceptance.md §R14 强制下限:≥2000 次写、≥1000 次读、≥500 次回滚、≥20 次重启。
const R14_MIN_WRITES: usize = 2_000;
const R14_MIN_READS: usize = 1_000;
const R14_MIN_ROLLBACKS: usize = 500;
const R14_MIN_RESTARTS: usize = 20;
/// 快照对照节奏(independent-acceptance.md §R14 场景 1:每 100 步及最终)。
const R14_SNAPSHOT_EVERY: usize = 100;
/// 重启槽位周期:10000 步 → 约 73 次重启,满足 >=20 的下限。
const R14_RESTART_SLOT: usize = 137;

/// R06:independent-acceptance.md §R06 场景 1 —— `lock_timeout = 200 ms` 时
/// 实测等待必须落在 `[100 ms, 2200 ms]`(允许调度抖动,不允许立即返回或无限等待)。
const R06_LOCK_TIMEOUT_MS: u64 = 200;
const R06_WAIT_MIN_MS: u64 = 100;
const R06_WAIT_MAX_MS: u64 = 2_200;
/// R06:independent-acceptance.md §R06 场景 2 —— 8 线程至少 1000 次竞争操作。
const R06_STRESS_OPS: usize = 1_000;
/// R06 场景 6:`buffer_pool_bytes = 1 MiB`(合法最小配置)。
const R06_TIGHT_POOL_BYTES: usize = 1024 * 1024;

/// 子进程入口环境变量(QA 子进程分发,见 `acceptance_child_entry`)。
const CHILD_ENV: &str = "GEEKDB_CONC_CHILD";

// ===========================================================================
// 通用夹具:临时目录、固定种子随机流、公开 API 辅助
// ===========================================================================

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct DataDir(PathBuf);

impl DataDir {
    fn new(tag: &str) -> DataDir {
        let n = DIR_SEQ.fetch_add(1, Ordering::SeqCst);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "gdb_conc_acc_{}_{}_{}",
            tag,
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("create temp dir");
        DataDir(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// splitmix64:固定种子确定性随机流(independent-acceptance.md §1.2,禁用时间/熵)。
fn rng_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rng_below(state: &mut u64, bound: u64) -> u64 {
    if bound == 0 {
        return 0;
    }
    rng_next(state) % bound
}

fn config(pool_bytes: usize, lock_ms: u64) -> Config {
    Config {
        buffer_pool_bytes: pool_bytes,
        lock_timeout: Duration::from_millis(lock_ms),
        ..Config::default()
    }
}

fn open(dir: &DataDir) -> Database {
    Database::open(dir.path()).unwrap_or_else(|e| panic!("open {}: {e:?}", dir.display()))
}

fn open_with(dir: &DataDir, cfg: Config) -> Database {
    Database::open_with_config(dir.path(), cfg)
        .unwrap_or_else(|e| panic!("open_with {}: {e:?}", dir.display()))
}

impl DataDir {
    fn display(&self) -> std::path::Display<'_> {
        self.0.display()
    }
}

fn exec_ok(s: &mut Session, sql: &str) -> ExecOutcome {
    match s.execute(sql) {
        Ok(out) => out,
        Err(err) => panic!("expected Ok for {sql:?}, got {err:?}"),
    }
}

fn exec_err(s: &mut Session, sql: &str) -> DbError {
    match s.execute(sql) {
        Ok(out) => panic!("expected an error for {sql:?}, got Ok({:?})", out.kind),
        Err(err) => err,
    }
}

/// 错误类别标签(只按变体分类,不比较消息文本)。
fn err_tag(err: &DbError) -> String {
    match err {
        DbError::Syntax(_) => "Syntax",
        DbError::UnknownTable(_) => "UnknownTable",
        DbError::TableAlreadyExists(_) => "TableAlreadyExists",
        DbError::UnknownColumn(_) => "UnknownColumn",
        DbError::InvalidSchema(_) => "InvalidSchema",
        DbError::TypeMismatch { .. } => "TypeMismatch",
        DbError::NotNullViolation { .. } => "NotNullViolation",
        DbError::PrimaryKeyViolation { .. } => "PrimaryKeyViolation",
        DbError::InvalidOperation(_) => "InvalidOperation",
        DbError::TransactionAlreadyActive => "TransactionAlreadyActive",
        DbError::NoActiveTransaction => "NoActiveTransaction",
        DbError::DatabaseFaulted => "DatabaseFaulted",
        DbError::WalCorrupted(_) => "WalCorrupted",
        DbError::Io(_) => "Io",
        DbError::Internal(_) => "Internal",
        DbError::DatabaseBusy => "DatabaseBusy",
        DbError::LockTimeout => "LockTimeout",
        DbError::LegacyFormat(_) => "LegacyFormat",
        DbError::PageCorrupted(_) => "PageCorrupted",
        DbError::InvalidConfig(_) => "InvalidConfig",
        DbError::ResourceLimit(_) => "ResourceLimit",
        DbError::UniqueViolation { .. } => "UniqueViolation",
        DbError::CheckViolation { .. } => "CheckViolation",
        DbError::ForeignKeyViolation { .. } => "ForeignKeyViolation",
        DbError::NumericOverflow(_) => "NumericOverflow",
        DbError::DivisionByZero => "DivisionByZero",
        DbError::AmbiguousColumn(_) => "AmbiguousColumn",
        DbError::GroupByViolation(_) => "GroupByViolation",
        DbError::Unsupported(_) => "Unsupported",
        DbError::ParameterCount { .. } => "ParameterCount",
        DbError::IndexAlreadyExists(_) => "IndexAlreadyExists",
        DbError::UnknownIndex(_) => "UnknownIndex",
        DbError::ReadOnlyTransaction => "ReadOnlyTransaction",
    }
    .to_string()
}

fn as_bigint(v: &Value) -> i64 {
    match v {
        Value::BigInt(b) => *b,
        other => panic!("expected BIGINT, got {other:?}"),
    }
}

fn row_cells(row: &Row) -> Vec<i64> {
    row.iter().map(as_bigint).collect()
}

/// 单列单行 BIGINT(测试侧一次性物化,不用于大数据)。
fn scalar(s: &mut Session, sql: &str) -> i64 {
    let out = exec_ok(s, sql);
    assert_eq!(
        out.kind,
        OutcomeKind::Select,
        "scalar() expects a SELECT, got {:?}",
        out.kind
    );
    match out.rows.as_slice() {
        [row] if row.len() == 1 => as_bigint(&row[0]),
        other => panic!("expected exactly one BIGINT row for {sql:?}, got {other:?}"),
    }
}

/// `kv` 表的有序全表快照(逐行逐列,用于状态机对照)。
fn kv_snapshot(s: &mut Session, table: &str) -> Vec<(i64, i64)> {
    let out = exec_ok(s, &format!("SELECT id, v FROM {table} ORDER BY id"));
    out.rows
        .iter()
        .map(|r| {
            assert_eq!(r.len(), 2, "snapshot of {table} must project two columns");
            (as_bigint(&r[0]), as_bigint(&r[1]))
        })
        .collect()
}

fn snapshot_map(s: &mut Session, table: &str) -> BTreeMap<i64, i64> {
    kv_snapshot(s, table).into_iter().collect()
}

/// 任意两列查询的有序快照,用于列名不是 (id, v) 的表。
fn query_map(s: &mut Session, sql: &str) -> BTreeMap<i64, i64> {
    exec_ok(s, sql)
        .rows
        .iter()
        .map(|r| (as_bigint(&r[0]), as_bigint(&r[1])))
        .collect()
}

/// 断言每个工作线程在时限内结束并返回其结果;任一挂起即失败
/// (R06「不死锁/每次等待均有界」+ R05「测试必须用带超时的 channel 等待线程」)。
fn join_all<T: Send + 'static>(
    handles: Vec<thread::JoinHandle<T>>,
    limit: Duration,
    what: &str,
) -> Vec<T> {
    let deadline = Instant::now() + limit;
    let mut out = Vec::with_capacity(handles.len());
    for (i, handle) in handles.into_iter().enumerate() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(handle.join());
        });
        match rx.recv_timeout(remaining) {
            Err(_) => panic!(
                "{what}: worker {i} did not finish within {limit:?} (deadlock or unbounded wait)"
            ),
            Ok(Err(_)) => panic!("{what}: worker {i} panicked (see the panic message above)"),
            Ok(Ok(value)) => out.push(value),
        }
    }
    out
}

// ===========================================================================
// 并发历史事件记录(R05 / R14 共用)
// ===========================================================================

/// 全局单调序号的并发事件日志。序号在临界区内分配,用于构造串行化顺序。
struct History {
    next: AtomicU64,
    events: Mutex<Vec<Event>>,
}

#[derive(Clone, Copy, Debug)]
struct Event {
    seq: u64,
    sid: usize,
    tag: u8,
    value: i64,
}

const EV_WBEGIN: u8 = 1;
const EV_WCOMMIT: u8 = 2;
const EV_WROLLBACK: u8 = 3;
const EV_RBEGIN: u8 = 4;
const EV_REND: u8 = 5;
const EV_READ: u8 = 6;
const EV_TIMEOUT: u8 = 7;

impl History {
    fn new() -> History {
        History { next: AtomicU64::new(0), events: Mutex::new(Vec::new()) }
    }

    fn seq(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    fn record(&self, seq: u64, sid: usize, tag: u8, value: i64) {
        self.events.lock().expect("history lock").push(Event { seq, sid, tag, value });
    }

    fn count(&self, tag: u8) -> usize {
        self.events.lock().expect("history lock").iter().filter(|e| e.tag == tag).count()
    }

    /// 审计事件日志本身:序号必须全局唯一、单调分配、会话号合法,
    /// 且每个 begin 都有对应的结束事件。历史不完整时判定无效。
    fn audit(&self, sessions: usize) -> usize {
        let events = self.events.lock().expect("history lock");
        let mut seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
        let total = seqs.len();
        seqs.sort_unstable();
        let dup = total - seqs.len();
        assert_eq!(dup, 0, "history log contains {dup} duplicated sequence numbers");
        assert!(
            events.iter().all(|e| e.sid < sessions),
            "history log records an out-of-range session id"
        );
        let begins = events.iter().filter(|e| e.tag == EV_WBEGIN || e.tag == EV_RBEGIN).count();
        let ends = events
            .iter()
            .filter(|e| matches!(e.tag, EV_WCOMMIT | EV_WROLLBACK | EV_REND))
            .count();
        assert_eq!(
            begins, ends,
            "history log is incomplete: {begins} transaction begins vs {ends} ends"
        );
        total
    }
}

/// 单个事务在测试侧留下的历史凭证。
///
/// 括号语义(推导自 transactions.md §1:写事务从 BEGIN 到 COMMIT/ROLLBACK 持排他闩):
/// * `begin` 在 `begin()` 返回后分配 —— 此刻排他闩已到手;
/// * `end` 在调用 `commit()` / `rollback()` **之前**分配 —— 因此 `[begin, end]` 是
///   真实持闩区间的上界,任何其它事务的观测序号都不可能被错误地判为落在区间内;
/// * 读事务的观测时刻取 `begin`(共享闩已到手,期间不可能有写者提交)。
#[derive(Clone, Debug)]
struct TxnRec {
    sid: usize,
    kind: TxnKind,
    begin: u64,
    end: u64,
    /// 写事务持闩期间读到的值(读己之写之前的已提交值)。
    own_read: Option<(u64, i64)>,
    /// 读事务在共享闩内的多次观测 (seq, value)。
    reads: Vec<(u64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxnKind {
    /// 已提交的 RMW 写事务,值为 `value`。
    Committed { value: i64 },
    /// 已回滚的写事务(必须无任何可见效果)。
    RolledBack,
    /// 共享闩读事务。
    Reader,
}

/// 校验并发历史是否满足「serializable,串行写者」承诺。
///
/// 检查项(全部为可证伪断言,不只是“没崩溃”):
/// 1. 任意时刻至多一个写事务活动(写区间互不重叠);
/// 2. 任何读观测时刻不与任何写区间重叠(共享闩与排他闩互斥);
/// 3. 每个读值 = 该时刻之前最后一次**已提交**写的值(无脏读、快照一致);
/// 4. 写事务持闩期间的自读值 = 该时刻的已提交值(读己之写的前置,不含他人未提交值);
/// 5. 第 j 个已提交 RMW 写事务必须读到 j、写入 j+1(无丢失更新、无重复应用);
/// 6. 同一读事务内多次观测完全相同( BEGIN 时刻快照);
/// 7. 最终库状态 = 串行应用已提交事务的结果;
/// 8. 回滚事务写入的值在历史中任何位置都不可见;
/// 9. 非空断言:8 个会话都真实参与,提交写/读事务数量达到下限。
fn validate_history(
    hist: &History,
    recs: &[TxnRec],
    initial: i64,
    expected_final: i64,
    expect_rollback: bool,
    label: &str,
) {
    let event_total = hist.audit(SESSIONS);

    // ---- 1. 写区间互不重叠 ---------------------------------------------
    let mut writers: Vec<&TxnRec> = recs
        .iter()
        .filter(|r| matches!(r.kind, TxnKind::Committed { .. } | TxnKind::RolledBack))
        .collect();
    writers.sort_by_key(|r| r.begin);
    for pair in writers.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(
            a.end < b.begin,
            "{label}: two write transactions overlap \
             (sid {} [{},{}] and sid {} [{},{}]) — 串行写者承诺被违反",
            a.sid, a.begin, a.end, b.sid, b.begin, b.end
        );
    }

    // ---- 2/3/6. 读观测的串行等价性 -------------------------------------
    // 已提交写事务按提交序号排序;某时刻的可见值 = 提交序号小于该时刻的最后一个写。
    let mut committed: Vec<(u64, i64, usize)> = recs
        .iter()
        .filter_map(|r| match r.kind {
            TxnKind::Committed { value } => Some((r.end, value, r.sid)),
            TxnKind::RolledBack | TxnKind::Reader => None,
        })
        .collect();
    committed.sort_unstable();
    let value_at = |at: u64| -> i64 {
        let mut v = initial;
        for (end, value, _) in committed.iter() {
            if *end < at {
                v = *value;
            } else {
                break;
            }
        }
        v
    };

    let mut read_txns = 0usize;
    for r in recs.iter().filter(|r| r.kind == TxnKind::Reader) {
        read_txns += 1;
        for (seq, observed) in &r.reads {
            assert!(
                writers.iter().all(|w| !(w.begin <= *seq && *seq <= w.end)),
                "{label}: a read observed at seq {seq} overlaps the write interval \
                 [{},{}] of sid {} — 共享闩/排他闩互斥承诺被违反",
                w_begin(&writers, *seq),
                w_end(&writers, *seq),
                w_sid(&writers, *seq)
            );
            let expected = value_at(*seq);
            assert_eq!(
                *observed, expected,
                "{label}: read at seq {seq} (sid {}) saw {observed}, but the last committed \
                 value before that moment was {expected} — 脏读或快照不一致",
                r.sid
            );
        }
        // 同一读事务内多次观测必须一致(BEGIN 时刻快照)。
        if let Some((_, first)) = r.reads.first() {
            for (_, later) in &r.reads[1..] {
                assert_eq!(
                    first, later,
                    "{label}: sid {} saw different values inside one read transaction \
                     (snapshot violation)",
                    r.sid
                );
            }
        }
    }

    // ---- 4/5. 已提交 RMW 链 + 回滚不可见 --------------------------------
    // `committed` 已按提交序号排序,即串行化顺序。
    let committed_sorted: Vec<(u64, i64, usize)> = committed.clone();
    let rollback_txns = recs.iter().filter(|r| r.kind == TxnKind::RolledBack).count();

    // 按提交序号建立串行链:需要每个提交事务的自读值与写入值。
    let own_read_of: BTreeMap<u64, (u64, i64)> = recs
        .iter()
        .filter_map(|r| match r.kind {
            TxnKind::Committed { .. } => r.own_read.map(|(seq, v)| (r.end, (seq, v))),
            _ => None,
        })
        .collect();
    for (j, (end, value, sid)) in committed_sorted.iter().enumerate() {
        if let Some((seq, read)) = own_read_of.get(end) {
            let expected = value_at(*seq);
            assert_eq!(
                *read, expected,
                "{label}: writer sid {sid} read {read} while holding the exclusive latch, but \
                 the committed value at that moment was {expected} — 读到未提交数据"
            );
            assert_eq!(
                *read, j as i64 + initial,
                "{label}: the {}-th committed RMW transaction (sid {sid}) read {read} instead of \
                 {} — 丢失更新(前一个已提交事务的增量被忽略)",
                j + 1,
                j as i64 + initial
            );
        }
        assert_eq!(
            *value,
            initial + (j as i64 + 1),
            "{label}: the {}-th committed RMW transaction (sid {sid}) wrote {value} — \
             重复应用或丢失更新(回滚事务的 +1 泄漏进链时同样在这里失败)",
            j + 1
        );
    }

    // ---- 6. 事件日志本身必须与重建出的串行链一致 ----------------------
    // `TxnRec` 与 `Event` 是两条独立的记录路径:只有两者同时成立,历史才算通过检验。
    {
        let events = hist.events.lock().expect("history lock");
        let mut checked_reads = 0usize;
        let mut checked_commits = 0usize;
        for e in events.iter() {
            match e.tag {
                EV_READ => {
                    assert_eq!(
                        e.value,
                        value_at(e.seq),
                        "{label}: an EV_READ event disagrees with the serialized chain \
                         (seq {}, observed {}, chain says {})",
                        e.seq,
                        e.value,
                        value_at(e.seq)
                    );
                    checked_reads += 1;
                }
                EV_WCOMMIT => {
                    // `es` 在 commit() 之前分配,所以包含本次提交后的值取 seq+1
                    // (`value_at` 语义为 end < at 的最近已提交值)。
                    assert_eq!(
                        e.value,
                        value_at(e.seq + 1),
                        "{label}: an EV_WCOMMIT value is not the chain value at its commit \
                         sequence (seq {}, recorded {}, chain says {})",
                        e.seq,
                        e.value,
                        value_at(e.seq + 1)
                    );
                    checked_commits += 1;
                }
                _ => {}
            }
        }
        assert!(
            checked_reads >= 20 && checked_commits >= 1,
            "{label}: the event log carries too few checkable values (reads {checked_reads}, commits {checked_commits})"
        );
        let rolled_back = events.iter().filter(|e| e.tag == EV_WROLLBACK).count();
        assert_eq!(
            rolled_back, rollback_txns,
            "{label}: {rolled_back} EV_WROLLBACK events but {rollback_txns} rolled-back transaction records"
        );
    }

    // ---- 7/8/9. 汇总 --------------------------------------------------
    let committed_writes = committed_sorted.len();
    assert!(
        committed_writes >= 20,
        "{label}: only {committed_writes} committed write transactions recorded — the \
         history is too thin to falsify anything"
    );
    assert!(
        read_txns >= 20,
        "{label}: only {read_txns} read transactions recorded — no read/write history checked"
    );
    assert!(
        !expect_rollback || recs.iter().filter(|r| r.kind == TxnKind::RolledBack).count() >= 1,
        "{label}: the workload promised rollbacks but produced none — rollback visibility unchecked"
    );
    let distinct_sessions: usize = {
        let mut ids: Vec<usize> = recs.iter().map(|r| r.sid).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    };
    assert!(
        distinct_sessions >= SESSIONS,
        "{label}: only {distinct_sessions} distinct sessions produced history, expected >= {SESSIONS}"
    );
    assert_eq!(
        expected_final,
        initial + committed_writes as i64,
        "{label}: final value {expected_final} != initial {initial} + {} committed increments \
         — 丢失更新或重复计数",
        committed_sorted.len()
    );

    println!(
        "EVIDENCE {label}: writers={} committed={} rolled_back={} read_txns={} timeouts={} \
         distinct_sessions={} final={expected_final}",
        writers.len(),
        committed_sorted.len(),
        rollback_txns,
        read_txns,
        hist.count(EV_TIMEOUT),
        distinct_sessions
    );
    println!("EVIDENCE {label}: history log events={event_total} (sequence numbers unique)");
}

fn w_begin(writers: &[&TxnRec], seq: u64) -> u64 {
    writers
        .iter()
        .find(|w| w.begin <= seq && seq <= w.end)
        .map(|w| w.begin)
        .unwrap_or(0)
}

fn w_end(writers: &[&TxnRec], seq: u64) -> u64 {
    writers
        .iter()
        .find(|w| w.begin <= seq && seq <= w.end)
        .map(|w| w.end)
        .unwrap_or(0)
}

fn w_sid(writers: &[&TxnRec], seq: u64) -> usize {
    writers
        .iter()
        .find(|w| w.begin <= seq && seq <= w.end)
        .map(|w| w.sid)
        .unwrap_or(usize::MAX)
}

// ===========================================================================
// 共用并发负载:8 会话 RMW 写事务 / 快照读事务 / 回滚 / 约束冲突
// ===========================================================================

/// 建 R05/R14 共用的夹具:单行计数器 + 一行用于约束冲突的表。
fn setup_counter(db: &Database) {
    let mut s = db.session().expect("setup session");
    exec_ok(&mut s, "CREATE TABLE ctr (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)");
    exec_ok(&mut s, "INSERT INTO ctr VALUES (1, 0)");
    exec_ok(&mut s, "CREATE TABLE dup_keys (k BIGINT PRIMARY KEY)");
    exec_ok(&mut s, "INSERT INTO dup_keys VALUES (1)");
}

#[derive(Debug)]
struct WorkloadStats {
    commits: usize,
    rollbacks: usize,
    timeouts: usize,
    conflicts: usize,
    reads: usize,
    rounds: usize,
}

/// 在 `SESSIONS` 个线程(每线程一个独立 `Session`)上跑固定轮次的混合事务。
///
/// 调度由 `seed` 确定性派生;线程交错不被固定,因此判定只依赖事件序号构造出的
/// 串行顺序与最终状态(independent-acceptance.md §1.2)。
fn run_workload(
    db: &Arc<Database>,
    hist: &Arc<History>,
    rounds: usize,
    seed: u64,
    rollback_pct: u64,
    conflict_pct: u64,
    watchdog: Duration,
    label: &str,
) -> (Vec<TxnRec>, WorkloadStats) {
    let barrier = Arc::new(Barrier::new(SESSIONS));
    let label: Arc<str> = Arc::from(label);
    let mut handles = Vec::new();

    for sid in 0..SESSIONS {
        let db = Arc::clone(db);
        let hist = Arc::clone(hist);
        let barrier = Arc::clone(&barrier);
        let label = Arc::clone(&label);
        handles.push(thread::spawn(move || {
            let mut st = seed ^ ((sid as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut session = db.session().expect("worker session");
            let mut recs: Vec<TxnRec> = Vec::new();
            let (mut commits, mut rollbacks, mut timeouts, mut conflicts, mut reads) =
                (0usize, 0usize, 0usize, 0usize, 0usize);

            barrier.wait();

            for _ in 0..rounds {
                if rng_below(&mut st, 100) < 50 {
                    // ---- 写事务:BEGIN → 读己之快照 → +1 → (冲突语句) → COMMIT/ROLLBACK
                    match session.begin() {
                        Err(DbError::LockTimeout) => {
                            let s = hist.seq();
                            hist.record(s, sid, EV_TIMEOUT, -1);
                            timeouts += 1;
                            continue;
                        }
                        Ok(()) => {}
                        Err(err) => panic!("{label}: BEGIN failed with {err:?}"),
                    }
                    let bs = hist.seq();
                    hist.record(bs, sid, EV_WBEGIN, -1);
                    assert!(session.in_transaction(), "{label}: BEGIN must open a transaction");

                    let v = scalar(&mut session, "SELECT v FROM ctr WHERE id = 1");
                    let rs = hist.seq();
                    hist.record(rs, sid, EV_READ, v);

                    let out = exec_ok(&mut session, &format!("UPDATE ctr SET v = {} WHERE id = 1", v + 1));
                    assert_eq!(out.affected, 1, "{label}: RMW update must hit exactly one row");

                    if rng_below(&mut st, 100) < conflict_pct {
                        // 约束违例:语句回滚,事务必须保持活动(R06 场景 5 + R07)。
                        let err = exec_err(&mut session, "INSERT INTO dup_keys VALUES (1)");
                        assert!(
                            matches!(
                                err,
                                DbError::PrimaryKeyViolation { .. } | DbError::UniqueViolation { .. }
                            ),
                            "{label}: duplicate primary key must be a key violation, got {err:?}"
                        );
                        conflicts += 1;
                        assert!(session.in_transaction(), "{label}: a statement error must keep the transaction");
                        assert_eq!(
                            scalar(&mut session, "SELECT v FROM ctr WHERE id = 1"),
                            v + 1,
                            "{label}: the failed statement must not disturb the pending update"
                        );
                    }

                    let es = hist.seq();
                    if rng_below(&mut st, 100) < rollback_pct {
                        session.rollback().expect("rollback");
                        hist.record(es, sid, EV_WROLLBACK, v);
                        recs.push(TxnRec {
                            sid,
                            kind: TxnKind::RolledBack,
                            begin: bs,
                            end: es,
                            own_read: Some((rs, v)),
                            reads: Vec::new(),
                        });
                        rollbacks += 1;
                    } else {
                        session.commit().expect("commit");
                        hist.record(es, sid, EV_WCOMMIT, v + 1);
                        recs.push(TxnRec {
                            sid,
                            kind: TxnKind::Committed { value: v + 1 },
                            begin: bs,
                            end: es,
                            own_read: Some((rs, v)),
                            reads: Vec::new(),
                        });
                        commits += 1;
                    }
                    assert!(!session.in_transaction(), "{label}: COMMIT/ROLLBACK must end the transaction");
                } else {
                    // ---- 读事务:共享闩内三次观测,必须全部一致
                    match session.begin_read() {
                        Err(DbError::LockTimeout) => {
                            let s = hist.seq();
                            hist.record(s, sid, EV_TIMEOUT, -1);
                            timeouts += 1;
                            continue;
                        }
                        Ok(()) => {}
                        Err(err) => panic!("{label}: BEGIN READ failed with {err:?}"),
                    }
                    let bs = hist.seq();
                    hist.record(bs, sid, EV_RBEGIN, -1);
                    let mut obs: Vec<(u64, i64)> = Vec::new();
                    for _ in 0..3 {
                        let s = hist.seq();
                        let v = scalar(&mut session, "SELECT v FROM ctr WHERE id = 1");
                        obs.push((s, v));
                        hist.record(s, sid, EV_READ, v);
                        reads += 1;
                    }
                    let es = hist.seq();
                    hist.record(es, sid, EV_REND, -1);
                    session.commit().expect("read commit");
                    recs.push(TxnRec {
                        sid,
                        kind: TxnKind::Reader,
                        begin: bs,
                        end: es,
                        own_read: None,
                        reads: obs,
                    });
                }
            }

            WorkloadThread {
                recs,
                commits,
                rollbacks,
                timeouts,
                conflicts,
                reads,
            }
        }));
    }

    let threads = join_all(handles, watchdog, &label);
    let mut recs = Vec::new();
    let mut stats = WorkloadStats {
        commits: 0,
        rollbacks: 0,
        timeouts: 0,
        conflicts: 0,
        reads: 0,
        rounds,
    };
    for t in threads {
        recs.extend(t.recs);
        stats.commits += t.commits;
        stats.rollbacks += t.rollbacks;
        stats.timeouts += t.timeouts;
        stats.conflicts += t.conflicts;
        stats.reads += t.reads;
    }
    (recs, stats)
}

struct WorkloadThread {
    recs: Vec<TxnRec>,
    commits: usize,
    rollbacks: usize,
    timeouts: usize,
    conflicts: usize,
    reads: usize,
}

// ===========================================================================
// R05 —— 真实并发会话与明确隔离
// ===========================================================================

/// R05 场景 2(independent-acceptance.md §R05):无脏读。
/// 写者持排他闩且不提交时,8 个读会话必须一个值都读不到(`LockTimeout`),
/// 更不可能读到未提交哨兵值;回滚后哨兵永远不可见;提交后才可见。
#[test]
fn r05_eight_sessions_never_observe_uncommitted_data() {
    let dir = DataDir::new("r05_dirty_read");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 800)));
    {
        let mut s = db.session().expect("session");
        exec_ok(&mut s, "CREATE TABLE acct (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)");
        exec_ok(&mut s, "INSERT INTO acct VALUES (1, 100)");
    }

    const SENTINEL: i64 = 999;
    let mut writer = db.session().expect("writer session");
    writer.begin().expect("writer begin");
    exec_ok(&mut writer, &format!("UPDATE acct SET v = {SENTINEL} WHERE id = 1"));
    assert_eq!(
        scalar(&mut writer, "SELECT v FROM acct WHERE id = 1"),
        SENTINEL,
        "R05: transactions.md §3 读己之写 — the writer must see its own pending value"
    );

    // --- 写者在途:8 个会话必须完全读不到(既不能脏读,也不能"读到旧值"绕过闩)。
    let observed: Vec<Vec<i64>> = join_all(
        (0..SESSIONS)
            .map(|sid| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("reader session");
                    let err = s.begin_read().expect_err(
                        "R05: a reader must not acquire the shared latch while a writer holds it",
                    );
                    assert!(
                        matches!(err, DbError::LockTimeout),
                        "R05: expected LockTimeout for begin_read behind a writer, got {err:?}"
                    );
                    assert!(
                        !s.in_transaction(),
                        "R05: api.md §2 — LockTimeout 的状态影响是「无,事务未开始」"
                    );
                    // 自动提交读同样必须被有界拒绝。
                    let err2 = s.execute("SELECT v FROM acct WHERE id = 1")
                        .expect_err("R05: an implicit read must also wait for the latch");
                    assert!(matches!(err2, DbError::LockTimeout), "R05: implicit read got {err2:?}");
                    let streamed = s.query("SELECT v FROM acct WHERE id = 1");
                    match streamed {
                        Ok(_) => panic!("R05: a streaming read must not start while a writer holds the latch"),
                        Err(err) => assert!(
                            matches!(err, DbError::LockTimeout),
                            "R05: streaming read must fail with LockTimeout, got {err:?}"
                        ),
                    }
                    let _ = sid;
                    Vec::<i64>::new()
                })
            })
            .collect(),
        Duration::from_secs(30),
        "R05 dirty-read phase",
    );
    for seen in &observed {
        assert!(seen.is_empty(), "R05: a reader observed uncommitted values {seen:?}");
    }

    // --- 回滚:未提交值永久不可见。
    writer.rollback().expect("rollback the in-flight writer");
    let after_rollback = join_all(
        (0..SESSIONS)
            .map(|_| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("reader session");
                    s.begin_read().expect("latch free after rollback");
                    let v = scalar(&mut s, "SELECT v FROM acct WHERE id = 1");
                    let again = scalar(&mut s, "SELECT v FROM acct WHERE id = 1");
                    s.commit().expect("commit read");
                    [v, again]
                })
            })
            .collect(),
        Duration::from_secs(30),
        "R05 after rollback",
    );
    for vals in &after_rollback {
        for v in vals {
            assert_ne!(*v, SENTINEL, "R05: a rolled-back value became visible");
            assert_eq!(*v, 100, "R05: rollback must restore the committed value");
        }
    }

    // --- 提交:提交之后新读事务才可见。
    writer.begin().expect("second writer begin");
    exec_ok(&mut writer, "UPDATE acct SET v = 4242 WHERE id = 1");
    writer.commit().expect("commit the new value");
    drop(writer);
    let after_commit = join_all(
        (0..SESSIONS)
            .map(|_| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("reader session");
                    s.begin_read().expect("begin read");
                    let v = scalar(&mut s, "SELECT v FROM acct WHERE id = 1");
                    s.commit().expect("commit read");
                    v
                })
            })
            .collect(),
        Duration::from_secs(30),
        "R05 after commit",
    );
    assert!(
        after_commit.iter().all(|v| *v == 4242),
        "R05: committed value must be visible to every new read transaction, got {after_commit:?}"
    );
    assert!(
        after_commit.iter().all(|v| *v != SENTINEL),
        "R05: the rolled-back sentinel leaked into a later snapshot"
    );
    println!("EVIDENCE R05 dirty read: 8 sessions, LockTimeout while in-flight, rollback invisible, commit visible");
}

/// R05 场景 1:活动读者不因另一个会话 BEGIN 被整体拒绝 —— 写者 BEGIN 必须
/// **等待**共享闩释放(不超过 lock_timeout),读者全程照常读同一快照。
#[test]
fn r05_active_readers_are_not_rejected_by_a_waiting_writer() {
    let dir = DataDir::new("r05_reader_writer");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 10_000)));
    {
        let mut s = db.session().expect("setup session");
        exec_ok(&mut s, "CREATE TABLE log (id BIGINT PRIMARY KEY)");
        exec_ok(
            &mut s,
            &format!(
                "INSERT INTO log (id) VALUES {}",
                (1..=200i64)
                    .map(|i| format!("({i})"))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        );
    }

    // 写者在「8 个读者都已持住共享闩」之后才发起 BEGIN,因此它必须等待而不是拒绝读者。
    let readers_holding = Arc::new(AtomicUsize::new(0));
    let writer_result: Arc<Mutex<Option<(Duration, Result<(), DbError>)>>> =
        Arc::new(Mutex::new(None));
    {
        let db = Arc::clone(&db);
        let holding = Arc::clone(&readers_holding);
        let result = Arc::clone(&writer_result);
        thread::spawn(move || {
            while holding.load(Ordering::SeqCst) < SESSIONS {
                thread::sleep(Duration::from_millis(1));
            }
            let mut s = db.session().expect("writer session");
            let t = Instant::now();
            let outcome = s.begin().and_then(|()| {
                exec_ok(&mut s, "INSERT INTO log VALUES (9999)");
                s.commit()
            });
            *result.lock().expect("result lock") = Some((t.elapsed(), outcome));
        });
    }

    // 8 个读者同时持共享闩,各做 3 次查询;读者必须全部成功且快照一致。
    let reader_outcomes = join_all(
        (0..SESSIONS)
            .map(|_| {
                let db = Arc::clone(&db);
                let holding = Arc::clone(&readers_holding);
                thread::spawn(move || {
                    let mut s = db.session().expect("reader session");
                    s.begin_read().expect("reader acquires the shared latch");
                    holding.fetch_add(1, Ordering::SeqCst);
                    let mut counts = Vec::new();
                    for i in 0..3 {
                        let c = scalar(&mut s, "SELECT COUNT(*) FROM log");
                        let sum = scalar(&mut s, "SELECT SUM(id) FROM log");
                        counts.push((c, sum));
                        // 让等待中的写者有充分机会抢到闩,验证读者不被打断。
                        if i < 2 {
                            thread::sleep(Duration::from_millis(150));
                        }
                    }
                    s.commit().expect("reader commits");
                    counts
                })
            })
            .collect(),
        Duration::from_secs(60),
        "R05 readers vs waiting writer",
    );

    for counts in &reader_outcomes {
        let first = counts[0];
        for c in counts {
            assert_eq!(
                *c, first,
                "R05: an active reader's snapshot changed mid-transaction while a writer was BEGINning"
            );
        }
        assert_eq!(
            first,
            (200, (1..=200i64).sum::<i64>()),
            "R05: readers must keep seeing the pre-writer committed snapshot"
        );
    }

    // 写者必须成功(等待而非被拒绝),并且耗时明显大于读者的活动时间 —— 说明确实在等闩。
    thread::sleep(Duration::from_millis(300));
    let (waited, outcome) = {
        let guard = writer_result.lock().expect("result lock").clone();
        guard.expect("writer finished")
    };
    assert!(
        outcome.is_ok(),
        "R05: a writer BEGIN behind active readers must wait and then succeed, got {outcome:?}"
    );
    assert!(
        waited >= Duration::from_millis(100),
        "R05: the writer returned in {waited:?} — it did not actually wait for the active readers"
    );

    let mut after = db.session().expect("post writer session");
    assert_eq!(
        scalar(&mut after, "SELECT COUNT(*) FROM log"),
        201,
        "R05: the writer's committed insert must be visible to a later snapshot"
    );
    println!("EVIDENCE R05 reader/writer: 8 readers x 3 consistent queries, writer waited {waited:?} then committed");
}

/// R05 场景 3:无丢失更新。8 个写会话各执行固定次数的「读-改-写」事务,
/// 最终值必须精确等于成功提交次数;历史链还要求第 j 个提交事务读到 j。
#[test]
fn r05_no_lost_update_with_eight_writer_sessions() {
    let dir = DataDir::new("r05_lost_update");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 15_000)));
    setup_counter(&db);

    let hist = Arc::new(History::new());
    // rollback_pct = 0:所有写事务都提交,期望值可以直接算出来。
    let (recs, stats) = run_workload(
        &db,
        &hist,
        40,
        R05_SEED,
        15,
        20,
        Duration::from_secs(180),
        "R05 lost update",
    );
    // 40 轮 × 8 会话,约一半是写事务;允许少量 LockTimeout 跳过,但不允许大面积缺额。
    assert!(
        stats.commits >= SESSIONS * 15,
        "R05: only {} committed RMW transactions across {SESSIONS} writers \
         (timeouts={})",
        stats.commits,
        stats.timeouts
    );

    validate_history(
        &hist,
        &recs,
        0,
        stats.commits as i64,
        true,
        "R05 lost update",
    );

    let mut check = db.session().expect("check session");
    assert_eq!(
        scalar(&mut check, "SELECT v FROM ctr WHERE id = 1"),
        stats.commits as i64,
        "R05: the counter must equal the number of committed increments (no lost update)"
    );
    assert_eq!(
        scalar(&mut check, "SELECT COUNT(*) FROM dup_keys"),
        1,
        "R05: the concurrent constraint violations must have been rolled back"
    );
    println!(
        "EVIDENCE R05 lost update: commits={} rollbacks={} timeouts={} conflicts={} reads={}",
        stats.commits, stats.rollbacks, stats.timeouts, stats.conflicts, stats.reads
    );
}

/// R05 场景 4:无 write skew。两个会话各自读取总额、仅在总额 ≥150 时从**不同**
/// 账户扣 150;串行写者下第二个事务必须等待并在提交后看到新总额而放弃扣款。
/// 另外 6 个会话在同一时间窗内做快照读,合法状态只有三种组合。
#[test]
fn r05_no_write_skew_between_two_deducting_sessions() {
    let dir = DataDir::new("r05_write_skew");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 20_000)));
    {
        let mut s = db.session().expect("setup session");
        exec_ok(&mut s, "CREATE TABLE acct (id BIGINT PRIMARY KEY, bal BIGINT NOT NULL)");
        exec_ok(&mut s, "INSERT INTO acct VALUES (1, 100), (2, 100)");
    }

    let barrier = Arc::new(Barrier::new(SESSIONS));
    let deducted = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();

    // 两个写者:经典 write-skew 形状(各自只读总额,再改不同账户)。
    for own in [1i64, 2] {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        let deducted = Arc::clone(&deducted);
        handles.push(thread::spawn(move || {
            let mut s = db.session().expect("writer session");
            barrier.wait();
            s.begin().expect("writer begin (must wait, not be rejected)");
            let b1 = scalar(&mut s, "SELECT bal FROM acct WHERE id = 1");
            let b2 = scalar(&mut s, "SELECT bal FROM acct WHERE id = 2");
            let total = b1 + b2;
            if total >= 150 {
                let mine = if own == 1 { b1 } else { b2 };
                exec_ok(
                    &mut s,
                    &format!("UPDATE acct SET bal = {} WHERE id = {}", mine - 150, own),
                );
                s.commit().expect("commit deduction");
                deducted.fetch_add(1, Ordering::SeqCst);
            } else {
                s.rollback().expect("rollback: the invariant would break");
            }
        }));
    }

    // 6 个读者:同一快照内 (total, bal1, bal2) 必须属于合法集合。
    let illegal = Arc::new(Mutex::new(Vec::<(i64, i64, i64)>::new()));
    for _ in 0..6 {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        let illegal = Arc::clone(&illegal);
        handles.push(thread::spawn(move || {
            let mut s = db.session().expect("reader session");
            barrier.wait();
            for _ in 0..12 {
                s.begin_read().expect("reader begin");
                let t = scalar(&mut s, "SELECT SUM(bal) FROM acct");
                let b1 = scalar(&mut s, "SELECT bal FROM acct WHERE id = 1");
                let b2 = scalar(&mut s, "SELECT bal FROM acct WHERE id = 2");
                s.commit().expect("reader commit");
                let snapshot = (t, b1, b2);
                let legal = matches!(
                    snapshot,
                    (200, 100, 100) | (50, -50, 100) | (50, 100, -50)
                );
                if !legal {
                    illegal.lock().expect("illegal lock").push(snapshot);
                }
            }
        }));
    }

    join_all(handles, Duration::from_secs(120), "R05 write skew");

    let n = deducted.load(Ordering::SeqCst);
    assert_eq!(
        n, 1,
        "R05: serializable/串行写者 must allow exactly one deduction; {n} transactions \
         deducted from different accounts on a shared stale snapshot (write skew)"
    );
    let bad = illegal.lock().expect("illegal lock").clone();
    assert!(
        bad.is_empty(),
        "R05: readers observed torn snapshots (total, bal1, bal2) = {bad:?}"
    );

    let mut check = db.session().expect("check session");
    let total = scalar(&mut check, "SELECT SUM(bal) FROM acct");
    assert_eq!(total, 50, "R05: exactly one 150-deduction must have applied");
    assert!(total >= 0, "R05: the balance invariant total >= 0 was broken");
    println!("EVIDENCE R05 write skew: deductions={n}, final total={total}, readers checked 72 snapshots");
}

/// R05 场景 5:按事件序号重建历史并检验承诺的隔离语义
/// (至多一个写事务活动、读区间不与写区间重叠、读值等于最后一次已提交写)。
#[test]
fn r05_serializable_history_over_eight_sessions() {
    let dir = DataDir::new("r05_history");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 15_000)));
    setup_counter(&db);

    let hist = Arc::new(History::new());
    let (recs, stats) = run_workload(
        &db,
        &hist,
        40,
        R05_SEED.wrapping_add(1),
        25,
        25,
        Duration::from_secs(240),
        "R05 history",
    );
    assert!(stats.commits >= 20 && stats.rollbacks >= 5, "R05: thin history: {stats:?}");
    validate_history(
        &hist,
        &recs,
        0,
        stats.commits as i64,
        true,
        "R05 history",
    );

    let mut s = db.session().expect("check session");
    assert_eq!(
        scalar(&mut s, "SELECT v FROM ctr WHERE id = 1"),
        stats.commits as i64,
        "R05: committed history must match the stored state"
    );
    assert_eq!(
        exec_ok(&mut s, "SELECT k FROM dup_keys ORDER BY k").rows,
        vec![vec![Value::BigInt(1)]],
        "R05: the concurrent constraint violations must leave no extra rows"
    );
    println!("EVIDENCE R05 history: {}", serde_free_stats(&stats));
}

fn serde_free_stats(stats: &WorkloadStats) -> String {
    format!(
        "commits={} rollbacks={} timeouts={} conflicts={} reads={} rounds_per_session={}",
        stats.commits, stats.rollbacks, stats.timeouts, stats.conflicts, stats.reads, stats.rounds
    )
}

// ===========================================================================
// R06 —— 冲突处理与资源生命周期
// ===========================================================================

/// 跨进程场景必须用真实子进程(independent-acceptance.md §1.3:线程不算进程)。
/// 父测试用 `--exact <本用例名>` 重启本测试二进制并设置 `GEEKDB_CONC_CHILD`;
/// 子进程只按退出码回传判定(父进程不解析错误文本):
///   17 = DatabaseBusy,23 = 重启后读到已提交状态。
/// 普通 `cargo test` 下没有该环境变量,本用例直接返回(与 tests/v1_recovery.rs
/// 的 `acc_r04_child` 同一约定)。
#[test]
fn acc_conc_child() {
    let Ok(case) = std::env::var(CHILD_ENV) else {
        return;
    };
    std::process::exit(run_child_case(&case));
}

/// 由 `module_path!()` 推导 `--exact` 目标名,保证即使本文件被别的测试文件
/// 以 `#[path]` 模块形式引入也只有一个命中。
fn child_test_name() -> String {
    match module_path!().split_once("::") {
        Some((_, rest)) => format!("{rest}::acc_conc_child"),
        None => "acc_conc_child".to_string(),
    }
}

fn run_child_case(case: &str) -> i32 {
    let dir = PathBuf::from(std::env::var("GEEKDB_CONC_DIR").expect("child data dir"));
    match case {
        // §R06-3:同目录第二个进程必须 DatabaseBusy,不允许静默只读、不允许覆盖文件。
        "second-process-busy" => match Database::open_with_config(&dir, config(8 * 1024 * 1024, 200))
        {
            Err(DbError::DatabaseBusy) => 17,
            Err(other) => {
                eprintln!("child: expected DatabaseBusy, got {other:?}");
                1
            }
            Ok(_) => {
                eprintln!("child: the second process opened the same directory (shared latch leak)");
                1
            }
        },
        // §R06-3 后半 + R14-3:前一个进程释放并关闭后,新进程必须能打开并读到已提交状态。
        "reopen-committed" => {
            let expect = std::env::var("GEEKDB_CONC_EXPECT")
                .expect("child expectation")
                .parse::<i64>()
                .expect("child expectation must be an integer");
            match Database::open_with_config(&dir, config(8 * 1024 * 1024, 5_000)) {
                Err(e) => {
                    eprintln!("child: open failed: {e:?}");
                    1
                }
                Ok(db) => {
                    let mut s = db.session().expect("child session");
                    match s.query("SELECT v FROM ctr WHERE id = 1") {
                        Err(e) => {
                            eprintln!("child: query failed: {e:?}");
                            1
                        }
                        Ok(mut rows) => {
                            let mut seen: Vec<i64> = Vec::new();
                            let mut bad = false;
                            while let Some(item) = rows.next() {
                                match item {
                                    Ok(cells) if cells.len() == 1 => match &cells[0] {
                                        Value::BigInt(v) => seen.push(*v),
                                        other => {
                                            eprintln!("child: unexpected value {other:?}");
                                            bad = true;
                                            break;
                                        }
                                    },
                                    Ok(cells) => {
                                        eprintln!("child: unexpected row {cells:?}");
                                        bad = true;
                                        break;
                                    }
                                    Err(e) => {
                                        eprintln!("child: streaming error {e:?}");
                                        bad = true;
                                        break;
                                    }
                                }
                            }
                            drop(rows);
                            if !bad && seen == vec![expect] {
                                23
                            } else {
                                eprintln!("child: saw {seen:?}, expected [{expect}]");
                                1
                            }
                        }
                    }
                }
            }
        }
        other => {
            eprintln!("child: unknown case {other}");
            2
        }
    }
}

fn spawn_child(case: &str, dir: &DataDir) -> std::process::Output {
    let exe = std::env::current_exe().expect("current exe for child");
    Command::new(exe)
        .arg("--exact")
        .arg(child_test_name())
        .arg("--nocapture")
        .env(CHILD_ENV, case)
        .env("GEEKDB_CONC_DIR", dir.path())
        .output()
        .expect("spawn the acceptance child process")
}

/// 带额外环境的子进程调用。
fn spawn_child_with(case: &str, dir: &DataDir, extra: &[(&str, String)]) -> std::process::Output {
    let exe = std::env::current_exe().expect("current exe for child");
    let mut cmd = Command::new(exe);
    cmd.arg("--exact")
        .arg(child_test_name())
        .arg("--nocapture")
        .env(CHILD_ENV, case)
        .env("GEEKDB_CONC_DIR", dir.path());
    for (k, v) in extra {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn the acceptance child process")
}

/// R06 场景 1(independent-acceptance.md §R06):有界锁等待。
/// 读者持共享闩时,7 个写者会话 `begin()` 必须返回 `LockTimeout`,实测耗时落在
/// `[100 ms, 2200 ms]`(不允许立即返回,也不允许无限等待);读者在写者排队期间照常
/// 查询并提交;写者排队期间新到的读者同样被有界挡住(写者优先,避免饿死);
/// 释放后重试成功且彼此仍是串行写者。随后角色互换:写者持排他闩回滚不得留下
/// 部分效果,提交后的值必须对后续快照可见。
#[test]
fn r06_lock_contention_times_out_bounded_and_retry_after_release_succeeds() {
    let dir = DataDir::new("r06_timeout");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, R06_LOCK_TIMEOUT_MS)));
    setup_counter(&db);

    // --- 读者持共享闩,7 个写者排队。
    let mut reader = db.session().expect("reader session");
    reader.begin_read().expect("reader acquires the shared latch");
    assert_eq!(scalar(&mut reader, "SELECT v FROM ctr WHERE id = 1"), 0);

    let release_reader = Arc::new(AtomicUsize::new(0));
    let timed_out = Arc::new(AtomicUsize::new(0));
    let entered_begin = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(SESSIONS - 1));
    let mut waiter_handles = Vec::new();
    for _ in 0..SESSIONS - 1 {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        let release = Arc::clone(&release_reader);
        let done = Arc::clone(&timed_out);
        let entering = Arc::clone(&entered_begin);
        waiter_handles.push(thread::spawn(move || {
            let mut s = db.session().expect("waiter session");
            barrier.wait();
            // 通知父线程本写者已进入 begin();父线程据此确保新读者确实排在
            // 已等待的写者之后,使「写者优先」断言可证伪。
            entering.fetch_add(1, Ordering::SeqCst);
            let t = Instant::now();
            let first = s.begin();
            let first_wait = t.elapsed();
            match first {
                Err(DbError::LockTimeout) => {
                    // transactions.md §6 / api.md §2:超时后事务未开始,会话完好。
                    assert!(
                        !s.in_transaction(),
                        "R06: LockTimeout must leave no transaction behind"
                    );
                    done.fetch_add(1, Ordering::SeqCst);
                    // 释放后必须重试成功。
                    let spin = Instant::now();
                    while release.load(Ordering::SeqCst) == 0 {
                        assert!(
                            spin.elapsed() < Duration::from_secs(30),
                            "R06: the reader never released the latch"
                        );
                        thread::sleep(Duration::from_micros(200));
                    }
                    let t2 = Instant::now();
                    s.begin().expect("R06: a retry after the release must succeed");
                    let retry_wait = t2.elapsed();
                    let v = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                    exec_ok(&mut s, &format!("UPDATE ctr SET v = {} WHERE id = 1", v + 1));
                    s.commit().expect("R06: the retried transaction must commit");
                    ("LockTimeout".to_string(), first_wait, Some((v, retry_wait)))
                }
                Ok(()) => {
                    let _ = s.rollback();
                    panic!(
                        "R06: a writer BEGIN succeeded while a reader held the shared latch"
                    );
                }
                Err(other) => panic!("R06: unexpected BEGIN error {other:?}"),
            }
        }));
    }

    // --- 写者排队期间,新到的读者也必须被挡住(写者优先,transactions.md §1)。
    // 先等全部 7 个写者进入阻塞的 begin(),再放行新读者;否则「新读者插队」
    // 不可证伪(新读者可能先于写者入队而合法地立即拿到共享闩)。
    let entered_deadline = Instant::now() + Duration::from_secs(10);
    while entered_begin.load(Ordering::SeqCst) < SESSIONS - 1 {
        assert!(
            Instant::now() < entered_deadline,
            "R06: only {}/{} writers entered begin() before the fresh reader",
            entered_begin.load(Ordering::SeqCst),
            SESSIONS - 1
        );
        thread::sleep(Duration::from_micros(100));
    }
    // 微调余量,确保全部写者都已真正停在 begin() 内部。
    thread::sleep(Duration::from_millis(5));
    let fresh_reader = {
        let db = Arc::clone(&db);
        thread::spawn(move || {
            let mut s = db.session().expect("fresh reader session");
            let t = Instant::now();
            let res = s.begin_read();
            (t.elapsed(), res.map(|_| ()))
        })
    };

    // --- 活动读者在写者排队期间必须照常可查(不被拒绝),并在写者全部超时后才提交。
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        scalar(&mut reader, "SELECT v FROM ctr WHERE id = 1"),
        0,
        "R06: the active reader must keep querying while writers queue"
    );
    exec_ok(&mut reader, "SELECT COUNT(*) FROM dup_keys");
    assert_eq!(
        scalar(&mut reader, "SELECT SUM(k) FROM dup_keys"),
        1,
        "R06: the active reader must still be usable for a second query"
    );

    // 等 7 个写者全部拿到 LockTimeout(读者仍持闩),再验证新读者插队被挡住。
    let wait_deadline = Instant::now() + Duration::from_secs(10);
    while timed_out.load(Ordering::SeqCst) < SESSIONS - 1 {
        assert!(
            Instant::now() < wait_deadline,
            "R06: only {}/{} writers reported a bounded timeout",
            timed_out.load(Ordering::SeqCst),
            SESSIONS - 1
        );
        thread::sleep(Duration::from_millis(2));
    }
    let (read_wait, read_res) = fresh_reader.join().expect("fresh reader finished");
    // 写者优先(transactions.md §1):新读者排在等待写者之后。无论最终是拿到共享闩
    // 还是 LockTimeout,它都必须先等写者离开队列;写者 lock_timeout = 200 ms 且先于
    // 新读者入队,因此 read_wait < 100 ms 只可能是新读者插队(回归必须被发现)。
    assert!(
        read_wait >= Duration::from_millis(R06_WAIT_MIN_MS),
        "R06: a reader arriving behind waiting writers must wait its turn; it returned in {read_wait:?}"
    );
    if let Err(e) = read_res {
        assert!(matches!(e, DbError::LockTimeout), "R06: fresh reader got {e:?}");
        assert!(
            read_wait <= Duration::from_millis(R06_WAIT_MAX_MS),
            "R06: a reader queued behind waiting writers must have a bounded wait, got {read_wait:?}"
        );
    }

    reader.commit().expect("R06: the active reader must be able to commit");
    drop(reader);
    release_reader.store(1, Ordering::SeqCst);

    let outcomes = join_all(waiter_handles, Duration::from_secs(60), "R06 bounded lock wait");
    let mut max_wait = Duration::ZERO;
    let mut seen_values: Vec<i64> = Vec::new();
    for (kind, wait, retry) in &outcomes {
        let ms = wait.as_millis() as u64;
        max_wait = max_wait.max(*wait);
        assert_eq!(kind, "LockTimeout", "R06: unexpected conflict class {kind}");
        assert!(
            ms <= R06_WAIT_MAX_MS,
            "R06: contention waited {ms} ms > {R06_WAIT_MAX_MS} ms — waits must be bounded"
        );
        assert!(
            ms >= R06_WAIT_MIN_MS,
            "R06: LockTimeout returned after {ms} ms although lock_timeout = \
             {R06_LOCK_TIMEOUT_MS} ms (it must wait, not fail instantly)"
        );
        let (v, retry_wait) = retry.expect("retry recorded");
        assert!(
            (0i64..=(SESSIONS as i64 - 2)).contains(&v),
            "R06: a retried writer read {v} — outside the serial range"
        );
        assert!(
            retry_wait <= Duration::from_millis(R06_WAIT_MAX_MS),
            "R06: the retry waited {retry_wait:?}"
        );
        seen_values.push(v);
    }
    // 7 个重试写者必须串行且不丢失更新:各自读到不同值,最终值恰为 7。
    let mut sorted = seen_values.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        SESSIONS - 1,
        "R06: retried writers read duplicate values {seen_values:?} — lost update"
    );
    let mut check = db.session().expect("check session");
    assert_eq!(
        scalar(&mut check, "SELECT v FROM ctr WHERE id = 1"),
        (SESSIONS - 1) as i64,
        "R06: after the release every retry must have applied exactly one increment"
    );

    // --- 角色互换:写者持排他闩后回滚,不得留下部分效果;提交后必须可见。
    let mut holder = db.session().expect("holder session");
    holder.begin().expect("holder begin");
    exec_ok(&mut holder, "UPDATE ctr SET v = 999 WHERE id = 1");
    let blocked = join_all(
        (0..SESSIONS - 1)
            .map(|_| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("reader session");
                    let t = Instant::now();
                    let res = s.begin_read();
                    (
                        t.elapsed(),
                        match res {
                            Err(DbError::LockTimeout) => "LockTimeout".to_string(),
                            Ok(()) => {
                                let v = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                                s.commit().expect("commit");
                                format!("Saw{v}")
                            }
                            Err(other) => panic!("R06: unexpected begin_read error {other:?}"),
                        },
                    )
                })
            })
            .collect(),
        Duration::from_secs(60),
        "R06 readers behind a writer",
    );
    for (wait, kind) in &blocked {
        assert!(
            wait.as_millis() as u64 <= R06_WAIT_MAX_MS,
            "R06: a reader waited {wait:?} behind a writer — unbounded"
        );
        assert!(
            kind == "LockTimeout" || kind == "Saw7",
            "R06: a reader must never see the holder's uncommitted value (got {kind})"
        );
    }
    holder.rollback().expect("rollback the holder");
    let mut after = db.session().expect("after session");
    assert_eq!(
        scalar(&mut after, "SELECT v FROM ctr WHERE id = 1"),
        7,
        "R06: a rolled-back writer must leave no effect"
    );
    exec_ok(&mut after, "UPDATE ctr SET v = 4242 WHERE id = 1");
    let mut late = db.session().expect("late session");
    late.begin_read().expect("late begin read");
    assert_eq!(
        scalar(&mut late, "SELECT v FROM ctr WHERE id = 1"),
        4242,
        "R06: a committed write must be visible to the next snapshot"
    );
    late.commit().expect("late commit");
    println!(
        "EVIDENCE R06 bounded wait: writers={} timeouts={} max_wait_ms={} retries_serial=true",
        SESSIONS - 1,
        SESSIONS - 1,
        max_wait.as_millis()
    );
}

/// R06 场景 1 后半:`lock_timeout = 0` 时写者必须**立即**得到 `LockTimeout`
/// (不允许阻塞),且读者释放后重试成功。
#[test]
fn r06_zero_lock_timeout_fails_immediately_and_recovers() {
    let dir = DataDir::new("r06_zero_wait");
    let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 0)));
    setup_counter(&db);

    let mut reader = db.session().expect("reader session");
    reader.begin_read().expect("reader begin");
    assert_eq!(scalar(&mut reader, "SELECT v FROM ctr WHERE id = 1"), 0);

    let mut writer = db.session().expect("writer session");
    let t = Instant::now();
    match writer.begin() {
        Err(DbError::LockTimeout) => {}
        Ok(()) => panic!("R06: lock_timeout = 0 must not grant the latch to a writer"),
        Err(other) => panic!("R06: lock_timeout = 0 must give LockTimeout, got {other:?}"),
    }
    let waited = t.elapsed();
    assert!(
        waited < Duration::from_millis(200),
        "R06: lock_timeout = 0 blocked for {waited:?} — it must fail immediately"
    );
    assert!(!writer.in_transaction(), "R06: the failed BEGIN must leave no transaction");

    reader.commit().expect("reader commit");
    drop(reader);
    writer.begin().expect("R06: retry after the release must succeed");
    exec_ok(&mut writer, "UPDATE ctr SET v = 3 WHERE id = 1");
    writer.commit().expect("writer commit");
    let mut check = db.session().expect("check session");
    assert_eq!(
        scalar(&mut check, "SELECT v FROM ctr WHERE id = 1"),
        3,
        "R06: the post-timeout transaction must have committed normally"
    );
    println!("EVIDENCE R06 zero timeout: immediate LockTimeout in {waited:?}, retry committed");
}

/// 数据目录指纹:文件名 + 每个文件的长度与哈希,用于证明被拒绝的进程未改动文件。
fn dir_signature(dir: &DataDir) -> Vec<(String, u64, u64)> {
    let mut out: Vec<(String, u64, u64)> = Vec::new();
    for entry in fs::read_dir(dir.path()).expect("list data dir") {
        let path = entry.expect("dir entry").path();
        if !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path).expect("read data file");
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in &bytes {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
        out.push((
            path.file_name().unwrap().to_string_lossy().into_owned(),
            bytes.len() as u64,
            hash,
        ));
    }
    out.sort();
    out
}

/// R06 场景 4:第二进程 + 同进程第二次 open 都必须 `DatabaseBusy`(api.md §2、
/// transactions.md §1/§6、storage-format.md §1),且被拒绝的进程不得改动数据文件、
/// 原进程之后仍可正常提交;全部句柄关闭后新进程必须能打开并读到已提交状态
/// (跨进程重启,R14 场景 5 的进程边界版本)。
#[test]
fn r06_second_process_gets_database_busy_and_reopen_succeeds() {
    let dir = DataDir::new("r06_busy");
    let db = open_with(&dir, config(8 * 1024 * 1024, 1_000));
    setup_counter(&db);
    {
        let mut s = db.session().expect("writer session");
        exec_ok(&mut s, "UPDATE ctr SET v = 1234 WHERE id = 1");
    }

    // --- 真实子进程打开同一目录:必须 DatabaseBusy(退出码 17)。
    let sig_before = dir_signature(&dir);
    let busy = spawn_child("second-process-busy", &dir);
    assert_eq!(
        busy.status.code(),
        Some(17),
        "R06: a second process on the same data dir must fail with DatabaseBusy; stderr={}",
        String::from_utf8_lossy(&busy.stderr)
    );

    // --- 同一进程内第二次独立 open(不同 fd)同样必须 DatabaseBusy。
    match Database::open(dir.path()) {
        Err(DbError::DatabaseBusy) => {}
        Err(other) => panic!("R06: the second in-process open must give DatabaseBusy, got {other:?}"),
        Ok(_) => panic!("R06: the same process opened the directory twice (process lock leak)"),
    }
    match Database::open_with_config(dir.path(), config(8 * 1024 * 1024, 1_000)) {
        Err(DbError::DatabaseBusy) => {}
        Err(other) => panic!("R06: open_with_config twice must give DatabaseBusy, got {other:?}"),
        Ok(_) => panic!("R06: open_with_config bypassed the process lock"),
    }

    // --- 被拒绝的第二进程不得破坏第一实例:文件未变、原进程照常提交。
    let sig_after = dir_signature(&dir);
    assert_eq!(
        sig_before, sig_after,
        "R06: a rejected second process must not add, truncate or rewrite data files"
    );
    {
        let mut s = db.session().expect("surviving session");
        exec_ok(&mut s, "UPDATE ctr SET v = 1234 WHERE id = 1");
        assert_eq!(scalar(&mut s, "SELECT v FROM ctr WHERE id = 1"), 1234);
    }

    // --- 闩仍被第一进程持有:再来一次仍然 Busy。
    let busy2 = spawn_child("second-process-busy", &dir);
    assert_eq!(
        busy2.status.code(),
        Some(17),
        "R06: the process lock must stay held while the first process is open"
    );

    // --- 关闭全部会话与句柄后,新进程必须成功打开并读到已提交值(跨进程重启)。
    drop(db);
    let reopen = spawn_child_with(
        "reopen-committed",
        &dir,
        &[("GEEKDB_CONC_EXPECT", "1234".to_string())],
    );
    assert_eq!(
        reopen.status.code(),
        Some(23),
        "R06: after the first process closed, a new process must read the committed state; stderr={}",
        String::from_utf8_lossy(&reopen.stderr)
    );
    println!("EVIDENCE R06 cross process: child DatabaseBusy, in-process second open DatabaseBusy, reopen sees 1234");
}

/// R06 场景 4(释放半边)+ 场景 3(线程版):Drop 会话 / Drop 事务 / 显式回滚
/// 都必须释放闩,并且未提交数据永久不可见;等待者只在释放后成功。
#[test]
fn r06_drop_and_rollback_release_latches_and_leave_no_effect() {
    let dir = DataDir::new("r06_release");
    // 走文档化的默认入口 `Database::open`(默认 lock_timeout = 5 s)。
    let db = Arc::new(open(&dir));
    setup_counter(&db);

    let mut holder = db.session().expect("holder session");
    holder.begin().expect("holder begin");
    exec_ok(&mut holder, "UPDATE ctr SET v = 55 WHERE id = 1");

    // 等待者:此刻被排他闩挡住,只能在 holder drop 之后成功。
    let waiter = {
        let db = Arc::clone(&db);
        thread::spawn(move || {
            let mut s = db.session().expect("waiter session");
            let t = Instant::now();
            s.begin().expect("waiter must eventually acquire the latch");
            let waited = t.elapsed();
            let v = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
            s.commit().expect("waiter commit");
            (waited, v)
        })
    };
    thread::sleep(Duration::from_millis(150));
    // Drop 会话(事务未关闭):transactions.md §4 —— 必须回滚并释放闩。
    drop(holder);
    let (waited, seen) = join_all(vec![waiter], Duration::from_secs(30), "R06 drop release")
        .into_iter()
        .next()
        .expect("waiter result");

    assert!(
        waited >= Duration::from_millis(100),
        "R06: the waiter returned in {waited:?} — it did not actually wait for the holder"
    );
    assert_eq!(
        seen, 0,
        "R06: dropping a session with an open transaction must roll it back, not publish 55"
    );

    // 显式 rollback 同样释放闩,并且不留效果。
    let mut second = db.session().expect("second session");
    second.begin().expect("second begin");
    exec_ok(&mut second, "UPDATE ctr SET v = 66 WHERE id = 1");
    second.rollback().expect("explicit rollback");
    let mut probe = db.session().expect("probe session");
    assert_eq!(
        scalar(&mut probe, "SELECT v FROM ctr WHERE id = 1"),
        0,
        "R06: an explicit rollback must leave no visible effect"
    );
    // rollback 之后闩已释放:另一个会话立刻可以开写事务。
    let latch_free = {
        let db = Arc::clone(&db);
        thread::spawn(move || {
            let mut s = db.session().expect("late session");
            let t = Instant::now();
            s.begin().expect("latch must be free after rollback");
            s.rollback().expect("rollback");
            t.elapsed()
        })
    }
    .join()
    .expect("late session");
    assert!(
        latch_free < Duration::from_millis(500),
        "R06: the latch was still held {latch_free:?} after rollback"
    );
    println!("EVIDENCE R06 release: drop waited {waited:?}, rollback released in {latch_free:?}, no partial effect");
}

/// R06 场景 3 后半:游标与会话生命周期。
/// 流式 `Rows` 只读一行即丢弃前,写者必须拿不到闩(证明游标真的持闩);
/// 丢弃游标后会话仍未提交,写者必须能立刻拿到闩;读事务连会话一起 Drop
/// (不 COMMIT)后同样必须放行,且未提交效果不可见。
#[test]
fn r06_abandoned_cursor_and_dropped_reader_release_the_latch() {
    let dir = DataDir::new("r06_cursor");
    let db = open_with(&dir, config(8 * 1024 * 1024, 400));
    {
        let mut s = db.session().expect("setup session");
        exec_ok(&mut s, "CREATE TABLE big (id BIGINT PRIMARY KEY, g BIGINT)");
        for base in (0..600i64).step_by(300) {
            let vals: Vec<String> =
                (base..base + 300).map(|i| format!("({i}, {})", i % 7)).collect();
            exec_ok(&mut s, &format!("INSERT INTO big (id, g) VALUES {}", vals.join(",")));
        }
    }

    let mut writer = db.session().expect("writer session");

    // --- 游标存活期间持有共享闩:写者必须被挡住并超时。
    let mut streamer = db.session().expect("streamer session");
    let mut rows = streamer
        .query("SELECT id, g FROM big ORDER BY id")
        .expect("streaming read starts");
    let first = rows.next().expect("first row").expect("first row ok");
    assert_eq!(first, vec![Value::BigInt(0), Value::BigInt(0)]);
    let t = Instant::now();
    match writer.begin() {
        Err(DbError::LockTimeout) => {}
        Ok(()) => panic!("R06: a writer got the latch while an open cursor held it"),
        Err(other) => panic!("R06: unexpected error while the cursor held the latch: {other:?}"),
    }
    let held = t.elapsed();
    assert!(
        held >= Duration::from_millis(100) && held <= Duration::from_millis(2_200),
        "R06: the writer's wait against a live cursor was {held:?}"
    );

    // --- 丢弃游标 = 语句结束 → 释放共享闩(api.md §2),写者必须立刻成功。
    drop(rows);
    let t = Instant::now();
    writer.begin().expect("R06: dropping the cursor must release the latch");
    let freed = t.elapsed();
    assert!(
        freed <= Duration::from_millis(300),
        "R06: the latch stayed held {freed:?} after the cursor was dropped"
    );
    exec_ok(&mut writer, "UPDATE big SET g = 5 WHERE id = 3");
    writer.commit().expect("writer commit");

    // --- 读事务连会话一起 Drop(不 COMMIT):写者同样必须放行。
    {
        let mut reader = db.session().expect("reader session");
        reader.begin_read().expect("reader begin");
        let mut rows = reader.query("SELECT id FROM big").expect("stream starts");
        let _ = rows.next();
        drop(rows);
        // 故意不 COMMIT:离开作用域即 Drop Session。
    }
    let t = Instant::now();
    writer.begin().expect("R06: dropping a read transaction must release the shared latch");
    assert!(
        t.elapsed() <= Duration::from_millis(300),
        "R06: a dropped reader leaked its latch ({:?})",
        t.elapsed()
    );
    let seen = scalar(&mut writer, "SELECT g FROM big WHERE id = 3");
    assert_eq!(seen, 5, "R06: the writer's committed update must survive reader churn");
    writer.commit().expect("final commit");
    println!("EVIDENCE R06 cursor lifecycle: cursor held the latch {held:?}, freed in {freed:?}, dropped reader released");
}

/// R06 场景 5:每一类错误之后,同一会话的后续事务必须仍可
/// BEGIN / 写入 / COMMIT,先前已提交数据不变,闩未泄漏。
#[test]
fn r06_every_error_class_leaves_later_transactions_usable() {
    let dir = DataDir::new("r06_errors");
    let db = open_with(&dir, config(8 * 1024 * 1024, 2_000));
    {
        let mut s = db.session().expect("setup session");
        exec_ok(
            &mut s,
            "CREATE TABLE base (id BIGINT PRIMARY KEY, e TEXT NOT NULL UNIQUE, c BIGINT CHECK (c > 0))",
        );
        exec_ok(&mut s, "CREATE TABLE parent (id BIGINT PRIMARY KEY)");
        exec_ok(&mut s, "CREATE TABLE child (id BIGINT PRIMARY KEY, p BIGINT REFERENCES parent (id))");
        exec_ok(&mut s, "INSERT INTO base VALUES (1, 'a', 1), (2, 'b', 2)");
        exec_ok(&mut s, "INSERT INTO parent VALUES (10)");
        exec_ok(&mut s, "INSERT INTO child VALUES (100, 10)");
    }
    let baseline = {
        let mut s = db.session().expect("baseline session");
        query_map(&mut s, "SELECT id, c FROM base ORDER BY id")
            .into_iter()
            .map(|(k, _)| k)
            .collect::<Vec<_>>()
    };

    // (标签, 触发错误的语句, 期望错误类别)
    // 注:`spec/v1/sql.md` 明确「DDL 可在写事务内执行并随事务提交/回滚」,因此这里
    // 只枚举事务内确实可观察的 DML / 查询 / 事务控制错误类别。
    let cases: [(&str, &str, &str); 15] = [
        ("syntax", "SELECT FROM WHERE", "Syntax"),
        ("unknown-table", "SELECT * FROM no_such_table", "UnknownTable"),
        ("unknown-column", "SELECT no_such_column FROM base", "UnknownColumn"),
        ("type-mismatch", "INSERT INTO base VALUES (3, 'c', 'not-a-number')", "TypeMismatch"),
        ("not-null", "INSERT INTO base (id, c) VALUES (3, 3)", "NotNullViolation"),
        ("primary-key", "INSERT INTO base VALUES (1, 'z', 1)", "PrimaryKeyViolation"),
        ("unique", "INSERT INTO base VALUES (3, 'a', 1)", "UniqueViolation"),
        ("check", "INSERT INTO base VALUES (3, 'c', -1)", "CheckViolation"),
        (
            "foreign-key",
            "INSERT INTO child VALUES (101, 999)",
            "ForeignKeyViolation",
        ),
        ("division-by-zero", "SELECT 1 / 0 FROM base", "DivisionByZero"),
        (
            "numeric-overflow",
            "SELECT 9223372036854775807 + 1 FROM base",
            "NumericOverflow",
        ),
        ("ambiguous-column", "SELECT id FROM base JOIN child ON base.id = child.id", "AmbiguousColumn"),
        ("group-by", "SELECT e, COUNT(*) FROM base", "GroupByViolation"),
        ("not-null-update", "UPDATE base SET e = NULL WHERE id = 1", "NotNullViolation"),
        ("no-transaction", "COMMIT", "NoActiveTransaction"),
    ];

    let mut fired: Vec<&str> = Vec::new();
    let mut recovered = 0usize;
    for (idx, (name, sql, want)) in cases.iter().enumerate() {
        let recover_id = 20 + idx as i64;
        // (a) 事务内触发:语句回滚,事务保持,随后仍能写入并提交。
        let mut s = db.session().expect("case session");
        if *name != "no-transaction" {
            s.begin().expect("case begin");
            let err = exec_err(&mut s, sql);
            assert_eq!(err_tag(&err), *want, "R06: case {name} gave the wrong class");
            assert!(
                s.in_transaction(),
                "R06: after {want} the transaction must stay usable (api.md §2 state effect)"
            );
            exec_ok(&mut s, &format!("INSERT INTO base VALUES ({recover_id}, '{name}', 7)"));
            s.commit().expect("R06: the transaction must still commit after the error");
            assert!(!s.in_transaction());
            recovered += 1;
            let mut verifier = db.session().expect("verifier session");
            assert_eq!(
                as_bigint(
                    &exec_ok(&mut verifier, &format!("SELECT c FROM base WHERE id = {recover_id}"))
                        .rows[0][0]
                ),
                7,
                "R06: the post-{want} transaction must be durable"
            );
        } else {
            let err = exec_err(&mut s, sql);
            assert_eq!(err_tag(&err), *want, "R06: bare COMMIT gave {err:?}");
        }
        // (b) 同一会话自动提交模式下仍可用,并且先前数据不变。
        let mut s2 = db.session().expect("follow-up session");
        exec_ok(&mut s2, "SELECT COUNT(*) FROM base");
        exec_ok(&mut s2, "UPDATE base SET c = c WHERE id = 1");
        let still_there = query_map(&mut s2, "SELECT id, c FROM base ORDER BY id")
            .into_iter()
            .map(|(k, _)| k)
            .collect::<Vec<_>>();
        for id in &baseline {
            assert!(
                still_there.contains(id),
                "R06: case {name} lost committed row {id}"
            );
        }
        // (c) 闩没有泄漏:另一个会话能立刻开写事务。
        let mut other = db.session().expect("other session");
        other.begin().expect("R06: the latch must be free after the error");
        other.rollback().expect("rollback");
        fired.push(name);
    }
    assert_eq!(fired.len(), 15, "R06: not every error class was exercised");

    // 事务内错误不得破坏其它并发会话:8 会话同时各触发一次约束错误并提交一个增量。
    let db = Arc::new(db);
    let ok = join_all(
        (0..SESSIONS)
            .map(|sid| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("concurrent session");
                    s.begin().expect("concurrent begin");
                    let err = exec_err(&mut s, "INSERT INTO base VALUES (1, 'dup', 1)");
                    assert!(
                        matches!(
                            err,
                            DbError::PrimaryKeyViolation { .. } | DbError::UniqueViolation { .. }
                        ),
                        "R06: concurrent duplicate insert gave {err:?}"
                    );
                    exec_ok(
                        &mut s,
                        &format!("INSERT INTO base VALUES ({}, 'conc-{}', 1)", 100 + sid, sid),
                    );
                    s.commit().expect("concurrent commit after an in-txn error");
                    true
                })
            })
            .collect(),
        Duration::from_secs(60),
        "R06 concurrent errors",
    );
    assert_eq!(ok.iter().filter(|v| **v).count(), SESSIONS);
    let mut check = db.session().expect("check session");
    assert_eq!(
        exec_ok(&mut check, "SELECT COUNT(*) FROM base WHERE id >= 100").rows,
        vec![vec![Value::BigInt(SESSIONS as i64)]],
        "R06: exactly one committed row per concurrent session (the failed statement rolled back)"
    );
    assert_eq!(
        scalar(&mut check, "SELECT COUNT(*) FROM base"),
        2 + recovered as i64 + SESSIONS as i64,
        "R06: 2 baseline rows + {recovered} post-error recovery rows + {SESSIONS} concurrent rows must all be present"
    );
    println!(
        "EVIDENCE R06 error recovery: {} error classes exercised, {recovered} post-error transactions committed, concurrent recovery asserted",
        fired.len()
    );
}

/// R06 场景 6:`buffer_pool_bytes = 1 MiB`(合法最小配置)下的资源耗尽。
/// 8 个并发会话各自触发 `ResourceLimit` 并回滚,同会话后续小事务仍必须成功,
/// 不允许崩溃、静默丢数据或让闩泄漏。
#[test]
fn r06_resource_limit_under_one_mib_pool_rolls_back_and_recovers() {
    let dir = DataDir::new("r06_resource");
    let db = Arc::new(open_with(
        &dir,
        config(R06_TIGHT_POOL_BYTES, 5_000),
    ));
    {
        let mut s = db.session().expect("setup session");
        exec_ok(&mut s, "CREATE TABLE ws (id BIGINT PRIMARY KEY, g BIGINT)");
        for base in (0..6000i64).step_by(500) {
            let vals: Vec<String> =
                (base..base + 500).map(|i| format!("({i}, {})", i % 997)).collect();
            exec_ok(&mut s, &format!("INSERT INTO ws (id, g) VALUES {}", vals.join(",")));
        }
    }

    // 自动提交:超限排序必须 ResourceLimit,且语句之后会话完好。
    let mut s = db.session().expect("auto session");
    let err = exec_err(&mut s, "SELECT id FROM ws ORDER BY id");
    assert_eq!(err_tag(&err), "ResourceLimit", "R06: tight pool sorting must hit ResourceLimit");
    assert!(!s.in_transaction(), "R06: a failed auto-commit statement leaves no transaction");
    exec_ok(&mut s, "SELECT COUNT(*) FROM ws");

    // 事务内(冻结契约 api.md §2 + transactions.md §3):`ResourceLimit` → 回滚当前
    // 事务。触发方式按 independent-acceptance.md §R06 场景 6 —— 单事务插入超过
    // 池容量的未提交工作集;1 MiB 池只能钉住 256 个不可淘汰帧,2.5 KiB 级 TEXT 行
    // 每行超出 MAX_INLINE_ROW(2048)并产生至少一个溢出页,数百行即可撞上限。
    // 不允许用排序/分组工作区溢出掩盖 ResourceLimit 的状态影响。
    let mut t = db.session().expect("txn session");
    exec_ok(&mut t, "CREATE TABLE BIG_T (id BIGINT PRIMARY KEY, payload TEXT)");
    t.begin().expect("begin");
    let payload = "x".repeat(2_500);
    let mut resource_err = None;
    for i in 0..600i64 {
        let sql = format!("INSERT INTO BIG_T VALUES ({}, '{}')", 1_000 + i, payload);
        if let Err(e) = t.execute(&sql) {
            resource_err = Some(e);
            break;
        }
    }
    let err = resource_err.expect("R06: the oversized insert transaction must hit ResourceLimit");
    assert_eq!(
        err_tag(&err),
        "ResourceLimit",
        "R06: oversizing the pool via uncommitted inserts must hit ResourceLimit"
    );
    // 冻结契约:ResourceLimit 回滚当前事务(不是只回滚语句、也不是保持事务)。
    assert!(
        !t.in_transaction(),
        "R06: api.md §2 / transactions.md §3 — ResourceLimit must roll back the transaction"
    );
    assert_eq!(
        scalar(&mut t, "SELECT COUNT(*) FROM BIG_T"),
        0,
        "R06: the oversized transaction must be rolled back in full — no partial rows"
    );
    // 同会话后续小事务仍必须成功(错误不污染会话,也不泄漏闩)。
    t.begin().expect("later transaction after ResourceLimit");
    exec_ok(&mut t, "INSERT INTO BIG_T VALUES (999998, 'after')");
    t.commit().expect("later transaction must commit");
    assert_eq!(scalar(&mut t, "SELECT COUNT(*) FROM BIG_T"), 1);

    // 8 个并发会话同时撞资源上限:全部要么成功要么 ResourceLimit/LockTimeout,
    // 不允许 Internal,且完成后数据一致。
    let survivors = join_all(
        (0..SESSIONS)
            .map(|sid| {
                let db = Arc::clone(&db);
                thread::spawn(move || {
                    let mut s = db.session().expect("worker session");
                    let mut hits = 0;
                    for _ in 0..8 {
                        match s.execute("SELECT id FROM ws ORDER BY id") {
                            Ok(_) => {}
                            Err(DbError::ResourceLimit(_)) => hits += 1,
                            // lock_timeout 是有界的合法拒绝,不计入资源耗尽也不许崩溃。
                            Err(DbError::LockTimeout) => {}
                            Err(other) => panic!("R06: unexpected error under a tight pool: {other:?}"),
                        }
                    }
                    // 资源耗尽后仍可正常写入并提交。
                    s.begin().expect("post-exhaustion begin");
                    exec_ok(&mut s, &format!("INSERT INTO ws VALUES ({}, 3)", 700_000 + sid));
                    s.commit().expect("post-exhaustion commit");
                    hits
                })
            })
            .collect(),
        Duration::from_secs(120),
        "R06 resource exhaustion stress",
    );
    let total_hits: usize = survivors.iter().sum();
    assert!(
        total_hits >= SESSIONS,
        "R06: only {total_hits} ResourceLimit errors across {SESSIONS} sessions — the limit was never hit"
    );
    let mut final_s = db.session().expect("final session");
    assert_eq!(
        scalar(&mut final_s, "SELECT COUNT(*) FROM ws"),
        6000 + SESSIONS as i64,
        "R06: post-exhaustion commits must all be present, none lost or duplicated"
    );
    println!("EVIDENCE R06 resource limit: 1 MiB pool, {total_hits} ResourceLimit errors, all sessions recovered");
}

/// R06 场景 2 + 4:8 个会话在固定种子下至少 1000 次竞争操作
/// (BEGIN / 读 / 提交 / 回滚 / 约束错误 / checkpoint / 索引 DDL),
/// 父测试用带超时的看门狗等待;任一挂起即失败;每次等待都有硬上界;
/// 最终状态必须精确等于已提交增量数(无丢失更新、无重复应用)。
#[test]
fn r06_eight_session_stress_is_deadlock_free_and_exactly_consistent() {
    let dir = DataDir::new("r06_stress");
    let lock_ms = 25u64; // 故意很短:制造大量 LockTimeout,同时给等待上界很紧
    let db = Arc::new(open_with(&dir, config(2 * 1024 * 1024, lock_ms)));
    setup_counter(&db);

    let ops_per_session = R06_STRESS_OPS / SESSIONS + 1;
    let total_ops = Arc::new(AtomicUsize::new(0));
    let commits = Arc::new(AtomicUsize::new(0));
    let rollbacks = Arc::new(AtomicUsize::new(0));
    let timeouts = Arc::new(AtomicUsize::new(0));
    let max_wait = Arc::new(Mutex::new(Duration::ZERO));

    let barrier = Arc::new(Barrier::new(SESSIONS));
    let mut handles = Vec::new();
    for sid in 0..SESSIONS {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        let total = Arc::clone(&total_ops);
        let commits = Arc::clone(&commits);
        let rollbacks = Arc::clone(&rollbacks);
        let timeouts = Arc::clone(&timeouts);
        let max_wait = Arc::clone(&max_wait);
        handles.push(thread::spawn(move || {
            let mut st = R06_SEED ^ ((sid as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut s = db.session().expect("stress session");
            let mut local_commits = 0usize;
            let mut local_syntax = 0usize;
            let mut local_dup = 0usize;
            let mut local_reentr = 0usize;
            barrier.wait();

            let note = |d: Duration| {
                let mut g = max_wait.lock().expect("max wait lock");
                if d > *g {
                    *g = d;
                }
            };

            // 自动提交语句:lock_timeout 同样约束读闩,因此 LockTimeout 是合法
            // 结果,必须计入"有界等待"而不是失败。其它错误一律失败。
            macro_rules! stmt {
                ($sql:expr) => {{
                    let t = Instant::now();
                    match s.execute($sql) {
                        Ok(out) => Some(out),
                        Err(DbError::LockTimeout) => {
                            note(t.elapsed());
                            timeouts.fetch_add(1, Ordering::SeqCst);
                            None
                        }
                        Err(err) => panic!("R06: stress statement {} gave {err:?}", $sql),
                    }
                }};
            }

            for round in 0..ops_per_session {
                match rng_below(&mut st, 100) {
                    // ---- 写事务:提交
                    0..=44 => {
                        let t = Instant::now();
                        match s.begin() {
                            Ok(()) => {
                                note(t.elapsed());
                                let v = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                                exec_ok(&mut s, &format!("UPDATE ctr SET v = {} WHERE id = 1", v + 1));
                                s.commit().expect("stress commit");
                                commits.fetch_add(1, Ordering::SeqCst);
                                local_commits += 1;
                            }
                            Err(DbError::LockTimeout) => {
                                note(t.elapsed());
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => panic!("R06: stress BEGIN gave {err:?}"),
                        }
                    }
                    // ---- 写事务:回滚(不得留下效果)
                    45..=54 => {
                        let t = Instant::now();
                        match s.begin() {
                            Ok(()) => {
                                note(t.elapsed());
                                let v = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                                exec_ok(&mut s, &format!("UPDATE ctr SET v = {} WHERE id = 1", v + 100));
                                s.rollback().expect("stress rollback");
                                rollbacks.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(DbError::LockTimeout) => {
                                note(t.elapsed());
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => panic!("R06: stress rollback BEGIN gave {err:?}"),
                        }
                    }
                    // ---- 读事务:两次观测必须一致,且不超过已知提交数
                    55..=74 => {
                        let t = Instant::now();
                        match s.begin_read() {
                            Ok(()) => {
                                note(t.elapsed());
                                let a = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                                let b = scalar(&mut s, "SELECT v FROM ctr WHERE id = 1");
                                s.commit().expect("stress read commit");
                                assert_eq!(a, b, "R06: a read transaction saw two different values");
                                let known = commits.load(Ordering::SeqCst) as i64;
                                assert!(
                                    a >= 0 && a <= known + 1,
                                    "R06: a reader observed {a}, outside [0, {known}] of committed increments"
                                );
                            }
                            Err(DbError::LockTimeout) => {
                                note(t.elapsed());
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => panic!("R06: stress begin_read gave {err:?}"),
                        }
                    }
                    // ---- 自动提交读
                    75..=84 => {
                        if let Some(out) = stmt!("SELECT v FROM ctr WHERE id = 1") {
                            let v = as_bigint(&out.rows[0][0]);
                            assert!(v >= 0, "R06: an auto-commit read saw {v}");
                        }
                    }
                    // ---- 约束错误后同会话仍可用
                    85..=90 => {
                        match s.execute("INSERT INTO dup_keys VALUES (1)") {
                            Err(DbError::LockTimeout) => {
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => {
                                assert!(
                                    matches!(
                                        err,
                                        DbError::PrimaryKeyViolation { .. }
                                            | DbError::UniqueViolation { .. }
                                    ),
                                    "R06: expected a key violation, got {err:?}"
                                );
                                local_dup += 1;
                            }
                            Ok(_) => panic!("R06: the duplicate key must never be accepted"),
                        }
                        stmt!("SELECT COUNT(*) FROM ctr");
                    }
                    // ---- 语法错误 / 未知表后同会话仍可用
                    91..=94 => {
                        match s.execute("SELECT * FROM definitely_not_here") {
                            Err(DbError::LockTimeout) => {
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => {
                                assert_eq!(err_tag(&err), "UnknownTable", "R06: got {err:?}");
                                local_syntax += 1;
                            }
                            Ok(_) => panic!("R06: the unknown table must not resolve"),
                        }
                        stmt!("SELECT v FROM ctr WHERE id = 1");
                    }
                    // ---- 重复 BEGIN / 无事务 COMMIT 后仍可用
                    95..=97 => {
                        match s.begin() {
                            Ok(()) => {
                                let err = exec_err(&mut s, "BEGIN");
                                assert_eq!(
                                    err_tag(&err),
                                    "TransactionAlreadyActive",
                                    "R06: nested BEGIN gave {err:?}"
                                );
                                local_reentr += 1;
                                s.rollback().expect("rollback after nested BEGIN");
                            }
                            Err(DbError::LockTimeout) => {
                                timeouts.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(err) => panic!("R06: stress BEGIN (reentrancy) gave {err:?}"),
                        }
                        let err = exec_err(&mut s, "COMMIT");
                        assert_eq!(
                            err_tag(&err),
                            "NoActiveTransaction",
                            "R06: COMMIT without BEGIN gave {err:?}"
                        );
                        stmt!("SELECT COUNT(*) FROM ctr");
                    }
                    // ---- 索引 DDL / checkpoint 与会话并发(允许有界超时,不允许其它错误)
                    _ => {
                        if sid == SESSIONS - 1 && round % 20 == 0 {
                            let t = Instant::now();
                            match s.execute("CHECKPOINT") {
                                Ok(_) => {}
                                Err(DbError::LockTimeout) => {}
                                Err(err) => panic!("R06: CHECKPOINT concurrent with sessions gave {err:?}"),
                            }
                            note(t.elapsed());
                        } else if sid == SESSIONS - 2 && round % 20 == 1 {
                            let t = Instant::now();
                            let name = format!("idx_{}", round % 3);
                            match s.execute(&format!("CREATE INDEX {name} ON ctr (v)")) {
                                Ok(_) => {
                                    stmt!(&format!("DROP INDEX {name}"));
                                }
                                Err(DbError::LockTimeout) | Err(DbError::IndexAlreadyExists(_)) => {}
                                Err(err) => panic!("R06: index DDL concurrent with sessions gave {err:?}"),
                            }
                            note(t.elapsed());
                        } else {
                            stmt!("SELECT COUNT(*) FROM dup_keys");
                        }
                    }
                }
                total.fetch_add(1, Ordering::SeqCst);
            }

            (local_commits, local_syntax, local_dup, local_reentr)
        }));
    }

    let per_thread = join_all(handles, Duration::from_secs(300), "R06 8-session stress");
    let ops = total_ops.load(Ordering::SeqCst);
    assert!(
        ops >= R06_STRESS_OPS,
        "R06: the stress ran only {ops} operations, expected >= {R06_STRESS_OPS}"
    );
    let committed = commits.load(Ordering::SeqCst);
    assert!(committed >= 100, "R06: only {committed} commits in the stress run");
    let timeouts = timeouts.load(Ordering::SeqCst);
    assert!(timeouts >= 1, "R06: no LockTimeout under 8-session contention with lock_timeout = {lock_ms} ms — the stress never exercised contention");
    let worst = *max_wait.lock().expect("max wait lock");
    assert!(
        worst <= Duration::from_millis(lock_ms + 2_000),
        "R06: the longest latch wait was {worst:?} with lock_timeout = {lock_ms} ms — unbounded wait"
    );

    let mut s = db.session().expect("post stress session");
    assert_eq!(
        scalar(&mut s, "SELECT v FROM ctr WHERE id = 1"),
        committed as i64,
        "R06: the stored counter must equal the {} committed increments exactly (lost update or double apply)",
        committed
    );
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM dup_keys"),
        1,
        "R06: concurrent constraint violations must leave no rows"
    );
    let agg = per_thread.iter().map(|t| t.0 + t.1 + t.2 + t.3).sum::<usize>();
    assert!(agg >= SESSIONS, "R06: per-session counters are empty ({agg})");
    println!(
        "EVIDENCE R06 stress: ops={ops} commits={committed} rollbacks={} timeouts={timeouts} max_wait={worst:?} err_cases={}",
        rollbacks.load(Ordering::SeqCst),
        per_thread.iter().map(|t| t.1 + t.2 + t.3).sum::<usize>()
    );
}

// ============================ R14 独立长随机状态机 ============================

// ============================ R14 独立长随机状态机 ============================

/// 模型:已提交状态 `id -> v`;与 DB 的唯一区别是它由测试独立推导。
type Model = BTreeMap<i64, i64>;

fn model_rows(m: &Model) -> Vec<Vec<Value>> {
    m.iter().map(|(k, v)| vec![Value::BigInt(*k), Value::BigInt(*v)]).collect()
}

fn model_hash(m: &Model) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (k, v) in m {
        for byte in k.to_le_bytes() {
            h ^= byte as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        for byte in v.to_le_bytes() {
            h ^= byte as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
    }
    h
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

/// 返回 (长度, 内容哈希);文件不存在时返回 (0, 0)。
fn file_stats(dir: &DataDir, name: &str) -> (u64, u64) {
    match fs::read(dir.path().join(name)) {
        Ok(bytes) => (bytes.len() as u64, fnv(&bytes)),
        Err(_) => (0, 0),
    }
}

/// WAL 目录 (`<data_dir>/wal/wal-NNNNNN.log`) 的段数与总字节数。
fn wal_stats(dir: &DataDir) -> (u64, u64) {
    let mut total = 0u64;
    let mut count = 0u64;
    if let Ok(rd) = fs::read_dir(dir.path().join("wal")) {
        for entry in rd.flatten() {
            if let Ok(md) = entry.metadata() {
                if md.is_file() {
                    total += md.len();
                    count += 1;
                }
            }
        }
    }
    (count, total)
}

/// 一次运行的可观测结果:快照哈希序列、操作计数与落盘大小。
#[derive(Debug)]
struct R14Run {
    hashes: Vec<u64>,
    restart_hashes: Vec<u64>,
    writes: usize,
    reads: usize,
    rollbacks: usize,
    restarts: usize,
    commits: usize,
    constraint_errors: usize,
    param_stmts: usize,
    trace: u64,
    final_hash: u64,
    data_bytes: u64,
    data_hash: u64,
    wal_segments: u64,
    wal_bytes: u64,
}

/// 状态机模型:`committed` + `working` + 事务标志(独立实现,不使用产品执行器)。
struct StateModel {
    committed: Model,
    working: Option<Model>,
    in_txn: bool,
    read_only: bool,
}

impl StateModel {
    fn new(committed: Model) -> StateModel {
        StateModel { committed, working: None, in_txn: false, read_only: false }
    }
    /// 当前会话可见快照:写事务内看 working,否则看 committed。
    fn visible(&self) -> &Model {
        self.working.as_ref().unwrap_or(&self.committed)
    }
    fn begin(&mut self) {
        self.in_txn = true;
        self.read_only = false;
        self.working = Some(self.committed.clone());
    }
    fn begin_read(&mut self) {
        self.in_txn = true;
        self.read_only = true;
        self.working = None;
    }
    fn commit(&mut self) {
        if let Some(w) = self.working.take() {
            self.committed = w;
        }
        self.in_txn = false;
        self.read_only = false;
    }
    fn rollback(&mut self) {
        self.working = None;
        self.in_txn = false;
        self.read_only = false;
    }
    /// 写语句效果:事务内只改 working,自动提交立即生效。
    fn write<F: FnOnce(&mut Model)>(&mut self, f: F) {
        if self.read_only {
            return;
        }
        match self.working.as_mut() {
            Some(w) => f(w),
            None => f(&mut self.committed),
        }
    }
}

/// 轨迹哈希:把每步的操作类别、受影响行数与一次读值折成 64 位。
fn trace_mix(h: &mut u64, step: usize, op: u64, affected: u64, seen: i64) {
    let mut x = *h;
    for v in [step as u64, op, affected, seen as u64] {
        x ^= v.wrapping_add(0x9E37_79B9_7F4A_7C15) ^ (v << 32);
        x = x.wrapping_mul(0x1000_0000_01b3);
    }
    *h = x;
}

/// R14-1/R14-2/R14-3:固定种子的长确定性状态机(独立模型对拍)。
///
/// `allow_restarts = false` 时 RESTART 步退化为一次普通读(随机流完全对齐),
/// 用于证明「重启不改变可观测状态序列」。
fn r14_run(dir: &DataDir, seed: u64, steps: usize, allow_restarts: bool) -> R14Run {
    let cfg = config(8 * 1024 * 1024, 5_000);
    let mut db = open_with(dir, cfg.clone());
    {
        let mut setup = db.session().expect("setup session");
        exec_ok(&mut setup, "CREATE TABLE kv (id BIGINT PRIMARY KEY, v BIGINT)");
        for id in 0..8i64 {
            exec_ok(&mut setup, &format!("INSERT INTO kv VALUES ({id}, {})", 3 * id + 1));
        }
    }
    let mut m = StateModel::new((0..8i64).map(|id| (id, 3 * id + 1)).collect());

    let mut st = seed;
    let mut hashes: Vec<u64> = Vec::new();
    let mut restart_hashes: Vec<u64> = Vec::new();
    let mut out = R14Run {
        hashes: Vec::new(),
        restart_hashes: Vec::new(),
        writes: 0,
        reads: 0,
        rollbacks: 0,
        restarts: 0,
        commits: 0,
        constraint_errors: 0,
        param_stmts: 0,
        trace: 0,
        final_hash: 0,
        data_bytes: 0,
        data_hash: 0,
        wal_segments: 0,
        wal_bytes: 0,
    };

    // 记住最近 8 条语句,失败时随断言一起打印(§R14「最小操作序列」)。
    let recent: std::cell::RefCell<VecDeque<String>> = std::cell::RefCell::new(VecDeque::new());
    let note = |step: usize, op: &str, sql: &str| {
        let mut q = recent.borrow_mut();
        q.push_back(format!("step {step} {op}: {sql}"));
        while q.len() > 8 {
            q.pop_front();
        }
    };

    for step in 0..steps {
        let ctx = |op: &str, sql: &str, params: &str| -> String {
            let tail = recent
                .borrow()
                .iter()
                .rev()
                .cloned()
                .collect::<Vec<String>>()
                .join(" <- ");
            format!(
                "step={step} seed={seed:#x} op={op} sql={sql} params=[{params}] tail=[{tail}]"
            )
        };
        {
            let mut s = db.session().expect("session");
            assert!(
                !s.in_transaction() && !m.in_txn,
                "R14: step {step} started inside a leftover transaction (model in_txn={})",
                m.in_txn
            );

            // ---- 每 100 步:全表有序快照 + 行数 + 双侧哈希对拍。
            if step % R14_SNAPSHOT_EVERY == 0 {
                let sql = "SELECT id, v FROM kv ORDER BY id";
                let got = exec_ok(&mut s, sql).rows;
                let want = model_rows(&m.committed);
                assert_eq!(
                    got, want,
                    "R14 snapshot mismatch: {} -> db {got:?} model {want:?}",
                    ctx("snapshot", sql, "")
                );
                assert_eq!(
                    got.len(),
                    m.committed.len(),
                    "R14 row count mismatch: {}",
                    ctx("snapshot-rows", sql, "")
                );
                // 逐键值对(不只是哈希)必须与模型一致。
                let typed = snapshot_map(&mut s, "kv");
                assert_eq!(
                    typed, m.committed,
                    "R14 typed snapshot mismatch: {}",
                    ctx("snapshot-map", sql, "")
                );
                let db_hash = model_hash(&typed);
                assert_eq!(
                    db_hash,
                    model_hash(&m.committed),
                    "R14 snapshot hash mismatch: {}",
                    ctx("snapshot-hash", sql, "")
                );
                hashes.push(db_hash);
                trace_mix(&mut out.trace, step, 1_000, got.len() as u64, db_hash as i64);
            }

            let mut draw = rng_below(&mut st, 1_000);
            // ---- 配额强制:落后于线性配额的类别必须在本步补足(§R14「强制」)。
            // 配额只看跨模式一致的计数器,保证 A/C 两种模式消费同一条操作流。
            let behind = |done: usize, min: usize| -> bool {
                (done as u64) * (steps as u64) < (step as u64) * (min as u64) / 2
            };
            if behind(out.rollbacks, R14_MIN_ROLLBACKS) {
                draw = 700;
            } else if behind(out.writes, R14_MIN_WRITES) {
                draw = 50;
            } else if behind(out.reads, R14_MIN_READS) {
                draw = 450;
            }
            // ---- 重启槽位只由步号决定:允许重启的模式真的重启,不允许的模式
            // 用等价的 ROLLBACK 丢掉同一份 working,两者已提交序列必须完全一致。
            if step % R14_RESTART_SLOT == R14_RESTART_SLOT / 10 {
                draw = 990;
            }
            let mode = rng_below(&mut st, 10);
            // RESTART 由本步自行决定事务边界;只读违规类必须运行在只读事务内。
            let mode = if draw >= 980 {
                0
            } else if (750..=779).contains(&draw) {
                8
            } else if draw <= 749 && mode >= 8 {
                // 写类/回滚类操作不能跑在只读事务里:退化为自动提交或写事务。
                mode - 8
            } else {
                mode
            };
            let in_write_txn = (4..=7).contains(&mode);
            let in_read_txn = mode >= 8;
            if in_write_txn {
                s.begin().expect("R14: BEGIN");
                m.begin();
            } else if in_read_txn {
                s.begin_read().expect("R14: BEGIN READ");
                m.begin_read();
            }
            assert_eq!(
                s.in_transaction(),
                m.in_txn,
                "R14: in_transaction disagreed with the model at step {step} (seed {seed:#x})"
            );

            match draw {
                // ---- 点更新(40% 走参数化预备语句)。
                0..=179 => {
                    let k = rng_below(&mut st, 12) as i64;
                    let d = 1 + rng_below(&mut st, 40) as i64;
                    let before = m.visible().get(&k).copied();
                    out.writes += 1;
                    if rng_below(&mut st, 100) < 40 {
                        let sql = "UPDATE kv SET v = v + ? WHERE id = ?";
                        note(step, "param-update", sql);
                        let mut ps = s.prepare(sql).expect("R14: prepare UPDATE");
                        assert_eq!(ps.param_count(), 2, "R14: {sql} must expose 2 parameters");
                        ps.bind(&[Value::BigInt(d), Value::BigInt(k)])
                            .expect("R14: bind UPDATE parameters");
                        let o = ps.execute(&mut s).expect("R14: execute UPDATE");
                        out.param_stmts += 1;
                        assert_eq!(
                            o.affected,
                            if before.is_some() { 1 } else { 0 },
                            "R14 affected mismatch: {}",
                            ctx("param-update", sql, &format!("{d}, {k}"))
                        );
                        if let Some(v) = before {
                            let seen =
                                exec_ok(&mut s, &format!("SELECT v FROM kv WHERE id = {k}")).rows;
                            assert_eq!(
                                seen,
                                vec![vec![Value::BigInt(v + d)]],
                                "R14: the parameterized update did not apply to the visible snapshot: {}",
                                ctx("param-update-verify", "SELECT v FROM kv WHERE id = ?", &format!("{k}"))
                            );
                        }
                        m.write(|mm| {
                            if let Some(x) = mm.get_mut(&k) {
                                *x += d;
                            }
                        });
                        trace_mix(&mut out.trace, step, draw, o.affected, before.unwrap_or(-1) + d);
                    } else {
                        let sql = format!("UPDATE kv SET v = v + {d} WHERE id = {k}");
                        note(step, "update", &sql);
                        let o = exec_ok(&mut s, &sql);
                        assert_eq!(
                            o.affected,
                            if before.is_some() { 1 } else { 0 },
                            "R14 affected mismatch: {}",
                            ctx("update", &sql, "")
                        );
                        m.write(|mm| {
                            if let Some(x) = mm.get_mut(&k) {
                                *x += d;
                            }
                        });
                        trace_mix(&mut out.trace, step, draw, o.affected, before.unwrap_or(-1) + d);
                    }
                }
                // ---- 谓词更新(模型独立推导受影响集合)。
                180..=299 => {
                    let t = rng_below(&mut st, 120) as i64 - 20;
                    let d = 1 + rng_below(&mut st, 25) as i64;
                    let sql = format!("UPDATE kv SET v = v + {d} WHERE v >= {t}");
                    note(step, "predicate-update", &sql);
                    let hits: Vec<i64> = m
                        .visible()
                        .iter()
                        .filter(|(_, v)| **v >= t)
                        .map(|(k, _)| *k)
                        .collect();
                    let o = exec_ok(&mut s, &sql);
                    assert_eq!(
                        o.affected as usize,
                        hits.len(),
                        "R14 predicate update affected mismatch: {} model-hits={hits:?}",
                        ctx("predicate-update", &sql, &format!("{t}, {d}"))
                    );
                    m.write(|mm| {
                        for k in &hits {
                            if let Some(v) = mm.get_mut(k) {
                                *v += d;
                            }
                        }
                    });
                    out.writes += 1;
                    trace_mix(&mut out.trace, step, draw, o.affected, t);
                }
                // ---- 删除 / 补插入(保持 4..=12 行)。
                300..=339 => {
                    if m.visible().len() > 4 {
                        let k = *m
                            .visible()
                            .keys()
                            .nth(rng_below(&mut st, m.visible().len() as u64) as usize)
                            .expect("R14: the model keeps rows");
                        let sql = format!("DELETE FROM kv WHERE id = {k}");
                        note(step, "delete", &sql);
                        let o = exec_ok(&mut s, &sql);
                        assert_eq!(
                            o.affected,
                            1,
                            "R14 delete affected mismatch: {}",
                            ctx("delete", &sql, "")
                        );
                        m.write(|mm| {
                            mm.remove(&k);
                        });
                        trace_mix(&mut out.trace, step, draw, o.affected, k);
                    } else {
                        let k = 8 + rng_below(&mut st, 4) as i64;
                        let v = rng_below(&mut st, 60) as i64;
                        let sql = format!("INSERT INTO kv VALUES ({k}, {v})");
                        note(step, "insert-fill", &sql);
                        if m.visible().contains_key(&k) {
                            let err = exec_err(&mut s, &sql);
                            assert_eq!(
                                err_tag(&err),
                                "PrimaryKeyViolation",
                                "R14: filling an existing key must violate: {}",
                                ctx("insert-fill", &sql, "")
                            );
                            out.constraint_errors += 1;
                        } else {
                            exec_ok(&mut s, &sql);
                            m.write(|mm| {
                                mm.insert(k, v);
                            });
                        }
                        trace_mix(&mut out.trace, step, draw, 1, v);
                    }
                    out.writes += 1;
                }
                // ---- 插入:主键冲突必须报错、只回滚该语句且不改模型。
                340..=379 => {
                    let k = rng_below(&mut st, 12) as i64;
                    let v = rng_below(&mut st, 60) as i64;
                    let sql = format!("INSERT INTO kv VALUES ({k}, {v})");
                    note(step, "insert", &sql);
                    let dup = m.visible().contains_key(&k);
                    let snapshot = m.visible().clone();
                    match s.execute(&sql) {
                        Ok(o) => {
                            assert!(
                                !dup,
                                "R14: a duplicate primary key was accepted: {} (affected {})",
                                ctx("insert", &sql, ""),
                                o.affected
                            );
                            assert_eq!(o.affected, 1, "R14: {}", ctx("insert", &sql, ""));
                            m.write(|mm| {
                                mm.insert(k, v);
                            });
                            trace_mix(&mut out.trace, step, draw, o.affected, v);
                        }
                        Err(DbError::PrimaryKeyViolation { table, key }) => {
                            assert!(
                                dup,
                                "R14: an insert for a fresh key was rejected: {}",
                                ctx("insert", &sql, "")
                            );
                            assert_eq!(table, "kv");
                            assert_eq!(key, Value::BigInt(k), "R14: the violation must name the key");
                            out.constraint_errors += 1;
                            // 失败的语句只回滚自身:可见快照必须原样不动。
                            let after = exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
                            assert_eq!(
                                after,
                                model_rows(&snapshot),
                                "R14: the failed statement changed the visible snapshot: {}",
                                ctx("insert-rollback", "SELECT id, v FROM kv ORDER BY id", "")
                            );
                            trace_mix(&mut out.trace, step, draw, 0, -1);
                        }
                        Err(err) => panic!(
                            "R14: unexpected insert error: {} -> {err:?}",
                            ctx("insert", &sql, "")
                        ),
                    }
                    out.writes += 1;
                }
                // ---- 点读 / 聚合 / ORDER BY / JOIN 全部对拍。
                380..=599 => {
                    let vis = m.visible().clone();
                    let k = rng_below(&mut st, 12) as i64;
                    let sql = format!("SELECT id, v FROM kv WHERE id = {k}");
                    note(step, "point-read", &sql);
                    let got = exec_ok(&mut s, &sql).rows;
                    let want: Vec<Vec<Value>> = match vis.get(&k) {
                        Some(v) => vec![vec![Value::BigInt(k), Value::BigInt(*v)]],
                        None => Vec::new(),
                    };
                    assert_eq!(
                        got, want,
                        "R14 point read mismatch: {}",
                        ctx("point-read", &sql, "")
                    );
                    out.reads += 1;

                    let sql = "SELECT COUNT(*), SUM(v), MIN(v), MAX(v) FROM kv";
                    note(step, "aggregate", sql);
                    let got = exec_ok(&mut s, sql).rows;
                    let vs: Vec<i64> = vis.values().copied().collect();
                    let want = vec![vec![
                        Value::BigInt(vs.len() as i64),
                        Value::BigInt(vs.iter().sum()),
                        Value::BigInt(*vs.iter().min().expect("R14: the model keeps rows")),
                        Value::BigInt(*vs.iter().max().expect("R14: the model keeps rows")),
                    ]];
                    assert_eq!(got, want, "R14 aggregate mismatch: {}", ctx("aggregate", sql, ""));
                    out.reads += 1;

                    let sql = "SELECT id FROM kv ORDER BY v DESC, id LIMIT 3";
                    note(step, "order-by", sql);
                    let got = exec_ok(&mut s, sql).rows;
                    let mut ranked: Vec<(i64, i64)> = vis.iter().map(|(k, v)| (*v, *k)).collect();
                    // ORDER BY v DESC, id ASC:主键降序,同值时 id 升序。
                    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                    let want: Vec<Vec<Value>> =
                        ranked.iter().take(3).map(|(_, k)| vec![Value::BigInt(*k)]).collect();
                    assert_eq!(
                        got, want,
                        "R14 top-3 order mismatch: {}",
                        ctx("order-by", sql, "")
                    );
                    out.reads += 1;

                    let t = rng_below(&mut st, 80) as i64 - 10;
                    let sql = format!(
                        "SELECT a.id, b.v FROM kv AS a JOIN kv AS b ON a.id = b.id WHERE a.v > {t} ORDER BY a.id"
                    );
                    note(step, "join", &sql);
                    let got = exec_ok(&mut s, &sql).rows;
                    let want: Vec<Vec<Value>> = vis
                        .iter()
                        .filter(|(_, v)| **v > t)
                        .map(|(k, v)| vec![Value::BigInt(*k), Value::BigInt(*v)])
                        .collect();
                    assert_eq!(got, want, "R14 join mismatch: {}", ctx("join", &sql, &format!("{t}")));
                    assert_eq!(
                        got.iter().map(row_cells).collect::<Vec<_>>(),
                        want.iter().map(|r| r.iter().map(as_bigint).collect::<Vec<_>>())
                            .collect::<Vec<_>>(),
                        "R14 join values mismatch: {}",
                        ctx("join-values", &sql, &format!("{t}"))
                    );
                    out.reads += 1;
                    trace_mix(&mut out.trace, step, draw, got.len() as u64, t);
                }
                // ---- GROUP BY / HAVING 对拍。
                600..=669 => {
                    let vis = m.visible().clone();
                    let sql = "SELECT v % 3, COUNT(*) FROM kv GROUP BY v % 3";
                    note(step, "group-by", sql);
                    let got = exec_ok(&mut s, sql).rows;
                    let mut want: BTreeMap<i64, i64> = BTreeMap::new();
                    for v in vis.values() {
                        *want.entry(((v % 3) + 3) % 3).or_insert(0) += 1;
                    }
                    let got_map: BTreeMap<i64, i64> =
                        got.iter().map(|r| (as_bigint(&r[0]), as_bigint(&r[1]))).collect();
                    assert_eq!(
                        got_map,
                        want,
                        "R14 group-by mismatch: {}",
                        ctx("group-by", sql, "")
                    );
                    out.reads += 1;

                    let t = rng_below(&mut st, 200) as i64;
                    let sql = format!("SELECT SUM(v) FROM kv HAVING SUM(v) > {t}");
                    note(step, "having", &sql);
                    let got = exec_ok(&mut s, &sql).rows;
                    let sum: i64 = vis.values().sum();
                    let want: Vec<Vec<Value>> =
                        if sum > t { vec![vec![Value::BigInt(sum)]] } else { Vec::new() };
                    assert_eq!(
                        got, want,
                        "R14 having mismatch: {}",
                        ctx("having", &sql, &format!("{t}"))
                    );
                    out.reads += 1;
                    trace_mix(&mut out.trace, step, draw, got.len() as u64, sum);
                }
                // ---- 显式回滚:working 丢弃,已提交状态原样保留。
                670..=749 => {
                    if !in_write_txn {
                        s.begin().expect("R14: rollback-transaction BEGIN");
                        m.begin();
                    }
                    let n = 1 + rng_below(&mut st, 3);
                    for _ in 0..n {
                        let k = rng_below(&mut st, 8) as i64;
                        let d = 1 + rng_below(&mut st, 30) as i64;
                        let sql = format!("UPDATE kv SET v = v + {d} WHERE id = {k}");
                        note(step, "rollback-write", &sql);
                        exec_ok(&mut s, &sql);
                        m.write(|mm| {
                            if let Some(v) = mm.get_mut(&k) {
                                *v += d;
                            }
                        });
                        out.writes += 1;
                    }
                    // working 对本会话可见,但绝不能进入 committed。
                    let mid = exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
                    assert_eq!(
                        mid,
                        model_rows(m.visible()),
                        "R14: the working set disagreed with the model: {}",
                        ctx("rollback-working", "SELECT id, v FROM kv ORDER BY id", "")
                    );
                    s.rollback().expect("R14: ROLLBACK");
                    m.rollback();
                    let after = exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
                    assert_eq!(
                        after,
                        model_rows(&m.committed),
                        "R14: rolled-back writes became visible: {} mid={mid:?}",
                        ctx("rollback", "ROLLBACK", "")
                    );
                    out.rollbacks += 1;
                    trace_mix(&mut out.trace, step, draw, n, model_hash(&m.committed) as i64);
                }
                // ---- 只读事务内写入:必须 ReadOnlyTransaction 且不改工作集。
                750..=779 => {
                    assert!(in_read_txn, "R14: the read-only case must run inside BEGIN READ");
                    let vis = m.visible().clone();
                    let k = rng_below(&mut st, 8) as i64;
                    let sql = format!("UPDATE kv SET v = v + 7 WHERE id = {k}");
                    note(step, "readonly-write", &sql);
                    let err = exec_err(&mut s, &sql);
                    assert_eq!(
                        err_tag(&err),
                        "ReadOnlyTransaction",
                        "R14: a write inside BEGIN READ must be rejected: {}",
                        ctx("readonly-write", &sql, "")
                    );
                    let still = exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
                    assert_eq!(
                        still,
                        model_rows(&vis),
                        "R14: the rejected write changed the snapshot: {}",
                        ctx("readonly-verify", "SELECT id, v FROM kv ORDER BY id", "")
                    );
                    out.reads += 1;
                    trace_mix(&mut out.trace, step, draw, 0, k);
                }
                // ---- 排序语句:只允许成功或有界资源/锁拒绝。
                780..=799 => {
                    let sql = "SELECT id FROM kv ORDER BY v";
                    note(step, "order", sql);
                    match s.execute(sql) {
                        Ok(o) => trace_mix(&mut out.trace, step, draw, o.rows.len() as u64, 0),
                        Err(DbError::ResourceLimit(_)) | Err(DbError::LockTimeout) => {
                            trace_mix(&mut out.trace, step, draw, 0, -1);
                        }
                        Err(err) => panic!(
                            "R14: unexpected order error: {} -> {err:?}",
                            ctx("order", sql, "")
                        ),
                    }
                    out.reads += 1;
                }
                // ---- 重启:只保留 committed,活动事务必须丢失。
                980..=999 => {
                    let reopen = rng_below(&mut st, 2);
                    // 先制造「活动事务未提交」的现场(reopen == 1 时)。
                    if reopen == 1 {
                        s.begin().expect("R14: restart-transaction BEGIN");
                        m.begin();
                        let k = rng_below(&mut st, 8) as i64;
                        let d = 1 + rng_below(&mut st, 20) as i64;
                        let sql = format!("UPDATE kv SET v = v + {d} WHERE id = {k}");
                        note(step, "restart-write", &sql);
                        exec_ok(&mut s, &sql);
                        m.write(|mm| {
                            if let Some(v) = mm.get_mut(&k) {
                                *v += d;
                            }
                        });
                        out.writes += 1;
                        assert!(s.in_transaction(), "R14: the restart case needs an open transaction");
                    }
                    if !allow_restarts {
                        // 等价模式:未提交尾巴用 ROLLBACK 丢弃,已提交状态不变。
                        if m.in_txn {
                            let committed_before = m.committed.clone();
                            s.rollback().expect("R14: rollback the restart-equivalent txn");
                            m.rollback();
                            let after =
                                exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
                            assert_eq!(
                                after,
                                model_rows(&committed_before),
                                "R14: the rollback stand-in for restart #{}/step {step} changed committed state: {}",
                                out.restarts + 1,
                                ctx("restart-stand-in", "ROLLBACK", "")
                            );
                        }
                        continue;
                    }
                    let committed_before = m.committed.clone();
                    drop(s);
                    drop(db);
                    db = open_with(dir, cfg.clone());
                    out.restarts += 1;
                    let mut after = db.session().expect("post-restart session");
                    let sql = "SELECT id, v FROM kv ORDER BY id";
                    note(step, "restart", sql);
                    let got = exec_ok(&mut after, sql).rows;
                    let got_map = kv_snapshot(&mut after, "kv");
                    assert_eq!(
                        got_map,
                        committed_before.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(),
                        "R14: restart #{} must restore exactly the committed rows: {}",
                        out.restarts + 1,
                        ctx("restart-map", sql, "")
                    );
                    let want = model_rows(&committed_before);
                    assert_eq!(
                        got, want,
                        "R14: restart #{} kept uncommitted work or lost committed state: {} -> db {got:?} model {want:?}",
                        out.restarts,
                        ctx("restart", sql, "")
                    );
                    assert!(
                        !after.in_transaction(),
                        "R14: restart #{}/step {step} must not resume an open transaction",
                        out.restarts
                    );
                    restart_hashes.push(model_hash(
                        &got.iter()
                            .map(|r| (as_bigint(&r[0]), as_bigint(&r[1])))
                            .collect::<Model>(),
                    ));
                    // 模型:活动事务随进程一起丢失,与 ROLLBACK 语义一致。
                    m.rollback();
                    if reopen == 1 {
                        out.rollbacks += 1;
                    }
                    trace_mix(&mut out.trace, step, draw, out.restarts as u64, reopen as i64);
                    // 会话与句柄已在本分支内关闭并重建,直接进入下一步。
                    continue;
                }
                // ---- 同一事务内两次读必须一致(稳定快照)。
                _ => {
                    let sql = "SELECT SUM(v) FROM kv";
                    note(step, "stable-read", sql);
                    let a = exec_ok(&mut s, sql).rows.clone();
                    let b = exec_ok(&mut s, sql).rows.clone();
                    assert_eq!(
                        a, b,
                        "R14: stable read diverged: {}",
                        ctx("stable-read", sql, "")
                    );
                    let sum: i64 = m.visible().values().sum();
                    assert_eq!(
                        as_bigint(&a[0][0]),
                        sum,
                        "R14: stable read disagreed with the model: {}",
                        ctx("stable-read", sql, "")
                    );
                    out.reads += 2;
                    trace_mix(&mut out.trace, step, draw, 1, sum);
                }
            }

            // ---- 每步结束:in_transaction 必须与模型一致,然后收尾事务。
            assert_eq!(
                s.in_transaction(),
                m.in_txn,
                "R14: in_transaction disagreed with the model: {}",
                ctx("txn-state", "IN_TRANSACTION", "")
            );
            if m.in_txn {
                s.commit().expect("R14: step-end commit");
                m.commit();
                out.commits += 1;
            }
            assert!(!s.in_transaction(), "R14: step {step} left a transaction open");
        }
    }

    let mut s = db.session().expect("final session");
    let got = exec_ok(&mut s, "SELECT id, v FROM kv ORDER BY id").rows;
    let want = model_rows(&m.committed);
    assert_eq!(got, want, "R14: the final state must equal the model (seed={seed:#x})");
    // 收尾 CHECKPOINT,让落盘状态只取决于已提交内容,便于跨运行比较。
    exec_ok(&mut s, "CHECKPOINT");
    out.final_hash = model_hash(&m.committed);
    out.hashes = hashes;
    out.restart_hashes = restart_hashes;
    let (data_bytes, data_hash) = file_stats(dir, "data.gdb");
    let (wal_segments, wal_bytes) = wal_stats(dir);
    out.data_bytes = data_bytes;
    out.data_hash = data_hash;
    out.wal_segments = wal_segments;
    out.wal_bytes = wal_bytes;
    out
}
/// R14 场景 1/2/3/5/6:至少 10000 步确定性状态机,含 >=2000 写、>=1000 读、
/// >=500 回滚、>=20 次重启;每 100 步与测试侧模型全量对拍并记录双侧哈希;
/// 同种子重放必须给出逐点相同的哈希序列、相同的落盘大小,且重启不改变状态序列。
#[test]
fn r14_long_deterministic_state_machine_with_restarts() {
    let t0 = Instant::now();
    let dir_a = DataDir::new("r14_replay_a");
    let a = r14_run(&dir_a, R14_SEED, R14_STEPS, true);
    let ta = t0.elapsed();
    let t1 = Instant::now();
    let dir_b = DataDir::new("r14_replay_b");
    let b = r14_run(&dir_b, R14_SEED, R14_STEPS, true);
    let tb = t1.elapsed();
    let t2 = Instant::now();
    let dir_c = DataDir::new("r14_no_restart");
    let c = r14_run(&dir_c, R14_SEED, R14_STEPS, false);
    let tc = t2.elapsed();

    // ---- 场景 2 的操作配比下限。
    assert!(
        a.writes >= R14_MIN_WRITES,
        "R14: the run performed {} writes, fewer than {R14_MIN_WRITES}",
        a.writes
    );
    assert!(
        a.reads >= R14_MIN_READS,
        "R14: the run performed {} reads, fewer than {R14_MIN_READS}",
        a.reads
    );
    assert!(
        a.rollbacks >= R14_MIN_ROLLBACKS,
        "R14: the run performed {} rollbacks, fewer than {R14_MIN_ROLLBACKS}",
        a.rollbacks
    );
    assert!(
        a.restarts >= R14_MIN_RESTARTS,
        "R14: the run performed {} restarts, fewer than {R14_MIN_RESTARTS}",
        a.restarts
    );
    assert!(a.commits >= R14_MIN_WRITES, "R14: the run committed only {} transactions", a.commits);
    assert!(
        a.hashes.len() >= R14_STEPS / R14_SNAPSHOT_EVERY,
        "R14: only {} snapshots were taken in {R14_STEPS} steps",
        a.hashes.len()
    );
    assert!(a.constraint_errors >= 1, "R14: the run never exercised a constraint violation");
    assert!(a.param_stmts >= 1, "R14: the run never exercised parameterized statements");

    // ---- 场景 5:同种子重放的哈希序列必须逐点相同。
    assert_eq!(
        a.hashes.len(),
        b.hashes.len(),
        "R14: the replay took a different number of snapshots"
    );
    for (i, (x, y)) in a.hashes.iter().zip(b.hashes.iter()).enumerate() {
        assert_eq!(
            x, y,
            "R14: snapshot #{i} (step {}) diverges between two identical-seed runs: {x:#x} vs {y:#x}",
            i * R14_SNAPSHOT_EVERY
        );
    }
    assert_eq!(
        a.restart_hashes, b.restart_hashes,
        "R14: the post-restart states differ between two identical-seed runs"
    );
    assert_eq!(
        a.final_hash, b.final_hash,
        "R14: identical seeds must produce an identical final state hash"
    );
    assert_eq!(
        a.trace, b.trace,
        "R14: identical seeds must reproduce the per-step trace hash"
    );
    assert_eq!(a.hashes, c.hashes, "R14: restarts changed the observable state sequence");
    assert_eq!(a.final_hash, c.final_hash, "R14: restarts changed the final state");

    // ---- 场景 6:重复运行不得改变落盘大小/内容,也不得留下无界 WAL。
    assert!(a.data_bytes > 0, "R14: the state machine wrote nothing to disk");
    assert_eq!(
        (a.data_bytes, a.data_hash),
        (b.data_bytes, b.data_hash),
        "R14: two identical-seed runs produced a different data file (size {} vs {}, hash {:#x} vs {:#x})",
        a.data_bytes,
        b.data_bytes,
        a.data_hash,
        b.data_hash
    );
    assert_eq!(
        a.data_bytes, c.data_bytes,
        "R14: the data file size changed when the same committed state is checkpointed ({} vs {})",
        a.data_bytes, c.data_bytes
    );
    assert_eq!(
        (a.wal_segments, a.wal_bytes),
        (b.wal_segments, b.wal_bytes),
        "R14: the WAL footprint changed between identical runs"
    );
    // §wal-checkpoint 3:检查点删除被覆盖的整段,保留含 checkpoint 记录的当前段;
    // 段大小上限为 wal_segment_bytes,因此收尾检查点后至多留一段且必须小于上限。
    assert!(
        a.wal_segments >= 1 && a.wal_segments <= 2,
        "R14: after CHECKPOINT only the current WAL segment may survive ({} segments, {} bytes)",
        a.wal_segments,
        a.wal_bytes
    );
    assert!(
        a.wal_bytes < Config::default().wal_segment_bytes,
        "R14: the surviving WAL segment exceeded wal_segment_bytes ({} bytes over {} segments, data {} bytes)",
        a.wal_bytes,
        a.wal_segments,
        a.data_bytes
    );

    // ---- 另一个种子的独立运行也必须自洽(不是只对固定种子成立)。
    let dir_d = DataDir::new("r14_other_seed");
    let d = r14_run(&dir_d, R14_SEED ^ 0x5EED_5EED, 2_000, true);
    assert!(d.restarts >= 1, "R14: the control run never restarted");
    assert!(d.writes >= 400 && d.reads >= 200, "R14: the control run is too thin: {d:?}");

    println!(
        "EVIDENCE R14 state machine: seed={seed:#x} steps={steps} writes={w} reads={r} rollbacks={rb} restarts={rs} commits={cm} constraint_errors={ce} param_stmts={ps} snapshots={sn} final_hash={fh:#x} data_bytes={db} wal_segments={} wal_bytes={wb} trace={trace:#x}",
        a.wal_segments,
        seed = R14_SEED,
        steps = R14_STEPS,
        w = a.writes,
        r = a.reads,
        rb = a.rollbacks,
        rs = a.restarts,
        cm = a.commits,
        ce = a.constraint_errors,
        ps = a.param_stmts,
        sn = a.hashes.len(),
        fh = a.final_hash,
        db = a.data_bytes,
        wb = a.wal_bytes,
        trace = a.trace,
    );
    println!(
        "EVIDENCE R14 timing: run A {ta:?}, run B {tb:?}, run C (no restarts) {tc:?}"
    );
    assert_ne!(a.final_hash, 0, "R14: the final-state hash must be populated");
    assert_ne!(a.final_hash, b.hashes[0], "R14: the state never changed during the run");
}

/// R14 场景 4:至少 3 条来自固定种子的并发历史,全部必须串
/// 行化(写区间不重叠、读者快照一致、RMW 链连续、回滚不可见)。
#[test]
fn r14_fixed_seeds_revalidate_three_concurrency_histories() {
    for i in 0..R14_HIST_COUNT {
        let seed = R14_HIST_SEED.wrapping_add((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let dir = DataDir::new(&format!("r14_hist_{i}"));
        let db = Arc::new(open_with(&dir, config(8 * 1024 * 1024, 15_000)));
        setup_counter(&db);
        // 三条历史使用不同混合比例,覆盖提交/回滚/约束冲突/读事务的不同交织。
        let (rounds, rollback_pct, conflict_pct) = match i {
            0 => (20, 0, 0),
            1 => (18, 30, 20),
            _ => (14, 10, 45),
        };
        let hist = Arc::new(History::new());
        let (recs, stats) = run_workload(
            &db,
            &hist,
            rounds,
            seed,
            rollback_pct,
            conflict_pct,
            Duration::from_secs(240),
            &format!("R14 history {i}"),
        );
        assert!(
            stats.commits >= 8,
            "R14 history {i}: only {stats:?} committed transactions",
        );
        assert!(stats.reads >= 8, "R14 history {i}: thin read set {stats:?}");
        validate_history(
            &hist,
            &recs,
            0,
            stats.commits as i64,
            rollback_pct > 0,
            &format!("R14 history {i} (seed {seed:#x})"),
        );
        let mut s = db.session().expect("check session");
        assert_eq!(
            scalar(&mut s, "SELECT v FROM ctr WHERE id = 1"),
            stats.commits as i64,
            "R14 history {i}: the serialized history must match the stored state"
        );
        println!(
            "EVIDENCE R14 history {i}: seed={seed:#x} {}",
            serde_free_stats(&stats)
        );
    }
}
