use std::path::Path;

use crate::error::{DbError, Result};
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

pub fn encode_record(rec: &Record) -> Result<Vec<u8>> {
    let (record_type, txn_id, lsn, payload) = match rec {
        Record::Commit(commit) => (
            RECORD_COMMIT,
            commit.txn_id,
            commit.lsn,
            encode_commit_payload(commit)?,
        ),
        Record::Checkpoint(checkpoint) => {
            let mut payload = Vec::with_capacity(8 + PAGE_SIZE);
            payload.extend_from_slice(&checkpoint.checkpoint_lsn.to_le_bytes());
            payload.extend_from_slice(checkpoint.meta.as_slice());
            (RECORD_CHECKPOINT, 0, checkpoint.checkpoint_lsn, payload)
        }
    };
    let record_len = u32::try_from(WAL_HEADER_LEN as u64 + payload.len() as u64 + 4)
        .map_err(|_| DbError::InvalidOperation("WAL record exceeds u32 length".into()))?;
    let payload_len = u32::try_from(payload.len())
        .map_err(|_| DbError::InvalidOperation("WAL payload exceeds u32 length".into()))?;
    let mut bytes = Vec::with_capacity(record_len as usize);
    bytes.extend_from_slice(&record_len.to_le_bytes());
    bytes.extend_from_slice(&WAL_MAGIC.to_le_bytes());
    bytes.extend_from_slice(&WAL_VERSION.to_le_bytes());
    bytes.push(record_type);
    bytes.push(0);
    bytes.extend_from_slice(&txn_id.to_le_bytes());
    bytes.extend_from_slice(&lsn.to_le_bytes());
    bytes.extend_from_slice(&payload_len.to_le_bytes());
    bytes.extend_from_slice(&payload);
    let checksum = crc32fast::hash(&bytes[4..]);
    bytes.extend_from_slice(&checksum.to_le_bytes());
    Ok(bytes)
}

fn encode_commit_payload(commit: &CommitRecord) -> Result<Vec<u8>> {
    let page_count = u32::try_from(commit.pages.len())
        .map_err(|_| DbError::InvalidOperation("commit page_count exceeds u32".into()))?;
    let payload_len = 4u64 + u64::from(page_count) * (4 + PAGE_SIZE as u64);
    if payload_len > u32::MAX as u64 - (WAL_HEADER_LEN as u64 + 4) {
        return Err(DbError::InvalidOperation(
            "commit payload exceeds u32 record length".into(),
        ));
    }
    let mut payload = Vec::with_capacity(payload_len as usize);
    payload.extend_from_slice(&page_count.to_le_bytes());
    for (page_id, image) in &commit.pages {
        payload.extend_from_slice(&page_id.to_le_bytes());
        payload.extend_from_slice(image.as_slice());
    }
    Ok(payload)
}

fn read_u16(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap())
}

/// 解析单条完整记录(scan 原语复用):bytes 必须恰好是一条记录。
/// 头部 magic/version/record_len/reserved/record_type、checksum 与 payload
/// 结构任一不符 → WalCorrupted;lsn 顺序判定由 scan 负责。
pub fn decode_record(bytes: &[u8]) -> Result<Record> {
    if bytes.len() < MIN_RECORD_LEN {
        return Err(DbError::WalCorrupted(format!(
            "record shorter than minimum: {} bytes",
            bytes.len()
        )));
    }
    let record_len = read_u32(bytes, 0) as usize;
    if record_len != bytes.len() {
        return Err(DbError::WalCorrupted(format!(
            "record_len {record_len} does not match slice length {}",
            bytes.len()
        )));
    }
    let magic = read_u32(bytes, 4);
    if magic != WAL_MAGIC {
        return Err(DbError::WalCorrupted(format!("bad magic {magic:#010x}")));
    }
    let version = read_u16(bytes, 8);
    if version != WAL_VERSION {
        return Err(DbError::WalCorrupted(format!("bad version {version}")));
    }
    let record_type = bytes[10];
    if record_type != RECORD_COMMIT && record_type != RECORD_CHECKPOINT {
        return Err(DbError::WalCorrupted(format!(
            "bad record_type {record_type}"
        )));
    }
    if bytes[11] != 0 {
        return Err(DbError::WalCorrupted(format!(
            "nonzero reserved byte {}",
            bytes[11]
        )));
    }
    let txn_id = read_u64(bytes, 12);
    let lsn = read_u64(bytes, 20);
    let payload_len = read_u32(bytes, 28) as usize;
    if record_len != WAL_HEADER_LEN + payload_len + 4 {
        return Err(DbError::WalCorrupted(format!(
            "record_len {record_len} != 36 + payload_len {payload_len}"
        )));
    }
    let stored_checksum = read_u32(bytes, record_len - 4);
    if stored_checksum != record_checksum(bytes) {
        return Err(DbError::WalCorrupted(format!(
            "checksum mismatch: stored {stored_checksum:#010x}, computed {:#010x}",
            record_checksum(bytes)
        )));
    }
    let payload = &bytes[WAL_HEADER_LEN..record_len - 4];
    match record_type {
        RECORD_COMMIT => {
            if payload.len() < 4 {
                return Err(DbError::WalCorrupted(
                    "commit payload missing page_count".into(),
                ));
            }
            let page_count = read_u32(payload, 0) as u64;
            if payload.len() as u64 != 4 + page_count * (4 + PAGE_SIZE as u64) {
                return Err(DbError::WalCorrupted(format!(
                    "commit payload length {} inconsistent with page_count {page_count}",
                    payload.len()
                )));
            }
            let mut pages = Vec::with_capacity(page_count as usize);
            let mut off = 4;
            for _ in 0..page_count {
                let page_id = read_u32(payload, off);
                off += 4;
                let mut image = Box::new([0u8; PAGE_SIZE]);
                image.copy_from_slice(&payload[off..off + PAGE_SIZE]);
                off += PAGE_SIZE;
                pages.push((page_id, image));
            }
            Ok(Record::Commit(CommitRecord { txn_id, lsn, pages }))
        }
        RECORD_CHECKPOINT => {
            if txn_id != 0 {
                return Err(DbError::WalCorrupted(format!(
                    "checkpoint txn_id must be 0, got {txn_id}"
                )));
            }
            if payload.len() != 8 + PAGE_SIZE {
                return Err(DbError::WalCorrupted(format!(
                    "checkpoint payload length {} != {}",
                    payload.len(),
                    8 + PAGE_SIZE
                )));
            }
            let checkpoint_lsn = read_u64(payload, 0);
            let mut meta = Box::new([0u8; PAGE_SIZE]);
            meta.copy_from_slice(&payload[8..]);
            Ok(Record::Checkpoint(CheckpointRecord {
                checkpoint_lsn,
                meta,
            }))
        }
        _ => unreachable!(),
    }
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