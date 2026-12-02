use std::path::Path;

use crate::error::Result;

pub const PAGE_SIZE: usize = 4096;
pub type PageId = u32;

pub const PAGE_META: u8 = 1;
pub const PAGE_FREE: u8 = 2;
pub const PAGE_INTERNAL: u8 = 3;
pub const PAGE_LEAF: u8 = 4;
pub const PAGE_OVERFLOW: u8 = 5;

pub const META_MAGIC: u32 = 0x3142_4447;
pub const FORMAT_VERSION: u16 = 2;
pub const MAX_INLINE_ROW: usize = 2048;

pub fn page_checksum(page: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&page[0..12]);
    hasher.update(&page[16..]);
    hasher.finalize()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub catalog_root: PageId,
    pub freelist_head: PageId,
    pub freelist_count: u32,
    pub next_table_id: u64,
    pub last_checkpoint_lsn: u64,
    pub total_pages: u64,
}

impl Meta {
    pub fn new() -> Meta {
        Meta {
            catalog_root: 0,
            freelist_head: 0,
            freelist_count: 0,
            next_table_id: 1,
            last_checkpoint_lsn: 0,
            total_pages: 1,
        }
    }

    pub fn decode(_page: &[u8; PAGE_SIZE]) -> Result<Meta> {
        todo!("A1: 校验 magic/version/page_size/checksum 后按偏移解码")
    }

    pub fn encode(&self, _page: &mut [u8; PAGE_SIZE]) {
        todo!("A1: 按偏移编码,checksum 由 write_page 重算")
    }
}

impl Default for Meta {
    fn default() -> Self {
        Meta::new()
    }
}

pub struct Pager {
    _private: (),
}

impl Pager {
    pub fn create(_path: &Path) -> Result<Pager> {
        todo!("A1: 新建 data.gdb,写 meta 页并 sync")
    }

    pub fn open(_path: &Path) -> Result<Pager> {
        todo!("A1: 读 page 0 并校验,失败 PageCorrupted")
    }

    pub fn read_page(&mut self, _id: PageId, _buf: &mut [u8; PAGE_SIZE]) -> Result<()> {
        todo!("A1: pread + checksum/类型校验")
    }

    pub fn write_page(&mut self, _id: PageId, _buf: &[u8; PAGE_SIZE]) -> Result<()> {
        todo!("A1: 重算 checksum 后 pwrite,不自动 sync")
    }

    pub fn allocate_page(&mut self) -> Result<PageId> {
        todo!("A1: 文件尾追加零页")
    }

    pub fn truncate(&mut self, _pages: u64) -> Result<()> {
        todo!("A1: 截断到 pages*PAGE_SIZE 并 sync")
    }

    pub fn sync(&mut self) -> Result<()> {
        todo!("A1: fsync")
    }

    pub fn page_count(&self) -> u64 {
        todo!("A1")
    }

    pub fn durable_pages(&self) -> u64 {
        todo!("A1")
    }

    pub fn set_durable_pages(&mut self, _n: u64) {
        todo!("A1")
    }
}

pub struct ProcessLock {
    _private: (),
}

impl ProcessLock {
    pub fn acquire(_path: &Path) -> Result<ProcessLock> {
        todo!("A1: extern flock(fd, LOCK_EX|LOCK_NB),失败 DatabaseBusy")
    }
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        todo!("A1: LOCK_UN + close")
    }
}