use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::error::{DbError, Result};
use crate::v1::buffer_pool::BufferPool;
use crate::v1::pager::{
    page_checksum, Meta, PageId, Pager, PAGE_FREE, PAGE_SIZE,
};
use crate::v1::wal_v1::{CheckpointRecord, Lsn, Record, WalV1};
use crate::v1::Config;
use crate::wal::{failpoints, TxnId};

pub struct Recovered {
    pub pool: BufferPool,
    pub next_txn_id: TxnId,
    pub next_lsn: Lsn,
}

fn read_u32_page(page: &[u8; PAGE_SIZE], offset: usize) -> u32 {
    u32::from_le_bytes(page[offset..offset + 4].try_into().unwrap())
}

fn write_u32_page(page: &mut [u8; PAGE_SIZE], offset: usize, value: u32) {
    page[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// Decode a meta page image from a WAL record (commit page 0 or checkpoint).
///
/// The image must already carry a valid page checksum; mismatches surface as
/// `PageCorrupted` because a bad meta page is not a legal recovery input.
fn decode_stored_meta(image: &[u8; PAGE_SIZE]) -> Result<Meta> {
    let stored = read_u32_page(image, 12);
    let computed = page_checksum(image);
    if stored != computed {
        return Err(DbError::PageCorrupted(format!(
            "WAL meta image checksum mismatch: stored 0x{stored:08X}, computed 0x{computed:08X}"
        )));
    }
    Meta::decode(image)
}

/// Build a valid meta page image for a checkpoint record and for phase C.
///
/// The in-memory meta page may have a stale checksum after `release_owner`
/// only updated `page_lsn`; we recompute it before decoding so the pool's
/// current logical meta state is captured exactly.
fn read_meta_from_pool(pool: &mut BufferPool) -> Result<Meta> {
    pool.fetch(0)?;
    let result = (|| {
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(0)?);
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        Meta::decode(&image)
    })();
    pool.unpin(0);
    result
}

fn build_checkpoint_meta(pool: &mut BufferPool, checkpoint_lsn: Lsn) -> Result<[u8; PAGE_SIZE]> {
    let mut meta = read_meta_from_pool(pool)?;
    meta.last_checkpoint_lsn = checkpoint_lsn;
    let mut image = [0u8; PAGE_SIZE];
    meta.encode(&mut image);
    image[4..12].copy_from_slice(&checkpoint_lsn.to_le_bytes());
    let checksum = page_checksum(&image);
    image[12..16].copy_from_slice(&checksum.to_le_bytes());
    Ok(image)
}

/// Encode `meta` as a fresh page-0 image with the given `page_lsn`.
fn encode_meta_image(meta: &Meta, page_lsn: Lsn) -> [u8; PAGE_SIZE] {
    let mut image = [0u8; PAGE_SIZE];
    meta.encode(&mut image);
    image[4..12].copy_from_slice(&page_lsn.to_le_bytes());
    let checksum = page_checksum(&image);
    image[12..16].copy_from_slice(&checksum.to_le_bytes());
    image
}

/// Recovery step 4 freelist validation.
///
/// Pages at or beyond `total_pages` are legal crash residue from an
/// uncommitted allocation tail and are discarded; any shorter valid prefix is
/// repaired to terminate with `next = 0`. A malformed chain (bad page type,
/// cycle, or a count that does not match the surviving chain length) reports
/// `PageCorrupted` and must not be silently ignored.
fn validate_and_repair_freelist(pager: &mut Pager, meta: &mut Meta) -> Result<()> {
    let total_pages = meta.total_pages;
    if meta.freelist_head == 0 {
        if meta.freelist_count != 0 {
            return Err(DbError::PageCorrupted(format!(
                "freelist_count {} is non-zero with an empty freelist",
                meta.freelist_count
            )));
        }
        return Ok(());
    }

    let mut visited = HashSet::new();
    let mut valid: Vec<PageId> = Vec::new();
    let mut dropped_out_of_range = false;
    let mut current = meta.freelist_head;
    while current != 0 {
        if u64::from(current) >= total_pages {
            dropped_out_of_range = true;
            break;
        }
        if !visited.insert(current) {
            return Err(DbError::PageCorrupted(format!(
                "freelist cycle detected at page {current}"
            )));
        }
        if valid.len() as u64 >= total_pages {
            return Err(DbError::PageCorrupted(
                "freelist chain exceeds the number of data pages".into(),
            ));
        }
        let mut page = [0u8; PAGE_SIZE];
        pager.read_page(current, &mut page)?;
        if page[0] != PAGE_FREE {
            return Err(DbError::PageCorrupted(format!(
                "freelist page {current} has type {}, expected free page",
                page[0]
            )));
        }
        valid.push(current);
        current = read_u32_page(&page, 16);
    }

    if dropped_out_of_range {
        // Uncommitted allocation tails are legal residue: keep the valid
        // prefix, terminate it at the first out-of-range link, and adopt the
        // corrected head/count in step 5. Dropping an out-of-range entry is
        // never a license to silently rewrite `freelist_count`; the durable
        // count must already match the surviving prefix (storage-format.md
        // 3.2 and wal-checkpoint.md step 4), otherwise the damage is reported
        // as `PageCorrupted`.
        if meta.freelist_count as u64 != valid.len() as u64 {
            return Err(DbError::PageCorrupted(format!(
                "freelist_count {} does not match the surviving chain length {} \
                 after dropping out-of-range entries",
                meta.freelist_count,
                valid.len()
            )));
        }
        if let Some(&last) = valid.last() {
            let mut page = [0u8; PAGE_SIZE];
            pager.read_page(last, &mut page)?;
            write_u32_page(&mut page, 16, 0);
            pager.write_page(last, &page)?;
        }
        meta.freelist_head = valid.first().copied().unwrap_or(0);
        meta.freelist_count = valid.len() as u32;
        return Ok(());
    }

    if meta.freelist_count as u64 != valid.len() as u64 {
        return Err(DbError::PageCorrupted(format!(
            "freelist_count {} does not match the actual chain length {}",
            meta.freelist_count,
            valid.len()
        )));
    }
    Ok(())
}

pub fn recover(data_dir: &Path, config: &Config) -> Result<Recovered> {
    config.validate()?;

    // Database::open holds the process lock before this entry point. Keeping
    // the lock here out of the function's scope matches the frozen protocol
    // (wal-checkpoint.md step 1: "ProcessLock 已持有") and also makes the
    // recovery primitive independently testable without global state.
    let mut pager = Pager::open_or_create_dir(data_dir)?;
    fs::create_dir_all(data_dir.join("wal"))?;

    // Step 1: page 0 was read and validated by Pager::open_or_create_dir.
    // Step 2: start from the durable meta; the latest Checkpoint/Commit meta
    // image encountered during replay replaces it below.
    let disk_meta = pager.read_meta()?;
    let mut adopted_meta = disk_meta;
    let mut meta_lsn = adopted_meta.last_checkpoint_lsn;
    let mut start_lsn = adopted_meta.last_checkpoint_lsn;

    // Step 3: scan all segments (a–f). scan performs the physical torn-tail
    // truncation and reports top-level WAL structure corruption.
    let outcome = WalV1::scan(data_dir)?;

    let mut max_lsn = None;
    let mut next_txn_id = outcome.max_txn_id.checked_add(1).ok_or_else(|| {
        DbError::WalCorrupted("max txn_id overflow during recovery".into())
    })?;
    if outcome.max_txn_id == 0 {
        next_txn_id = 1;
    }

    let mut pager = pager;
    for record in &outcome.records {
        match record {
            Record::Commit(commit) => {
                max_lsn = Some(max_lsn.map_or(commit.lsn, |m: Lsn| m.max(commit.lsn)));

                if commit.lsn > start_lsn {
                    // e: full-record checksum/structure were already verified by
                    // scan. Validate the page image itself before redoing it; a
                    // logically corrupt page after image is an explicit
                    // PageCorrupted, never silently rewritten.
                    for (page_id, image) in &commit.pages {
                        let stored = read_u32_page(image, 12);
                        let computed = page_checksum(&image[..]);
                        if stored != computed {
                            return Err(DbError::PageCorrupted(format!(
                                "commit {lsn} page {page_id} post-image checksum mismatch: \
                                 stored 0x{stored:08X}, computed 0x{computed:08X}",
                                lsn = commit.lsn,
                            )));
                        }
                        pager.write_page(*page_id, image)?;
                    }
                    if let Some((_, image)) =
                        commit.pages.iter().find(|(page_id, _)| *page_id == 0)
                    {
                        adopted_meta = decode_stored_meta(image)?;
                        meta_lsn = commit.lsn;
                    }
                }
            }
            Record::Checkpoint(checkpoint) => {
                max_lsn =
                    Some(max_lsn.map_or(checkpoint.checkpoint_lsn, |m: Lsn| {
                        m.max(checkpoint.checkpoint_lsn)
                    }));

                // A checkpoint never moves the durable state backward; WAL
                // ordering guarantees non-decreasing checkpoint LSNs, but a
                // defensive comparison keeps adoption idempotent.
                if checkpoint.checkpoint_lsn > adopted_meta.last_checkpoint_lsn {
                    adopted_meta = decode_stored_meta(&checkpoint.meta)?;
                    meta_lsn = checkpoint.checkpoint_lsn;
                    start_lsn = checkpoint.checkpoint_lsn;
                }
            }
        }
    }

    let next_lsn = max_lsn
        .map(|lsn| {
            lsn.checked_add(1).ok_or_else(|| {
                DbError::WalCorrupted("record lsn overflow during recovery".into())
            })
        })
        .transpose()?
        .unwrap_or(1);

    // Step 4: make the redo durable, then drop any uncommitted allocation tail
    // and validate/repair the freelist.
    pager.sync()?;
    pager.truncate(adopted_meta.total_pages)?;
    validate_and_repair_freelist(&mut pager, &mut adopted_meta)?;

    // Step 5: persist the adopted meta page (idempotent). It is the newest of
    // the durable meta, the latest checkpoint image, and any latest commit
    // image containing page 0.
    let adopted_image = encode_meta_image(&adopted_meta, meta_lsn);
    pager.write_page(0, &adopted_image)?;
    pager.sync()?;
    // `durable_pages` is the in-memory mirror of `meta.total_pages`. Pager::open
    // initialized it from the pre-replay disk meta, so when a replayed commit
    // extended `total_pages` we must advance it before the pool is rebuilt;
    // otherwise a later undo rollback truncates a `post-commit` tail that is
    // actually committed and leaves `data.gdb` shorter than `meta.total_pages`.
    pager.set_durable_pages(adopted_meta.total_pages);

    // Step 6: rebuild the bounded buffer pool and counters for the kernel.
    let capacity_pages = config.buffer_pool_bytes / PAGE_SIZE;
    let pool = BufferPool::new(pager, capacity_pages)?;

    Ok(Recovered {
        pool,
        next_txn_id,
        next_lsn,
    })
}

/// Four-phase checkpoint (wal-checkpoint.md §4).
///
/// * A flush committed dirty pages (write pages then `pager.sync`)
/// * B publish the checkpoint record (`write_all → flush → sync_all`)
/// * C write the updated meta page to page 0 and sync
/// * D delete reclaimed old WAL segments
///
/// The failpoints `v1_checkpoint_after_flush`, `v1_checkpoint_after_publish`
/// and `v1_checkpoint_before_delete` are process-abort boundaries between
/// these phases. The phase-A write itself is interrupted by
/// `v1_pager_mid_flush` inherited from `Pager::write_page`.
pub fn run_checkpoint(pool: &mut BufferPool, wal: &mut WalV1) -> Result<()> {
    // There is no recoverable state without a commit. An empty explicit
    // checkpoint is a no-op: records must carry LSN ≥ 1 and a checkpoint LSN
    // of 0 would not be a legal recovery anchor.
    let checkpoint_lsn = match wal.next_lsn().checked_sub(1) {
        Some(lsn) if lsn > 0 => lsn,
        _ => return Ok(()),
    };

    // Phase A: all committed dirty pages to the data file + sync. This is the
    // "脏页刷盘" boundary; `v1_pager_mid_flush` aborts inside Pager::write_page
    // when it is active and `v1_checkpoint_after_flush` aborts once this phase
    // has finished.
    pool.flush_committed()?;
    if failpoints::is_active("v1_checkpoint_after_flush") {
        failpoints::crash("v1_checkpoint_after_flush");
    }

    // Phase B: publish the checkpoint record. Its meta image is a full page
    // with last_checkpoint_lsn updated and a valid checksum.
    let checkpoint_meta = build_checkpoint_meta(pool, checkpoint_lsn)?;
    wal.append_checkpoint(&CheckpointRecord {
        checkpoint_lsn,
        meta: Box::new(checkpoint_meta),
    })?;
    if failpoints::is_active("v1_checkpoint_after_publish") {
        failpoints::crash("v1_checkpoint_after_publish");
    }

    // Phase C: land the updated meta page on page 0 and sync the data file.
    pool.pager().write_page(0, &checkpoint_meta)?;
    pool.pager().sync()?;
    // After landing directly through the pager, refresh the pool's resident
    // page 0 frame. A later commit encodes page 0's post-image from this
    // frame; a stale frame would carry `last_checkpoint_lsn == 0` and roll the
    // already-published checkpoint anchor backward during recovery.
    pool.refresh_resident(0, &checkpoint_meta);
    if failpoints::is_active("v1_checkpoint_before_delete") {
        failpoints::crash("v1_checkpoint_before_delete");
    }

    // Phase D: safe old segment reclamation. delete_segments_below is the
    // reentrant safe-reclaim primitive from wal_v1; only non-current segments
    // whose records are fully covered are removed in ascending sequence order.
    wal.delete_segments_below(checkpoint_lsn)
}
