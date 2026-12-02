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
use std::time::Duration;

use crate::error::{DbError, Result};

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
    _private: (),
}

impl Database {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Database> {
        Database::open_with_config(data_dir, Config::default())
    }

    pub fn open_with_config(_data_dir: impl AsRef<Path>, _config: Config) -> Result<Database> {
        todo!("C1: config.validate → ProcessLock → 格式判定(LegacyFormat) → recover → Shared")
    }

    pub fn session(&self) -> Result<Session> {
        todo!("C1")
    }

    pub fn checkpoint(&self) -> Result<()> {
        todo!("C1: 排他闩内 run_checkpoint")
    }

    pub fn config(&self) -> &Config {
        todo!("C1")
    }
}