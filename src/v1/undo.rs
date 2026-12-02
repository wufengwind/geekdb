use std::collections::HashMap;

use crate::error::{DbError, Result};
use crate::v1::buffer_pool::BufferPool;
use crate::v1::pager::{page_checksum, Meta, PageId, PAGE_FREE, PAGE_SIZE};
use crate::wal::TxnId;

#[derive(Debug, Clone)]
pub struct PreImage {
    pub image: Box<[u8; PAGE_SIZE]>,
    pub was_dirty: bool,
    pub prior_lsn: u64,
}

#[derive(Debug, Clone, Copy)]
struct Allocation {
    id: PageId,
    appended: bool,
    was_in_txn: bool,
    drop_on_stmt_rollback: bool,
}

pub struct UndoLog {
    txn: HashMap<PageId, PreImage>,
    txn_order: Vec<PageId>,
    stmt: HashMap<PageId, PreImage>,
    stmt_order: Vec<PageId>,
    txn_allocations: Vec<Allocation>,
    stmt_allocations: Vec<Allocation>,
    stmt_txn_captures: Vec<PageId>,
    stmt_reown: HashMap<PageId, TxnId>,
    stmt_page_count: u64,
    owner: Option<TxnId>,
}

impl UndoLog {
    pub fn new() -> UndoLog {
        UndoLog {
            txn: HashMap::new(),
            txn_order: Vec::new(),
            stmt: HashMap::new(),
            stmt_order: Vec::new(),
            txn_allocations: Vec::new(),
            stmt_allocations: Vec::new(),
            stmt_txn_captures: Vec::new(),
            stmt_reown: HashMap::new(),
            stmt_page_count: 1,
            owner: None,
        }
    }

    pub fn begin_statement(&mut self, pool: &BufferPool) {
        self.stmt.clear();
        self.stmt_order.clear();
        self.stmt_allocations.clear();
        self.stmt_txn_captures.clear();
        self.stmt_reown.clear();
        self.stmt_page_count = pool.page_count();
    }

    fn allocation(&self, id: PageId) -> Option<Allocation> {
        self.txn_allocations.iter().find(|entry| entry.id == id).copied()
    }

    fn snapshot(pool: &BufferPool, id: PageId) -> Result<PreImage> {
        let (was_dirty, prior_lsn) = pool.undo_state(id)?;
        let mut image = Box::new([0u8; PAGE_SIZE]);
        image.copy_from_slice(pool.read(id)?);
        Ok(PreImage { image, was_dirty, prior_lsn })
    }

    pub fn capture(&mut self, pool: &mut BufferPool, id: PageId, owner: TxnId) -> Result<()> {
        if let Some(existing) = self.owner {
            if existing != owner {
                return Err(DbError::Internal(format!(
                    "undo log belongs to transaction {existing}, not {owner}"
                )));
            }
        } else {
            self.owner = Some(owner);
        }

        let already_modified = self.txn.contains_key(&id) || self.allocation(id).is_some();
        if !self.stmt.contains_key(&id) {
            let image = Self::snapshot(pool, id)?;
            self.stmt.insert(id, image);
            self.stmt_order.push(id);
            if already_modified {
                self.stmt_reown.insert(id, owner);
            }
        }

        if !self.txn.contains_key(&id) && self.allocation(id).is_none() {
            let image = Self::snapshot(pool, id)?;
            self.txn.insert(id, image);
            self.txn_order.push(id);
            self.stmt_txn_captures.push(id);
        }
        pool.mark_dirty(id, owner, 0)
    }

    fn read_meta(pool: &BufferPool) -> Result<Meta> {
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(0)?);
        // release_owner updates page_lsn in memory; pager recomputes the
        // checksum only when the committed frame is eventually written.
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        Meta::decode(&image)
    }

    fn write_meta(pool: &mut BufferPool, meta: &Meta) -> Result<()> {
        let (_, prior_lsn) = pool.undo_state(0)?;
        let mut image = [0u8; PAGE_SIZE];
        meta.encode(&mut image);
        image[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pool.write(0)?.copy_from_slice(&image);
        Ok(())
    }

    fn record_allocation(&mut self, id: PageId, appended: bool) {
        let already_allocated = self.allocation(id).is_some();
        if !already_allocated {
            self.txn_allocations.push(Allocation {
                id,
                appended,
                was_in_txn: false,
                drop_on_stmt_rollback: appended,
            });
        }
        if !self.stmt_allocations.iter().any(|entry| entry.id == id) {
            self.stmt_allocations.push(Allocation {
                id,
                appended,
                was_in_txn: already_allocated,
                drop_on_stmt_rollback: appended && !already_allocated,
            });
        }
    }

    pub fn allocate(&mut self, pool: &mut BufferPool) -> Result<PageId> {
        // B-tree mutations capture a page before their first allocation, which
        // supplies the real owner. A standalone allocate remains useful in
        // storage tests and uses transaction zero until capture establishes one.
        let owner = self.owner.unwrap_or(0);
        pool.fetch(0)?;
        let result = (|| {
            self.capture(pool, 0, owner)?;
            let mut meta = Self::read_meta(pool)?;
            let id = if meta.freelist_head == 0 {
                let id = pool.pager().allocate_page()?;
                meta.total_pages = u64::from(id) + 1;
                self.record_allocation(id, true);
                id
            } else {
                let id = meta.freelist_head;
                pool.fetch(id)?;
                let free = pool.read(id)?;
                if free[0] != PAGE_FREE || meta.freelist_count == 0 {
                    pool.unpin(id);
                    return Err(DbError::PageCorrupted(format!(
                        "invalid freelist head {id}"
                    )));
                }
                let next = u32::from_le_bytes(free[16..20].try_into().unwrap());
                self.capture(pool, id, owner)?;
                meta.freelist_head = next;
                meta.freelist_count -= 1;
                self.record_allocation(id, false);
                pool.unpin(id);
                id
            };
            Self::write_meta(pool, &meta)?;
            pool.fetch_new(id)?;
            pool.mark_dirty(id, owner, 0)?;
            Ok(id)
        })();
        pool.unpin(0);
        result
    }

    /// Push an existing page onto the transaction-local freelist. The caller
    /// must hold a pin on `id`; both the page and meta are captured first.
    pub(crate) fn free(
        &mut self,
        pool: &mut BufferPool,
        id: PageId,
        owner: TxnId,
    ) -> Result<()> {
        self.capture(pool, id, owner)?;
        pool.fetch(0)?;
        let result = (|| {
            self.capture(pool, 0, owner)?;
            let mut meta = Self::read_meta(pool)?;
            let next_count = meta.freelist_count.checked_add(1).ok_or_else(|| {
                DbError::ResourceLimit("freelist_count overflow".into())
            })?;
            let (_, prior_lsn) = pool.undo_state(id)?;
            let free = pool.write(id)?;
            free.fill(0);
            free[0] = PAGE_FREE;
            free[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
            free[16..20].copy_from_slice(&meta.freelist_head.to_le_bytes());
            meta.freelist_head = id;
            meta.freelist_count = next_count;
            Self::write_meta(pool, &meta)
        })();
        pool.unpin(0);
        result
    }

    pub fn rollback_statement(&mut self, pool: &mut BufferPool) -> Result<()> {
        let allocations = self.stmt_allocations.clone();
        for allocation in &allocations {
            if allocation.drop_on_stmt_rollback {
                pool.drop_frame(allocation.id);
            }
        }

        let order = self.stmt_order.clone();
        for id in order.into_iter().rev() {
            if allocations
                .iter()
                .any(|entry| entry.id == id && entry.drop_on_stmt_rollback)
            {
                continue;
            }
            if let Some(image) = self.stmt.get(&id).cloned() {
                pool.restore(id, &image.image, image.was_dirty, image.prior_lsn)?;
                if let Some(owner) = self.stmt_reown.get(&id) {
                    pool.mark_dirty(id, *owner, 0)?;
                }
            }
        }

        // These pages are back at their transaction-start state. Removing the
        // now redundant txn entries lets clean frames be evicted safely.
        for id in self.stmt_txn_captures.drain(..) {
            self.txn.remove(&id);
        }
        pool.pager().truncate(self.stmt_page_count)?;
        for allocation in &allocations {
            if !allocation.was_in_txn {
                self.txn_allocations.retain(|entry| entry.id != allocation.id);
            }
        }
        self.stmt.clear();
        self.stmt_order.clear();
        self.stmt_allocations.clear();
        self.stmt_reown.clear();
        self.stmt_page_count = pool.page_count();
        Ok(())
    }

    pub fn rollback_txn(&mut self, pool: &mut BufferPool) -> Result<()> {
        let order = self.txn_order.clone();
        for id in order.into_iter().rev() {
            if let Some(image) = self.txn.get(&id).cloned() {
                pool.restore(id, &image.image, image.was_dirty, image.prior_lsn)?;
            }
        }
        for allocation in &self.txn_allocations {
            if allocation.appended {
                pool.drop_frame(allocation.id);
            }
        }
        let durable_pages = pool.pager().durable_pages();
        pool.pager().truncate(durable_pages)?;
        self.commit_clear();
        Ok(())
    }

    pub fn commit_clear(&mut self) {
        self.txn.clear();
        self.txn_order.clear();
        self.stmt.clear();
        self.stmt_order.clear();
        self.txn_allocations.clear();
        self.stmt_allocations.clear();
        self.stmt_txn_captures.clear();
        self.stmt_reown.clear();
        self.stmt_page_count = 1;
        self.owner = None;
    }
}

impl Default for UndoLog {
    fn default() -> Self {
        UndoLog::new()
    }
}