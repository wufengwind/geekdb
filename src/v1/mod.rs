pub mod ast;
pub mod binder;
pub mod btree;
pub mod buffer_pool;
pub mod catalog_v1;
pub mod checkpoint;
pub mod executor;
pub mod keycode;
pub mod lock;
pub mod pager;
pub mod parser;
pub mod planner;
pub mod session;
pub mod stats;
pub mod undo;
pub mod wal_v1;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::error::{DbError, Result};

use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::catalog_v1::CatalogCache;
use crate::v1::lock::DbLatch;
use crate::v1::pager::{ProcessLock, LOCK_FILE_NAME};
use crate::v1::session::Shared;
use crate::v1::wal_v1::WalV1;

pub use binder::{BoundStatement, OutputColumn};
pub use executor::{ExecOutcome, OutcomeKind, Rows};
pub use pager::{PageId, PAGE_SIZE};
pub use session::{PreparedStatement, Session};
pub use stats::ExecStats;

pub const DEFAULT_BUFFER_POOL_BYTES: usize = 8 * 1024 * 1024;
pub const MIN_BUFFER_POOL_BYTES: usize = 1024 * 1024;
pub const DEFAULT_WAL_SEGMENT_BYTES: u64 = 16 * 1024 * 1024;
pub const DEFAULT_WAL_CHECKPOINT_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub buffer_pool_bytes: usize,
    pub lock_timeout: Duration,
    pub wal_segment_bytes: u64,
    pub wal_checkpoint_threshold_bytes: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            buffer_pool_bytes: DEFAULT_BUFFER_POOL_BYTES,
            lock_timeout: Duration::from_millis(5000),
            wal_segment_bytes: DEFAULT_WAL_SEGMENT_BYTES,
            wal_checkpoint_threshold_bytes: DEFAULT_WAL_CHECKPOINT_THRESHOLD_BYTES,
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        if self.buffer_pool_bytes < MIN_BUFFER_POOL_BYTES
            || self.buffer_pool_bytes % PAGE_SIZE != 0
        {
            return Err(DbError::InvalidConfig(
                "buffer_pool_bytes must be >= 1 MiB and a multiple of 4096".into(),
            ));
        }
        if self.wal_segment_bytes < PAGE_SIZE as u64 {
            return Err(DbError::InvalidConfig(
                "wal_segment_bytes must be >= 4096".into(),
            ));
        }
        Ok(())
    }
}

pub struct Database {
    shared: Arc<Shared>,
}

impl Database {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Database> {
        Database::open_with_config(data_dir, Config::default())
    }

    pub fn open_with_config(data_dir: impl AsRef<Path>, config: Config) -> Result<Database> {
        let data_dir = data_dir.as_ref();
        config.validate()?;

        // Frozen open order (storage-format.md §1, api.md §1): create the
        // directory, take the single-process flock, then run format detection
        // + recovery inside `checkpoint::recover`.
        std::fs::create_dir_all(data_dir)?;
        let lock = ProcessLock::acquire(&data_dir.join(LOCK_FILE_NAME))?;
        let recovered = checkpoint::recover(data_dir, &config)?;

        let pool: SharedPool = Arc::new(Mutex::new(recovered.pool));
        let catalog_root = lock_guard(&pool)?.pager().read_meta()?.catalog_root;
        let catalog = CatalogCache::load(&pool, catalog_root)?;
        let wal = WalV1::open(data_dir, config.wal_segment_bytes)?;

        let shared = Arc::new(Shared::new(
            DbLatch::new(),
            pool,
            wal,
            catalog,
            recovered.next_txn_id,
            config,
            lock,
        ));
        Ok(Database { shared })
    }

    pub fn session(&self) -> Result<Session> {
        Ok(Session::new(self.shared.clone()))
    }

    pub fn checkpoint(&self) -> Result<()> {
        match self.shared.run_checkpoint() {
            Ok(()) => Ok(()),
            // A lock timeout merely means the explicit checkpoint could not
            // start; it does not corrupt the kernel (error classification
            // table: LockTimeout 状态影响 = 无).
            Err(err @ DbError::LockTimeout) => Err(err),
            Err(err) => {
                self.shared.mark_faulted();
                Err(err)
            }
        }
    }

    pub fn config(&self) -> &Config {
        &self.shared.config
    }

    /// Sorted names of every table currently in the catalog cache.
    ///
    /// Locks only `shared.catalog` and reuses [`CatalogCache::tables()`]; an
    /// empty database returns an empty `Vec`. Committed DDL is visible here;
    /// the snapshot follows exactly what SQL in this process can see (no
    /// additional isolation guarantees beyond the catalog mutex).
    pub fn table_names(&self) -> Result<Vec<String>> {
        let catalog = self
            .shared
            .catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut names: Vec<String> =
            catalog.tables().into_iter().map(|table| table.name.clone()).collect();
        names.sort();
        Ok(names)
    }
}

fn lock_guard(pool: &SharedPool) -> Result<MutexGuard<'_, BufferPool>> {
    Ok(pool
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()))
}