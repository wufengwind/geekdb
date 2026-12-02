use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::error::{DbError, Result};
use crate::wal::failpoints;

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

pub const DATA_FILE_NAME: &str = "data.gdb";
pub const LEGACY_WAL_FILE_NAME: &str = "geekdb.wal";
pub const LOCK_FILE_NAME: &str = "geekdb.lock";

const META_CHECKSUM_OFFSET: usize = 12;
const META_RESERVED_OFFSET: usize = 22;
const META_PAGE_SIZE_OFFSET: usize = 24;
const META_CATALOG_ROOT_OFFSET: usize = 28;
const META_FREELIST_HEAD_OFFSET: usize = 32;
const META_FREELIST_COUNT_OFFSET: usize = 36;
const META_NEXT_TABLE_ID_OFFSET: usize = 40;
const META_LAST_CHECKPOINT_LSN_OFFSET: usize = 48;
const META_TOTAL_PAGES_OFFSET: usize = 56;
const META_RESERVED_START: usize = 64;

const FREE_NEXT_OFFSET: usize = 16;

const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;
const LOCK_UN: i32 = 8;

pub fn page_checksum(page: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&page[0..12]);
    hasher.update(&page[16..]);
    hasher.finalize()
}

fn read_u16(page: &[u8; PAGE_SIZE], offset: usize) -> u16 {
    u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap())
}

fn read_u32(page: &[u8; PAGE_SIZE], offset: usize) -> u32 {
    u32::from_le_bytes(page[offset..offset + 4].try_into().unwrap())
}

fn read_u64(page: &[u8; PAGE_SIZE], offset: usize) -> u64 {
    u64::from_le_bytes(page[offset..offset + 8].try_into().unwrap())
}

fn write_u16(page: &mut [u8; PAGE_SIZE], offset: usize, value: u16) {
    page[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(page: &mut [u8; PAGE_SIZE], offset: usize, value: u32) {
    page[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(page: &mut [u8; PAGE_SIZE], offset: usize, value: u64) {
    page[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn resign_page(page: &mut [u8; PAGE_SIZE]) {
    let checksum = page_checksum(page);
    write_u32(page, META_CHECKSUM_OFFSET, checksum);
}

fn validate_common_header(page: &[u8; PAGE_SIZE]) -> Result<u8> {
    let page_type = page[0];
    if !(PAGE_META..=PAGE_OVERFLOW).contains(&page_type) {
        return Err(DbError::PageCorrupted(format!(
            "unknown page type {page_type}"
        )));
    }
    if page[1] != 0 {
        return Err(DbError::PageCorrupted(format!(
            "page flags must be zero, found {}",
            page[1]
        )));
    }
    if read_u16(page, 2) != 0 {
        return Err(DbError::PageCorrupted(
            "reserved page-header field must be zero".into(),
        ));
    }
    let stored = read_u32(page, META_CHECKSUM_OFFSET);
    let computed = page_checksum(page);
    if stored != computed {
        return Err(DbError::PageCorrupted(format!(
            "checksum mismatch: stored 0x{stored:08X}, computed 0x{computed:08X}"
        )));
    }
    Ok(page_type)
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

    pub fn decode(page: &[u8; PAGE_SIZE]) -> Result<Meta> {
        let page_type = validate_common_header(page)?;
        if page_type != PAGE_META {
            return Err(DbError::PageCorrupted(format!(
                "meta page has page type {page_type}, expected {PAGE_META}"
            )));
        }

        let magic = read_u32(page, 16);
        if magic != META_MAGIC {
            return Err(DbError::PageCorrupted(format!(
                "bad meta magic 0x{magic:08X}, expected 0x{META_MAGIC:08X}"
            )));
        }
        let version = read_u16(page, 20);
        if version != FORMAT_VERSION {
            return Err(DbError::PageCorrupted(format!(
                "unsupported format version {version}, expected {FORMAT_VERSION}"
            )));
        }
        if read_u16(page, META_RESERVED_OFFSET) != 0 {
            return Err(DbError::PageCorrupted(
                "reserved meta field must be zero".into(),
            ));
        }
        let page_size = read_u32(page, META_PAGE_SIZE_OFFSET);
        if page_size != PAGE_SIZE as u32 {
            return Err(DbError::PageCorrupted(format!(
                "unsupported page size {page_size}, expected {PAGE_SIZE}"
            )));
        }
        if page[META_RESERVED_START..].iter().any(|&byte| byte != 0) {
            return Err(DbError::PageCorrupted(
                "reserved meta page area must be zero".into(),
            ));
        }

        let meta = Meta {
            catalog_root: read_u32(page, META_CATALOG_ROOT_OFFSET),
            freelist_head: read_u32(page, META_FREELIST_HEAD_OFFSET),
            freelist_count: read_u32(page, META_FREELIST_COUNT_OFFSET),
            next_table_id: read_u64(page, META_NEXT_TABLE_ID_OFFSET),
            last_checkpoint_lsn: read_u64(page, META_LAST_CHECKPOINT_LSN_OFFSET),
            total_pages: read_u64(page, META_TOTAL_PAGES_OFFSET),
        };

        if meta.total_pages == 0 {
            return Err(DbError::PageCorrupted(
                "meta total_pages must include the meta page".into(),
            ));
        }
        if meta.freelist_head == 0 && meta.freelist_count != 0 {
            return Err(DbError::PageCorrupted(format!(
                "freelist_count {} is non-zero with an empty freelist",
                meta.freelist_count
            )));
        }
        Ok(meta)
    }

    pub fn encode(&self, page: &mut [u8; PAGE_SIZE]) {
        page.fill(0);
        page[0] = PAGE_META;
        write_u32(page, 16, META_MAGIC);
        write_u16(page, 20, FORMAT_VERSION);
        write_u16(page, META_RESERVED_OFFSET, 0);
        write_u32(page, META_PAGE_SIZE_OFFSET, PAGE_SIZE as u32);
        write_u32(page, META_CATALOG_ROOT_OFFSET, self.catalog_root);
        write_u32(page, META_FREELIST_HEAD_OFFSET, self.freelist_head);
        write_u32(page, META_FREELIST_COUNT_OFFSET, self.freelist_count);
        write_u64(page, META_NEXT_TABLE_ID_OFFSET, self.next_table_id);
        write_u64(
            page,
            META_LAST_CHECKPOINT_LSN_OFFSET,
            self.last_checkpoint_lsn,
        );
        write_u64(page, META_TOTAL_PAGES_OFFSET, self.total_pages);
        resign_page(page);
    }
}

impl Default for Meta {
    fn default() -> Self {
        Meta::new()
    }
}

/// Result of inspecting the on-disk format of a data directory.
///
/// A directory containing a v0.1 `geekdb.wal` but no v1 `data.gdb` is rejected
/// with `DbError::LegacyFormat` by [`detect_format`]; this function never
/// creates v1 files or attempts to interpret legacy bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// No v1 data file and no v0.1 WAL: a new v1 database may be created.
    Empty,
    /// A v1 `data.gdb` exists; it must be opened and validated as v1.
    V1,
}

pub fn detect_format(data_dir: &Path) -> Result<Format> {
    let data_path = data_dir.join(DATA_FILE_NAME);
    let legacy_path = data_dir.join(LEGACY_WAL_FILE_NAME);
    if data_path.exists() {
        Ok(Format::V1)
    } else if legacy_path.exists() {
        Err(DbError::LegacyFormat(format!(
            "{} exists but {} is missing; v0.1 data is not read as v1",
            legacy_path.display(),
            data_path.display()
        )))
    } else {
        Ok(Format::Empty)
    }
}

pub struct Pager {
    file: File,
    page_count: u64,
    durable_pages: u64,
}

impl Pager {
    pub fn create(path: &Path) -> Result<Pager> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(path)?;
        let meta = Meta::new();
        let mut page = [0u8; PAGE_SIZE];
        meta.encode(&mut page);
        file.write_all(&page)?;
        file.sync_all()?;
        Ok(Pager {
            file,
            page_count: 1,
            durable_pages: meta.total_pages,
        })
    }

    pub fn open(path: &Path) -> Result<Pager> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.metadata()?.len();
        if len < PAGE_SIZE as u64 {
            return Err(DbError::PageCorrupted(format!(
                "{} is only {len} bytes, shorter than one page",
                path.display()
            )));
        }
        let page_count = len / PAGE_SIZE as u64;
        let mut page = [0u8; PAGE_SIZE];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut page)?;
        let meta = Meta::decode(&page)?;
        if meta.total_pages > page_count {
            return Err(DbError::PageCorrupted(format!(
                "meta.total_pages {} exceeds file page count {page_count}",
                meta.total_pages
            )));
        }
        Ok(Pager {
            file,
            page_count,
            durable_pages: meta.total_pages,
        })
    }

    /// Open an existing v1 data file from `data_dir`, create a new one when the
    /// directory is empty, or reject a v0.1 directory without touching it.
    pub fn open_or_create_dir(data_dir: &Path) -> Result<Pager> {
        let path = data_dir.join(DATA_FILE_NAME);
        match detect_format(data_dir)? {
            Format::V1 => Pager::open(&path),
            Format::Empty => Pager::create(&path),
        }
    }

    pub fn read_page(&mut self, id: PageId, buf: &mut [u8; PAGE_SIZE]) -> Result<()> {
        if u64::from(id) >= self.page_count {
            return Err(DbError::Internal(format!(
                "page {id} is out of bounds; file has {} pages",
                self.page_count
            )));
        }
        self.file
            .seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))?;
        self.file.read_exact(buf)?;

        let page_type = match validate_common_header(buf) {
            Ok(page_type) => page_type,
            Err(DbError::PageCorrupted(message)) => {
                return Err(DbError::PageCorrupted(format!("page {id}: {message}")));
            }
            Err(other) => return Err(other),
        };
        if id == 0 && page_type != PAGE_META {
            return Err(DbError::PageCorrupted(format!(
                "page 0 is type {page_type}, expected meta"
            )));
        }
        if id != 0 && page_type == PAGE_META {
            return Err(DbError::PageCorrupted(format!(
                "page {id} is a meta page; meta is only valid on page 0"
            )));
        }
        Ok(())
    }

    pub fn write_page(&mut self, id: PageId, buf: &[u8; PAGE_SIZE]) -> Result<()> {
        let mut page = [0u8; PAGE_SIZE];
        page.copy_from_slice(buf);
        resign_page(&mut page);
        self.file
            .seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))?;
        if id != 0 && failpoints::is_active("v1_pager_mid_flush") {
            // Simulate a torn page write during checkpoint/eviction. Page 0 is
            // deliberately excluded: the recovery anchor must remain readable
            // (wal-checkpoint.md step 1), while any torn non-meta page is
            // redo-repaired from the WAL after the next open.
            self.file.write_all(&page[..PAGE_SIZE / 2])?;
            failpoints::crash("v1_pager_mid_flush");
        }
        self.file.write_all(&page)?;
        let end_page = u64::from(id) + 1;
        if end_page > self.page_count {
            self.page_count = end_page;
        }
        Ok(())
    }

    pub fn allocate_page(&mut self) -> Result<PageId> {
        if self.page_count > u64::from(u32::MAX) {
            return Err(DbError::ResourceLimit(
                "no more page ids are available".into(),
            ));
        }
        let id = self.page_count as PageId;
        let zero = [0u8; PAGE_SIZE];
        self.file
            .seek(SeekFrom::Start(self.page_count * PAGE_SIZE as u64))?;
        self.file.write_all(&zero)?;
        self.page_count += 1;
        Ok(id)
    }

    /// Pop a page from the meta freelist, or append a new page when the list is
    /// empty. The caller owns persistence of the updated [`Meta`] page.
    pub fn allocate_free_page(&mut self, meta: &mut Meta) -> Result<PageId> {
        if meta.freelist_head == 0 {
            let id = self.allocate_page()?;
            if u64::from(id) >= meta.total_pages {
                meta.total_pages = u64::from(id) + 1;
            }
            return Ok(id);
        }

        let id = meta.freelist_head;
        if u64::from(id) >= meta.total_pages {
            return Err(DbError::PageCorrupted(format!(
                "freelist head {id} is outside total_pages {}",
                meta.total_pages
            )));
        }
        if meta.freelist_count == 0 {
            return Err(DbError::PageCorrupted(
                "freelist head is set but freelist_count is zero".into(),
            ));
        }
        let mut page = [0u8; PAGE_SIZE];
        self.read_page(id, &mut page)?;
        if page[0] != PAGE_FREE {
            return Err(DbError::PageCorrupted(format!(
                "freelist page {id} has type {}, expected free",
                page[0]
            )));
        }
        let next = read_u32(&page, FREE_NEXT_OFFSET);
        if next != 0 && u64::from(next) >= meta.total_pages {
            return Err(DbError::PageCorrupted(format!(
                "freelist link {next} from page {id} is outside total_pages {}",
                meta.total_pages
            )));
        }
        meta.freelist_head = next;
        meta.freelist_count -= 1;
        Ok(id)
    }

    /// Push `id` onto the meta freelist as a zero-filled free page. The caller
    /// owns persistence of the updated [`Meta`] page.
    pub fn free_page(&mut self, meta: &mut Meta, id: PageId) -> Result<()> {
        let next_count = meta
            .freelist_count
            .checked_add(1)
            .ok_or_else(|| DbError::ResourceLimit("freelist_count overflow".into()))?;
        if id == 0 || u64::from(id) >= meta.total_pages {
            return Err(DbError::Internal(format!(
                "cannot free page {id}; valid data pages are 1..{}",
                meta.total_pages
            )));
        }
        let mut page = [0u8; PAGE_SIZE];
        page[0] = PAGE_FREE;
        write_u32(&mut page, FREE_NEXT_OFFSET, meta.freelist_head);
        self.write_page(id, &page)?;
        meta.freelist_head = id;
        meta.freelist_count = next_count;
        Ok(())
    }

    pub fn read_meta(&mut self) -> Result<Meta> {
        let mut page = [0u8; PAGE_SIZE];
        self.read_page(0, &mut page)?;
        Meta::decode(&page)
    }

    pub fn write_meta(&mut self, meta: &Meta) -> Result<()> {
        let mut page = [0u8; PAGE_SIZE];
        meta.encode(&mut page);
        self.write_page(0, &page)
    }

    pub fn truncate(&mut self, pages: u64) -> Result<()> {
        let len = pages
            .checked_mul(PAGE_SIZE as u64)
            .ok_or_else(|| DbError::ResourceLimit("truncate size overflow".into()))?;
        self.file.set_len(len)?;
        self.file.sync_all()?;
        self.page_count = pages;
        Ok(())
    }

    pub fn sync(&mut self) -> Result<()> {
        self.file.sync_all()?;
        Ok(())
    }

    pub fn page_count(&self) -> u64 {
        self.page_count
    }

    pub fn durable_pages(&self) -> u64 {
        self.durable_pages
    }

    pub fn set_durable_pages(&mut self, n: u64) {
        self.durable_pages = n;
    }
}

pub struct ProcessLock {
    file: File,
}

impl ProcessLock {
    pub fn acquire(path: &Path) -> Result<ProcessLock> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(path)?;
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc != 0 {
            return Err(DbError::DatabaseBusy);
        }
        Ok(ProcessLock { file })
    }
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        unsafe {
            let _ = flock(self.file.as_raw_fd(), LOCK_UN);
        }
    }
}

#[cfg(unix)]
use std::os::unix::io::AsRawFd;

#[cfg(unix)]
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}

#[cfg(not(unix))]
fn flock(_fd: i32, _operation: i32) -> i32 {
    -1
}

#[cfg(not(unix))]
trait AsRawFd {
    fn as_raw_fd(&self) -> i32;
}

#[cfg(not(unix))]
impl AsRawFd for File {
    fn as_raw_fd(&self) -> i32 {
        -1
    }
}