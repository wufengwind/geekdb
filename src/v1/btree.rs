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

fn finish_page(page: &mut [u8]) {
    let checksum = page_checksum(page);
    write_u32(page, 12, checksum);
}

fn encode_leaf(page: &mut [u8], leaf: &LeafPage) -> Result<()> {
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

fn encode_internal(page: &mut [u8], internal: &InternalPage) -> Result<()> {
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

#[derive(Debug)]
struct Split {
    separator: Vec<u8>,
    right: PageId,
}

#[derive(Debug)]
struct InsertOutcome {
    split: Option<Split>,
    retry_insert: bool,
}

fn encode_overflow(page: &mut [u8], next: PageId, data: &[u8]) {
    let prior_lsn = u64::from_le_bytes(page[4..12].try_into().unwrap());
    page.fill(0);
    page[0] = PAGE_OVERFLOW;
    page[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
    write_u32(page, 16, next);
    write_u16(page, 20, data.len() as u16);
    page[OVERFLOW_HEADER..OVERFLOW_HEADER + data.len()].copy_from_slice(data);
    finish_page(page);
}

fn write_overflow(
    pool: &mut BufferPool,
    value: &[u8],
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<Vec<u8>> {
    let total_len = u32::try_from(value.len())
        .map_err(|_| DbError::ResourceLimit("row value exceeds u32::MAX bytes".into()))?;
    let first = undo.allocate(pool)?;
    stats.pages_read += 1;
    let mut current = first;
    let mut offset = 0usize;
    loop {
        let end = (offset + OVERFLOW_CAPACITY).min(value.len());
        let next = if end < value.len() {
            let id = undo.allocate(pool)?;
            stats.pages_read += 1;
            id
        } else {
            0
        };
        let written: Result<()> = (|| {
            let page = pool.write(current)?;
            encode_overflow(page, next, &value[offset..end]);
            Ok(())
        })();
        pool.unpin(current);
        written?;
        if next == 0 {
            break;
        }
        current = next;
        offset = end;
    }

    let mut descriptor = Vec::with_capacity(8);
    descriptor.extend_from_slice(&first.to_le_bytes());
    descriptor.extend_from_slice(&total_len.to_le_bytes());
    Ok(descriptor)
}


fn free_overflow(
    pool: &mut BufferPool,
    descriptor: &[u8],
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<()> {
    let mut current = read_u32(descriptor, 0);
    let mut remaining = usize::try_from(read_u32(descriptor, 4)).unwrap();
    while current != 0 {
        pool.fetch(current)?;
        stats.pages_read += 1;
        let (next, data_len) = {
            let page = pool.read(current)?;
            if page[0] != PAGE_OVERFLOW {
                pool.unpin(current);
                return Err(corrupted(current, "expected an overflow page"));
            }
            (read_u32(page, 16), usize::from(read_u16(page, 20)))
        };
        if data_len > OVERFLOW_CAPACITY || data_len > remaining {
            pool.unpin(current);
            return Err(corrupted(current, "invalid overflow chain length"));
        }
        let freed = undo.free(pool, current, owner);
        pool.unpin(current);
        freed?;
        remaining -= data_len;
        current = next;
        if remaining == 0 && current != 0 {
            return Err(corrupted(current, "overflow chain exceeds total_len"));
        }
    }
    if remaining != 0 {
        return Err(DbError::PageCorrupted(
            "overflow chain ends before total_len".into(),
        ));
    }
    Ok(())
}

fn make_leaf_cell(
    pool: &mut BufferPool,
    key: &[u8],
    value: &[u8],
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<LeafCell> {
    if value.len() <= MAX_INLINE_ROW {
        Ok(LeafCell {
            key: key.to_vec(),
            kind: 0,
            value: value.to_vec(),
        })
    } else {
        Ok(LeafCell {
            key: key.to_vec(),
            kind: 1,
            value: write_overflow(pool, value, undo, stats)?,
        })
    }
}

fn balanced_leaf_split(weights: &[usize]) -> Result<usize> {
    let mut best = None;
    for split in 1..weights.len() {
        let left: usize = weights[..split].iter().sum();
        let right: usize = weights[split..].iter().sum();
        if BTREE_HEADER + left <= PAGE_SIZE && BTREE_HEADER + right <= PAGE_SIZE {
            let candidate = (left.abs_diff(right), split);
            if best.map_or(true, |current| candidate < current) {
                best = Some(candidate);
            }
        }
    }
    best.map(|(_, split)| split)
        .ok_or_else(|| DbError::Internal("no balanced leaf split fits both pages".into()))
}

fn balanced_internal_split(weights: &[usize]) -> Result<usize> {
    let mut best = None;
    // The promoted cell is not stored in either resulting internal page.
    for promoted in 1..weights.len().saturating_sub(1) {
        let left: usize = weights[..promoted].iter().sum();
        let right: usize = weights[promoted + 1..].iter().sum();
        if BTREE_HEADER + left <= PAGE_SIZE && BTREE_HEADER + right <= PAGE_SIZE {
            let candidate = (left.abs_diff(right), promoted);
            if best.map_or(true, |current| candidate < current) {
                best = Some(candidate);
            }
        }
    }
    best.map(|(_, promoted)| promoted)
        .ok_or_else(|| DbError::Internal("no balanced internal split fits both pages".into()))
}

fn split_leaf_at(
    pool: &mut BufferPool,
    left_id: PageId,
    cells: &mut Vec<LeafCell>,
    old_right: PageId,
    split: usize,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<Split> {
    if split == 0 || split >= cells.len() {
        return Err(DbError::Internal(
            "leaf split must leave at least one cell on each side".into(),
        ));
    }
    let right_cells = cells.split_off(split);
    let separator = right_cells[0].key.clone();
    let right_id = undo.allocate(pool)?;
    stats.pages_read += 1;
    let left = LeafPage {
        right_sibling: right_id,
        cells: std::mem::take(cells),
    };
    let right = LeafPage {
        right_sibling: old_right,
        cells: right_cells,
    };
    let written: Result<()> = (|| {
        encode_leaf(pool.write(left_id)?, &left)?;
        encode_leaf(pool.write(right_id)?, &right)?;
        Ok(())
    })();
    pool.unpin(right_id);
    written?;
    Ok(Split {
        separator,
        right: right_id,
    })
}

fn split_leaf(
    pool: &mut BufferPool,
    left_id: PageId,
    cells: &mut Vec<LeafCell>,
    old_right: PageId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<Split> {
    let weights: Vec<usize> = cells.iter().map(|cell| cell.encoded_len() + 2).collect();
    let split = balanced_leaf_split(&weights)?;
    split_leaf_at(pool, left_id, cells, old_right, split, undo, stats)
}

fn apply_root_split(
    pool: &mut BufferPool,
    root: &mut PageId,
    split: Split,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<()> {
    let new_root = undo.allocate(pool)?;
    stats.pages_read += 1;
    let internal = InternalPage {
        cells: vec![InternalCell {
            key: split.separator,
            child: *root,
        }],
        rightmost_child: split.right,
    };
    let initialized: Result<()> = (|| {
        encode_internal(pool.write(new_root)?, &internal)?;
        Ok(())
    })();
    pool.unpin(new_root);
    initialized?;
    *root = new_root;
    Ok(())
}

pub fn insert(
    pool: &mut BufferPool,
    root: &mut PageId,
    key: &[u8],
    value: &[u8],
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<()> {
    if key.len() > MAX_KEY_LEN {
        return Err(DbError::ResourceLimit(format!(
            "encoded key is {} bytes; maximum is {MAX_KEY_LEN}",
            key.len()
        )));
    }
    if *root == 0 {
        *root = create_root(pool, owner, undo, stats)?;
    }
    let outcome = insert_recursive(pool, *root, key, value, owner, undo, stats)?;
    if let Some(split) = outcome.split {
        apply_root_split(pool, root, split, undo, stats)?;
    }
    if outcome.retry_insert {
        let retry = insert_recursive(pool, *root, key, value, owner, undo, stats)?;
        if retry.retry_insert {
            return Err(DbError::Internal(
                "prepared leaf still has no balanced binary split".into(),
            ));
        }
        if let Some(split) = retry.split {
            apply_root_split(pool, root, split, undo, stats)?;
        }
    }
    Ok(())
}

fn insert_into_leaf(
    pool: &mut BufferPool,
    id: PageId,
    mut leaf: LeafPage,
    key: &[u8],
    value: &[u8],
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<InsertOutcome> {
    let position = leaf.cells.binary_search_by(|cell| cell.key.as_slice().cmp(key));
    let stored_value_len = if value.len() <= MAX_INLINE_ROW {
        value.len()
    } else {
        8
    };
    let new_weight = 2 + key.len() + 1 + 4 + stored_value_len + 2;
    let mut prospective_weights: Vec<usize> = leaf
        .cells
        .iter()
        .map(|cell| cell.encoded_len() + 2)
        .collect();
    match position {
        Ok(index) => prospective_weights[index] = new_weight,
        Err(index) => prospective_weights.insert(index, new_weight),
    }
    let requires_split =
        BTREE_HEADER + prospective_weights.iter().sum::<usize>() > PAGE_SIZE;
    let split_index = match position {
        Ok(index) | Err(index) => index,
    };

    if requires_split && balanced_leaf_split(&prospective_weights).is_err() {
        // No binary partition of the overflowing cell set fits. Split the old
        // leaf immediately before the target key, then retry the insertion.
        // The retry puts a new key at the end of the left leaf (or replaces the
        // first key of the right leaf), so a second binary split can isolate
        // the new cell. Both splits retain the frozen two-page split rule.
        let result = (|| {
            undo.capture(pool, id, owner)?;
            split_leaf_at(
                pool,
                id,
                &mut leaf.cells,
                leaf.right_sibling,
                split_index,
                undo,
                stats,
            )
            .map(|split| InsertOutcome {
                split: Some(split),
                retry_insert: true,
            })
        })();
        pool.unpin(id);
        return result;
    }

    let result = (|| {
        undo.capture(pool, id, owner)?;
        let cell = make_leaf_cell(pool, key, value, undo, stats)?;
        match position {
            Ok(index) => {
                let old = std::mem::replace(&mut leaf.cells[index], cell);
                if old.kind == 1 {
                    free_overflow(pool, &old.value, owner, undo, stats)?;
                }
            }
            Err(index) => leaf.cells.insert(index, cell),
        }
        if leaf.encoded_len() <= PAGE_SIZE {
            encode_leaf(pool.write(id)?, &leaf)?;
            Ok(InsertOutcome {
                split: None,
                retry_insert: false,
            })
        } else {
            split_leaf(
                pool,
                id,
                &mut leaf.cells,
                leaf.right_sibling,
                undo,
                stats,
            )
            .map(|split| InsertOutcome {
                split: Some(split),
                retry_insert: false,
            })
        }
    })();
    pool.unpin(id);
    result
}

fn add_split_to_internal(
    internal: &mut InternalPage,
    child_index: usize,
    left: PageId,
    split: Split,
) {
    if child_index == internal.cells.len() {
        internal.cells.push(InternalCell {
            key: split.separator,
            child: left,
        });
        internal.rightmost_child = split.right;
    } else {
        let old_upper_key = internal.cells[child_index].key.clone();
        internal.cells[child_index] = InternalCell {
            key: split.separator,
            child: left,
        };
        internal.cells.insert(
            child_index + 1,
            InternalCell {
                key: old_upper_key,
                child: split.right,
            },
        );
    }
}

fn split_internal(
    pool: &mut BufferPool,
    left_id: PageId,
    internal: &InternalPage,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<Split> {
    let weights: Vec<usize> = internal
        .cells
        .iter()
        .map(|cell| 2 + cell.key.len() + 4 + 2)
        .collect();
    let promoted = balanced_internal_split(&weights)?;
    let promoted_cell = internal.cells[promoted].clone();
    let left = InternalPage {
        cells: internal.cells[..promoted].to_vec(),
        rightmost_child: promoted_cell.child,
    };
    let right = InternalPage {
        cells: internal.cells[promoted + 1..].to_vec(),
        rightmost_child: internal.rightmost_child,
    };
    let right_id = undo.allocate(pool)?;
    stats.pages_read += 1;
    let written: Result<()> = (|| {
        encode_internal(pool.write(left_id)?, &left)?;
        encode_internal(pool.write(right_id)?, &right)?;
        Ok(())
    })();
    pool.unpin(right_id);
    written?;
    Ok(Split {
        separator: promoted_cell.key,
        right: right_id,
    })
}

fn insert_recursive(
    pool: &mut BufferPool,
    id: PageId,
    key: &[u8],
    value: &[u8],
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<InsertOutcome> {
    pool.fetch(id)?;
    stats.pages_read += 1;
    if pool.read(id)?[0] == PAGE_LEAF {
        let leaf = match decode_leaf(id, pool.read(id)?) {
            Ok(leaf) => leaf,
            Err(error) => {
                pool.unpin(id);
                return Err(error);
            }
        };
        return insert_into_leaf(pool, id, leaf, key, value, owner, undo, stats);
    }
    let mut internal = match decode_internal(id, pool.read(id)?) {
        Ok(internal) => internal,
        Err(error) => {
            pool.unpin(id);
            return Err(error);
        }
    };
    let child_index = internal.child_index(key);
    let child = internal.child_at(child_index);
    let child_outcome = match insert_recursive(pool, child, key, value, owner, undo, stats) {
        Ok(outcome) => outcome,
        Err(error) => {
            pool.unpin(id);
            return Err(error);
        }
    };
    let InsertOutcome {
        split: child_split,
        retry_insert,
    } = child_outcome;
    let Some(split) = child_split else {
        pool.unpin(id);
        return Ok(InsertOutcome {
            split: None,
            retry_insert,
        });
    };

    let result = (|| {
        undo.capture(pool, id, owner)?;
        add_split_to_internal(&mut internal, child_index, child, split);
        if internal.encoded_len() <= PAGE_SIZE {
            encode_internal(pool.write(id)?, &internal)?;
            Ok(InsertOutcome {
                split: None,
                retry_insert,
            })
        } else {
            split_internal(pool, id, &internal, undo, stats).map(|split| InsertOutcome {
                split: Some(split),
                retry_insert,
            })
        }
    })();
    pool.unpin(id);
    result
}

struct DeletePathEntry {
    id: PageId,
    internal: InternalPage,
    child_index: usize,
}

enum DeleteOutcome {
    /// The page remains in place; `Some` is its changed subtree minimum.
    Present(Option<Vec<u8>>),
    /// An empty leaf was unlinked and freed.
    Removed,
    /// An empty internal page was freed and replaced by its only child.
    Replaced { child: PageId, new_min: Option<Vec<u8>> },
}

fn rightmost_leaf(pool: &mut BufferPool, root: PageId, stats: &mut ExecStats) -> Result<PageId> {
    let mut current = root;
    pool.fetch(current)?;
    stats.pages_read += 1;
    loop {
        if pool.read(current)?[0] == PAGE_LEAF {
            pool.unpin(current);
            return Ok(current);
        }
        let internal = match decode_internal(current, pool.read(current)?) {
            Ok(internal) => internal,
            Err(error) => {
                pool.unpin(current);
                return Err(error);
            }
        };
        let child = internal.rightmost_child;
        if let Err(error) = pool.fetch(child) {
            pool.unpin(current);
            return Err(error);
        }
        stats.pages_read += 1;
        pool.unpin(current);
        current = child;
    }
}

fn locate_leaf_for_delete(
    pool: &mut BufferPool,
    root: PageId,
    key: &[u8],
    stats: &mut ExecStats,
) -> Result<(Vec<DeletePathEntry>, PageId, LeafPage, Option<PageId>)> {
    let mut path = Vec::new();
    let mut current = root;
    let mut previous_leaf = None;
    pool.fetch(current)?;
    stats.pages_read += 1;
    loop {
        if pool.read(current)?[0] == PAGE_LEAF {
            let decoded = decode_leaf(current, pool.read(current)?);
            if decoded.is_err() {
                pool.unpin(current);
            }
            // Keep the successful leaf pin for delete_from_leaf, which always
            // releases it on both the found and not-found paths.
            return decoded.map(|leaf| (path, current, leaf, previous_leaf));
        }
        let internal = match decode_internal(current, pool.read(current)?) {
            Ok(internal) => internal,
            Err(error) => {
                pool.unpin(current);
                return Err(error);
            }
        };
        let child_index = internal.child_index(key);
        let next_previous = if child_index == 0 {
            previous_leaf
        } else {
            match rightmost_leaf(pool, internal.child_at(child_index - 1), stats) {
                Ok(leaf) => Some(leaf),
                Err(error) => {
                    pool.unpin(current);
                    return Err(error);
                }
            }
        };
        let child = internal.child_at(child_index);
        path.push(DeletePathEntry {
            id: current,
            internal,
            child_index,
        });
        if let Err(error) = pool.fetch(child) {
            pool.unpin(current);
            return Err(error);
        }
        stats.pages_read += 1;
        pool.unpin(current);
        previous_leaf = next_previous;
        current = child;
    }
}

fn delete_from_leaf(
    pool: &mut BufferPool,
    id: PageId,
    mut leaf: LeafPage,
    key: &[u8],
    is_root: bool,
    previous_leaf: Option<PageId>,
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<Option<DeleteOutcome>> {
    let Ok(index) = leaf.cells.binary_search_by(|cell| cell.key.as_slice().cmp(key)) else {
        pool.unpin(id);
        return Ok(None);
    };
    let result = (|| {
        undo.capture(pool, id, owner)?;
        let old = leaf.cells.remove(index);
        if old.kind == 1 {
            free_overflow(pool, &old.value, owner, undo, stats)?;
        }
        if leaf.cells.is_empty() && !is_root {
            if let Some(previous) = previous_leaf {
                pool.fetch(previous)?;
                stats.pages_read += 1;
                let unlinked = (|| {
                    let mut predecessor = decode_leaf(previous, pool.read(previous)?)?;
                    undo.capture(pool, previous, owner)?;
                    predecessor.right_sibling = leaf.right_sibling;
                    encode_leaf(pool.write(previous)?, &predecessor)
                })();
                pool.unpin(previous);
                unlinked?;
            }
            undo.free(pool, id, owner)?;
            Ok(DeleteOutcome::Removed)
        } else {
            encode_leaf(pool.write(id)?, &leaf)?;
            let new_min = if index == 0 {
                leaf.cells.first().map(|cell| cell.key.clone())
            } else {
                None
            };
            Ok(DeleteOutcome::Present(new_min))
        }
    })();
    pool.unpin(id);
    result.map(Some)
}

fn apply_delete_to_parent(
    pool: &mut BufferPool,
    entry: DeletePathEntry,
    outcome: DeleteOutcome,
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<DeleteOutcome> {
    if matches!(outcome, DeleteOutcome::Present(None)) {
        return Ok(DeleteOutcome::Present(None));
    }
    if let DeleteOutcome::Present(Some(_)) = outcome {
        if entry.child_index == 0 && !entry.internal.cells.is_empty() {
            // The minimum is stored in an ancestor, not in this parent.
            return Ok(outcome);
        }
    }

    pool.fetch(entry.id)?;
    stats.pages_read += 1;
    let mut internal = entry.internal;
    let child_index = entry.child_index;
    let result: Result<DeleteOutcome> = (|| {
        undo.capture(pool, entry.id, owner)?;
        let new_min = match outcome {
            DeleteOutcome::Present(new_min) => {
                if child_index > 0 {
                    if let Some(new_min) = new_min {
                        internal.cells[child_index - 1].key = new_min;
                    }
                    None
                } else {
                    new_min
                }
            }
            DeleteOutcome::Removed => {
                if child_index < internal.cells.len() {
                    // This key is the minimum of the child following the
                    // removed one; it becomes the preceding child's upper key.
                    let following_min = internal.cells.remove(child_index).key;
                    if child_index == 0 {
                        Some(following_min)
                    } else {
                        internal.cells[child_index - 1].key = following_min;
                        None
                    }
                } else {
                    let previous = internal.cells.pop().ok_or_else(|| {
                        corrupted(entry.id, "cannot remove the only internal child")
                    })?;
                    internal.rightmost_child = previous.child;
                    None
                }
            }
            DeleteOutcome::Replaced { child, new_min } => {
                if child_index < internal.cells.len() {
                    internal.cells[child_index].child = child;
                } else {
                    internal.rightmost_child = child;
                }
                if child_index == 0 {
                    new_min
                } else {
                    if let Some(new_min) = new_min {
                        internal.cells[child_index - 1].key = new_min;
                    }
                    None
                }
            }
        };

        if internal.cells.is_empty() {
            let child = internal.rightmost_child;
            undo.free(pool, entry.id, owner)?;
            Ok(DeleteOutcome::Replaced {
                child,
                new_min,
            })
        } else {
            encode_internal(pool.write(entry.id)?, &internal)?;
            Ok(DeleteOutcome::Present(new_min))
        }
    })();
    pool.unpin(entry.id);
    result
}

pub fn delete(
    pool: &mut BufferPool,
    root: &mut PageId,
    key: &[u8],
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<bool> {
    if *root == 0 || key.len() > MAX_KEY_LEN {
        return Ok(false);
    }
    let (path, leaf_id, leaf, previous_leaf) =
        locate_leaf_for_delete(pool, *root, key, stats)?;
    let Some(mut outcome) = delete_from_leaf(
        pool,
        leaf_id,
        leaf,
        key,
        path.is_empty(),
        previous_leaf,
        owner,
        undo,
        stats,
    )?
    else {
        return Ok(false);
    };

    let path_len = path.len();
    for (depth, entry) in path.into_iter().rev().enumerate() {
        let is_root = depth + 1 == path_len;
        outcome = apply_delete_to_parent(pool, entry, outcome, owner, undo, stats)?;
        if is_root {
            if let DeleteOutcome::Replaced { child, .. } = outcome {
                *root = child;
            }
        }
    }
    Ok(true)
}

fn free_subtree(
    pool: &mut BufferPool,
    id: PageId,
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<()> {
    pool.fetch(id)?;
    stats.pages_read += 1;
    let result = (|| {
        match pool.read(id)?[0] {
            PAGE_LEAF => {
                let leaf = decode_leaf(id, pool.read(id)?)?;
                for cell in &leaf.cells {
                    if cell.kind == 1 {
                        free_overflow(pool, &cell.value, owner, undo, stats)?;
                    }
                }
            }
            PAGE_INTERNAL => {
                let internal = decode_internal(id, pool.read(id)?)?;
                let mut children: Vec<PageId> =
                    internal.cells.iter().map(|cell| cell.child).collect();
                children.push(internal.rightmost_child);
                for child in children {
                    free_subtree(pool, child, owner, undo, stats)?;
                }
            }
            other => {
                return Err(corrupted(
                    id,
                    format!("expected a B+Tree page, found type {other}"),
                ));
            }
        }
        undo.free(pool, id, owner)
    })();
    pool.unpin(id);
    result
}

pub fn free_tree(
    pool: &mut BufferPool,
    root: PageId,
    owner: TxnId,
    undo: &mut UndoLog,
    stats: &mut ExecStats,
) -> Result<()> {
    if root != 0 {
        free_subtree(pool, root, owner, undo, stats)?;
    }
    Ok(())
}

/// Materialise a bounded scan using an exclusive `&mut BufferPool`.
///
/// The frozen [`range`] cursor borrows a [`SharedPool`] because it may outlive
/// the caller's lock. Catalog/index maintenance (CREATE INDEX, foreign-key
/// checks) already holds `&mut BufferPool` and uses this helper instead of
/// re-implementing leaf decoding outside this module. Ordering and bound
/// semantics are identical to [`range`].
pub fn scan_range(
    pool: &mut BufferPool,
    root: PageId,
    start: Bound<Vec<u8>>,
    end: Bound<Vec<u8>>,
    stats: &mut ExecStats,
) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut out = Vec::new();
    visit_range(pool, root, start, end, stats, |_, _, key, value| {
        out.push((key, value));
        Ok(())
    })?;
    Ok(out)
}

/// Visit a range one cell at a time without materialising the table. The leaf
/// is decoded into a page-sized copy, so the callback may safely perform other
/// B+Tree operations through the supplied pool (for example CREATE INDEX).
pub(crate) fn visit_range(
    pool: &mut BufferPool,
    root: PageId,
    start: Bound<Vec<u8>>,
    end: Bound<Vec<u8>>,
    stats: &mut ExecStats,
    mut visitor: impl FnMut(&mut BufferPool, &mut ExecStats, Vec<u8>, Vec<u8>) -> Result<()>,
) -> Result<()> {
    if root == 0 {
        return Ok(());
    }
    let key = match &start {
        Bound::Included(key) | Bound::Excluded(key) => Some(key.as_slice()),
        Bound::Unbounded => None,
    };
    let (_, mut leaf) = locate_leaf(pool, root, key, stats)?;
    let mut index = match &start {
        Bound::Included(key) => leaf
            .cells
            .partition_point(|cell| cell.key.as_slice() < key.as_slice()),
        Bound::Excluded(key) => leaf
            .cells
            .partition_point(|cell| cell.key.as_slice() <= key.as_slice()),
        Bound::Unbounded => 0,
    };

    loop {
        while index < leaf.cells.len() {
            let cell = &leaf.cells[index];
            index += 1;
            let past_end = match &end {
                Bound::Included(end) => cell.key.as_slice() > end.as_slice(),
                Bound::Excluded(end) => cell.key.as_slice() >= end.as_slice(),
                Bound::Unbounded => false,
            };
            if past_end {
                return Ok(());
            }
            let key = cell.key.clone();
            let value = read_cell_value(pool, cell, stats)?;
            visitor(pool, stats, key, value)?;
        }
        let right = leaf.right_sibling;
        if right == 0 {
            return Ok(());
        }
        pool.fetch(right)?;
        stats.pages_read += 1;
        let decoded = decode_leaf(right, pool.read(right)?);
        pool.unpin(right);
        leaf = decoded?;
        index = 0;
    }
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