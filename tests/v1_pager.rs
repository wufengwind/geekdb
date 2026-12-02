use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::DbError;
use geekdb::v1::pager::{
    detect_format, page_checksum, Format, Meta, PageId, Pager, ProcessLock, FORMAT_VERSION,
    META_MAGIC, PAGE_FREE, PAGE_LEAF, PAGE_META, PAGE_SIZE,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-pager-{}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed),
            name
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn data_file(&self) -> PathBuf {
        self.path.join("data.gdb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn raw_read_page(path: &Path, id: PageId) -> [u8; PAGE_SIZE] {
    let mut file = File::open(path).unwrap();
    file.seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))
        .unwrap();
    let mut page = [0u8; PAGE_SIZE];
    file.read_exact(&mut page).unwrap();
    page
}

fn raw_write_page(path: &Path, id: PageId, page: &[u8; PAGE_SIZE]) {
    let mut file = OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))
        .unwrap();
    file.write_all(page).unwrap();
    file.flush().unwrap();
}

fn resign(page: &mut [u8; PAGE_SIZE]) {
    let checksum = page_checksum(page);
    page[12..16].copy_from_slice(&checksum.to_le_bytes());
}

fn assert_page_corrupted(page: &[u8; PAGE_SIZE]) {
    match Meta::decode(page) {
        Err(DbError::PageCorrupted(_)) => {}
        other => panic!("expected PageCorrupted, got {other:?}"),
    }
}

fn leaf_page(marker: u8) -> [u8; PAGE_SIZE] {
    let mut page = [0u8; PAGE_SIZE];
    page[0] = PAGE_LEAF;
    page[100] = marker;
    page
}

#[test]
fn create_writes_a_valid_meta_page_and_restarts() {
    let dir = TempDir::new("create-meta");
    let path = dir.data_file();
    let pager = Pager::create(&path).unwrap();

    assert_eq!(pager.page_count(), 1);
    assert_eq!(pager.durable_pages(), 1);
    assert_eq!(fs::metadata(&path).unwrap().len(), PAGE_SIZE as u64);

    let page = raw_read_page(&path, 0);
    assert_eq!(page[0], PAGE_META);
    assert_eq!(page[1], 0);
    assert_eq!(u16::from_le_bytes(page[2..4].try_into().unwrap()), 0);
    assert_eq!(
        u32::from_le_bytes(page[12..16].try_into().unwrap()),
        page_checksum(&page)
    );
    assert_eq!(u32::from_le_bytes(page[16..20].try_into().unwrap()), META_MAGIC);
    assert_eq!(
        u16::from_le_bytes(page[20..22].try_into().unwrap()),
        FORMAT_VERSION
    );
    assert_eq!(
        u32::from_le_bytes(page[24..28].try_into().unwrap()),
        PAGE_SIZE as u32
    );
    assert_eq!(Meta::decode(&page).unwrap(), Meta::new());

    drop(pager);
    let mut reopened = Pager::open(&path).unwrap();
    assert_eq!(reopened.page_count(), 1);
    assert_eq!(reopened.durable_pages(), 1);
    assert_eq!(reopened.read_meta().unwrap(), Meta::new());
}

#[test]
fn write_recomputes_checksum_and_read_validates_it() {
    let dir = TempDir::new("checksum");
    let path = dir.data_file();
    let mut pager = Pager::create(&path).unwrap();
    let id = pager.allocate_page().unwrap();
    assert_eq!(id, 1);
    assert_eq!(pager.page_count(), 2);

    let page = leaf_page(0xA5);
    pager.write_page(id, &page).unwrap();

    let mut read_back = [0u8; PAGE_SIZE];
    pager.read_page(id, &mut read_back).unwrap();
    assert_eq!(read_back[0], PAGE_LEAF);
    assert_eq!(read_back[100], 0xA5);

    let on_disk = raw_read_page(&path, id);
    assert_eq!(
        u32::from_le_bytes(on_disk[12..16].try_into().unwrap()),
        page_checksum(&on_disk)
    );

    // Corrupt one payload byte without touching the stored checksum.
    let mut corrupted = on_disk;
    corrupted[100] ^= 0xFF;
    raw_write_page(&path, id, &corrupted);
    match pager.read_page(id, &mut read_back) {
        Err(DbError::PageCorrupted(message)) => assert!(message.contains("checksum")),
        other => panic!("expected PageCorrupted, got {other:?}"),
    }

    // Restoring a valid image makes the page readable again.
    pager.write_page(id, &page).unwrap();
    pager.read_page(id, &mut read_back).unwrap();

    // Header type, flags and reserved fields are part of the fixed format.
    for (offset, value) in [(0usize, 9u8), (1, 1), (2, 1)] {
        let mut bad = page;
        bad[offset] = value;
        pager.write_page(id, &bad).unwrap();
        match pager.read_page(id, &mut read_back) {
            Err(DbError::PageCorrupted(_)) => {}
            other => panic!("expected PageCorrupted for header byte {offset}, got {other:?}"),
        }
    }

    // A valid leaf page cannot masquerade as the meta page.
    pager.write_page(0, &page).unwrap();
    match pager.read_page(0, &mut read_back) {
        Err(DbError::PageCorrupted(_)) => {}
        other => panic!("expected PageCorrupted for non-meta page 0, got {other:?}"),
    }
}

#[test]
fn out_of_bounds_and_truncate_are_enforced() {
    let dir = TempDir::new("bounds");
    let path = dir.data_file();
    let mut pager = Pager::create(&path).unwrap();
    let mut page = [0u8; PAGE_SIZE];

    match pager.read_page(1, &mut page) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal for out-of-bounds read, got {other:?}"),
    }

    let id = pager.allocate_page().unwrap();
    assert_eq!(id, 1);
    pager.write_page(id, &leaf_page(1)).unwrap();
    assert_eq!(pager.page_count(), 2);

    pager.set_durable_pages(2);
    assert_eq!(pager.durable_pages(), 2);
    pager.truncate(1).unwrap();
    assert_eq!(pager.page_count(), 1);
    assert_eq!(fs::metadata(&path).unwrap().len(), PAGE_SIZE as u64);
    match pager.read_page(1, &mut page) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal after truncate, got {other:?}"),
    }
}

#[test]
fn allocation_and_freelist_recycling_survive_restart() {
    let dir = TempDir::new("freelist");
    let path = dir.data_file();
    let mut pager = Pager::create(&path).unwrap();
    let mut meta = pager.read_meta().unwrap();
    assert_eq!(meta, Meta::new());

    let p1 = pager.allocate_free_page(&mut meta).unwrap();
    let p2 = pager.allocate_free_page(&mut meta).unwrap();
    let p3 = pager.allocate_free_page(&mut meta).unwrap();
    assert_eq!((p1, p2, p3), (1, 2, 3));
    assert_eq!(meta.total_pages, 4);
    assert_eq!(pager.page_count(), 4);

    pager.write_page(p1, &leaf_page(11)).unwrap();
    pager.write_page(p2, &leaf_page(22)).unwrap();
    pager.write_page(p3, &leaf_page(33)).unwrap();

    // LIFO: freeing 2 then 3 builds 3 -> 2 -> end.
    pager.free_page(&mut meta, p2).unwrap();
    pager.free_page(&mut meta, p3).unwrap();
    pager.write_meta(&meta).unwrap();
    let saved = meta.clone();
    assert_eq!(saved.freelist_head, 3);
    assert_eq!(saved.freelist_count, 2);

    drop(pager);
    let mut pager = Pager::open(&path).unwrap();
    assert_eq!(pager.page_count(), 4);
    assert_eq!(pager.read_meta().unwrap(), saved);

    let mut page = [0u8; PAGE_SIZE];
    pager.read_page(p1, &mut page).unwrap();
    assert_eq!(page[100], 11);
    pager.read_page(p3, &mut page).unwrap();
    assert_eq!(page[0], PAGE_FREE);

    let mut meta = pager.read_meta().unwrap();
    assert_eq!(pager.allocate_free_page(&mut meta).unwrap(), 3);
    assert_eq!(meta.freelist_head, 2);
    assert_eq!(meta.freelist_count, 1);
    assert_eq!(pager.allocate_free_page(&mut meta).unwrap(), 2);
    assert_eq!(meta.freelist_head, 0);
    assert_eq!(meta.freelist_count, 0);

    // Empty freelist appends at the file tail and advances total_pages.
    let p4 = pager.allocate_free_page(&mut meta).unwrap();
    assert_eq!(p4, 4);
    assert_eq!(meta.total_pages, 5);
    assert_eq!(pager.page_count(), 5);
    pager.write_page(p4, &leaf_page(44)).unwrap();
    pager.write_meta(&meta).unwrap();

    drop(pager);
    let mut pager = Pager::open(&path).unwrap();
    assert_eq!(pager.page_count(), 5);
    assert_eq!(pager.read_meta().unwrap(), meta);
    pager.read_page(p4, &mut page).unwrap();
    assert_eq!(page[100], 44);
}

#[test]
fn meta_validation_rejects_bad_format_fields() {
    let mut valid = [0u8; PAGE_SIZE];
    Meta::new().encode(&mut valid);
    assert_eq!(Meta::decode(&valid).unwrap(), Meta::new());

    // Stored checksum itself.
    let mut bad = valid;
    bad[12] ^= 0x01;
    assert_page_corrupted(&bad);

    // Public header fields.
    let mut bad = valid;
    bad[0] = PAGE_LEAF;
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[1] = 1;
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[2] = 1;
    resign(&mut bad);
    assert_page_corrupted(&bad);

    // Magic, version, page size, reserved fields and total_pages.
    let mut bad = valid;
    bad[16..20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[20..22].copy_from_slice(&1u16.to_le_bytes());
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[24..28].copy_from_slice(&8192u32.to_le_bytes());
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[22] = 1;
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[64] = 1;
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[56..64].copy_from_slice(&0u64.to_le_bytes());
    resign(&mut bad);
    assert_page_corrupted(&bad);

    let mut bad = valid;
    bad[36..40].copy_from_slice(&1u32.to_le_bytes());
    resign(&mut bad);
    assert_page_corrupted(&bad);
}

#[test]
fn open_rejects_unknown_version_and_short_files() {
    let dir = TempDir::new("open-reject");
    let path = dir.data_file();
    drop(Pager::create(&path).unwrap());

    let mut page = raw_read_page(&path, 0);
    page[20..22].copy_from_slice(&99u16.to_le_bytes());
    resign(&mut page);
    raw_write_page(&path, 0, &page);
    match Pager::open(&path) {
        Err(DbError::PageCorrupted(message)) => assert!(message.contains("version")),
        Err(other) => panic!("expected PageCorrupted for unknown version, got {other:?}"),
        Ok(_) => panic!("expected PageCorrupted for unknown version, got Ok"),
    }

    let short = dir.path().join("short.gdb");
    fs::write(&short, [0u8; 100]).unwrap();
    match Pager::open(&short) {
        Err(DbError::PageCorrupted(_)) => {}
        Err(other) => panic!("expected PageCorrupted for short file, got {other:?}"),
        Ok(_) => panic!("expected PageCorrupted for short file, got Ok"),
    }
}

#[test]
fn v01_directory_is_explicitly_rejected_without_creating_v1_files() {
    let dir = TempDir::new("legacy");
    fs::write(dir.path().join("geekdb.wal"), b"v0.1 legacy bytes").unwrap();

    match detect_format(dir.path()) {
        Err(DbError::LegacyFormat(_)) => {}
        other => panic!("expected LegacyFormat, got {other:?}"),
    }
    match Pager::open_or_create_dir(dir.path()) {
        Err(DbError::LegacyFormat(_)) => {}
        Err(other) => panic!("expected LegacyFormat from open_or_create_dir, got {other:?}"),
        Ok(_) => panic!("expected LegacyFormat from open_or_create_dir, got Ok"),
    }
    assert!(!dir.data_file().exists());
    assert!(!dir.path().join("wal").exists());
    assert_eq!(
        fs::read(dir.path().join("geekdb.wal")).unwrap(),
        b"v0.1 legacy bytes"
    );

    let empty = TempDir::new("empty");
    assert_eq!(detect_format(empty.path()).unwrap(), Format::Empty);
    let pager = Pager::open_or_create_dir(empty.path()).unwrap();
    assert_eq!(pager.page_count(), 1);
    drop(pager);
    assert_eq!(detect_format(empty.path()).unwrap(), Format::V1);
}

#[test]
fn process_lock_is_exclusive_and_released_on_drop() {
    let dir = TempDir::new("lock");
    let path = dir.path().join("geekdb.lock");

    let first = ProcessLock::acquire(&path).unwrap();
    match ProcessLock::acquire(&path) {
        Err(DbError::DatabaseBusy) => {}
        Err(other) => panic!("expected DatabaseBusy for a second lock, got {other:?}"),
        Ok(_) => panic!("expected DatabaseBusy for a second lock, got Ok"),
    }

    drop(first);
    let second = ProcessLock::acquire(&path).unwrap();
    drop(second);
    let third = ProcessLock::acquire(&path).unwrap();
    drop(third);
}