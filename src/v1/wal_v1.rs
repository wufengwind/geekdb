use std::path::Path;

use crate::error::Result;
use crate::v1::pager::{PageId, PAGE_SIZE};
use crate::wal::TxnId;

pub const WAL_MAGIC: u32 = 0x4C41_5747;
pub const WAL_VERSION: u16 = 2;
pub const WAL_HEADER_LEN: usize = 32;
pub const MIN_RECORD_LEN: usize = 36;
pub const RECORD_COMMIT: u8 = 1;
pub const RECORD_CHECKPOINT: u8 = 2;

pub type Lsn = u64;

#[derive(Debug, Clone, PartialEq)]
pub struct CommitRecord {
    pub txn_id: TxnId,
    pub lsn: Lsn,
    pub pages: Vec<(PageId, Box<[u8; PAGE_SIZE]>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointRecord {
    pub checkpoint_lsn: Lsn,
    pub meta: Box<[u8; PAGE_SIZE]>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Commit(CommitRecord),
    Checkpoint(CheckpointRecord),
}

pub fn record_checksum(bytes: &[u8]) -> u32 {
    crc32fast::hash(&bytes[4..bytes.len() - 4])
}

pub fn encode_record(_rec: &Record) -> Result<Vec<u8>> {
    todo!("A5: 按第 1 节字节格式编码,checksum 覆盖 magic..payload")
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScanOutcome {
    pub records: Vec<Record>,
    pub truncated_bytes: u64,
    pub max_txn_id: TxnId,
}

pub struct WalV1 {
    _private: (),
}

impl WalV1 {
    pub fn open(_dir: &Path, _segment_bytes: u64) -> Result<WalV1> {
        todo!("A5: 定位/创建当前段,不做恢复")
    }

    pub fn next_lsn(&self) -> Lsn {
        todo!("A5")
    }

    pub fn append_commit(&mut self, _rec: &CommitRecord) -> Result<()> {
        todo!("A5: write_all→flush→sync_all;Io 上抛;含 v1_wal_mid_write/after_sync 注入点")
    }

    pub fn append_checkpoint(&mut self, _rec: &CheckpointRecord) -> Result<()> {
        todo!("A5: 同上")
    }

    pub fn scan(_dir: &Path) -> Result<ScanOutcome> {
        todo!("A5: 恢复判定顺序 a–f(wal-checkpoint.md 第 5 节);损坏不得伪装截断")
    }

    pub fn delete_segments_below(&mut self, _checkpoint_lsn: Lsn) -> Result<()> {
        todo!("A5: 仅删除全记录 ≤ checkpoint_lsn 且非当前段;升序可重入")
    }

    pub fn total_bytes(&self) -> u64 {
        todo!("A5")
    }
}