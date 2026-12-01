use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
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

/// Process-level failure injection points used by recovery QA.
///
/// The module itself is always compiled; only the private `active()` helper is
/// feature gated. With the `failpoints` feature off (the default) `active()`
/// returns `None` unconditionally, so `GEEKDB_FAILPOINT` is never read and no
/// injection point can fire. With the feature on, a process selects one
/// failpoint by setting `GEEKDB_FAILPOINT` to its name; the first matching
/// point then logs the exact failpoint name to stderr and either aborts the
/// process or injects an I/O error, depending on the failpoint.
pub(crate) mod failpoints {
    #[cfg(feature = "failpoints")]
    fn active() -> Option<&'static str> {
        use std::sync::OnceLock;
        static ENABLED: OnceLock<Option<String>> = OnceLock::new();
        ENABLED
            .get_or_init(|| std::env::var("GEEKDB_FAILPOINT").ok())
            .as_deref()
    }

    #[cfg(not(feature = "failpoints"))]
    fn active() -> Option<&'static str> {
        None
    }

    pub fn is_active(name: &str) -> bool {
        active() == Some(name)
    }

    pub fn crash(name: &str) -> ! {
        eprintln!("GEEKDB_FAILPOINT:{name}");
        let _ = std::io::Write::flush(&mut std::io::stderr());
        std::process::abort()
    }
}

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
    file: File,
}

impl Wal {
    pub fn open(path: impl AsRef<Path>) -> Result<Wal> {
        let path = path.as_ref().to_path_buf();
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Wal { path, file })
    }

    pub fn append_commit(&mut self, snapshot: &CommitSnapshot) -> Result<()> {
        let frame = encode_frame(snapshot)?;

        if failpoints::is_active("wal_mid_write") {
            // Simulate a crash part-way through the frame write: the file ends
            // at a legal prefix of the frame and recovery must truncate it.
            let prefix_len = frame.len() / 2;
            self.file.write_all(&frame[..prefix_len])?;
            failpoints::crash("wal_mid_write");
        }

        self.file.write_all(&frame)?;
        self.file.flush()?;

        if failpoints::is_active("wal_sync_error") {
            // The write and flush complete, but fdatasync/fsync fails. The
            // engine must enter the faulted state and leave `committed` alone.
            eprintln!("GEEKDB_FAILPOINT:wal_sync_error");
            return Err(DbError::Io(
                "injected WAL sync failure (failpoint wal_sync_error)".into(),
            ));
        }
        self.file.sync_all()?;

        if failpoints::is_active("after_wal_sync") {
            // The complete frame is durable but the engine has not yet applied
            // the snapshot to its visible committed state.
            failpoints::crash("after_wal_sync");
        }

        Ok(())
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
    let payload = encode_payload(snapshot)?;
    let payload_len = u32::try_from(payload.len())
        .map_err(|_| DbError::Internal("WAL payload exceeds u32 length".to_string()))?;
    let frame_len = u32::try_from(MIN_FRAME_LEN)
        .map_err(|_| DbError::Internal("frame header length overflow".to_string()))?
        .checked_add(payload_len)
        .ok_or_else(|| DbError::Internal("WAL frame length overflow".to_string()))?;

    let mut frame = Vec::with_capacity(frame_len as usize);
    frame.extend_from_slice(&frame_len.to_le_bytes());
    frame.extend_from_slice(&FRAME_MAGIC.to_le_bytes());
    frame.extend_from_slice(&WAL_VERSION.to_le_bytes());
    frame.extend_from_slice(&snapshot.txn_id.to_le_bytes());
    frame.extend_from_slice(&payload_len.to_le_bytes());
    frame.extend_from_slice(&payload);

    let checksum = frame_checksum(&frame[4..]);
    frame.extend_from_slice(&checksum.to_le_bytes());
    Ok(frame)
}

pub fn recover(path: impl AsRef<Path>) -> Result<RecoveryOutcome> {
    let path = path.as_ref();
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(RecoveryOutcome {
                catalog: Catalog::new(),
                next_txn_id: 1,
                truncated_bytes: 0,
            });
        }
        Err(err) => return Err(DbError::Io(err.to_string())),
    };

    let mut catalog = Catalog::new();
    let mut next_txn_id: TxnId = 1;
    let mut last_txn: Option<TxnId> = None;
    let mut offset: usize = 0;
    let mut truncated_bytes: u64 = 0;

    while offset < data.len() {
        let remaining = &data[offset..];

        // Step 2: fewer bytes than a full header -> physically truncated tail.
        if remaining.len() < FRAME_HEADER_LEN {
            truncated_bytes = remaining.len() as u64;
            break;
        }

        // Step 3: header consistency must be checked before declaring truncation,
        // otherwise a corrupted frame_len could masquerade as a partial frame.
        let header = FrameHeader::parse(remaining)?;
        header.validate()?;

        // Step 4: header is consistent but the file ends inside the frame -> truncated tail.
        if (remaining.len() as u64) < u64::from(header.frame_len) {
            truncated_bytes = remaining.len() as u64;
            break;
        }

        // Step 5: full frame available; verify and apply it.
        let frame_len = header.frame_len as usize;
        let frame = &remaining[..frame_len];
        verify_frame(frame, &header)?;

        let payload = &frame[FRAME_HEADER_LEN..frame_len - FRAME_CHECKSUM_LEN];
        let snapshot = decode_payload(payload)?;

        if snapshot.txn_id != header.txn_id {
            return Err(DbError::WalCorrupted(format!(
                "snapshot txn_id {} does not match frame header txn_id {}",
                snapshot.txn_id, header.txn_id
            )));
        }
        if let Some(last) = last_txn {
            if snapshot.txn_id <= last {
                return Err(DbError::WalCorrupted(format!(
                    "txn_id {} is not strictly greater than previous txn_id {}",
                    snapshot.txn_id, last
                )));
            }
        }
        next_txn_id = snapshot
            .txn_id
            .checked_add(1)
            .ok_or_else(|| DbError::WalCorrupted("txn_id overflow in WAL frame".to_string()))?;

        last_txn = Some(snapshot.txn_id);
        catalog = snapshot.catalog;
        offset += frame_len;
    }

    if truncated_bytes > 0 {
        // Only the partial tail is dropped; the file is synced back to the last
        // complete frame boundary so subsequent appends can be recovered.
        let file = OpenOptions::new().write(true).open(path)?;
        file.set_len(offset as u64)?;
        file.sync_all()?;
    }

    Ok(RecoveryOutcome { catalog, next_txn_id, truncated_bytes })
}

struct FrameHeader {
    frame_len: u32,
    magic: u32,
    version: u16,
    txn_id: u64,
    payload_len: u32,
}

impl FrameHeader {
    fn parse(bytes: &[u8]) -> Result<FrameHeader> {
        debug_assert!(bytes.len() >= FRAME_HEADER_LEN);
        let frame_len = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let magic = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let version = u16::from_le_bytes(bytes[8..10].try_into().unwrap());
        let txn_id = u64::from_le_bytes(bytes[10..18].try_into().unwrap());
        let payload_len = u32::from_le_bytes(bytes[18..22].try_into().unwrap());
        Ok(FrameHeader { frame_len, magic, version, txn_id, payload_len })
    }

    fn validate(&self) -> Result<()> {
        if self.magic != FRAME_MAGIC {
            return Err(DbError::WalCorrupted(format!(
                "bad frame magic 0x{:08X}, expected 0x{:08X}",
                self.magic, FRAME_MAGIC
            )));
        }
        if self.version != WAL_VERSION {
            return Err(DbError::WalCorrupted(format!(
                "unsupported WAL version {}, expected {}",
                self.version, WAL_VERSION
            )));
        }
        if self.frame_len < MIN_FRAME_LEN as u32 {
            return Err(DbError::WalCorrupted(format!(
                "frame_len {} is smaller than minimum frame length {}",
                self.frame_len, MIN_FRAME_LEN
            )));
        }
        if u64::from(self.frame_len) != u64::from(MIN_FRAME_LEN as u32) + u64::from(self.payload_len)
        {
            return Err(DbError::WalCorrupted(format!(
                "frame_len {} does not equal minimum frame length {} + payload_len {}",
                self.frame_len, MIN_FRAME_LEN, self.payload_len
            )));
        }
        Ok(())
    }
}

fn verify_frame(frame: &[u8], header: &FrameHeader) -> Result<()> {
    let frame_len = frame.len();
    let stored = u32::from_le_bytes(frame[frame_len - FRAME_CHECKSUM_LEN..].try_into().unwrap());
    let computed = frame_checksum(&frame[4..frame_len - FRAME_CHECKSUM_LEN]);
    if stored != computed {
        return Err(DbError::WalCorrupted(format!(
            "checksum mismatch for txn {}: stored 0x{:08X}, computed 0x{:08X}",
            header.txn_id, stored, computed
        )));
    }
    Ok(())
}