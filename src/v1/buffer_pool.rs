use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::error::{DbError, Result};
use crate::v1::pager::{PageId, Pager, PAGE_SIZE};
use crate::wal::TxnId;

pub type SharedPool = Arc<Mutex<BufferPool>>;

/// The frozen contract requires at least 1 MiB (256 pages) of buffer memory.
const MIN_CAPACITY_PAGES: usize = 256;

/// Offset of `page_lsn` in the common page header (see storage-format.md §2).
const PAGE_LSN_OFFSET: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub pages_read: u64,
    pub pages_written: u64,
    pub hits: u64,
    pub misses: u64,
}

struct Frame {
    id: Option<PageId>,
    data: Box<[u8; PAGE_SIZE]>,
    /// Number of outstanding pins. A pinned frame is never evicted.
    pin_count: u32,
    /// Set by [`BufferPool::mark_dirty`]; cleared when the page is written back.
    dirty: bool,
    /// Set while a transaction owns the uncommitted change (no-steal).
    owner: Option<TxnId>,
    /// Clock reference bit: set on access, cleared by the first clock sweep.
    referenced: bool,
}

impl Frame {
    fn empty() -> Frame {
        Frame {
            id: None,
            data: Box::new([0u8; PAGE_SIZE]),
            pin_count: 0,
            dirty: false,
            owner: None,
            referenced: false,
        }
    }

    fn reset(&mut self) {
        self.id = None;
        self.pin_count = 0;
        self.dirty = false;
        self.owner = None;
        self.referenced = false;
    }
}

/// Fixed-capacity page cache with pin/unpin, clock eviction and no-steal dirty
/// page handling.
///
/// Memory use is exactly `capacity_pages * PAGE_SIZE` for frame data and never
/// grows with the size of the database (R01). Uncommitted dirty frames
/// (`owner = Some`) are pinned implicitly and are never evicted or written to
/// the data file; only the WAL may contain their post-images.
pub struct BufferPool {
    pager: Pager,
    frames: Vec<Frame>,
    index: HashMap<PageId, usize>,
    clock: usize,
    stats: PoolStats,
}

impl BufferPool {
    pub fn new(pager: Pager, capacity_pages: usize) -> Result<BufferPool> {
        if capacity_pages < MIN_CAPACITY_PAGES {
            return Err(DbError::InvalidConfig(format!(
                "buffer pool capacity must be at least {MIN_CAPACITY_PAGES} pages, got {capacity_pages}"
            )));
        }

        let mut frames = Vec::with_capacity(capacity_pages);
        for _ in 0..capacity_pages {
            frames.push(Frame::empty());
        }

        Ok(BufferPool {
            pager,
            frames,
            index: HashMap::with_capacity(capacity_pages),
            clock: 0,
            stats: PoolStats::default(),
        })
    }

    pub fn capacity_pages(&self) -> usize {
        self.frames.len()
    }

    fn frame_index(&self, id: PageId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    fn resident_index(&self, id: PageId) -> Result<usize> {
        self.frame_index(id)
            .ok_or_else(|| DbError::Internal(format!("page {id} is not resident in the buffer pool")))
    }

    fn pinned_index(&self, id: PageId) -> Result<usize> {
        let idx = self.resident_index(id)?;
        if self.frames[idx].pin_count == 0 {
            return Err(DbError::Internal(format!(
                "page {id} is not pinned in the buffer pool"
            )));
        }
        Ok(idx)
    }

    /// Find a reusable frame using the clock algorithm. Frames that are pinned
    /// or owned by an uncommitted transaction are skipped unconditionally.
    fn find_victim(&mut self) -> Option<usize> {
        let capacity = self.frames.len();
        if capacity == 0 {
            return None;
        }

        // Two full sweeps are enough: the first clears reference bits, the
        // second selects the first unpinned, unowned frame.
        for _ in 0..capacity.saturating_mul(2) {
            let idx = self.clock;
            self.clock = (self.clock + 1) % capacity;

            let frame = &mut self.frames[idx];
            if frame.id.is_none() {
                return Some(idx);
            }
            if frame.pin_count != 0 || frame.owner.is_some() {
                continue;
            }
            if frame.referenced {
                frame.referenced = false;
                continue;
            }
            return Some(idx);
        }
        None
    }

    /// Make `idx` reusable. A committed dirty frame is written back first; an
    /// uncommitted frame can never reach this path (no-steal).
    fn evict(&mut self, idx: usize) -> Result<()> {
        let (id, dirty) = {
            let frame = &self.frames[idx];
            if frame.pin_count != 0 || frame.owner.is_some() {
                return Err(DbError::Internal(
                    "attempted to evict a pinned or uncommitted buffer frame".into(),
                ));
            }
            (frame.id, frame.dirty)
        };

        let Some(id) = id else {
            return Ok(());
        };

        if dirty {
            let frame = &self.frames[idx];
            self.pager.write_page(id, &frame.data)?;
            self.stats.pages_written = self.stats.pages_written.saturating_add(1);
        }

        self.index.remove(&id);
        self.frames[idx].reset();
        Ok(())
    }

    fn acquire_frame(&mut self) -> Result<usize> {
        let idx = self.find_victim().ok_or_else(|| {
            DbError::ResourceLimit(
                "buffer pool is full of pinned or uncommitted pages; no evictable frame".into(),
            )
        })?;
        self.evict(idx)?;
        Ok(idx)
    }

    pub fn fetch(&mut self, id: PageId) -> Result<()> {
        if let Some(idx) = self.frame_index(id) {
            let frame = &mut self.frames[idx];
            frame.pin_count = frame.pin_count.checked_add(1).ok_or_else(|| {
                DbError::Internal(format!("pin count overflow for page {id}"))
            })?;
            frame.referenced = true;
            self.stats.hits = self.stats.hits.saturating_add(1);
            return Ok(());
        }

        let idx = self.acquire_frame()?;
        let mut page = [0u8; PAGE_SIZE];
        self.pager.read_page(id, &mut page)?;

        let frame = &mut self.frames[idx];
        frame.data.copy_from_slice(&page);
        frame.id = Some(id);
        frame.pin_count = 1;
        frame.dirty = false;
        frame.owner = None;
        frame.referenced = true;
        self.index.insert(id, idx);
        self.stats.misses = self.stats.misses.saturating_add(1);
        self.stats.pages_read = self.stats.pages_read.saturating_add(1);
        Ok(())
    }

    pub fn fetch_new(&mut self, id: PageId) -> Result<()> {
        if u64::from(id) >= self.pager.page_count() {
            return Err(DbError::Internal(format!(
                "page {id} is not allocated; file has {} pages",
                self.pager.page_count()
            )));
        }

        if let Some(idx) = self.frame_index(id) {
            // Re-allocating a page (for example from the freelist) discards any
            // stale in-memory image and presents the mandated zero frame.
            let frame = &mut self.frames[idx];
            frame.data.fill(0);
            frame.pin_count = frame.pin_count.checked_add(1).ok_or_else(|| {
                DbError::Internal(format!("pin count overflow for page {id}"))
            })?;
            frame.dirty = false;
            frame.owner = None;
            frame.referenced = true;
            return Ok(());
        }

        let idx = self.acquire_frame()?;
        let frame = &mut self.frames[idx];
        frame.data.fill(0);
        frame.id = Some(id);
        frame.pin_count = 1;
        frame.dirty = false;
        frame.owner = None;
        frame.referenced = true;
        self.index.insert(id, idx);
        Ok(())
    }

    pub fn read(&self, id: PageId) -> Result<&[u8]> {
        let idx = self.pinned_index(id)?;
        Ok(&self.frames[idx].data[..])
    }

    pub fn write(&mut self, id: PageId) -> Result<&mut [u8]> {
        let idx = self.pinned_index(id)?;
        self.frames[idx].referenced = true;
        Ok(&mut self.frames[idx].data[..])
    }

    pub fn mark_dirty(&mut self, id: PageId, owner: TxnId, _lsn: u64) -> Result<()> {
        let idx = self.resident_index(id)?;
        let frame = &mut self.frames[idx];
        if let Some(existing) = frame.owner {
            if existing != owner {
                return Err(DbError::Internal(format!(
                    "page {id} is already owned by transaction {existing}, cannot mark it dirty for {owner}"
                )));
            }
        }
        frame.owner = Some(owner);
        frame.dirty = true;
        frame.referenced = true;
        Ok(())
    }

    pub fn release_owner(&mut self, id: PageId, commit_lsn: u64) -> Result<()> {
        let idx = self.resident_index(id)?;
        let frame = &mut self.frames[idx];
        frame.owner = None;
        frame.dirty = true;
        frame.referenced = true;
        frame.data[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8]
            .copy_from_slice(&commit_lsn.to_le_bytes());
        Ok(())
    }

    pub fn unpin(&mut self, id: PageId) {
        if let Some(idx) = self.frame_index(id) {
            let frame = &mut self.frames[idx];
            if frame.pin_count > 0 {
                frame.pin_count -= 1;
            }
        }
    }

    pub fn restore(
        &mut self,
        id: PageId,
        image: &[u8; PAGE_SIZE],
        dirty: bool,
        lsn: u64,
    ) -> Result<()> {
        let idx = self.resident_index(id)?;
        let frame = &mut self.frames[idx];
        frame.data.copy_from_slice(image);
        frame.data[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8].copy_from_slice(&lsn.to_le_bytes());
        frame.dirty = dirty;
        frame.owner = None;
        frame.referenced = true;
        Ok(())
    }

    pub fn drop_frame(&mut self, id: PageId) {
        if let Some(idx) = self.frame_index(id) {
            self.index.remove(&id);
            self.frames[idx].reset();
        }
    }

    /// Replace the contents of the resident frame with an already-validated
    /// page image and clear its dirty/owner state. Used by the checkpoint to
    /// keep page 0's in-memory image in sync after phase C lands the meta page
    /// directly through the pager. A non-resident page is left untouched; the
    /// next fetch reads the durable image from disk.
    pub(crate) fn refresh_resident(&mut self, id: PageId, image: &[u8; PAGE_SIZE]) {
        if let Some(idx) = self.frame_index(id) {
            let frame = &mut self.frames[idx];
            frame.data.copy_from_slice(image);
            frame.dirty = false;
            frame.owner = None;
            frame.referenced = true;
        }
    }

    pub fn dirty_of(&self, owner: TxnId) -> Vec<PageId> {
        let mut pages: Vec<PageId> = self
            .frames
            .iter()
            .filter_map(|frame| {
                if frame.owner == Some(owner) && frame.dirty {
                    frame.id
                } else {
                    None
                }
            })
            .collect();
        // Deterministic order keeps commit records and tests reproducible.
        pages.sort_unstable();
        pages
    }

    pub fn flush_committed(&mut self) -> Result<()> {
        for idx in 0..self.frames.len() {
            let (id, should_write) = {
                let frame = &self.frames[idx];
                (frame.id, frame.dirty && frame.owner.is_none())
            };
            let Some(id) = id else {
                continue;
            };
            if !should_write {
                continue;
            }

            let frame = &self.frames[idx];
            self.pager.write_page(id, &frame.data)?;
            self.stats.pages_written = self.stats.pages_written.saturating_add(1);
            self.frames[idx].dirty = false;
        }
        self.pager.sync()?;
        Ok(())
    }

    pub fn stats(&self) -> PoolStats {
        self.stats
    }

    pub fn reset_stats(&mut self) {
        self.stats = PoolStats::default();
    }

    pub fn pager(&mut self) -> &mut Pager {
        &mut self.pager
    }

    /// Internal undo support: capture the exact dirty/LSN state without
    /// exposing frame ownership or changing the frozen public pool API.
    pub(crate) fn undo_state(&self, id: PageId) -> Result<(bool, u64)> {
        let idx = self.resident_index(id)?;
        let frame = &self.frames[idx];
        let lsn = u64::from_le_bytes(
            frame.data[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8]
                .try_into()
                .unwrap(),
        );
        Ok((frame.dirty, lsn))
    }

    /// Internal undo support for `begin_statement(&BufferPool)`.
    pub(crate) fn page_count(&self) -> u64 {
        self.pager.page_count()
    }
}