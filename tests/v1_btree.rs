use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::DbError;
use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::pager::{Meta, Pager, PAGE_LEAF, PAGE_SIZE};
use geekdb::v1::undo::UndoLog;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-btree-{}-{}-{}",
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

fn setup_with_leaf(name: &str) -> (TempDir, BufferPool, u32) {
    let dir = TempDir::new(name);
    let mut pager = Pager::create(&dir.data_file()).unwrap();
    let mut meta = pager.read_meta().unwrap();
    let id = pager.allocate_free_page(&mut meta).unwrap();
    let mut leaf = [0u8; PAGE_SIZE];
    leaf[0] = PAGE_LEAF;
    leaf[100] = 0x11;
    pager.write_page(id, &leaf).unwrap();
    pager.write_meta(&meta).unwrap();
    pager.set_durable_pages(meta.total_pages);
    pager.sync().unwrap();
    (dir, BufferPool::new(pager, 256).unwrap(), id)
}

fn pool_byte(pool: &mut BufferPool, id: u32, offset: usize) -> u8 {
    pool.fetch(id).unwrap();
    let value = pool.read(id).unwrap()[offset];
    pool.unpin(id);
    value
}

fn meta_in_pool(pool: &mut BufferPool) -> Meta {
    pool.fetch(0).unwrap();
    let mut image = [0u8; PAGE_SIZE];
    image.copy_from_slice(pool.read(0).unwrap());
    pool.unpin(0);
    Meta::decode(&image).unwrap()
}

#[test]
fn undo_statement_restores_existing_pages_and_drops_new_tail_pages() {
    let (_dir, mut pool, page) = setup_with_leaf("undo-one-statement");
    let owner = 7;
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);

    pool.fetch(page).unwrap();
    undo.capture(&mut pool, page, owner).unwrap();
    pool.write(page).unwrap()[100] = 0x77;
    pool.unpin(page);
    let allocated = undo.allocate(&mut pool).unwrap();
    assert_eq!(allocated, 2);
    pool.write(allocated).unwrap()[0] = PAGE_LEAF;
    pool.write(allocated).unwrap()[100] = 0x88;
    pool.unpin(allocated);
    assert_eq!(pool.pager().page_count(), 3);
    assert_eq!(meta_in_pool(&mut pool).total_pages, 3);

    undo.rollback_statement(&mut pool).unwrap();
    assert_eq!(pool_byte(&mut pool, page, 100), 0x11);
    assert_eq!(pool.pager().page_count(), 2);
    assert_eq!(meta_in_pool(&mut pool).total_pages, 2);
    assert!(pool.dirty_of(owner).is_empty());
    match pool.pager().read_page(allocated, &mut [0u8; PAGE_SIZE]) {
        Err(DbError::Internal(_)) => {}
        other => panic!("rolled-back tail page must be out of bounds: {other:?}"),
    }
}

#[test]
fn undo_statement_preserves_earlier_statement_then_txn_rolls_back_everything() {
    let (_dir, mut pool, page) = setup_with_leaf("undo-two-statements");
    let owner = 9;
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);

    pool.fetch(page).unwrap();
    undo.capture(&mut pool, page, owner).unwrap();
    pool.write(page).unwrap()[100] = 0x21;
    pool.unpin(page);
    let allocated = undo.allocate(&mut pool).unwrap();
    pool.write(allocated).unwrap()[0] = PAGE_LEAF;
    pool.write(allocated).unwrap()[100] = 0x31;
    pool.unpin(allocated);

    undo.begin_statement(&pool);
    for (id, marker) in [(page, 0x42), (allocated, 0x52)] {
        pool.fetch(id).unwrap();
        undo.capture(&mut pool, id, owner).unwrap();
        pool.write(id).unwrap()[100] = marker;
        pool.unpin(id);
    }
    undo.rollback_statement(&mut pool).unwrap();
    assert_eq!(pool_byte(&mut pool, page, 100), 0x21);
    assert_eq!(pool_byte(&mut pool, allocated, 100), 0x31);
    assert!(pool.dirty_of(owner).contains(&page));
    assert!(pool.dirty_of(owner).contains(&allocated));
    assert_eq!(pool.pager().page_count(), 3);

    undo.rollback_txn(&mut pool).unwrap();
    assert_eq!(pool_byte(&mut pool, page, 100), 0x11);
    assert_eq!(pool.pager().page_count(), 2);
    assert_eq!(meta_in_pool(&mut pool).total_pages, 2);
    assert!(pool.dirty_of(owner).is_empty());
}

