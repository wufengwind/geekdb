use std::ops::Bound;

use crate::error::{DbError, Result};
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::keycode::MAX_KEY_LEN;
use crate::v1::pager::{
    page_checksum, PageId, MAX_INLINE_ROW, PAGE_INTERNAL, PAGE_LEAF, PAGE_OVERFLOW, PAGE_SIZE,
};
use crate::v1::stats::ExecStats;
use crate::v1::undo::UndoLog;
use crate::wal::TxnId;

const BTREE_HEADER: usize = 28;
const OVERFLOW_HEADER: usize = 24;
const OVERFLOW_CAPACITY: usize = PAGE_SIZE - OVERFLOW_HEADER;

#[derive(Debug, Clone)]
struct LeafCell {
    key: Vec<u8>,
    kind: u8,
    value: Vec<u8>,
}

impl LeafCell {
    fn encoded_len(&self) -> usize {
        2 + self.key.len() + 1 + 4 + self.value.len()
    }
}

#[derive(Debug, Clone)]
struct LeafPage {
    right_sibling: PageId,
    cells: Vec<LeafCell>,
}

impl LeafPage {
    fn empty() -> LeafPage {
        LeafPage { right_sibling: 0, cells: Vec::new() }
    }

    fn encoded_len(&self) -> usize {
        BTREE_HEADER
            + self.cells.len() * 2
            + self.cells.iter().map(LeafCell::encoded_len).sum::<usize>()
    }
}

#[derive(Debug, Clone)]
struct InternalCell {
    key: Vec<u8>,
    child: PageId,
}

#[derive(Debug, Clone)]
struct InternalPage {
    rightmost_child: PageId,
    cells: Vec<InternalCell>,
}

impl InternalPage {
    fn encoded_len(&self) -> usize {
        BTREE_HEADER
            + self.cells.len() * 2
            + self
                .cells
                .iter()
                .map(|cell| 2 + cell.key.len() + 4)
                .sum::<usize>()
    }

    fn child_index(&self, key: &[u8]) -> usize {
        self.cells.partition_point(|cell| key >= cell.key.as_slice())
    }

    fn child_at(&self, index: usize) -> PageId {
        self.cells
            .get(index)
            .map_or(self.rightmost_child, |cell| cell.child)
    }
}

fn corrupted(id: PageId, message: impl Into<String>) -> DbError {
    DbError::PageCorrupted(format!("page {id}: {}", message.into()))
}

fn read_u16(page: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap())
}

fn read_u32(page: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(page[offset..offset + 4].try_into().unwrap())
}

fn write_u16(page: &mut [u8], offset: usize, value: u16) {
    page[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(page: &mut [u8], offset: usize, value: u32) {
    page[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn checked_end(id: PageId, offset: usize, len: usize) -> Result<usize> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| corrupted(id, "cell offset overflow"))?;
    if end > PAGE_SIZE {
        return Err(corrupted(id, "cell extends beyond the page"));
    }
    Ok(end)
}

fn decode_leaf(id: PageId, page: &[u8]) -> Result<LeafPage> {
    if page[0] != PAGE_LEAF {
        return Err(corrupted(id, "expected a leaf page"));
    }
    let count = usize::from(read_u16(page, 16));
    let free_start = usize::from(read_u16(page, 18));
    let content_start = usize::from(read_u16(page, 20));
    let pointers_end = BTREE_HEADER + count * 2;
    if free_start != pointers_end
        || pointers_end > content_start
        || content_start > PAGE_SIZE
        || (count == 0 && content_start != PAGE_SIZE)
    {
        return Err(corrupted(id, "invalid leaf free-space boundaries"));
    }

    let mut cells = Vec::with_capacity(count);
    for index in 0..count {
        let offset = usize::from(read_u16(page, BTREE_HEADER + index * 2));
        if offset < content_start || offset > PAGE_SIZE - 2 {
            return Err(corrupted(id, "invalid leaf cell pointer"));
        }
        let key_end = checked_end(id, offset + 2, usize::from(read_u16(page, offset)))?;
        let value_start = checked_end(id, key_end, 5)?;
        let key = page[offset + 2..key_end].to_vec();
        if key.len() > MAX_KEY_LEN {
            return Err(corrupted(id, "leaf key exceeds MAX_KEY_LEN"));
        }
        let kind = page[key_end];
        let value_len = usize::try_from(read_u32(page, key_end + 1)).unwrap();
        let value_end = checked_end(id, value_start, value_len)?;
        if kind > 1 || (kind == 1 && value_len != 8) {
            return Err(corrupted(id, "invalid leaf value descriptor"));
        }
        cells.push(LeafCell {
            key,
            kind,
            value: page[value_start..value_end].to_vec(),
        });
    }
    if cells.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(corrupted(id, "leaf keys are not strictly ordered"));
    }
    Ok(LeafPage {
        right_sibling: read_u32(page, 22),
        cells,
    })
}

fn decode_internal(id: PageId, page: &[u8]) -> Result<InternalPage> {
    if page[0] != PAGE_INTERNAL {
        return Err(corrupted(id, "expected an internal page"));
    }
    let count = usize::from(read_u16(page, 16));
    let pointers_end = BTREE_HEADER + count * 2;
    if pointers_end > PAGE_SIZE {
        return Err(corrupted(id, "internal pointer array exceeds the page"));
    }
    let mut cells = Vec::with_capacity(count);
    for index in 0..count {
        let offset = usize::from(read_u16(page, BTREE_HEADER + index * 2));
        if offset < pointers_end || offset > PAGE_SIZE - 2 {
            return Err(corrupted(id, "invalid internal cell pointer"));
        }
        let key_end = checked_end(id, offset + 2, usize::from(read_u16(page, offset)))?;
        let child_end = checked_end(id, key_end, 4)?;
        let child = read_u32(page, key_end);
        if child == 0 {
            return Err(corrupted(id, "internal child pointer is zero"));
        }
        cells.push(InternalCell {
            key: page[offset + 2..key_end].to_vec(),
            child,
        });
        debug_assert_eq!(child_end, key_end + 4);
    }
    if cells.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(corrupted(id, "internal keys are not strictly ordered"));
    }
    Ok(InternalPage {
        rightmost_child: read_u32(page, 20),
        cells,
    })
}

fn finish_page(page: &mut [u8; PAGE_SIZE]) {
    let checksum = page_checksum(page);
    write_u32(page, 12, checksum);
}

fn encode_leaf(page: &mut [u8; PAGE_SIZE], leaf: &LeafPage) -> Result<()> {
    if leaf.encoded_len() > PAGE_SIZE || leaf.cells.len() > usize::from(u16::MAX) {
        return Err(DbError::Internal("leaf cell set does not fit one page".into()));
    }
    let prior_lsn = u64::from_le_bytes(page[4..12].try_into().unwrap());
    page.fill(0);
    page[0] = PAGE_LEAF;
    page[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
    write_u16(page, 16, leaf.cells.len() as u16);
    write_u16(page, 18, (BTREE_HEADER + leaf.cells.len() * 2) as u16);
    write_u32(page, 22, leaf.right_sibling);
    let mut content_start = PAGE_SIZE;
    for (index, cell) in leaf.cells.iter().enumerate() {
        content_start -= cell.encoded_len();
        write_u16(page, BTREE_HEADER + index * 2, content_start as u16);
        write_u16(page, content_start, cell.key.len() as u16);
        let key_end = content_start + 2 + cell.key.len();
        page[content_start + 2..key_end].copy_from_slice(&cell.key);
        page[key_end] = cell.kind;
        write_u32(page, key_end + 1, cell.value.len() as u32);
        let value_start = key_end + 5;
        page[value_start..value_start + cell.value.len()].copy_from_slice(&cell.value);
    }
    write_u16(page, 20, content_start as u16);
    finish_page(page);
    Ok(())
}

fn encode_internal(page: &mut [u8; PAGE_SIZE], internal: &InternalPage) -> Result<()> {
    if internal.encoded_len() > PAGE_SIZE || internal.cells.len() > usize::from(u16::MAX) {
        return Err(DbError::Internal(
            "internal cell set does not fit one page".into(),
        ));
    }
    let prior_lsn = u64::from_le_bytes(page[4..12].try_into().unwrap());
    page.fill(0);
    page[0] = PAGE_INTERNAL;
    page[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
    write_u16(page, 16, internal.cells.len() as u16);
    write_u32(page, 20, internal.rightmost_child);
    let mut content_start = PAGE_SIZE;
    for (index, cell) in internal.cells.iter().enumerate() {
        let cell_len = 2 + cell.key.len() + 4;
        content_start -= cell_len;
        write_u16(page, BTREE_HEADER + index * 2, content_start as u16);
        write_u16(page, content_start, cell.key.len() as u16);
        let key_end = content_start + 2 + cell.key.len();
        page[content_start + 2..key_end].copy_from_slice(&cell.key);
        write_u32(page, key_end, cell.child);
    }
    finish_page(page);
    Ok(())
}

pub fn create_root(
    pool: &mut BufferPool,
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<PageId> {
    // Allocate has no owner parameter in the frozen API. Capturing meta first
    // both registers the transaction owner and makes its update recoverable.
    pool.fetch(0)?;
    let captured = undo.capture(pool, 0, owner);
    pool.unpin(0);
    captured?;
    let id = undo.allocate(pool)?;
    stats.pages_read += 1;
    let initialized = (|| {
        let mut image = [0u8; PAGE_SIZE];
        encode_leaf(&mut image, &LeafPage::empty())?;
        pool.write(id)?.copy_from_slice(&image);
        Ok(id)
    })();
    pool.unpin(id);
    initialized
}

fn locate_leaf(
    pool: &mut BufferPool,
    root: PageId,
    key: Option<&[u8]>,
    stats: &mut ExecStats,
) -> Result<(PageId, LeafPage)> {
    let mut current = root;
    pool.fetch(current)?;
    stats.pages_read += 1;
    loop {
        let page_type = pool.read(current)?[0];
        if page_type == PAGE_LEAF {
            let decoded = decode_leaf(current, pool.read(current)?);
            pool.unpin(current);
            return decoded.map(|leaf| (current, leaf));
        }
        let internal = match decode_internal(current, pool.read(current)?) {
            Ok(internal) => internal,
            Err(error) => {
                pool.unpin(current);
                return Err(error);
            }
        };
        let child = match key {
            Some(key) => internal.child_at(internal.child_index(key)),
            None => internal.child_at(0),
        };
        if let Err(error) = pool.fetch(child) {
            pool.unpin(current);
            return Err(error);
        }
        stats.pages_read += 1;
        pool.unpin(current);
        current = child;
    }
}

fn read_overflow(
    pool: &mut BufferPool,
    first: PageId,
    total_len: usize,
    stats: &mut ExecStats,
) -> Result<Vec<u8>> {
    let mut result = Vec::with_capacity(total_len);
    let mut current = first;
    while result.len() < total_len {
        if current == 0 {
            return Err(DbError::PageCorrupted(
                "overflow chain ends before total_len".into(),
            ));
        }
        pool.fetch(current)?;
        stats.pages_read += 1;
        let read_result = (|| {
            let page = pool.read(current)?;
            if page[0] != PAGE_OVERFLOW {
                return Err(corrupted(current, "expected an overflow page"));
            }
            let data_len = usize::from(read_u16(page, 20));
            if data_len > OVERFLOW_CAPACITY || data_len > total_len - result.len() {
                return Err(corrupted(current, "invalid overflow data length"));
            }
            result.extend_from_slice(&page[OVERFLOW_HEADER..OVERFLOW_HEADER + data_len]);
            Ok(read_u32(page, 16))
        })();
        pool.unpin(current);
        current = read_result?;
    }
    if current != 0 {
        return Err(DbError::PageCorrupted(
            "overflow chain continues beyond total_len".into(),
        ));
    }
    Ok(result)
}

fn read_cell_value(
    pool: &mut BufferPool,
    cell: &LeafCell,
    stats: &mut ExecStats,
) -> Result<Vec<u8>> {
    if cell.kind == 0 {
        return Ok(cell.value.clone());
    }
    let first = read_u32(&cell.value, 0);
    let total_len = usize::try_from(read_u32(&cell.value, 4)).unwrap();
    read_overflow(pool, first, total_len, stats)
}

pub fn search(
    pool: &mut BufferPool,
    root: PageId,
    key: &[u8],
    stats: &mut ExecStats,
) -> Result<Option<Vec<u8>>> {
    if root == 0 {
        return Ok(None);
    }
    let (_, leaf) = locate_leaf(pool, root, Some(key), stats)?;
    match leaf.cells.binary_search_by(|cell| cell.key.as_slice().cmp(key)) {
        Ok(index) => read_cell_value(pool, &leaf.cells[index], stats).map(Some),
        Err(_) => Ok(None),
    }
}

pub fn insert(
    _pool: &mut BufferPool,
    _root: &mut PageId,
    _key: &[u8],
    _value: &[u8],
    _owner: TxnId,
    _undo: &mut UndoLog,
    _stats: &mut ExecStats,
) -> Result<()> {
    todo!("A4: 重复键原位替换;满页按字节均分分裂;换根由调用方持久化")
}

pub fn delete(
    _pool: &mut BufferPool,
    _root: &mut PageId,
    _key: &[u8],
    _owner: TxnId,
    _undo: &mut UndoLog,
    _stats: &mut ExecStats,
) -> Result<bool> {
    todo!("A4: 空页摘链归还 freelist;根收缩;不做部分下溢再平衡")
}

pub fn free_tree(
    _pool: &mut BufferPool,
    _root: PageId,
    _owner: TxnId,
    _undo: &mut UndoLog,
    _stats: &mut ExecStats,
) -> Result<()> {
    todo!("A4: 整树(含溢出链)归还 freelist")
}

pub fn range(
    pool: &SharedPool,
    root: PageId,
    start: Bound<Vec<u8>>,
    end: Bound<Vec<u8>>,
    stats: &mut ExecStats,
) -> Result<Cursor> {
    if root == 0 {
        return Ok(Cursor {
            pool: pool.clone(),
            leaf: LeafPage::empty(),
            index: 0,
            end,
            done: true,
        });
    }
    let key = match &start {
        Bound::Included(key) | Bound::Excluded(key) => Some(key.as_slice()),
        Bound::Unbounded => None,
    };
    let leaf = {
        let mut guard = pool
            .lock()
            .map_err(|_| DbError::Internal("buffer pool mutex is poisoned".into()))?;
        locate_leaf(&mut guard, root, key, stats)?.1
    };
    let index = match &start {
        Bound::Included(key) => leaf
            .cells
            .partition_point(|cell| cell.key.as_slice() < key.as_slice()),
        Bound::Excluded(key) => leaf
            .cells
            .partition_point(|cell| cell.key.as_slice() <= key.as_slice()),
        Bound::Unbounded => 0,
    };
    Ok(Cursor {
        pool: pool.clone(),
        leaf,
        index,
        end,
        done: false,
    })
}

pub struct Cursor {
    pool: SharedPool,
    leaf: LeafPage,
    index: usize,
    end: Bound<Vec<u8>>,
    done: bool,
}

impl Cursor {
    pub fn next(&mut self, stats: &mut ExecStats) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        loop {
            if self.done {
                return Ok(None);
            }
            if self.index == self.leaf.cells.len() {
                let right = self.leaf.right_sibling;
                if right == 0 {
                    self.done = true;
                    return Ok(None);
                }
                let next = {
                    let mut guard = self
                        .pool
                        .lock()
                        .map_err(|_| DbError::Internal("buffer pool mutex is poisoned".into()))?;
                    guard.fetch(right)?;
                    stats.pages_read += 1;
                    let decoded = decode_leaf(right, guard.read(right)?);
                    guard.unpin(right);
                    decoded?
                };
                self.leaf = next;
                self.index = 0;
                continue;
            }

            let cell = self.leaf.cells[self.index].clone();
            self.index += 1;
            let past_end = match &self.end {
                Bound::Included(end) => cell.key.as_slice() > end.as_slice(),
                Bound::Excluded(end) => cell.key.as_slice() >= end.as_slice(),
                Bound::Unbounded => false,
            };
            if past_end {
                self.done = true;
                return Ok(None);
            }
            let value = {
                let mut guard = self
                    .pool
                    .lock()
                    .map_err(|_| DbError::Internal("buffer pool mutex is poisoned".into()))?;
                read_cell_value(&mut guard, &cell, stats)?
            };
            return Ok(Some((cell.key, value)));
        }
    }
}