use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{DbError, Result};
use crate::v1::pager::{PageId, PAGE_SIZE};
use crate::wal::{failpoints, TxnId};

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
    match rec {
        Record::Commit(commit) => assemble_record(
            RECORD_COMMIT,
            commit.txn_id,
            commit.lsn,
            &encode_commit_payload(commit)?,
        ),
        Record::Checkpoint(checkpoint) => {
            let mut payload = Vec::with_capacity(8 + PAGE_SIZE);
            payload.extend_from_slice(&checkpoint.checkpoint_lsn.to_le_bytes());
            payload.extend_from_slice(checkpoint.meta.as_slice());
            assemble_record(
                RECORD_CHECKPOINT,
                0,
                checkpoint.checkpoint_lsn,
                &payload,
            )
        }
    }
}

fn assemble_record(record_type: u8, txn_id: TxnId, lsn: Lsn, payload: &[u8]) -> Result<Vec<u8>> {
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
    bytes.extend_from_slice(payload);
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
    wal_dir: PathBuf,
    segment_bytes: u64,
    current_seq: u64,
    current_file: File,
    current_size: u64,
    total_bytes: u64,
    next_lsn: Lsn,
}

fn segment_path(wal_dir: &Path, seq: u64) -> PathBuf {
    wal_dir.join(format!("wal-{seq:06}.log"))
}

fn parse_segment_name(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("wal-")?.strip_suffix(".log")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// 列出并校验段序号:非法条目/序号 0/非普通文件/缺号 → WalCorrupted。
/// open 与 scan 共用同一套段完整性判定。
fn list_segment_seqs(wal_dir: &Path) -> Result<Vec<u64>> {
    let mut seqs = Vec::new();
    for entry in fs::read_dir(wal_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| {
            DbError::WalCorrupted("non-utf8 wal segment name".into())
        })?;
        let seq = parse_segment_name(name).ok_or_else(|| {
            DbError::WalCorrupted(format!("unexpected wal entry {name}"))
        })?;
        if seq == 0 {
            return Err(DbError::WalCorrupted(format!(
                "segment sequence must start at 1, found {name}"
            )));
        }
        let meta = entry.metadata()?;
        if !meta.is_file() {
            return Err(DbError::WalCorrupted(format!(
                "wal entry {name} is not a regular file"
            )));
        }
        seqs.push(seq);
    }
    seqs.sort_unstable();
    for pair in seqs.windows(2) {
        if pair[1] != pair[0] + 1 {
            return Err(DbError::WalCorrupted(format!(
                "wal segment sequence gap: {} -> {}",
                pair[0], pair[1]
            )));
        }
    }
    Ok(seqs)
}

/// scan 第 c 步:头部可读时先校验 magic/version/record_len≥36/
/// record_len==36+payload_len,任一不符 → WalCorrupted。必须先于截尾判定,
/// 不得把长度损坏伪装成物理截断。返回一致的 record_len。
fn validate_record_header(bytes: &[u8]) -> Result<usize> {
    debug_assert!(bytes.len() >= WAL_HEADER_LEN);
    let record_len = read_u32(bytes, 0) as usize;
    let magic = read_u32(bytes, 4);
    if magic != WAL_MAGIC {
        return Err(DbError::WalCorrupted(format!("bad magic {magic:#010x}")));
    }
    let version = read_u16(bytes, 8);
    if version != WAL_VERSION {
        return Err(DbError::WalCorrupted(format!("bad version {version}")));
    }
    if record_len < MIN_RECORD_LEN {
        return Err(DbError::WalCorrupted(format!(
            "record_len {record_len} below minimum {MIN_RECORD_LEN}"
        )));
    }
    let payload_len = read_u32(bytes, 28) as usize;
    if record_len as u64 != WAL_HEADER_LEN as u64 + payload_len as u64 + 4 {
        return Err(DbError::WalCorrupted(format!(
            "record_len {record_len} != 36 + payload_len {payload_len}"
        )));
    }
    Ok(record_len)
}

/// 只读地扫过全部段,返回已有记录的最大 lsn + 1(wal-checkpoint.md 第 5 节第 6 步)。
/// 与 `scan` 相同的判定顺序:a–f 中仅最后一段允许物理残尾,残尾不参与计数;
/// 头部/校验和/payload/非末段截断仍报 `WalCorrupted`,但本函数不修改任何文件。
fn next_lsn_from_disk(wal_dir: &Path) -> Result<Lsn> {
    if !wal_dir.exists() {
        return Ok(1);
    }
    let seqs = list_segment_seqs(wal_dir)?;
    let Some(&last_seq) = seqs.last() else {
        return Ok(1);
    };
    let mut max_lsn = 0u64;
    for seq in &seqs {
        let data = fs::read(segment_path(wal_dir, *seq))?;
        let is_last = *seq == last_seq;
        let mut offset = 0usize;
        while offset < data.len() {
            let remaining = &data[offset..];
            // b. 剩余不足头部 → 物理残尾,仅最后一段允许。
            if remaining.len() < WAL_HEADER_LEN {
                if !is_last {
                    return Err(DbError::WalCorrupted(format!(
                        "segment {seq:06} ends with {} unreadable header bytes; \
                         only the current segment may be truncated",
                        remaining.len()
                    )));
                }
                break;
            }
            // c. 头部一致性先于截尾判定,长度损坏不得伪装截断。
            let record_len = validate_record_header(remaining)?;
            // d. 头部一致但剩余不足整记录 → 物理残尾,仅最后一段允许。
            if remaining.len() < record_len {
                if !is_last {
                    return Err(DbError::WalCorrupted(format!(
                        "segment {seq:06} ends inside a record; \
                         only the current segment may be truncated"
                    )));
                }
                break;
            }
            // e. 完整记录:checksum/payload 结构必须合法。
            let rec = decode_record(&remaining[..record_len])?;
            let lsn = match &rec {
                Record::Commit(commit) => commit.lsn,
                Record::Checkpoint(checkpoint) => checkpoint.checkpoint_lsn,
            };
            max_lsn = max_lsn.max(lsn);
            offset += record_len;
        }
    }
    Ok(max_lsn
        .checked_add(1)
        .ok_or_else(|| DbError::WalCorrupted("record lsn overflow computing next_lsn".into()))?)
}

/// 回收判定所需的段覆盖信息:段内最大记录 lsn 与最大 checkpoint lsn。
struct SegmentCoverage {
    max_lsn: Lsn,
    max_checkpoint_lsn: Option<Lsn>,
}

/// 解析非当前段的全部记录以判定覆盖范围。非当前段不允许物理残尾
/// (仅最后/当前段可截尾),头部/校验和/payload 损坏 → WalCorrupted。
fn segment_coverage(data: &[u8], seq: u64) -> Result<SegmentCoverage> {
    let mut max_lsn = 0;
    let mut max_checkpoint_lsn: Option<Lsn> = None;
    let mut offset = 0usize;
    while offset < data.len() {
        let remaining = &data[offset..];
        if remaining.len() < WAL_HEADER_LEN {
            return Err(DbError::WalCorrupted(format!(
                "segment {seq:06} ends with {} unreadable header bytes; \
                 only the current segment may be truncated",
                remaining.len()
            )));
        }
        let record_len = validate_record_header(remaining)?;
        if remaining.len() < record_len {
            return Err(DbError::WalCorrupted(format!(
                "segment {seq:06} ends inside a record; \
                 only the current segment may be truncated"
            )));
        }
        let lsn = match decode_record(&remaining[..record_len])? {
            Record::Commit(commit) => commit.lsn,
            Record::Checkpoint(checkpoint) => {
                max_checkpoint_lsn = Some(
                    max_checkpoint_lsn
                        .unwrap_or(0)
                        .max(checkpoint.checkpoint_lsn),
                );
                checkpoint.checkpoint_lsn
            }
        };
        max_lsn = max_lsn.max(lsn);
        offset += record_len;
    }
    Ok(SegmentCoverage {
        max_lsn,
        max_checkpoint_lsn,
    })
}

impl WalV1 {
    /// 定位/创建当前段,不做恢复。`dir` 为数据库根目录,段位于 `dir/wal/`。
    /// 段序号从 1 开始、严格连续;缺号或非法条目报 WalCorrupted。
    pub fn open(dir: &Path, segment_bytes: u64) -> Result<WalV1> {
        if segment_bytes == 0 {
            return Err(DbError::InvalidConfig(
                "wal segment_bytes must be positive".into(),
            ));
        }
        let wal_dir = dir.join("wal");
        fs::create_dir_all(&wal_dir)?;
        let seqs = list_segment_seqs(&wal_dir)?;
        let mut total_bytes = 0u64;
        for seq in &seqs {
            total_bytes += fs::metadata(segment_path(&wal_dir, *seq))?.len();
        }
        let current_seq = seqs.last().copied().unwrap_or(1);
        let current_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(segment_path(&wal_dir, current_seq))?;
        let current_size = current_file.metadata()?.len();
        // wal-checkpoint.md 第 5 节第 6 步:写者重新打开非空日志时,必须接在
        // 已有记录之后,不能从 1 重新取号,否则会写出更小的 lsn 并破坏严格的
        // 递增恢复判定。
        let next_lsn = next_lsn_from_disk(&wal_dir)?;
        Ok(WalV1 {
            wal_dir,
            segment_bytes,
            current_seq,
            current_file,
            current_size,
            total_bytes,
            next_lsn,
        })
    }

    pub fn next_lsn(&self) -> Lsn {
        self.next_lsn
    }

    pub fn append_commit(&mut self, rec: &CommitRecord) -> Result<()> {
        let next = rec.lsn.checked_add(1).ok_or_else(|| {
            DbError::InvalidOperation("commit lsn overflow".into())
        })?;
        let bytes = assemble_record(
            RECORD_COMMIT,
            rec.txn_id,
            rec.lsn,
            &encode_commit_payload(rec)?,
        )?;
        self.append_bytes(&bytes)?;
        self.next_lsn = self.next_lsn.max(next);
        Ok(())
    }

    pub fn append_checkpoint(&mut self, rec: &CheckpointRecord) -> Result<()> {
        let next = rec.checkpoint_lsn.checked_add(1).ok_or_else(|| {
            DbError::InvalidOperation("checkpoint lsn overflow".into())
        })?;
        let mut payload = Vec::with_capacity(8 + PAGE_SIZE);
        payload.extend_from_slice(&rec.checkpoint_lsn.to_le_bytes());
        payload.extend_from_slice(rec.meta.as_slice());
        let bytes = assemble_record(RECORD_CHECKPOINT, 0, rec.checkpoint_lsn, &payload)?;
        self.append_bytes(&bytes)?;
        self.next_lsn = self.next_lsn.max(next);
        Ok(())
    }

    fn append_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        let len = bytes.len() as u64;
        if self.current_size > 0 && self.current_size + len > self.segment_bytes {
            self.rotate()?;
        }
        if failpoints::is_active("v1_wal_mid_write") {
            // Crash part-way through the record write: the segment ends at a
            // legal prefix of the record and recovery must truncate the tail.
            let prefix_len = bytes.len() / 2;
            self.current_file.write_all(&bytes[..prefix_len])?;
            failpoints::crash("v1_wal_mid_write");
        }
        // write_all → flush → sync_all; any I/O failure propagates and leaves
        // current_size/total_bytes/next_lsn untouched (fault state, no publish).
        self.current_file.write_all(bytes)?;
        self.current_file.flush()?;
        self.current_file.sync_all()?;
        if failpoints::is_active("v1_wal_after_sync") {
            // The complete record is durable but not yet published/returned.
            failpoints::crash("v1_wal_after_sync");
        }
        self.current_size += len;
        self.total_bytes += len;
        Ok(())
    }

    fn rotate(&mut self) -> Result<()> {
        let next_seq = self.current_seq.checked_add(1).ok_or_else(|| {
            DbError::InvalidOperation("wal segment sequence overflow".into())
        })?;
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(segment_path(&self.wal_dir, next_seq))?;
        self.current_file = file;
        self.current_seq = next_seq;
        self.current_size = 0;
        Ok(())
    }

    /// 恢复原语(wal-checkpoint.md 第 5 节第 3 步 a–f):按序号扫描全部段,
    /// 逐记录判定,返回完整记录序列 + 截尾字节数 + 最大 Commit txn_id。
    /// 仅最后一段允许物理截尾,截断后文件落在最后完整记录边界并 sync;
    /// 头部/校验和/payload/lsn 顺序损坏 → WalCorrupted 且不改动任何文件。
    /// 本原语只做日志判定与截尾,页重放/meta 采纳由 checkpoint::recover 编排。
    pub fn scan(dir: &Path) -> Result<ScanOutcome> {
        let wal_dir = dir.join("wal");
        let mut outcome = ScanOutcome {
            records: Vec::new(),
            truncated_bytes: 0,
            max_txn_id: 0,
        };
        if !wal_dir.exists() {
            return Ok(outcome);
        }
        let seqs = list_segment_seqs(&wal_dir)?;
        let Some(&last_seq) = seqs.last() else {
            return Ok(outcome);
        };
        // Commit 的 lsn 严格递增;Checkpoint 的 lsn = 最后提交 lsn(第 4 节 B),
        // 允许与前一记录相等,但不得回退。
        let mut last_lsn: Option<Lsn> = None;
        for seq in &seqs {
            let path = segment_path(&wal_dir, *seq);
            let data = fs::read(&path)?;
            let is_last = *seq == last_seq;
            let mut offset = 0usize;
            let mut truncate_at: Option<usize> = None;
            while offset < data.len() {
                let remaining = &data[offset..];
                // b. 剩余不足头部 → 物理截断(仅最后一段)。
                if remaining.len() < WAL_HEADER_LEN {
                    if !is_last {
                        return Err(DbError::WalCorrupted(format!(
                            "segment {seq:06} ends with {} unreadable header bytes; \
                             only the last segment may be truncated",
                            remaining.len()
                        )));
                    }
                    truncate_at = Some(offset);
                    outcome.truncated_bytes = remaining.len() as u64;
                    break;
                }
                // c. 头部一致性先于截尾判定,长度损坏不得伪装截断。
                let record_len = validate_record_header(remaining)?;
                // d. 头部一致但剩余不足整记录 → 物理截断(仅最后一段)。
                if remaining.len() < record_len {
                    if !is_last {
                        return Err(DbError::WalCorrupted(format!(
                            "segment {seq:06} ends inside a record; \
                             only the last segment may be truncated"
                        )));
                    }
                    truncate_at = Some(offset);
                    outcome.truncated_bytes = remaining.len() as u64;
                    break;
                }
                // e. 整记录:checksum/payload 结构(decode_record)+ lsn 顺序。
                let rec = decode_record(&remaining[..record_len])?;
                let lsn = match &rec {
                    Record::Commit(commit) => commit.lsn,
                    Record::Checkpoint(checkpoint) => checkpoint.checkpoint_lsn,
                };
                if let Some(prev) = last_lsn {
                    let ordered = match &rec {
                        Record::Commit(_) => lsn > prev,
                        Record::Checkpoint(_) => lsn >= prev,
                    };
                    if !ordered {
                        return Err(DbError::WalCorrupted(format!(
                            "record lsn {lsn} violates ordering against previous lsn {prev}"
                        )));
                    }
                }
                last_lsn = Some(lsn);
                if let Record::Commit(commit) = &rec {
                    outcome.max_txn_id = outcome.max_txn_id.max(commit.txn_id);
                }
                outcome.records.push(rec);
                offset += record_len;
            }
            // f. 截断后文件落在最后完整记录边界;损坏路径已在上面提前返回,
            // 不会改动任何文件。
            if let Some(end) = truncate_at {
                let file = OpenOptions::new().write(true).open(&path)?;
                file.set_len(end as u64)?;
                file.sync_all()?;
            }
        }
        Ok(outcome)
    }

    /// 回收(wal-checkpoint.md 第 3 节,仅检查点第 4 阶段调用):删除**所有记录
    /// lsn ≤ checkpoint_lsn** 且非当前段的段;含本次 checkpoint 记录
    /// (checkpoint_lsn 等于边界)的段保留。按序号升序逐个 unlink,中途崩溃后
    /// 剩余段仍是连续后缀,重入继续删除即可。被删段字节数从 total_bytes 扣除。
    /// 段内记录损坏(头部/校验和/payload/残尾)→ WalCorrupted,不删除该段。
    pub fn delete_segments_below(&mut self, checkpoint_lsn: Lsn) -> Result<()> {
        let seqs = list_segment_seqs(&self.wal_dir)?;
        for seq in seqs {
            // 当前段永不回收;序号升序且当前段为最大序号,遇到即可停止。
            if seq == self.current_seq {
                break;
            }
            let path = segment_path(&self.wal_dir, seq);
            let data = fs::read(&path)?;
            let coverage = segment_coverage(&data, seq)?;
            // 含边界 checkpoint 记录的段保留(恢复可能需要采纳其 meta 后像);
            // 更早的 checkpoint 记录不保护所在段,否则旧段永远无法回收(R03)。
            let keeps_boundary_checkpoint = coverage.max_checkpoint_lsn == Some(checkpoint_lsn);
            if coverage.max_lsn <= checkpoint_lsn && !keeps_boundary_checkpoint {
                fs::remove_file(&path)?;
                self.total_bytes = self.total_bytes.saturating_sub(data.len() as u64);
            }
        }
        Ok(())
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}