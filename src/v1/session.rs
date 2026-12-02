use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::{DbError, Result};
use crate::v1::ast::Statement;
use crate::v1::binder::{self, BoundKind, BoundStatement, OutputColumn};
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::catalog_v1::CatalogCache;
use crate::v1::checkpoint;
use crate::v1::executor::{self, ExecOutcome, OutcomeKind, Rows};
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

    pub fn query(&mut self, sql: &str) -> Result<Rows<'_>> {
        let stmt = parser::parse(sql)?;
        self.query_statement(&stmt, Vec::new())
    }

    pub fn prepare(&mut self, sql: &str) -> Result<PreparedStatement> {
        let stmt = parser::parse(sql)?;
        // Binding is a catalog read. Take the shared latch so another writer's
        // transaction-local DDL cache can never leak into a prepared statement.
        let guard = self.acquire_read_guard()?;
        let bound = self.bind_statement(&stmt)?;
        drop(guard);
        Ok(PreparedStatement { statement: stmt, bound, params: None })
    }

    fn bind_statement(&self, stmt: &Statement) -> Result<BoundStatement> {
        let catalog = self
            .shared
            .catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        binder::bind(stmt, &catalog)
    }

    fn validate_bound_parameters(&self, bound: &BoundStatement, params: &[Value]) -> Result<()> {
        let catalog = self
            .shared
            .catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        binder::validate_parameters(bound, &catalog, params)
    }

    fn execute_statement(&mut self, stmt: &Statement) -> Result<ExecOutcome> {
        self.execute_statement_with_params(stmt, Vec::new())
    }

    fn execute_statement_with_params(
        &mut self,
        stmt: &Statement,
        params: Vec<Value>,
    ) -> Result<ExecOutcome> {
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
                self.execute_checkpoint()?;
                Ok(outcome(OutcomeKind::Checkpoint))
            }
            Statement::Select(_) => self.execute_select_statement(stmt, params),
            Statement::Explain(_) => self.execute_explain_statement(stmt, params),
            _ => self.execute_write_statement(stmt, params),
        }
    }

    fn acquire_read_guard(&self) -> Result<Option<SharedGuard>> {
        if self.txn.is_none() {
            Ok(Some(self.shared.latch.shared(self.shared.config.lock_timeout)?))
        } else {
            Ok(None)
        }
    }

    fn query_statement(&mut self, stmt: &Statement, params: Vec<Value>) -> Result<Rows<'_>> {
        if !matches!(stmt, Statement::Select(_)) {
            return Err(DbError::InvalidOperation(
                "streaming query requires a SELECT statement".into(),
            ));
        }
        // Bind, plan, and open the cursor under the same latch that Rows will
        // retain. An existing transaction already owns the correct latch.
        let guard = self.acquire_read_guard()?;
        let bound = self.bind_statement(stmt)?;
        self.stream_bound(&bound, params, guard)
    }

    fn stream_bound(
        &self,
        bound: &BoundStatement,
        params: Vec<Value>,
        guard: Option<SharedGuard>,
    ) -> Result<Rows<'_>> {
        check_parameter_count(bound, params.len())?;
        self.validate_bound_parameters(bound, &params)?;
        let BoundKind::Query(query) = &bound.kind else {
            return Err(DbError::InvalidOperation(
                "streaming query requires a SELECT statement".into(),
            ));
        };
        let plan = executor::make_plan(query, &self.shared, &params)?;
        executor::stream_query(
            query,
            plan,
            bound.output.clone(),
            self.shared.clone(),
            params,
            guard,
        )
    }

    fn execute_select_statement(
        &mut self,
        stmt: &Statement,
        params: Vec<Value>,
    ) -> Result<ExecOutcome> {
        let guard = self.acquire_read_guard()?;
        let bound = self.bind_statement(stmt)?;
        let columns = bound.output.clone();
        let mut rows = self.stream_bound(&bound, params, guard)?;
        let mut output = Vec::new();
        while let Some(row) = rows.next() {
            output.push(row?);
        }
        let stats = rows.stats();
        Ok(ExecOutcome {
            kind: OutcomeKind::Select,
            columns,
            rows: output,
            affected: 0,
            stats,
            explain: None,
        })
    }

    fn execute_explain_statement(
        &mut self,
        stmt: &Statement,
        params: Vec<Value>,
    ) -> Result<ExecOutcome> {
        let guard = self.acquire_read_guard()?;
        let bound = self.bind_statement(stmt)?;
        check_parameter_count(&bound, params.len())?;
        self.validate_bound_parameters(&bound, &params)?;
        let BoundKind::Explain(inner) = &bound.kind else {
            return Err(DbError::Internal("EXPLAIN binding changed statement kind".into()));
        };
        let BoundKind::Query(query) = &inner.kind else {
            return Err(DbError::Unsupported(
                "EXPLAIN currently requires a SELECT statement".into(),
            ));
        };
        let plan = executor::make_plan(query, &self.shared, &params)?;
        drop(guard);
        Ok(ExecOutcome {
            kind: OutcomeKind::Explain,
            columns: Vec::new(),
            rows: Vec::new(),
            affected: 0,
            stats: Default::default(),
            explain: Some(crate::v1::planner::explain(&plan)),
        })
    }

    fn execute_checkpoint(&self) -> Result<()> {
        if self.in_transaction() {
            return Err(DbError::InvalidOperation(
                "CHECKPOINT cannot run inside an active transaction".into(),
            ));
        }
        match self.shared.run_checkpoint() {
            Ok(()) => Ok(()),
            Err(err @ DbError::LockTimeout) => Err(err),
            Err(err) => {
                self.shared.mark_faulted();
                Err(err)
            }
        }
    }

    fn execute_write_statement(
        &mut self,
        stmt: &Statement,
        params: Vec<Value>,
    ) -> Result<ExecOutcome> {
        if self.shared.is_faulted() {
            return Err(DbError::DatabaseFaulted);
        }
        if matches!(self.txn, Some(TxnState::Read { .. })) {
            return Err(DbError::ReadOnlyTransaction);
        }
        let automatic = self.txn.is_none();
        if automatic {
            self.begin()?;
        }

        // Bind only after this session owns the write latch. Besides providing
        // a stable schema, this hides another transaction's uncommitted DDL.
        let bound = match self.bind_statement(stmt).and_then(|bound| {
            check_parameter_count(&bound, params.len())?;
            self.validate_bound_parameters(&bound, &params)?;
            Ok(bound)
        }) {
            Ok(bound) => bound,
            Err(error) => {
                if automatic && self.txn.is_some() {
                    self.rollback()?;
                }
                return Err(error);
            }
        };

        let result = match &mut self.txn {
            Some(TxnState::Write { owner, undo, .. }) => {
                {
                    let pool = self.shared.pool_guard();
                    undo.begin_statement(&pool);
                }
                executor::execute_write(
                    &bound,
                    self.shared.clone(),
                    &params,
                    *owner,
                    undo,
                )
            }
            _ => {
                return Err(DbError::Internal(
                    "write execution did not acquire a write transaction".into(),
                ));
            }
        };

        match result {
            Ok(outcome) => {
                if automatic {
                    self.commit()?;
                }
                Ok(outcome)
            }
            Err(error) => self.handle_write_error(error, automatic),
        }
    }

    fn handle_write_error(&mut self, error: DbError, automatic: bool) -> Result<ExecOutcome> {
        let statement_rollback = match &mut self.txn {
            Some(TxnState::Write { undo, .. }) => {
                let mut catalog = self
                    .shared
                    .catalog
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let mut pool = self.shared.pool_guard();
                catalog.rollback_statement(&mut pool, undo)
            }
            _ => Ok(()),
        };
        if let Err(rollback_error) = statement_rollback {
            self.shared.mark_faulted();
            if self.txn.is_some() {
                let _ = self.rollback();
            }
            return Err(rollback_error);
        }

        let abort_transaction = automatic
            || matches!(error, DbError::ResourceLimit(_) | DbError::Io(_));
        if abort_transaction && self.txn.is_some() {
            self.rollback()?;
        }
        if matches!(error, DbError::Io(_)) {
            self.shared.mark_faulted();
        }
        Err(error)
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
        let mut catalog = self
            .shared
            .catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut pool = self.shared.pool_guard();
        undo.rollback_txn(&mut pool)?;
        catalog.reload(&mut pool)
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

fn check_parameter_count(bound: &BoundStatement, found: usize) -> Result<()> {
    if bound.param_count != found {
        return Err(DbError::ParameterCount {
            expected: bound.param_count,
            found,
        });
    }
    Ok(())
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
    statement: Statement,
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

    pub fn execute(&mut self, session: &mut Session) -> Result<ExecOutcome> {
        let params = self.params.clone().unwrap_or_default();
        session.execute_statement_with_params(&self.statement, params)
    }

    pub fn query<'s>(&mut self, session: &'s mut Session) -> Result<Rows<'s>> {
        if !matches!(self.statement, Statement::Select(_)) {
            return Err(DbError::InvalidOperation(
                "PreparedStatement::query requires a SELECT statement".into(),
            ));
        }
        let params = self.params.clone().unwrap_or_default();
        session.query_statement(&self.statement, params)
    }
}
