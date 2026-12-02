use std::collections::BTreeMap;
use std::fs;
use std::ops::Bound;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use geekdb::{DbError, Value};
use geekdb::v1::btree::{create_root, delete, free_tree, insert, range, search};
use geekdb::v1::buffer_pool::{BufferPool, SharedPool};
use geekdb::v1::keycode::{decode_key, encode_key};
use geekdb::v1::pager::{
    Meta, Pager, MAX_INLINE_ROW, PAGE_INTERNAL, PAGE_LEAF, PAGE_SIZE,
};
use geekdb::v1::stats::ExecStats;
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

fn test_leaf(cells: &[(u8, u8)], right_sibling: u32) -> [u8; PAGE_SIZE] {
    let mut page = [0u8; PAGE_SIZE];
    page[0] = PAGE_LEAF;
    page[16..18].copy_from_slice(&(cells.len() as u16).to_le_bytes());
    page[18..20].copy_from_slice(&((28 + cells.len() * 2) as u16).to_le_bytes());
    page[22..26].copy_from_slice(&right_sibling.to_le_bytes());
    let mut content = PAGE_SIZE;
    for (index, &(key, value)) in cells.iter().enumerate() {
        content -= 2 + 1 + 1 + 4 + 1;
        page[28 + index * 2..30 + index * 2]
            .copy_from_slice(&(content as u16).to_le_bytes());
        page[content..content + 2].copy_from_slice(&1u16.to_le_bytes());
        page[content + 2] = key;
        page[content + 3] = 0;
        page[content + 4..content + 8].copy_from_slice(&1u32.to_le_bytes());
        page[content + 8] = value;
    }
    page[20..22].copy_from_slice(&(content as u16).to_le_bytes());
    page
}

fn test_internal(cells: &[(u8, u32)], rightmost: u32) -> [u8; PAGE_SIZE] {
    let mut page = [0u8; PAGE_SIZE];
    page[0] = PAGE_INTERNAL;
    page[16..18].copy_from_slice(&(cells.len() as u16).to_le_bytes());
    page[20..24].copy_from_slice(&rightmost.to_le_bytes());
    let mut content = PAGE_SIZE;
    for (index, &(key, child)) in cells.iter().enumerate() {
        content -= 2 + 1 + 4;
        page[28 + index * 2..30 + index * 2]
            .copy_from_slice(&(content as u16).to_le_bytes());
        page[content..content + 2].copy_from_slice(&1u16.to_le_bytes());
        page[content + 2] = key;
        page[content + 3..content + 7].copy_from_slice(&child.to_le_bytes());
    }
    page
}

fn setup_two_level_tree(name: &str) -> (TempDir, SharedPool) {
    let dir = TempDir::new(name);
    let mut pager = Pager::create(&dir.data_file()).unwrap();
    let mut meta = pager.read_meta().unwrap();
    for _ in 0..4 {
        pager.allocate_free_page(&mut meta).unwrap();
    }
    pager
        .write_page(1, &test_internal(&[(3, 2), (6, 3)], 4))
        .unwrap();
    pager.write_page(2, &test_leaf(&[(1, 11), (2, 12)], 3)).unwrap();
    pager
        .write_page(3, &test_leaf(&[(3, 13), (4, 14), (5, 15)], 4))
        .unwrap();
    pager.write_page(4, &test_leaf(&[(6, 16), (7, 17)], 0)).unwrap();
    pager.write_meta(&meta).unwrap();
    pager.set_durable_pages(meta.total_pages);
    pager.sync().unwrap();
    let pool = BufferPool::new(pager, 256).unwrap();
    (dir, Arc::new(Mutex::new(pool)))
}

fn collect_range(
    pool: &SharedPool,
    root: u32,
    start: Bound<Vec<u8>>,
    end: Bound<Vec<u8>>,
) -> (Vec<(Vec<u8>, Vec<u8>)>, ExecStats) {
    let mut stats = ExecStats::default();
    let mut cursor = range(pool, root, start, end, &mut stats).unwrap();
    let mut rows = Vec::new();
    while let Some(row) = cursor.next(&mut stats).unwrap() {
        rows.push(row);
    }
    (rows, stats)
}

#[test]
fn create_empty_root_and_search_use_logical_page_counts() {
    let dir = TempDir::new("create-root");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    assert_eq!(root, 1);
    assert_eq!(stats.pages_read, 1);
    assert_eq!(search(&mut pool, root, b"absent", &mut stats).unwrap(), None);
    assert_eq!(stats.pages_read, 2);

    let mut empty_stats = ExecStats::default();
    assert_eq!(search(&mut pool, 0, b"key", &mut empty_stats).unwrap(), None);
    assert_eq!(empty_stats.pages_read, 0);
}

#[test]
fn search_descends_internal_pages_with_pin_coupling() {
    let (_dir, pool) = setup_two_level_tree("search");
    for key in 1..=7u8 {
        let mut guard = pool.lock().unwrap();
        let mut stats = ExecStats::default();
        assert_eq!(
            search(&mut guard, 1, &[key], &mut stats).unwrap(),
            Some(vec![key + 10])
        );
        assert_eq!(stats.pages_read, 2, "root plus one leaf for key {key}");
    }
    for key in [0u8, 8, 255] {
        let mut guard = pool.lock().unwrap();
        let mut stats = ExecStats::default();
        assert_eq!(search(&mut guard, 1, &[key], &mut stats).unwrap(), None);
        assert_eq!(stats.pages_read, 2);
    }
}

#[test]
fn cursor_honours_bounds_and_crosses_right_siblings() {
    let (_dir, pool) = setup_two_level_tree("range");
    let expected = |keys: &[u8]| -> Vec<(Vec<u8>, Vec<u8>)> {
        keys.iter().map(|&key| (vec![key], vec![key + 10])).collect()
    };

    let (rows, stats) = collect_range(
        &pool,
        1,
        Bound::Included(vec![2]),
        Bound::Excluded(vec![6]),
    );
    assert_eq!(rows, expected(&[2, 3, 4, 5]));
    assert_eq!(stats.pages_read, 4, "root and all three visited leaves");

    let (rows, _) = collect_range(
        &pool,
        1,
        Bound::Excluded(vec![2]),
        Bound::Included(vec![6]),
    );
    assert_eq!(rows, expected(&[3, 4, 5, 6]));

    let (rows, full_stats) = collect_range(&pool, 1, Bound::Unbounded, Bound::Unbounded);
    assert_eq!(rows, expected(&[1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(full_stats.pages_read, 4);

    for (start, end) in [
        (Bound::Included(vec![5]), Bound::Excluded(vec![5])),
        (Bound::Included(vec![6]), Bound::Included(vec![4])),
        (Bound::Excluded(vec![7]), Bound::Unbounded),
    ] {
        let (rows, _) = collect_range(&pool, 1, start, end);
        assert!(rows.is_empty());
    }
}

fn commit_and_flush(pool: &mut BufferPool, undo: &mut UndoLog, owner: u64, lsn: u64) {
    for id in pool.dirty_of(owner) {
        pool.release_owner(id, lsn).unwrap();
    }
    let pages = pool.pager().page_count();
    pool.pager().set_durable_pages(pages);
    undo.commit_clear();
    pool.flush_committed().unwrap();
}

fn page_image(pool: &mut BufferPool, id: u32) -> Vec<u8> {
    pool.fetch(id).unwrap();
    let image = pool.read(id).unwrap().to_vec();
    pool.unpin(id);
    image
}

fn long_key(index: u64, len: usize) -> Vec<u8> {
    let mut key = index.to_be_bytes().to_vec();
    key.resize(len, (index % 251) as u8);
    key
}

fn expected_value(index: u64) -> Vec<u8> {
    if index % 9 == 0 {
        format!("updated-{index:04}").into_bytes()
    } else {
        format!("value-{index:04}").into_bytes()
    }
}

fn tree_height(pool: &mut BufferPool, root: u32) -> usize {
    let mut current = root;
    let mut height = 0;
    loop {
        pool.fetch(current).unwrap();
        height += 1;
        if pool.read(current).unwrap()[0] == PAGE_LEAF {
            pool.unpin(current);
            return height;
        }
        let page = pool.read(current).unwrap();
        let count = u16::from_le_bytes(page[16..18].try_into().unwrap());
        let child = if count == 0 {
            u32::from_le_bytes(page[20..24].try_into().unwrap())
        } else {
            let offset = u16::from_le_bytes(page[28..30].try_into().unwrap()) as usize;
            let key_len = u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap()) as usize;
            u32::from_le_bytes(page[offset + 2 + key_len..offset + 6 + key_len].try_into().unwrap())
        };
        pool.fetch(child).unwrap();
        pool.unpin(current);
        current = child;
    }
}

fn leaf_value_kind(pool: &mut BufferPool, leaf: u32, key: &[u8]) -> u8 {
    pool.fetch(leaf).unwrap();
    let page = pool.read(leaf).unwrap();
    assert_eq!(page[0], PAGE_LEAF);
    let count = u16::from_le_bytes(page[16..18].try_into().unwrap()) as usize;
    let mut found = None;
    for index in 0..count {
        let offset = u16::from_le_bytes(page[28 + index * 2..30 + index * 2].try_into().unwrap()) as usize;
        let key_len = u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap()) as usize;
        if &page[offset + 2..offset + 2 + key_len] == key {
            found = Some(page[offset + 2 + key_len]);
            break;
        }
    }
    pool.unpin(leaf);
    found.unwrap()
}

fn inspect_subtree(pool: &mut BufferPool, id: u32, is_root: bool, leaves: &mut Vec<u32>) -> Vec<u8> {
    pool.fetch(id).unwrap();
    let mut page = [0u8; PAGE_SIZE];
    page.copy_from_slice(pool.read(id).unwrap());
    pool.unpin(id);
    match page[0] {
        PAGE_LEAF => {
            let count = u16::from_le_bytes(page[16..18].try_into().unwrap()) as usize;
            assert!(is_root || count > 0, "non-root leaf {id} is empty");
            let mut keys = Vec::with_capacity(count);
            for index in 0..count {
                let offset = u16::from_le_bytes(page[28 + index * 2..30 + index * 2].try_into().unwrap()) as usize;
                let key_len = u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap()) as usize;
                keys.push(page[offset + 2..offset + 2 + key_len].to_vec());
            }
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
            leaves.push(id);
            keys.first().cloned().unwrap_or_default()
        }
        PAGE_INTERNAL => {
            let count = u16::from_le_bytes(page[16..18].try_into().unwrap()) as usize;
            assert!(count > 0, "internal page {id} should have been contracted");
            let mut separators = Vec::with_capacity(count);
            let mut children = Vec::with_capacity(count + 1);
            for index in 0..count {
                let offset = u16::from_le_bytes(page[28 + index * 2..30 + index * 2].try_into().unwrap()) as usize;
                let key_len = u16::from_le_bytes(page[offset..offset + 2].try_into().unwrap()) as usize;
                separators.push(page[offset + 2..offset + 2 + key_len].to_vec());
                children.push(u32::from_le_bytes(
                    page[offset + 2 + key_len..offset + 6 + key_len].try_into().unwrap(),
                ));
            }
            children.push(u32::from_le_bytes(page[20..24].try_into().unwrap()));
            let minimums: Vec<Vec<u8>> = children
                .into_iter()
                .map(|child| inspect_subtree(pool, child, false, leaves))
                .collect();
            for index in 0..count {
                assert_eq!(
                    separators[index], minimums[index + 1],
                    "separator {index} in page {id} is not the right child's minimum"
                );
            }
            minimums[0].clone()
        }
        other => panic!("page {id} has non-tree type {other}"),
    }
}

fn validate_tree_invariants(pool: &mut BufferPool, root: u32) {
    let mut leaves = Vec::new();
    inspect_subtree(pool, root, true, &mut leaves);
    assert!(!leaves.is_empty());

    let mut chain = Vec::new();
    let mut current = leaves[0];
    loop {
        chain.push(current);
        pool.fetch(current).unwrap();
        assert_eq!(pool.read(current).unwrap()[0], PAGE_LEAF);
        let right = u32::from_le_bytes(pool.read(current).unwrap()[22..26].try_into().unwrap());
        pool.unpin(current);
        if right == 0 {
            break;
        }
        assert!(chain.len() <= leaves.len(), "right_sibling cycle at {current}");
        current = right;
    }
    assert_eq!(chain, leaves, "leaf chain differs from in-order tree traversal");
}

#[test]
fn insert_recursively_splits_internal_pages_and_upserts_duplicates() {
    let dir = TempDir::new("multi-level-insert");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    let original_root = root;

    const ROWS: u64 = 180;
    for index in 0..ROWS {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("value-{index:04}").into_bytes(),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    assert_ne!(root, original_root, "leaf split must replace the root");
    assert!(tree_height(&mut pool, root) >= 3, "internal pages must split recursively");

    for index in (0..ROWS).step_by(9) {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("updated-{index:04}").into_bytes(),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    for index in 0..ROWS {
        assert_eq!(
            search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
            Some(expected_value(index)),
            "wrong value after split/upsert for key {index}"
        );
    }

    let pool = Arc::new(Mutex::new(pool));
    let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
    assert_eq!(rows.len(), ROWS as usize, "upsert must not add duplicate cells");
    for (index, (key, value)) in rows.into_iter().enumerate() {
        assert_eq!(key, long_key(index as u64, 700));
        assert_eq!(value, expected_value(index as u64));
    }
}

#[test]
fn full_leaf_accepts_a_middle_key_with_two_binary_splits() {
    let dir = TempDir::new("full-leaf-middle-key");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();

    // Each of the first two cells weighs 2034 bytes including its pointer, so
    // the leaf is exactly full: 28 + 2 * 2034 = PAGE_SIZE.
    insert(
        &mut pool,
        &mut root,
        b"a",
        &vec![b'a'; 2024],
        1,
        &mut undo,
        &mut stats,
    )
    .unwrap();
    insert(
        &mut pool,
        &mut root,
        b"c",
        &vec![b'c'; 2024],
        1,
        &mut undo,
        &mut stats,
    )
    .unwrap();
    assert_eq!(root, 1, "the first two cells exactly fill the root leaf");

    // Neither binary partition of [a, b, c] fits: b weighs 2035 bytes. The
    // insertion must still succeed without overflowing or changing the format.
    insert(
        &mut pool,
        &mut root,
        b"b",
        &vec![b'b'; 2025],
        1,
        &mut undo,
        &mut stats,
    )
    .unwrap();

    validate_tree_invariants(&mut pool, root);
    for (key, len) in [
        (b"a".as_slice(), 2024),
        (b"b".as_slice(), 2025),
        (b"c".as_slice(), 2024),
    ] {
        assert_eq!(
            search(&mut pool, root, key, &mut ExecStats::default()).unwrap(),
            Some(vec![key[0]; len])
        );
    }
    let pool = Arc::new(Mutex::new(pool));
    let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
    assert_eq!(
        rows,
        vec![
            (b"a".to_vec(), vec![b'a'; 2024]),
            (b"b".to_vec(), vec![b'b'; 2025]),
            (b"c".to_vec(), vec![b'c'; 2024]),
        ]
    );
}

#[test]
fn overflow_threshold_roundtrip_and_upsert_recycles_old_chain() {
    let dir = TempDir::new("overflow-upsert");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    let inline = vec![b'a'; MAX_INLINE_ROW];
    let just_overflow = vec![b'b'; MAX_INLINE_ROW + 1];
    let large = (0..9000).map(|index| (index % 251) as u8).collect::<Vec<_>>();

    for (key, value) in [(b"inline".as_slice(), &inline), (b"large".as_slice(), &large), (b"next".as_slice(), &just_overflow)] {
        insert(&mut pool, &mut root, key, value, 1, &mut undo, &mut stats).unwrap();
    }
    assert_eq!(root, 1, "descriptor cells keep this test on one leaf");
    assert_eq!(leaf_value_kind(&mut pool, root, b"inline"), 0);
    assert_eq!(leaf_value_kind(&mut pool, root, b"large"), 1);
    assert_eq!(leaf_value_kind(&mut pool, root, b"next"), 1);
    assert_eq!(search(&mut pool, root, b"large", &mut ExecStats::default()).unwrap(), Some(large.clone()));
    assert_eq!(search(&mut pool, root, b"inline", &mut ExecStats::default()).unwrap(), Some(inline.clone()));
    assert_eq!(search(&mut pool, root, b"next", &mut ExecStats::default()).unwrap(), Some(just_overflow.clone()));
    let page_count = pool.pager().page_count();
    assert_eq!(meta_in_pool(&mut pool).freelist_count, 0);

    insert(&mut pool, &mut root, b"large", b"small", 1, &mut undo, &mut stats).unwrap();
    assert_eq!(leaf_value_kind(&mut pool, root, b"large"), 0);
    assert_eq!(meta_in_pool(&mut pool).freelist_count, 3);
    assert_eq!(search(&mut pool, root, b"large", &mut ExecStats::default()).unwrap(), Some(b"small".to_vec()));

    let replacement = vec![0x5A; 5000];
    insert(&mut pool, &mut root, b"large", &replacement, 1, &mut undo, &mut stats).unwrap();
    assert_eq!(leaf_value_kind(&mut pool, root, b"large"), 1);
    assert_eq!(meta_in_pool(&mut pool).freelist_count, 1);
    assert_eq!(pool.pager().page_count(), page_count, "freelist pages must be reused before file growth");
    assert_eq!(search(&mut pool, root, b"large", &mut ExecStats::default()).unwrap(), Some(replacement));
}

#[test]
fn delete_recycles_pages_shrinks_root_and_survives_restarts() {
    let dir = TempDir::new("delete-restart-reuse");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    const ROWS: u64 = 180;
    for index in 0..ROWS {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("value-{index:04}").into_bytes(),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    let original_pages = pool.pager().page_count();
    assert!(tree_height(&mut pool, root) >= 3);
    commit_and_flush(&mut pool, &mut undo, 1, 1);

    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let before_missing = page_image(&mut pool, root);
    assert!(!delete(
        &mut pool,
        &mut root,
        &long_key(ROWS + 1, 700),
        2,
        &mut undo,
        &mut stats,
    )
    .unwrap());
    assert_eq!(page_image(&mut pool, root), before_missing);
    assert!(pool.dirty_of(2).is_empty());

    for index in 3..ROWS {
        assert!(delete(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            2,
            &mut undo,
            &mut stats,
        )
        .unwrap(), "existing key {index} must be deleted");
    }
    assert_eq!(tree_height(&mut pool, root), 1, "empty internal roots must contract");
    assert_eq!(meta_in_pool(&mut pool).freelist_count as u64 + 2, original_pages);
    for index in 0..ROWS {
        let actual = search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap();
        assert_eq!(actual, (index < 3).then(|| format!("value-{index:04}").into_bytes()));
    }
    commit_and_flush(&mut pool, &mut undo, 2, 2);
    drop(pool);

    let pager = Pager::open(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    for index in 0..ROWS {
        let actual = search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap();
        assert_eq!(actual, (index < 3).then(|| format!("value-{index:04}").into_bytes()));
    }
    let pool = Arc::new(Mutex::new(pool));
    let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, long_key(0, 700));
    assert_eq!(rows[2].0, long_key(2, 700));
    let mut pool = Arc::into_inner(pool).unwrap().into_inner().unwrap();

    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    for index in 3..ROWS {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("value-{index:04}").into_bytes(),
            3,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    assert_eq!(pool.pager().page_count(), original_pages, "all required pages should come from the freelist");
    assert_eq!(meta_in_pool(&mut pool).freelist_count, 0);
    for index in 0..ROWS {
        assert_eq!(
            search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
            Some(format!("value-{index:04}").into_bytes())
        );
    }
    commit_and_flush(&mut pool, &mut undo, 3, 3);
    drop(pool);

    let pager = Pager::open(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    for index in 0..ROWS {
        assert_eq!(
            search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
            Some(format!("value-{index:04}").into_bytes()),
            "restarted/reused tree mismatch at {index}"
        );
    }
    let pool = Arc::new(Mutex::new(pool));
    let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
    assert_eq!(rows.len(), ROWS as usize);
}

#[test]
fn delete_and_free_tree_release_overflow_and_all_tree_pages() {
    let dir = TempDir::new("delete-overflow-free-tree");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    let large = vec![0x33; 9000];
    insert(&mut pool, &mut root, b"a", b"left", 1, &mut undo, &mut stats).unwrap();
    insert(&mut pool, &mut root, b"large", &large, 1, &mut undo, &mut stats).unwrap();
    insert(&mut pool, &mut root, b"z", b"right", 1, &mut undo, &mut stats).unwrap();

    assert!(delete(&mut pool, &mut root, b"large", 1, &mut undo, &mut stats).unwrap());
    assert_eq!(meta_in_pool(&mut pool).freelist_count, 3);
    assert_eq!(search(&mut pool, root, b"large", &mut ExecStats::default()).unwrap(), None);
    let after_delete = page_image(&mut pool, root);
    let free_after_delete = meta_in_pool(&mut pool).freelist_count;
    assert!(!delete(&mut pool, &mut root, b"large", 1, &mut undo, &mut stats).unwrap());
    assert_eq!(page_image(&mut pool, root), after_delete);
    assert_eq!(meta_in_pool(&mut pool).freelist_count, free_after_delete);

    let replacement = vec![0x44; 5000];
    insert(&mut pool, &mut root, b"large", &replacement, 1, &mut undo, &mut stats).unwrap();
    let pages = pool.pager().page_count();
    free_tree(&mut pool, root, 1, &mut undo, &mut stats).unwrap();
    assert_eq!(meta_in_pool(&mut pool).freelist_count as u64 + 1, pages);

    let new_root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    assert_eq!(pool.pager().page_count(), pages);
    assert_eq!(meta_in_pool(&mut pool).freelist_count as u64 + 2, pages);
    root = new_root;
    insert(&mut pool, &mut root, b"reused", b"ok", 1, &mut undo, &mut stats).unwrap();
    assert_eq!(search(&mut pool, root, b"reused", &mut ExecStats::default()).unwrap(), Some(b"ok".to_vec()));
}

#[test]
fn keycode_primary_and_composite_secondary_keys_work_in_btree() {
    let dir = TempDir::new("keycode-primary-secondary");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut primary = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    let mut secondary = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();

    for (id, value) in [(1, "one"), (500, "five-hundred"), (-2, "minus-two"), (0, "zero")] {
        insert(
            &mut pool,
            &mut primary,
            &encode_key(&[Value::BigInt(id)]),
            value.as_bytes(),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    for (group, id) in [(2, 10), (1, 30), (1, 20), (2, 5)] {
        let index_key = encode_key(&[Value::BigInt(group), Value::BigInt(id)]);
        insert(
            &mut pool,
            &mut secondary,
            &index_key,
            &encode_key(&[Value::BigInt(id)]),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }

    for id in [-2, 0, 1, 500] {
        assert!(search(
            &mut pool,
            primary,
            &encode_key(&[Value::BigInt(id)]),
            &mut ExecStats::default(),
        )
        .unwrap()
        .is_some());
    }
    let exact_secondary = encode_key(&[Value::BigInt(1), Value::BigInt(20)]);
    assert_eq!(
        search(&mut pool, secondary, &exact_secondary, &mut ExecStats::default()).unwrap(),
        Some(encode_key(&[Value::BigInt(20)]))
    );

    let pool = Arc::new(Mutex::new(pool));
    let (rows, _) = collect_range(
        &pool,
        primary,
        Bound::Included(encode_key(&[Value::BigInt(-2)])),
        Bound::Excluded(encode_key(&[Value::BigInt(500)])),
    );
    let ids: Vec<i64> = rows
        .iter()
        .map(|(key, _)| match decode_key(key).unwrap().as_slice() {
            [Value::BigInt(id)] => *id,
            other => panic!("unexpected primary key {other:?}"),
        })
        .collect();
    assert_eq!(ids, [-2, 0, 1]);

    let (rows, _) = collect_range(
        &pool,
        secondary,
        Bound::Included(encode_key(&[Value::BigInt(1)])),
        Bound::Excluded(encode_key(&[Value::BigInt(2)])),
    );
    let secondary_ids: Vec<i64> = rows
        .iter()
        .map(|(key, _)| match decode_key(key).unwrap().as_slice() {
            [Value::BigInt(1), Value::BigInt(id)] => *id,
            other => panic!("unexpected secondary key {other:?}"),
        })
        .collect();
    assert_eq!(secondary_ids, [20, 30]);
}

#[test]
fn fixed_seed_mixed_operations_match_model_and_page_invariants() {
    let dir = TempDir::new("fixed-seed-model");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut stats = ExecStats::default();
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    let pool = Arc::new(Mutex::new(pool));
    let mut model = BTreeMap::new();
    let mut random = 0x0202_0002u64;

    for step in 0..600u64 {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let index = random % 90;
        let key = long_key(index, 700);
        let should_insert = (random >> 32) % 100 < 62;
        {
            let mut guard = pool.lock().unwrap();
            if should_insert {
                let value = format!("step-{step:04}").into_bytes();
                insert(&mut guard, &mut root, &key, &value, 1, &mut undo, &mut stats).unwrap();
                model.insert(key, value);
            } else {
                let expected = model.remove(&key).is_some();
                assert_eq!(
                    delete(&mut guard, &mut root, &key, 1, &mut undo, &mut stats).unwrap(),
                    expected,
                    "delete result mismatch at step {step}, key {index}"
                );
            }
        }

        if step % 15 == 0 {
            let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
            let expected: Vec<(Vec<u8>, Vec<u8>)> = model
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            assert_eq!(rows, expected, "ordered model mismatch at step {step}");
        }
        if step % 75 == 0 {
            validate_tree_invariants(&mut pool.lock().unwrap(), root);
        }
        if step % 60 == 0 {
            let mut guard = pool.lock().unwrap();
            for index in 0..90u64 {
                let key = long_key(index, 700);
                assert_eq!(
                    search(&mut guard, root, &key, &mut ExecStats::default()).unwrap(),
                    model.get(&key).cloned(),
                    "point lookup mismatch at step {step}, key {index}"
                );
            }
        }
    }

    {
        let mut guard = pool.lock().unwrap();
        validate_tree_invariants(&mut guard, root);
        commit_and_flush(&mut guard, &mut undo, 1, 1);
    }
    let pool = Arc::into_inner(pool).unwrap().into_inner().unwrap();
    drop(pool);
    let pager = Pager::open(&dir.data_file()).unwrap();
    let mut reopened = BufferPool::new(pager, 256).unwrap();
    validate_tree_invariants(&mut reopened, root);
    let pool = Arc::new(Mutex::new(reopened));
    let (rows, _) = collect_range(&pool, root, Bound::Unbounded, Bound::Unbounded);
    let expected: Vec<(Vec<u8>, Vec<u8>)> = model.into_iter().collect();
    assert_eq!(rows, expected, "restart changed the mixed-operation model");
}

#[test]
fn btree_statement_and_transaction_rollbacks_restore_whole_tree() {
    let dir = TempDir::new("btree-undo");
    let pager = Pager::create(&dir.data_file()).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut stats = ExecStats::default();
    let mut undo = UndoLog::new();
    undo.begin_statement(&pool);
    let mut root = create_root(&mut pool, 1, &mut undo, &mut stats).unwrap();
    for index in 0..48u64 {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("value-{index:04}").into_bytes(),
            1,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    commit_and_flush(&mut pool, &mut undo, 1, 1);
    let committed_root = root;
    let committed_pages = pool.pager().page_count();

    let mut undo = UndoLog::new();
    for _attempt in 0..2 {
        undo.begin_statement(&pool);
        let statement_root = root;
        for index in 48..72u64 {
            insert(
                &mut pool,
                &mut root,
                &long_key(index, 700),
                &format!("value-{index:04}").into_bytes(),
                2,
                &mut undo,
                &mut stats,
            )
            .unwrap();
        }
        assert!(pool.pager().page_count() > committed_pages);
        undo.rollback_statement(&mut pool).unwrap();
        // The catalog owns the root field's statement pre-image.
        root = statement_root;
        assert_eq!(root, committed_root);
        assert_eq!(pool.pager().page_count(), committed_pages);
        for index in 0..72u64 {
            let expected = (index < 48).then(|| format!("value-{index:04}").into_bytes());
            assert_eq!(
                search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
                expected
            );
        }
    }

    // This statement survives the next statement's rollback.
    undo.begin_statement(&pool);
    for index in 48..72u64 {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            &format!("value-{index:04}").into_bytes(),
            2,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    let statement_root = root;
    let statement_pages = pool.pager().page_count();

    undo.begin_statement(&pool);
    for index in 0..16u64 {
        assert!(delete(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            2,
            &mut undo,
            &mut stats,
        )
        .unwrap());
    }
    for index in 16..48u64 {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            b"must-be-rolled-back",
            2,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    for index in 72..84u64 {
        insert(
            &mut pool,
            &mut root,
            &long_key(index, 700),
            b"new-in-rolled-back-statement",
            2,
            &mut undo,
            &mut stats,
        )
        .unwrap();
    }
    undo.rollback_statement(&mut pool).unwrap();
    root = statement_root;
    assert_eq!(pool.pager().page_count(), statement_pages);
    for index in 0..84u64 {
        let expected = (index < 72).then(|| format!("value-{index:04}").into_bytes());
        assert_eq!(
            search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
            expected,
            "statement rollback mismatch at {index}"
        );
    }

    undo.rollback_txn(&mut pool).unwrap();
    root = committed_root;
    assert_eq!(pool.pager().page_count(), committed_pages);
    for index in 0..84u64 {
        let expected = (index < 48).then(|| format!("value-{index:04}").into_bytes());
        assert_eq!(
            search(&mut pool, root, &long_key(index, 700), &mut ExecStats::default()).unwrap(),
            expected,
            "transaction rollback mismatch at {index}"
        );
    }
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

