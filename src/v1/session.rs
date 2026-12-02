use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::{DbError, Result};
use crate::v1::ast::Statement;
use crate::v1::binder::{self, BoundStatement, OutputColumn};
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::catalog_v1::CatalogCache;
use crate::v1::checkpoint;
use crate::v1::executor::{ExecOutcome, OutcomeKind, Rows};
use crate::v1::lock::{DbLatch, ExclusiveGuard, SharedGuard};
use crate::v1::pager::{page_checksum, PageId, ProcessLock, PAGE_SIZE};
use crate::v1::parser;
use crate::v1::undo::UndoLog;
use crate::v1::wal_v1::{CommitRecord, WalV1};
use crate::v1::Config;
use crate::value::Value;
use crate::wal::TxnId;

pub struct KernelState {
    pub faulted: bool,
    pub next_txn_id: TxnId,
}

pub struct Shared {
    pub latch: DbLatch,
    pub pool: SharedPool,
    pub wal: Mutex<WalV1>,
    pub catalog: Mutex<CatalogCache>,
    pub state: Mutex<KernelState>,
    pub config: Config,
    _lock: ProcessLock,
}

impl Shared {
    pub(crate) fn new(
        latch: DbLatch,
        pool: SharedPool,
        wal: WalV1,
        catalog: CatalogCache,
        next_txn_id: TxnId,
        config: Config,
        lock: ProcessLock,
    ) -> Shared {
        Shared {
            latch,
            pool,
            wal: Mutex::new(wal),
            catalog: Mutex::new(catalog),
            state: Mutex::new(KernelState { faulted: false, next_txn_id }),
            config,
            _lock: lock,
        }
    }

    pub(crate) fn pool_guard(&self) -> MutexGuard<'_, BufferPool> {
        self.pool.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn wal_guard(&self) -> MutexGuard<'_, WalV1> {
        self.wal.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn is_faulted(&self) -> bool {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).faulted
    }

    pub(crate) fn mark_faulted(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.faulted = true;
        }
    }

    /// Run a checkpoint under a fresh exclusive latch. The caller decides
    /// how to translate a failure into the kernel state: a storage failure is
    /// faulting, while a `LockTimeout` merely means the checkpoint could not
    /// start.
    pub(crate) fn run_checkpoint(&self) -> Result<()> {
        let _guard = self.latch.exclusive(self.config.lock_timeout)?;
        self.run_checkpoint_body()
    }

    /// Four-phase checkpoint assuming the caller already holds the exclusive
    /// latch (used by the commit-triggered checkpoint, which must run inside
    /// the committing transaction's latch and before commit returns).
    fn run_checkpoint_body(&self) -> Result<()> {
        let mut pool = self.pool_guard();
        let mut wal = self.wal_guard();
        checkpoint::run_checkpoint(&mut pool, &mut wal)
    }
}

#[allow(dead_code)]
enum TxnState {
    Read { guard: SharedGuard },
    Write { guard: ExclusiveGuard, owner: TxnId, undo: UndoLog },
}

pub struct Session {
    shared: Arc<Shared>,
    txn: Option<TxnState>,
    // Session is Send but deliberately not Sync: two threads must never drive
    // the same Session handle.
    _not_sync: PhantomData<Cell<()>>,
}

impl Session {
    pub(crate) fn new(shared: Arc<Shared>) -> Session {
        Session { shared, txn: None, _not_sync: PhantomData }
    }

    pub fn begin(&mut self) -> Result<()> {
        if self.shared.is_faulted() {
            return Err(DbError::DatabaseFaulted);
        }
        if self.txn.is_some() {
            return Err(DbError::TransactionAlreadyActive);
        }
        let guard = self.shared.latch.exclusive(self.shared.config.lock_timeout)?;
        let owner = self.allocate_txn_id()?;
        self.txn = Some(TxnState::Write { guard, owner, undo: UndoLog::new() });
        Ok(())
    }

    pub fn begin_read(&mut self) -> Result<()> {
        if self.txn.is_some() {
            return Err(DbError::TransactionAlreadyActive);
        }
        let guard = self.shared.latch.shared(self.shared.config.lock_timeout)?;
        self.txn = Some(TxnState::Read { guard });
        Ok(())
    }

    pub fn commit(&mut self) -> Result<()> {
        if self.shared.is_faulted() {
            return Err(DbError::DatabaseFaulted);
        }
        match self.txn.take() {
            None => Err(DbError::NoActiveTransaction),
            Some(TxnState::Read { guard }) => {
                drop(guard);
                Ok(())
            }
            Some(TxnState::Write { guard, owner, mut undo }) => {
                self.commit_write(guard, owner, &mut undo)
            }
        }
    }

    pub fn rollback(&mut self) -> Result<()> {
        match self.txn.take() {
            None => Err(DbError::NoActiveTransaction),
            Some(TxnState::Read { guard }) => {
                drop(guard);
                Ok(())
            }
            Some(TxnState::Write { guard, owner: _, mut undo }) => {
                // Roll the transaction back first, then release the exclusive
                // latch. If the rollback itself fails the latch still must be
                // released: the guard is dropped on any path out of this arm.
                let result = self.rollback_write(&mut undo);
                drop(guard);
                result
            }
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.txn.is_some()
    }

    pub fn execute(&mut self, sql: &str) -> Result<ExecOutcome> {
        let stmt = parser::parse(sql)?;
        self.execute_statement(&stmt)
    }

    pub fn execute_script(&mut self, sql: &str) -> Result<Vec<ExecOutcome>> {
        let statements = parser::parse_script(sql)?;
        let mut outcomes = Vec::with_capacity(statements.len());
        for stmt in &statements {
            outcomes.push(self.execute_statement(stmt)?);
        }
        Ok(outcomes)
    }

    pub fn query(&mut self, _sql: &str) -> Result<Rows<'_>> {
        Err(DbError::Unsupported(
            "v1 streaming query execution is wired by the planner/executor task (B5)".into(),
        ))
    }

    pub fn prepare(&mut self, sql: &str) -> Result<PreparedStatement> {
        let stmt = parser::parse(sql)?;
        let bound = {
            let catalog = self
                .shared
                .catalog
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            binder::bind(&stmt, &catalog)?
        };
        Ok(PreparedStatement { bound, params: None })
    }

    fn execute_statement(&mut self, stmt: &Statement) -> Result<ExecOutcome> {
        match stmt {
            Statement::Begin => {
                self.begin()?;
                Ok(outcome(OutcomeKind::Begin))
            }
            Statement::BeginRead => {
                self.begin_read()?;
                Ok(outcome(OutcomeKind::BeginRead))
            }
            Statement::Commit => {
                self.commit()?;
                Ok(outcome(OutcomeKind::Commit))
            }
            Statement::Rollback => {
                self.rollback()?;
                Ok(outcome(OutcomeKind::Rollback))
            }
            Statement::Checkpoint => {
                if self.in_transaction() {
                    return Err(DbError::InvalidOperation(
                        "CHECKPOINT cannot run inside an active transaction".into(),
                    ));
                }
                match self.shared.run_checkpoint() {
                    Ok(()) => Ok(outcome(OutcomeKind::Checkpoint)),
                    Err(err @ DbError::LockTimeout) => Err(err),
                    Err(err) => {
                        self.shared.mark_faulted();
                        Err(err)
                    }
                }
            }
            _ => Err(DbError::Unsupported(
                "v1 statement execution is wired by the planner/executor task (B5)".into(),
            )),
        }
    }

    fn allocate_txn_id(&self) -> Result<TxnId> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let id = state.next_txn_id;
        state.next_txn_id = state.next_txn_id.checked_add(1).ok_or_else(|| {
            DbError::ResourceLimit("transaction id overflow".into())
        })?;
        Ok(id)
    }

    fn commit_write(
        &mut self,
        guard: ExclusiveGuard,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        // WAL sync protocol while still holding the exclusive latch.
        if let Err(err) = self.commit_write_hold(owner, undo) {
            self.shared.mark_faulted();
            let _ = self.rollback_write(undo);
            drop(guard);
            return Err(err);
        }

        // Threshold-triggered checkpoint must run inside the committing
        // transaction's exclusive latch and before commit returns
        // (wal-checkpoint.md §2). `0` disables automatic checkpointing.
        let threshold = self.shared.config.wal_checkpoint_threshold_bytes;
        let threshold_exceeded = threshold != 0
            && self.shared.wal_guard().total_bytes() > threshold;
        if threshold_exceeded {
            if let Err(err) = self.shared.run_checkpoint_body() {
                self.shared.mark_faulted();
                drop(guard);
                return Err(err);
            }
        }

        drop(guard);
        Ok(())
    }

    fn commit_write_hold(&mut self, owner: TxnId, undo: &mut UndoLog) -> Result<()> {
        let lsn = self.shared.wal_guard().next_lsn();

        let ids;
        let pages;
        {
            let mut pool = self.shared.pool_guard();
            ids = pool.dirty_of(owner);
            pages = build_commit_pages(&mut pool, &ids, lsn)?;
        }

        self.shared.wal_guard().append_commit(&CommitRecord {
            txn_id: owner,
            lsn,
            pages,
        })?;

        {
            let mut pool = self.shared.pool_guard();
            for id in &ids {
                pool.release_owner(*id, lsn)?;
            }
            let durable = pool.pager().page_count();
            pool.pager().set_durable_pages(durable);
        }

        undo.commit_clear();
        Ok(())
    }

    fn rollback_write(&self, undo: &mut UndoLog) -> Result<()> {
        let mut pool = self.shared.pool_guard();
        undo.rollback_txn(&mut pool)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(TxnState::Write { owner: _, undo, .. }) = self.txn.take() {
            let mut undo = undo;
            let _ = self.rollback_write(&mut undo);
        }
    }
}

fn outcome(kind: OutcomeKind) -> ExecOutcome {
    ExecOutcome {
        kind,
        columns: Vec::new(),
        rows: Vec::new(),
        affected: 0,
        stats: Default::default(),
        explain: None,
    }
}

/// Encode the full-page post-image for every dirty page owned by `owner`.
///
/// `release_owner` only rewrites `page_lsn` in the resident frame and never
/// recomputes the checksum, so the WAL post-image must carry a freshly
/// recomputed checksum itself; recovery validates that checksum before redo.
fn build_commit_pages(
    pool: &mut BufferPool,
    ids: &[PageId],
    lsn: u64,
) -> Result<Vec<(PageId, Box<[u8; PAGE_SIZE]>)>> {
    let mut pages = Vec::with_capacity(ids.len());
    for id in ids {
        pool.fetch(*id)?;
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(*id)?);
        pool.unpin(*id);
        image[4..12].copy_from_slice(&lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pages.push((*id, Box::new(image)));
    }
    Ok(pages)
}

pub struct PreparedStatement {
    bound: BoundStatement,
    params: Option<Vec<Value>>,
}

impl PreparedStatement {
    pub fn param_count(&self) -> usize {
        self.bound.param_count
    }

    pub fn columns(&self) -> &[OutputColumn] {
        &self.bound.output
    }

    pub fn bind(&mut self, params: &[Value]) -> Result<()> {
        if params.len() != self.bound.param_count {
            return Err(DbError::ParameterCount {
                expected: self.bound.param_count,
                found: params.len(),
            });
        }
        self.params = Some(params.to_vec());
        Ok(())
    }

    pub fn execute(&mut self, _session: &mut Session) -> Result<ExecOutcome> {
        Err(DbError::Unsupported(
            "prepared statement execution is wired by the planner/executor task (B5)".into(),
        ))
    }

    pub fn query<'s>(&mut self, _session: &'s mut Session) -> Result<Rows<'s>> {
        Err(DbError::Unsupported(
            "prepared statement streaming is wired by the planner/executor task (B5)".into(),
        ))
    }
}