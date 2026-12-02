use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use geekdb::DbError;
use geekdb::v1::buffer_pool::{BufferPool, SharedPool};
use geekdb::v1::pager::{page_checksum, PageId, Pager, PAGE_LEAF, PAGE_SIZE};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-buffer-{}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed),
            name
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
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

fn leaf_page(marker: u8) -> [u8; PAGE_SIZE] {
    let mut page = [0u8; PAGE_SIZE];
    page[0] = PAGE_LEAF;
    page[100] = marker;
    page
}

fn raw_read_page(path: &Path, id: PageId) -> [u8; PAGE_SIZE] {
    let mut file = File::open(path).unwrap();
    file.seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))
        .unwrap();
    let mut page = [0u8; PAGE_SIZE];
    file.read_exact(&mut page).unwrap();
    page
}

fn page_lsn(page: &[u8; PAGE_SIZE]) -> u64 {
    u64::from_le_bytes(page[4..12].try_into().unwrap())
}

/// Create a data file with `total_pages` valid pages (page 0 is the meta page)
/// and open a buffer pool over it.
fn setup_pool(name: &str, capacity: usize, total_pages: u64) -> (TempDir, BufferPool) {
    assert!(total_pages >= 1);
    let dir = TempDir::new(name);
    let path = dir.data_file();
    let mut pager = Pager::create(&path).unwrap();
    while pager.page_count() < total_pages {
        let id = pager.allocate_page().unwrap();
        pager.write_page(id, &leaf_page(id as u8)).unwrap();
    }
    pager.sync().unwrap();
    let pool = BufferPool::new(pager, capacity).unwrap();
    (dir, pool)
}

#[test]
fn capacity_must_be_at_least_256_pages() {
    for capacity in [0usize, 1, 255] {
        let dir = TempDir::new(&format!("min-{capacity}"));
        let pager = Pager::create(&dir.data_file()).unwrap();
        match BufferPool::new(pager, capacity) {
            Err(DbError::InvalidConfig(_)) => {}
            Err(other) => panic!("expected InvalidConfig for capacity {capacity}, got {other:?}"),
            Ok(_) => panic!("expected InvalidConfig for capacity {capacity}, got Ok"),
        }
    }

    let dir = TempDir::new("min-ok");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let pool = BufferPool::new(pager, 256).unwrap();
    assert_eq!(pool.capacity_pages(), 256);
    assert_eq!(pool.stats().pages_read, 0);
    assert_eq!(pool.stats().pages_written, 0);
}

#[test]
fn capacity_is_a_hard_bound_and_exhaustion_reports_resource_limit() {
    let (_dir, mut pool) = setup_pool("bounded", 256, 257);

    for id in 0..256u32 {
        pool.fetch(id).unwrap();
    }
    assert_eq!(pool.capacity_pages(), 256);
    assert_eq!(pool.stats().misses, 256);
    assert_eq!(pool.stats().pages_read, 256);
    assert_eq!(pool.stats().hits, 0);

    // Every frame is pinned, so a page that is not resident cannot be loaded.
    match pool.fetch(256) {
        Err(DbError::ResourceLimit(_)) => {}
        other => panic!("expected ResourceLimit with all frames pinned, got {other:?}"),
    }
    assert_eq!(pool.capacity_pages(), 256);

    // Re-fetching a resident page is a hit even while it is pinned.
    pool.fetch(0).unwrap();
    assert_eq!(pool.stats().hits, 1);
    assert_eq!(pool.stats().pages_read, 256);

    // Releasing one pin makes exactly one frame available for eviction.
    pool.unpin(100);
    pool.fetch(256).unwrap();
    assert_eq!(pool.capacity_pages(), 256);
    assert_eq!(pool.stats().misses, 257);
    assert_eq!(pool.stats().pages_read, 257);
    assert_eq!(pool.read(256).unwrap()[0], PAGE_LEAF);
}

#[test]
fn reads_require_a_pin_and_unpin_counts_are_per_fetch() {
    let (_dir, mut pool) = setup_pool("pin-count", 256, 4);

    pool.fetch(1).unwrap();
    pool.fetch(1).unwrap();
    assert_eq!(pool.read(1).unwrap()[100], 1);
    assert_eq!(pool.write(1).unwrap()[100], 1);

    pool.unpin(1);
    assert_eq!(pool.read(1).unwrap()[100], 1);

    pool.unpin(1);
    match pool.read(1) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal reading without a pin, got {other:?}"),
    }
    match pool.write(1) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal writing without a pin, got {other:?}"),
    }

    // Unpinning beyond zero is harmless.
    pool.unpin(1);
    pool.unpin(999);
}

#[test]
fn fetch_new_presents_a_zero_frame_without_reading_from_disk() {
    let (dir, mut pool) = setup_pool("fetch-new", 256, 1);
    let before = pool.stats();
    let id = pool.pager().allocate_page().unwrap();

    pool.fetch_new(id).unwrap();
    assert_eq!(pool.stats(), before, "fetch_new must not count a disk read");
    assert!(pool.read(id).unwrap().iter().all(|&byte| byte == 0));

    pool.write(id).unwrap()[0] = PAGE_LEAF;
    pool.write(id).unwrap()[100] = 0x5A;
    pool.mark_dirty(id, 5, 100).unwrap();
    assert_eq!(pool.dirty_of(5), vec![id]);
    pool.release_owner(id, 77).unwrap();
    assert!(pool.dirty_of(5).is_empty());
    pool.unpin(id);
    pool.flush_committed().unwrap();

    let raw = raw_read_page(&dir.data_file(), id);
    assert_eq!(raw[0], PAGE_LEAF);
    assert_eq!(raw[100], 0x5A);
    assert_eq!(page_lsn(&raw), 77);
    assert_eq!(
        u32::from_le_bytes(raw[12..16].try_into().unwrap()),
        page_checksum(&raw)
    );
    assert!(pool.stats().pages_written >= 1);
}

#[test]
fn dirty_pages_of_a_transaction_are_ordered_and_isolated() {
    let (dir, mut pool) = setup_pool("dirty-order", 256, 5);

    for id in [3u32, 1, 4, 2] {
        pool.fetch(id).unwrap();
        pool.write(id).unwrap()[100] = 0xA0 + id as u8;
        pool.mark_dirty(id, 42, 0).unwrap();
        pool.unpin(id);
    }

    // Frame placement depends on the clock, but dirty_of is deterministic.
    assert_eq!(pool.dirty_of(42), vec![1, 2, 3, 4]);
    assert_eq!(pool.dirty_of(42), vec![1, 2, 3, 4]);
    assert!(pool.dirty_of(7).is_empty());
    assert!(!pool.dirty_of(42).contains(&0));

    for id in [1u32, 2, 3, 4] {
        pool.release_owner(id, 99).unwrap();
    }
    assert!(pool.dirty_of(42).is_empty());
    pool.flush_committed().unwrap();

    for id in [1u32, 2, 3, 4] {
        let raw = raw_read_page(&dir.data_file(), id);
        assert_eq!(raw[100], 0xA0 + id as u8);
        assert_eq!(page_lsn(&raw), 99);
        assert_eq!(
            u32::from_le_bytes(raw[12..16].try_into().unwrap()),
            page_checksum(&raw)
        );
    }
}

#[test]
fn uncommitted_dirty_pages_are_never_written_or_evicted() {
    let (dir, mut pool) = setup_pool("no-steal", 256, 300);
    const OWNER: u64 = 7;
    let id = 1u32;

    assert_eq!(raw_read_page(&dir.data_file(), id)[100], id as u8);
    pool.fetch(id).unwrap();
    pool.write(id).unwrap()[100] = 0xEE;
    pool.mark_dirty(id, OWNER, 0).unwrap();
    assert_eq!(pool.dirty_of(OWNER), vec![id]);
    pool.unpin(id);

    // Flushing committed pages must skip the uncommitted owner's frame.
    pool.flush_committed().unwrap();
    assert_eq!(
        raw_read_page(&dir.data_file(), id)[100],
        id as u8,
        "uncommitted page content must not reach the data file"
    );

    // Fill every remaining frame, then force an eviction. Page 1 stays resident
    // because it is owned by an active transaction.
    for page in std::iter::once(0u32).chain(2..256) {
        pool.fetch(page).unwrap();
        pool.unpin(page);
    }
    let misses_before = pool.stats().misses;
    pool.fetch(256).unwrap();
    assert_eq!(pool.stats().misses, misses_before + 1);

    let hits_before = pool.stats().hits;
    pool.fetch(id).unwrap();
    assert_eq!(pool.stats().hits, hits_before + 1);
    assert_eq!(pool.read(id).unwrap()[100], 0xEE);
    assert_eq!(pool.dirty_of(OWNER), vec![id]);
    pool.unpin(id);

    // Commit: clear the owner, publish the LSN and then write the frame.
    pool.release_owner(id, 4242).unwrap();
    assert!(pool.dirty_of(OWNER).is_empty());
    pool.flush_committed().unwrap();

    let raw = raw_read_page(&dir.data_file(), id);
    assert_eq!(raw[100], 0xEE);
    assert_eq!(page_lsn(&raw), 4242);
    assert_eq!(
        u32::from_le_bytes(raw[12..16].try_into().unwrap()),
        page_checksum(&raw)
    );
}

#[test]
fn committed_dirty_frames_are_written_back_before_reuse() {
    let (dir, mut pool) = setup_pool("evict-dirty", 256, 258);
    let id = 1u32;

    pool.fetch(id).unwrap();
    pool.write(id).unwrap()[100] = 0x77;
    pool.mark_dirty(id, 3, 0).unwrap();
    pool.release_owner(id, 123).unwrap();
    pool.unpin(id);

    // Fill every other frame without flushing. Page 1 remains a committed
    // dirty frame and is the first clock candidate once all reference bits are
    // cleared.
    for page in std::iter::once(0u32).chain(2..256) {
        pool.fetch(page).unwrap();
        pool.unpin(page);
    }
    let writes_before = pool.stats().pages_written;
    pool.fetch(256).unwrap();

    assert_eq!(pool.stats().pages_written, writes_before + 1);
    let raw = raw_read_page(&dir.data_file(), id);
    assert_eq!(raw[100], 0x77);
    assert_eq!(page_lsn(&raw), 123);
    assert_eq!(
        u32::from_le_bytes(raw[12..16].try_into().unwrap()),
        page_checksum(&raw)
    );
}

#[test]
fn concurrent_sessions_share_pins_and_stats_safely() {
    let (_dir, pool) = setup_pool("concurrent-pins", 256, 8);
    let pool: SharedPool = Arc::new(Mutex::new(pool));
    let threads = 8usize;
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::new();

    for thread_index in 0..threads {
        let pool = Arc::clone(&pool);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let id = (1 + (thread_index % 4)) as PageId;
            {
                let mut guard = pool.lock().unwrap();
                guard.fetch(id).unwrap();
            }
            barrier.wait();

            {
                let guard = pool.lock().unwrap();
                let data = guard.read(id).unwrap();
                assert_eq!(data[0], PAGE_LEAF);
                assert_eq!(data[100], id as u8);
            }
            barrier.wait();

            {
                let mut guard = pool.lock().unwrap();
                guard.unpin(id);
            }
        }));
    }

    for handle in handles {
        handle.join().unwrap();
    }

    let guard = pool.lock().unwrap();
    for id in 1..=4u32 {
        match guard.read(id) {
            Err(DbError::Internal(_)) => {}
            other => panic!("expected unpinned read failure for page {id}, got {other:?}"),
        }
    }
    let stats = guard.stats();
    assert_eq!(stats.hits + stats.misses, threads as u64);
    assert_eq!(stats.misses, 4);
    assert_eq!(stats.hits, 4);
    assert_eq!(stats.pages_read, 4);
}

#[test]
fn concurrent_fetch_and_eviction_stays_within_capacity() {
    const THREADS: usize = 8;
    const ITERATIONS: usize = 200;
    const PAGES: u32 = 320;

    let (_dir, pool) = setup_pool("concurrent-evict", 256, u64::from(PAGES) + 1);
    let pool: SharedPool = Arc::new(Mutex::new(pool));
    let mut handles = Vec::new();

    for thread_index in 0..THREADS {
        let pool = Arc::clone(&pool);
        handles.push(thread::spawn(move || {
            for iteration in 0..ITERATIONS {
                let id = 1 + ((thread_index * ITERATIONS + iteration) as u32 % PAGES);
                let mut guard = pool.lock().unwrap();
                guard.fetch(id).unwrap();
                assert_eq!(guard.read(id).unwrap()[100], id as u8);
                guard.unpin(id);
            }
        }));
    }

    for handle in handles {
        handle.join().unwrap();
    }

    let guard = pool.lock().unwrap();
    assert_eq!(guard.capacity_pages(), 256);
    let stats = guard.stats();
    assert_eq!(stats.hits + stats.misses, (THREADS * ITERATIONS) as u64);
    assert_eq!(stats.pages_read, stats.misses);
    assert!(stats.pages_read > 0);
    assert!(stats.misses >= u64::from(PAGES));
}