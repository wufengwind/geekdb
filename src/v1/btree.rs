use std::ops::Bound;

use crate::error::Result;
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::pager::PageId;
use crate::v1::stats::ExecStats;
use crate::v1::undo::UndoLog;
use crate::wal::TxnId;

pub fn create_root(
    _pool: &mut BufferPool,
    _owner: TxnId,
    _undo: &mut UndoLog,
    _stats: &mut ExecStats,
) -> Result<PageId> {
    todo!("A4: 空叶子根")
}

pub fn search(
    _pool: &mut BufferPool,
    _root: PageId,
    _key: &[u8],
    _stats: &mut ExecStats,
) -> Result<Option<Vec<u8>>> {
    todo!("A4: root=0 → None;pin 耦合下降")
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
    _pool: &SharedPool,
    _root: PageId,
    _start: Bound<Vec<u8>>,
    _end: Bound<Vec<u8>>,
    _stats: &mut ExecStats,
) -> Result<Cursor> {
    todo!("A4: 定位起始叶子,持有页拷贝")
}

pub struct Cursor {
    _private: (),
}

impl Cursor {
    pub fn next(&mut self, _stats: &mut ExecStats) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        todo!("A4: 沿 right_sibling 升序;短暂锁池取下一叶")
    }
}