use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::Catalog;
use crate::error::{DbError, Result};

pub type TxnId = u64;

pub const WAL_VERSION: u16 = 1;
pub const FRAME_MAGIC: u32 = 0x4745_454B;
pub const FRAME_HEADER_LEN: usize = 22;
pub const FRAME_CHECKSUM_LEN: usize = 4;
pub const MIN_FRAME_LEN: usize = FRAME_HEADER_LEN + FRAME_CHECKSUM_LEN;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommitSnapshot {
    pub txn_id: TxnId,
    pub catalog: Catalog,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryOutcome {
    pub catalog: Catalog,
    pub next_txn_id: TxnId,
    pub truncated_bytes: u64,
}

pub struct Wal {
    path: PathBuf,
}

impl Wal {
    pub fn open(path: impl AsRef<Path>) -> Result<Wal> {
        unimplemented!("TODO(WAL): open or create log for append, see spec/interfaces.md section 4.3")
    }

    pub fn append_commit(&mut self, snapshot: &CommitSnapshot) -> Result<()> {
        unimplemented!("TODO(WAL): encode frame, write_all, flush, sync_all")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn frame_checksum(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

pub fn encode_payload(snapshot: &CommitSnapshot) -> Result<Vec<u8>> {
    serde_json::to_vec(snapshot).map_err(|e| DbError::Internal(e.to_string()))
}

pub fn decode_payload(bytes: &[u8]) -> Result<CommitSnapshot> {
    serde_json::from_slice(bytes).map_err(|e| DbError::WalCorrupted(e.to_string()))
}

pub fn encode_frame(snapshot: &CommitSnapshot) -> Result<Vec<u8>> {
    unimplemented!("TODO(WAL): frame layout in spec/interfaces.md section 5")
}

pub fn recover(path: impl AsRef<Path>) -> Result<RecoveryOutcome> {
    unimplemented!("TODO(WAL): replay rules in spec/semantics.md section 9")
}