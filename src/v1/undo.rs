use crate::error::Result;
use crate::v1::buffer_pool::BufferPool;
use crate::v1::pager::{PageId, PAGE_SIZE};
use crate::wal::TxnId;

#[derive(Debug, Clone)]
pub struct PreImage {
    pub image: Box<[u8; PAGE_SIZE]>,
    pub was_dirty: bool,
    pub prior_lsn: u64,
}

pub struct UndoLog {
    _private: (),
}

impl UndoLog {
    pub fn new() -> UndoLog {
        todo!("A4: txn/stmt 两层前像表 + 分配清单 + 语句前文件页数")
    }

    pub fn begin_statement(&mut self, _pool: &BufferPool) {
        todo!("A4: 清 stmt 层,记录当前文件页数")
    }

    pub fn capture(&mut self, _pool: &mut BufferPool, _id: PageId, _owner: TxnId) -> Result<()> {
        todo!("A4: 首次修改前记录整页前像,然后 mark_dirty")
    }

    pub fn allocate(&mut self, _pool: &mut BufferPool) -> Result<PageId> {
        todo!("A4: freelist 优先分配 + 记录 + fetch_new")
    }

    pub fn rollback_statement(&mut self, _pool: &mut BufferPool) -> Result<()> {
        todo!("A4: stmt 前像逆序 restore,丢弃 stmt 新页,截断回语句前页数")
    }

    pub fn rollback_txn(&mut self, _pool: &mut BufferPool) -> Result<()> {
        todo!("A4: txn 前像 restore;新页 drop_frame;截断到 durable_pages")
    }

    pub fn commit_clear(&mut self) {
        todo!("A4: 提交成功后丢弃前像")
    }
}

impl Default for UndoLog {
    fn default() -> Self {
        UndoLog::new()
    }
}