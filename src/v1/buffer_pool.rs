use std::sync::{Arc, Mutex};

use crate::error::Result;
use crate::v1::pager::{PageId, Pager, PAGE_SIZE};
use crate::wal::TxnId;

pub type SharedPool = Arc<Mutex<BufferPool>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub pages_read: u64,
    pub pages_written: u64,
    pub hits: u64,
    pub misses: u64,
}

pub struct BufferPool {
    _private: (),
}

impl BufferPool {
    pub fn new(_pager: Pager, _capacity_pages: usize) -> Result<BufferPool> {
        todo!("A2: ≥256 页,否则 InvalidConfig;帧表 + clock 指针")
    }

    pub fn capacity_pages(&self) -> usize {
        todo!("A2")
    }

    pub fn fetch(&mut self, _id: PageId) -> Result<()> {
        todo!("A2: pin+1;未命中淘汰并读盘;无可用帧 ResourceLimit")
    }

    pub fn fetch_new(&mut self, _id: PageId) -> Result<()> {
        todo!("A2: 新分配页零帧,不读盘")
    }

    pub fn read(&self, _id: PageId) -> Result<&[u8]> {
        todo!("A2: 要求已 pin")
    }

    pub fn write(&mut self, _id: PageId) -> Result<&mut [u8]> {
        todo!("A2: 要求已 pin;不置脏")
    }

    pub fn mark_dirty(&mut self, _id: PageId, _owner: TxnId, _lsn: u64) -> Result<()> {
        todo!("A2: 置 dirty_owner;未提交帧绝不淘汰/写回")
    }

    pub fn release_owner(&mut self, _id: PageId, _commit_lsn: u64) -> Result<()> {
        todo!("A2: 提交后清 owner,置 page_lsn")
    }

    pub fn unpin(&mut self, _id: PageId) {
        todo!("A2")
    }

    pub fn restore(
        &mut self,
        _id: PageId,
        _image: &[u8; PAGE_SIZE],
        _dirty: bool,
        _lsn: u64,
    ) -> Result<()> {
        todo!("A2: undo 恢复前像与先前脏状态")
    }

    pub fn drop_frame(&mut self, _id: PageId) {
        todo!("A2: 丢弃未提交新页帧")
    }

    pub fn dirty_of(&self, _owner: TxnId) -> Vec<PageId> {
        todo!("A2")
    }

    pub fn flush_committed(&mut self) -> Result<()> {
        todo!("A2: 已提交脏页写盘 + pager.sync")
    }

    pub fn stats(&self) -> PoolStats {
        todo!("A2")
    }

    pub fn reset_stats(&mut self) {
        todo!("A2")
    }

    pub fn pager(&mut self) -> &mut Pager {
        todo!("A2")
    }
}