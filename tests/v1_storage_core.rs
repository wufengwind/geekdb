//! tests/v1_storage_core.rs — 独立 QA(M1 存储内核组件组合)
//!
//! 岗位:存储与恢复测试工程师。预期全部从 `spec/PRODUCT_REQUIREMENTS_V1.md`
//! (R02/R03/R04)与冻结契约 `spec/v1/storage-format.md`、`spec/v1/btree.md`、
//! `spec/v1/wal-checkpoint.md` 推导,不复制实现结果,也不调用 v0.1 旧存储
//! (`src/storage.rs`/`src/wal.rs` 的引擎路径)充当内核。
//!
//! 本文件只验证 **组件组合**:pager + buffer_pool + btree + wal_v1 + checkpoint
//! (+ undo/keycode)。提交协议按 wal-checkpoint.md 第 2 节的冻结顺序在测试侧
//! 驱动,因为 session/facade(B4/C1)尚未实现;这不是产品公开 API 验收。
//!
//! 覆盖:
//! 1. 驱逐后的重新读取(clock 淘汰 → 磁盘重读 → 与写入字节/模型逐键相等);
//! 2. no-steal:未提交帧既不写回也不能被驱逐(有界 ResourceLimit + 回滚后可续写);
//! 3. B+Tree 重启一致性(仅 WAL 重放 / 检查点 + WAL 尾巴 / 页重用 / 整树释放);
//! 4. 检查点四阶段与旧段回收的正常路径与中断路径(failpoints 独立子进程 abort);
//! 5. 完整帧/页损坏:数据页、meta 页、WAL 记录帧、提交页后像 → 明确失败,
//!    不得静默返回数据、不得把长度损坏伪装成截尾;
//! 6. 已知缺陷证据(2 个 RED 用例,同一根因,详见 docs/v1-storage-core-qa.md):
//!    `WalV1::open` 不继承恢复出来的 next_lsn,导致重启后写者取号倒退、
//!    显式检查点静默 no-op;
//! 7. 检查点四阶段与 WAL 段回收的中断路径:6 个注入点 × 3 个固定 seed,
//!    由独立子进程真实 SIGABRT 触发,父进程用模型断言重启后的可见状态。
//!
//! 门槛说明:通过仅证明 M1 组件基础,不等于 R01–R16 产品验收;R04 的
//! "每边界 ≥20 固定种子" 完整矩阵属于 tests/v1_recovery.rs,此处只做组件级
//! 边界与损坏判定;进程中断不等于真实掉电验证。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use geekdb::v1::btree::{
    delete as btree_delete, free_tree as btree_free_tree, insert as btree_insert,
    range as btree_range, search as btree_search,
};
use geekdb::v1::buffer_pool::{BufferPool, PoolStats, SharedPool};
use geekdb::v1::checkpoint::{recover, run_checkpoint, Recovered};
use geekdb::v1::keycode::{decode_key, encode_key};
use geekdb::v1::pager::{
    page_checksum, Meta, PageId, Pager, MAX_INLINE_ROW, PAGE_FREE, PAGE_INTERNAL, PAGE_LEAF,
    PAGE_OVERFLOW, PAGE_SIZE,
};
use geekdb::v1::stats::ExecStats;
use geekdb::v1::undo::UndoLog;
use geekdb::v1::wal_v1::{record_checksum, CommitRecord, Lsn, Record, WalV1, WAL_HEADER_LEN};
use geekdb::v1::Config;
use geekdb::{DbError, TxnId, Value};

/// 契约下限:缓冲池至少 256 页(1 MiB)。
const CAP_PAGES: usize = 256;

// ---------------------------------------------------------------------------
// 临时目录
// ---------------------------------------------------------------------------

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-core-{}-{}-{}",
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

    fn data(&self) -> PathBuf {
        self.path.join("data.gdb")
    }

    fn wal_dir(&self) -> PathBuf {
        self.path.join("wal")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// ---------------------------------------------------------------------------
// 确定性数据生成(固定种子,父进程模型与子进程写入共用)
// ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(2862933555777941757).wrapping_add(3037000493) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

fn key_of(row: u64) -> Vec<u8> {
    encode_key(&[Value::BigInt(row as i64)])
}

/// 行载荷:长度与内容都由 (seed, row) 决定,便于逐字节比对与混用检测。
fn payload(seed: u64, row: u64, len: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(len);
    let mut state = seed ^ row.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    while bytes.len() < len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        bytes.push((state >> 33) as u8);
    }
    bytes
}

// ---------------------------------------------------------------------------
// 页字节层:按 storage-format.md 第 2/3 节独立实现(不依赖 btree 私有解码器)
// ---------------------------------------------------------------------------

const BTREE_HEADER: usize = 28;
const OVERFLOW_HEADER: usize = 24;
const FREE_NEXT: usize = 16;
const OVERFLOW_NEXT: usize = 16;
const OVERFLOW_LEN: usize = 20;

fn u16_at(page: &[u8], off: usize) -> usize {
    usize::from(u16::from_le_bytes(page[off..off + 2].try_into().unwrap()))
}

fn u32_at(page: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(page[off..off + 4].try_into().unwrap())
}

fn put_u16(page: &mut [u8], off: usize, value: usize) {
    page[off..off + 2].copy_from_slice(&(value as u16).to_le_bytes());
}

fn put_u32(page: &mut [u8], off: usize, value: u32) {
    page[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(page: &mut [u8], off: usize, value: u64) {
    page[off..off + 8].copy_from_slice(&value.to_le_bytes());
}

fn frame_lsn(page: &[u8]) -> u64 {
    u64::from_le_bytes(page[4..12].try_into().unwrap())
}

/// 在页像上重算并写入 crc32(storage-format.md 第 2 节)。
fn resign(page: &mut [u8; PAGE_SIZE]) {
    let checksum = page_checksum(page);
    put_u32(page, 12, checksum);
}

#[derive(Debug, Clone)]
struct QaCell {
    key: Vec<u8>,
    kind: u8,
    value: Vec<u8>,
}

#[derive(Debug, Clone)]
struct QaLeaf {
    cell_count: usize,
    right_sibling: PageId,
    cells: Vec<QaCell>,
}

/// QA 侧独立编码的叶子页;用于验证 "pager 写的字节能被 btree 读回"。
fn qa_encode_leaf(page: &mut [u8; PAGE_SIZE], lsn: u64, cells: &[QaCell], right_sibling: PageId) {
    page.fill(0);
    page[0] = PAGE_LEAF;
    put_u64(page, 4, lsn);
    put_u16(page, 16, cells.len());
    put_u16(page, 18, BTREE_HEADER + cells.len() * 2);
    put_u32(page, 22, right_sibling);
    let mut content_start = PAGE_SIZE;
    for (index, cell) in cells.iter().enumerate() {
        let cell_len = 2 + cell.key.len() + 1 + 4 + cell.value.len();
        content_start -= cell_len;
        put_u16(page, BTREE_HEADER + index * 2, content_start);
        put_u16(page, content_start, cell.key.len());
        page[content_start + 2..content_start + 2 + cell.key.len()].copy_from_slice(&cell.key);
        page[content_start + 2 + cell.key.len()] = cell.kind;
        put_u32(page, content_start + 3 + cell.key.len(), cell.value.len() as u32);
        let value_at = content_start + 7 + cell.key.len();
        page[value_at..value_at + cell.value.len()].copy_from_slice(&cell.value);
    }
    put_u16(page, 20, content_start);
    resign(page);
}

/// 解析叶子页并按契约校验布局字段(调用方保证 checksum/类型已通过 pager)。
fn qa_decode_leaf(id: PageId, page: &[u8; PAGE_SIZE]) -> QaLeaf {
    assert_eq!(
        page[0],
        PAGE_LEAF,
        "page {id} must be a leaf page, found type {}",
        page[0]
    );
    let cell_count = u16_at(page, 16);
    let free_start = u16_at(page, 18);
    let content_start = u16_at(page, 20);
    let right_sibling = u32_at(page, 22);
    let pointers_end = BTREE_HEADER + cell_count * 2;
    assert_eq!(
        free_start, pointers_end,
        "page {id}: free_start {free_start} must equal 28 + 2*cell_count"
    );
    if cell_count == 0 {
        assert_eq!(
            content_start, PAGE_SIZE,
            "page {id}: an empty leaf must report content_start 4096"
        );
    } else {
        assert!(
            content_start >= pointers_end && content_start < PAGE_SIZE,
            "page {id}: content_start {content_start} overlaps the pointer array {pointers_end}"
        );
    }
    let mut cells = Vec::with_capacity(cell_count);
    let mut lowest = PAGE_SIZE;
    for index in 0..cell_count {
        let offset = u16_at(page, BTREE_HEADER + index * 2);
        assert!(offset >= content_start, "page {id}: cell {index} points before content_start");
        let key_len = u16_at(page, offset);
        let key_at = offset + 2;
        let kind_at = key_at + key_len;
        let len_at = kind_at + 1;
        let value_at = len_at + 4;
        assert!(value_at <= PAGE_SIZE, "page {id}: cell {index} header runs past the page");
        let kind = page[kind_at];
        let value_len = u32_at(page, len_at) as usize;
        assert!(
            kind <= 1,
            "page {id}: cell {index} has illegal value_kind {kind}"
        );
        let value_end = value_at + value_len;
        assert!(value_end <= PAGE_SIZE, "page {id}: cell {index} value runs past the page");
        cells.push(QaCell {
            key: page[key_at..key_at + key_len].to_vec(),
            kind,
            value: page[value_at..value_end].to_vec(),
        });
        lowest = lowest.min(offset);
    }
    assert_eq!(
        lowest, content_start,
        "page {id}: content_start must be the lowest cell offset"
    );
    for pair in cells.windows(2) {
        assert!(
            pair[0].key < pair[1].key,
            "page {id}: leaf cells must be strictly ascending"
        );
    }
    QaLeaf {
        cell_count,
        right_sibling,
        cells,
    }
}

fn qa_decode_internal(id: PageId, page: &[u8; PAGE_SIZE]) -> (Vec<(Vec<u8>, PageId)>, PageId) {
    assert_eq!(
        page[0],
        PAGE_INTERNAL,
        "page {id} must be an internal page, found type {}",
        page[0]
    );
    let cell_count = u16_at(page, 16);
    let rightmost = u32_at(page, 20);
    let pointers_end = BTREE_HEADER + cell_count * 2;
    let mut cells = Vec::with_capacity(cell_count);
    for index in 0..cell_count {
        let offset = u16_at(page, BTREE_HEADER + index * 2);
        assert!(offset >= pointers_end, "page {id}: internal cell {index} overlaps pointer array");
        let key_len = u16_at(page, offset);
        let key_at = offset + 2;
        let child_at = key_at + key_len;
        assert!(child_at + 4 <= PAGE_SIZE, "page {id}: internal cell {index} runs past the page");
        let child = u32_at(page, child_at);
        assert_ne!(child, 0, "page {id}: internal cell {index} has a zero child pointer");
        cells.push((page[key_at..key_at + key_len].to_vec(), child));
    }
    for pair in cells.windows(2) {
        assert!(
            pair[0].0 < pair[1].0,
            "page {id}: internal separator keys must be strictly ascending"
        );
    }
    assert_ne!(rightmost, 0, "page {id}: rightmost_child must be a real page");
    (cells, rightmost)
}

fn read_page(pager: &mut Pager, id: PageId) -> [u8; PAGE_SIZE] {
    let mut page = [0u8; PAGE_SIZE];
    pager
        .read_page(id, &mut page)
        .unwrap_or_else(|err| panic!("page {id} must be readable and signed: {err}"));
    page
}

fn qa_read_overflow(
    pager: &mut Pager,
    descriptor: &[u8],
    track: &mut Vec<PageId>,
) -> Vec<u8> {
    let mut first = u32_at(descriptor, 0);
    let total = u32_at(descriptor, 4) as usize;
    let mut out = Vec::with_capacity(total);
    while first != 0 {
        track.push(first);
        let page = read_page(pager, first);
        assert_eq!(
            page[0],
            PAGE_OVERFLOW,
            "overflow page {first} must carry type 5, found {}",
            page[0]
        );
        let len = u16_at(&page, OVERFLOW_LEN);
        assert!(
            len <= PAGE_SIZE - OVERFLOW_HEADER,
            "overflow page {first} claims {len} bytes, above the 4072 byte capacity"
        );
        assert!(out.len() + len <= total, "overflow page {first} exceeds total_len {total}");
        out.extend_from_slice(&page[OVERFLOW_HEADER..OVERFLOW_HEADER + len]);
        first = u32_at(&page, OVERFLOW_NEXT);
    }
    assert_eq!(out.len(), total, "overflow chain must reconstruct total_len bytes");
    out
}

// ---------------------------------------------------------------------------
// 整树审计:直接从 data.gdb 走页,验证结构不变量并与内存模型逐键比对
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct Audit {
    leaves: Vec<PageId>,
    internals: Vec<PageId>,
    overflow: Vec<PageId>,
    entries: Vec<(Vec<u8>, Vec<u8>)>,
    /// 每个叶子的最小键,用于把行定位到具体页。
    leaf_first_key: Vec<(PageId, Vec<u8>)>,
}

impl Audit {
    /// 树实际占用的页数(不含 meta)。
    pub fn pages(&self) -> usize {
        self.leaves.len() + self.internals.len() + self.overflow.len()
    }
}

/// 只读范围扫描,损坏必须作为 Err 返回而不是被吞掉。
fn try_range_rows(shared: &SharedPool, root: PageId) -> Result<Vec<(u64, Vec<u8>)>, DbError> {
    use std::ops::Bound;
    let mut cursor = btree_range(shared, root, Bound::Unbounded, Bound::Unbounded, &mut ExecStats::default())?;
    let mut out = Vec::new();
    let mut stats = ExecStats::default();
    while let Some((key, value)) = cursor.next(&mut stats)? {
        out.push((row_of_key(&key), value));
    }
    Ok(out)
}

fn audit_dir(dir: &Path, root: PageId) -> Audit {
    let mut pager = Pager::open(&dir.join("data.gdb")).unwrap();
    audit_pages(&mut pager, root)
}

fn audit_pages(pager: &mut Pager, root: PageId) -> Audit {
    let mut audit = Audit::default();
    let mut visited = HashSet::new();
    audit_node(pager, root, true, &mut visited, &mut audit);

    // 同层叶子链必须完整覆盖深度优先看到的叶子并提前终止。
    let mut cursor = root;
    let mut walked = 0usize;
    // 找最左叶子
    loop {
        let page = read_page(pager, cursor);
        if page[0] == PAGE_LEAF {
            break;
        }
        let (cells, rightmost) = qa_decode_internal(cursor, &page);
        cursor = cells.first().map(|(_, child)| *child).unwrap_or(rightmost);
    }
    let mut prev: Option<Vec<u8>> = None;
    while cursor != 0 && walked < audit.leaves.len() + 1 {
        let page = read_page(pager, cursor);
        let leaf = qa_decode_leaf(cursor, &page);
        assert!(
            audit.leaves.contains(&cursor),
            "leaf chain page {cursor} is not part of the tree walk"
        );
        if let Some(previous) = &prev {
            assert!(
                leaf.cells.is_empty() || &leaf.cells[0].key > previous,
                "leaf {cursor} breaks the ascending sibling order"
            );
        }
        prev = leaf.cells.last().map(|cell| cell.key.clone());
        cursor = leaf.right_sibling;
        walked += 1;
    }
    assert_eq!(
        walked,
        audit.leaves.len(),
        "the right_sibling chain must cover exactly the leaves reached by descent"
    );
    audit
}

fn audit_node(
    pager: &mut Pager,
    id: PageId,
    is_root: bool,
    visited: &mut HashSet<PageId>,
    audit: &mut Audit,
) -> Option<Vec<u8>> {
    assert!(visited.insert(id), "page {id} is reachable twice (cycle)");
    let page = read_page(pager, id);
    match page[0] {
        PAGE_LEAF => {
            let leaf = qa_decode_leaf(id, &page);
            assert!(
                leaf.cell_count > 0 || is_root,
                "non-root leaf {id} must keep at least one cell"
            );
            audit.leaves.push(id);
            audit
                .leaf_first_key
                .push((id, leaf.cells.first().map(|c| c.key.clone()).unwrap_or_default()));
            for cell in &leaf.cells {
                assert!(
                    cell.key.len() <= 1024,
                    "leaf {id}: key longer than MAX_KEY_LEN"
                );
                let mut chain = Vec::new();
                let value = if cell.kind == 0 {
                    assert!(
                        cell.value.len() <= MAX_INLINE_ROW,
                        "leaf {id}: inline value of {} bytes exceeds MAX_INLINE_ROW",
                        cell.value.len()
                    );
                    cell.value.clone()
                } else {
                    assert_eq!(cell.value.len(), 8, "leaf {id}: overflow descriptor must be 8 bytes");
                    qa_read_overflow(pager, &cell.value, &mut chain)
                };
                audit.overflow.extend_from_slice(&chain);
                audit.entries.push((cell.key.clone(), value));
            }
            leaf.cells.first().map(|cell| cell.key.clone())
        }
        PAGE_INTERNAL => {
            let (cells, rightmost) = qa_decode_internal(id, &page);
            audit.internals.push(id);
            let mut children: Vec<PageId> = cells.iter().map(|(_, child)| *child).collect();
            children.push(rightmost);
            let mut mins = Vec::with_capacity(children.len());
            for child in &children {
                mins.push(audit_node(pager, *child, false, visited, audit));
            }
            for (index, (separator, _)) in cells.iter().enumerate() {
                assert_eq!(
                    mins.get(index + 1).cloned().flatten().as_deref(),
                    Some(separator.as_slice()),
                    "internal page {id}: separator {index} must be a copy of the minimum key \
                     of its right subtree"
                );
            }
            mins.first().cloned().flatten()
        }
        other => panic!("page {id} has illegal type {other} inside the B+Tree"),
    }
}

fn audit_matches_model(audit: &Audit, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<(Vec<u8>, Vec<u8>)> =
        model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(
        audit.entries, expected,
        "the on-disk tree must contain exactly the committed model"
    );
}

/// 沿 meta.freelist_head 走链,校验类型/边界/计数(storage-format.md 3.2)。
fn walk_freelist(pager: &mut Pager, meta: &Meta) -> Vec<PageId> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut cursor = meta.freelist_head;
    while cursor != 0 {
        assert!(
            u64::from(cursor) < meta.total_pages,
            "freelist page {cursor} is outside total_pages {}",
            meta.total_pages
        );
        assert!(seen.insert(cursor), "freelist cycle at page {cursor}");
        let page = read_page(pager, cursor);
        assert_eq!(
            page[0],
            PAGE_FREE,
            "freelist page {cursor} must carry type 2, found {}",
            page[0]
        );
        out.push(cursor);
        cursor = u32_at(&page, FREE_NEXT);
    }
    assert_eq!(
        out.len(),
        meta.freelist_count as usize,
        "meta.freelist_count must equal the reachable free pages"
    );
    out
}

fn count_page_types(dir: &Path, total_pages: u64) -> (usize, usize, usize, usize) {
    let mut pager = Pager::open(&dir.join("data.gdb")).unwrap();
    let (mut leaf, mut internal, mut free, mut overflow) = (0, 0, 0, 0);
    for id in 1..total_pages as PageId {
        let page = read_page(&mut pager, id);
        match page[0] {
            PAGE_LEAF => leaf += 1,
            PAGE_INTERNAL => internal += 1,
            PAGE_FREE => free += 1,
            PAGE_OVERFLOW => overflow += 1,
            other => panic!("page {id} carries illegal type {other}"),
        }
    }
    (leaf, internal, free, overflow)
}

// ---------------------------------------------------------------------------
// 组件组合夹具:按 wal-checkpoint.md 第 2 节顺序驱动 pager+pool+btree+wal
// ---------------------------------------------------------------------------

fn config_for(segment_bytes: u64) -> Config {
    Config {
        buffer_pool_bytes: CAP_PAGES * PAGE_SIZE,
        lock_timeout: Duration::from_millis(5_000),
        wal_segment_bytes: segment_bytes,
        wal_checkpoint_threshold_bytes: 0,
    }
}

struct Core {
    dir: PathBuf,
    pool: SharedPool,
    wal: WalV1,
    next_txn: TxnId,
    next_lsn: Lsn,
    root: PageId,
}

impl Core {
    /// 空目录新建:Pager::create + BufferPool + WalV1::open(v1 页式内核)。
    fn create(dir: &Path, capacity_pages: usize, segment_bytes: u64) -> Core {
        let pager = Pager::create(&dir.join("data.gdb")).unwrap();
        let pool = Arc::new(Mutex::new(
            BufferPool::new(pager, capacity_pages).unwrap(),
        ));
        let wal = WalV1::open(dir, segment_bytes).unwrap();
        Core {
            dir: dir.to_path_buf(),
            pool,
            wal,
            next_txn: 1,
            next_lsn: 1,
            root: 0,
        }
    }

    /// 重启:checkpoint::recover 编排的恢复结果重新接成一套组件。
    /// 事务内分配一页(与 `create_root` 同法:先以真实 owner capture meta)。
    fn allocate_page(&mut self, undo: &mut UndoLog, txn: TxnId) -> PageId {
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        g.fetch(0).unwrap();
        undo.capture(&mut g, 0, txn).unwrap();
        g.unpin(0);
        let id = undo.allocate(&mut g).unwrap();
        id
    }

    fn write_frame(&mut self, id: PageId, image: &[u8; PAGE_SIZE]) {
        let mut g = self.guard();
        g.write(id).unwrap().copy_from_slice(image);
        g.unpin(id);
    }

    fn rollback_txn(&mut self, undo: &mut UndoLog) {
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        undo.rollback_txn(&mut g).unwrap();
    }

    fn attach(dir: &Path, segment_bytes: u64, mut recovered: Recovered) -> Core {
        let root = recovered.pool.pager().read_meta().unwrap().catalog_root;
        let pool = Arc::new(Mutex::new(recovered.pool));
        let wal = WalV1::open(dir, segment_bytes).unwrap();
        Core {
            dir: dir.to_path_buf(),
            pool,
            wal,
            next_txn: recovered.next_txn_id,
            next_lsn: recovered.next_lsn,
            root,
        }
    }

    fn dir(&self) -> &Path {
        &self.dir
    }

    fn pool(&self) -> SharedPool {
        self.pool.clone()
    }

    fn guard(&self) -> MutexGuard<'_, BufferPool> {
        self.pool.lock().unwrap()
    }

    fn stats(&self) -> PoolStats {
        self.guard().stats()
    }

    fn reset_stats(&self) {
        self.guard().reset_stats()
    }

    fn page_count(&self) -> u64 {
        self.guard().pager().page_count()
    }

    /// 磁盘 meta 页(已发布状态)。
    fn durable_meta(&self) -> Meta {
        self.guard().pager().read_meta().unwrap()
    }

    /// 池内 meta 帧(可能含未提交修改),重算 checksum 后解码。
    fn pool_meta(&self) -> Meta {
        let mut g = self.guard();
        g.fetch(0).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(g.read(0).unwrap());
        g.unpin(0);
        drop(g);
        resign(&mut image);
        Meta::decode(&image).unwrap()
    }

    fn flush(&self) {
        let mut g = self.guard();
        g.flush_committed().unwrap();
    }

    fn begin(&self) -> UndoLog {
        let g = self.guard();
        let mut undo = UndoLog::new();
        undo.begin_statement(&g);
        undo
    }

    ///  wal-checkpoint.md 第 2 节:编码本事务全部脏页后像(page_lsn=lsn)→
    /// append(write_all/flush/sync_all)→ release_owner → set_durable_pages。
    fn commit(&mut self, undo: &mut UndoLog) -> Lsn {
        self.commit_result(undo).unwrap()
    }

    fn commit_result(&mut self, undo: &mut UndoLog) -> Result<Lsn, DbError> {
        let txn = self.next_txn;
        let lsn = self.next_lsn;
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        let ids = g.dirty_of(txn);
        let mut pages = Vec::with_capacity(ids.len());
        for id in &ids {
            g.fetch(*id).unwrap();
            let mut image = [0u8; PAGE_SIZE];
            image.copy_from_slice(g.read(*id).unwrap());
            g.unpin(*id);
            put_u64(&mut image, 4, lsn);
            resign(&mut image);
            pages.push((*id, Box::new(image)));
        }
        self.wal.append_commit(&CommitRecord {
            txn_id: txn,
            lsn,
            pages,
        })?;
        for id in &ids {
            g.release_owner(*id, lsn).unwrap();
        }
        let durable = g.pager().page_count();
        g.pager().set_durable_pages(durable);
        drop(g);
        undo.commit_clear();
        self.next_txn += 1;
        self.next_lsn += 1;
        Ok(lsn)
    }

    /// btree.md 第 1 节:换根后必须把新根写回 meta(catalog_root)并 mark_dirty。
    fn persist_root(&mut self, undo: &mut UndoLog, txn: TxnId) {
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        g.fetch(0).unwrap();
        undo.capture(&mut g, 0, txn).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(g.read(0).unwrap());
        let lsn = frame_lsn(&image);
        resign(&mut image);
        let mut meta = Meta::decode(&image).unwrap();
        meta.catalog_root = self.root;
        let mut next = [0u8; PAGE_SIZE];
        meta.encode(&mut next);
        put_u64(&mut next, 4, lsn);
        resign(&mut next);
        g.write(0).unwrap().copy_from_slice(&next);
        g.unpin(0);
    }

    fn checkpoint(&mut self) -> Result<(), DbError> {
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        run_checkpoint(&mut g, &mut self.wal)
    }

    /// 插入一批行并提交;返回提交 LSN。
    fn insert_batch(&mut self, rows: &[(u64, usize)], seed: u64) -> Lsn {
        let txn = self.next_txn;
        let mut undo = self.begin();
        let mut stats = ExecStats::default();
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        for (row, len) in rows {
            let value = payload(seed, *row, *len);
            btree_insert(
                &mut g,
                &mut self.root,
                &key_of(*row),
                &value,
                txn,
                &mut undo,
                &mut stats,
            )
            .unwrap_or_else(|err| panic!("insert row {row} failed: {err}"));
        }
        drop(g);
        self.persist_root(&mut undo, txn);
        self.commit(&mut undo)
    }

    fn delete_batch(&mut self, rows: &[u64]) -> Lsn {
        let txn = self.next_txn;
        let mut undo = self.begin();
        let mut stats = ExecStats::default();
        let pool = self.pool.clone();
        let mut g = pool.lock().unwrap();
        for row in rows {
            let removed = btree_delete(
                &mut g,
                &mut self.root,
                &key_of(*row),
                txn,
                &mut undo,
                &mut stats,
            )
            .unwrap_or_else(|err| panic!("delete row {row} failed: {err}"));
            assert!(removed, "row {row} must exist before deletion");
        }
        drop(g);
        self.persist_root(&mut undo, txn);
        self.commit(&mut undo)
    }

    fn search(&mut self, row: u64, stats: &mut ExecStats) -> Option<Vec<u8>> {
        let root = self.root;
        let mut g = self.guard();
        btree_search(&mut g, root, &key_of(row), stats)
            .unwrap_or_else(|err| panic!("search row {row} failed: {err}"))
    }

    fn search_result(&mut self, row: u64) -> Result<Option<Vec<u8>>, DbError> {
        let root = self.root;
        let mut g = self.guard();
        let mut stats = ExecStats::default();
        btree_search(&mut g, root, &key_of(row), &mut stats)
    }

    fn range_rows(&mut self, start: Option<u64>, end: Option<u64>) -> Vec<(u64, Vec<u8>)> {
        use std::ops::Bound;
        let root = self.root;
        let shared = self.pool();
        let lower = match start {
            Some(row) => Bound::Included(key_of(row)),
            None => Bound::Unbounded,
        };
        let upper = match end {
            Some(row) => Bound::Excluded(key_of(row)),
            None => Bound::Unbounded,
        };
        let mut cursor = btree_range(&shared, root, lower, upper, &mut ExecStats::default())
            .expect("range must open a cursor");
        let mut out = Vec::new();
        let mut stats = ExecStats::default();
        while let Some((key, value)) = cursor.next(&mut stats).unwrap() {
            out.push((row_of_key(&key), value));
        }
        out
    }
}

/// 本文件的 QA 模型把 `BTreeMap<Vec<u8>, _>` 的键序当作行号序,并用 `row_of_key`
/// 把键还原成行号。这两条都依赖 storage-format.md 第 6 节的保序自定界编码,
/// 所以先把前提本身钉住:编码字节序 == 值序、单 BIGINT 键 9 字节、decode 往返。
/// 否则后面每一条断言都可能建立在写错的期望上。
#[test]
fn the_encoded_key_order_matches_the_value_order() {
    let signed: Vec<i64> = vec![
        i64::MIN,
        -1_000_000,
        -2,
        -1,
        0,
        1,
        2,
        25,
        1_000,
        i64::MAX,
    ];
    let mut encoded: Vec<(i64, Vec<u8>)> = signed
        .iter()
        .map(|value| (*value, encode_key(&[Value::BigInt(*value)])))
        .collect();
    for (value, key) in &encoded {
        assert_eq!(key.len(), 9, "a single BIGINT key is tag + 8 ordered bytes");
        assert_eq!(key[0], 0x03, "BIGINT must use the v1 tag 0x03");
        assert_eq!(
            decode_key(key).unwrap(),
            vec![Value::BigInt(*value)],
            "decode_key must round-trip {value}"
        );
    }
    encoded.sort_by(|left, right| left.1.cmp(&right.1));
    let mut by_value = signed.clone();
    by_value.sort();
    assert_eq!(
        encoded.iter().map(|(value, _)| *value).collect::<Vec<_>>(),
        by_value,
        "byte order of encoded keys must equal the order of the BIGINT values"
    );

    // 复合键自定界:再加一个值必须排在短键之后,且不被前缀吞掉。
    let single = encode_key(&[Value::BigInt(1)]);
    let longer = encode_key(&[Value::BigInt(1), Value::Text("x".into())]);
    let next = encode_key(&[Value::BigInt(2)]);
    assert!(single < longer && longer < next, "composite keys must stay ordered");

    // 行号 ↔ 键 的往返(后面所有模型比对都靠它)。
    for row in 0..300u64 {
        assert_eq!(row_of_key(&key_of(row)), row);
    }
    for pair in (0..64u64).zip(1..65u64) {
        assert!(key_of(pair.0) < key_of(pair.1), "row {pair:?} key order");
    }
}

fn row_of_key(key: &[u8]) -> u64 {
    assert_eq!(key[0], 0x03, "QA model uses BIGINT keys");
    assert_eq!(key.len(), 9, "a single BIGINT key encodes to 9 bytes");
    let raw = u64::from_be_bytes(key[1..9].try_into().unwrap());
    ((raw ^ 0x8000_0000_0000_0000) as i64) as u64
}

/// ---------------------------------------------------------------------------
// 段与 WAL 文件辅助
// ---------------------------------------------------------------------------

fn segment_seqs(dir: &Path) -> Vec<u64> {
    let wal_dir = dir.join("wal");
    if !wal_dir.exists() {
        return Vec::new();
    }
    let mut seqs: Vec<u64> = fs::read_dir(&wal_dir)
        .unwrap()
        .map(|entry| {
            let name = entry.unwrap().file_name();
            let name = name.to_str().unwrap().to_string();
            name.strip_prefix("wal-")
                .and_then(|rest| rest.strip_suffix(".log"))
                .map(|digits| digits.parse::<u64>().unwrap())
                .unwrap_or_else(|| panic!("unexpected wal entry {name}"))
        })
        .collect();
    seqs.sort_unstable();
    seqs
}

fn assert_no_segment_gap(dir: &Path) {
    let seqs = segment_seqs(dir);
    for pair in seqs.windows(2) {
        assert_eq!(pair[1], pair[0] + 1, "wal segment sequence gap: {seqs:?}");
    }
}

fn read_segment(dir: &Path, seq: u64) -> Vec<u8> {
    fs::read(dir.join("wal").join(format!("wal-{seq:06}.log"))).unwrap()
}

fn write_segment(dir: &Path, seq: u64, bytes: &[u8]) {
    fs::write(dir.join("wal").join(format!("wal-{seq:06}.log")), bytes).unwrap();
}

fn resign_record(record: &mut [u8]) {
    let checksum = record_checksum(record);
    let len = record.len();
    record[len - 4..].copy_from_slice(&checksum.to_le_bytes());
}

/// 定位段内最后一条完整记录的 (start, len)。
fn last_record_bounds(bytes: &[u8]) -> (usize, usize) {
    let mut offset = 0usize;
    let mut last = None;
    while offset + WAL_HEADER_LEN <= bytes.len() {
        let record_len = u32_at(bytes, offset) as usize;
        assert!(record_len >= 36, "QA fixture wrote a record below MIN_RECORD_LEN");
        assert!(offset + record_len <= bytes.len(), "QA fixture expected a complete record");
        last = Some((offset, record_len));
        offset += record_len;
    }
    last.expect("segment holds at least one record")
}

fn raw_data_page(path: &Path, id: PageId) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    let start = id as usize * PAGE_SIZE;
    assert!(start + PAGE_SIZE <= bytes.len(), "data.gdb is too short for page {id}");
    bytes[start..start + PAGE_SIZE].to_vec()
}

fn write_raw_data_page(path: &Path, id: PageId, page: &[u8]) {
    let mut bytes = fs::read(path).unwrap();
    let start = id as usize * PAGE_SIZE;
    bytes[start..start + PAGE_SIZE].copy_from_slice(page);
    fs::write(path, bytes).unwrap();
}

fn recover_err(dir: &Path, config: &Config) -> DbError {
    match recover(dir, config) {
        Ok(_) => panic!("recovery was expected to fail but it returned a usable database"),
        Err(err) => err,
    }
}

fn pager_open_err(path: &Path) -> DbError {
    match Pager::open(path) {
        Ok(_) => panic!("Pager::open was expected to fail"),
        Err(err) => err,
    }
}

fn is_page_corrupted(err: &DbError, label: &str) {
    assert!(
        matches!(err, DbError::PageCorrupted(_)),
        "{label}: expected PageCorrupted, got {err:?}"
    );
}

fn is_wal_corrupted(err: &DbError, label: &str) {
    assert!(
        matches!(err, DbError::WalCorrupted(_)),
        "{label}: expected WalCorrupted, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// 1. 驱逐后的重新读取
// ---------------------------------------------------------------------------

/// 用 QA 自己按冻结格式编码的叶子页,必须能被 `btree::search` 读回;把它从池里
/// 驱逐(写回)后再取回,字节必须与编码时一致(含 page_lsn 与 crc32)。
#[test]
fn qa_encoded_leaf_page_survives_eviction_and_is_reread_byte_identical() {
    let dir = TempDir::new("qa-leaf-evict");
    let seed = 4242;
    let mut core = Core::create(dir.path(), CAP_PAGES, 1 << 20);

    let cell_count = 45u64;
    let cells: Vec<QaCell> = (0..cell_count)
        .map(|index| QaCell {
            key: key_of(index),
            kind: 0,
            value: payload(seed, index, 64),
        })
        .collect();

    let txn = core.next_txn;
    let mut undo = core.begin();
    let root = core.allocate_page(&mut undo, txn);
    let mut image = [0u8; PAGE_SIZE];
    qa_encode_leaf(&mut image, 0, &cells, 0);
    core.write_frame(root, &image);
    core.root = root;
    core.persist_root(&mut undo, txn);
    let lsn = core.commit(&mut undo);

    // 契约:提交前页像已落 WAL;此刻帧仍是脏的(committed),尚未要求写回数据文件。
    let mut expected = image.clone();
    put_u64(&mut expected, 4, lsn);
    resign(&mut expected);
    let mut stats = ExecStats::default();
    for index in 0..cell_count {
        let found = core.search(index, &mut stats).expect("committed leaf must be searchable");
        assert_eq!(found, cells[index as usize].value, "row {index} mismatch");
    }

    // 驱逐:再分配并提交超过池容量的页,把根页挤出内存。
    fill_committed_leaves(&mut core, CAP_PAGES + 32, 0xA7);
    let before = core.stats();
    assert!(
        before.pages_written > 0,
        "evicting a dirty committed frame must write it back: {before:?}"
    );

    // 重新读取:这次 fetch 必须是一次 miss(帧已不在池中),内容来自磁盘。
    let id = core.root;
    {
        let g = core.guard();
        let hits_before = g.stats().hits;
        let misses_before = g.stats().misses;
        drop(g);
        let mut g = core.guard();
        g.fetch(id).unwrap();
        let after = g.stats();
        assert_eq!(
            after.misses,
            misses_before + 1,
            "the evicted page must be re-read from disk, not served from memory"
        );
        assert_eq!(after.hits, hits_before, "a re-read of an absent frame is not a hit");
        let frame = g.read(id).unwrap().to_vec();
        let durable = raw_data_page(&core.dir().join("data.gdb"), id);
        assert_eq!(
            frame, expected,
            "re-read frame bytes must equal the encoded page image"
        );
        assert_eq!(
            durable, expected,
            "the writeback must be byte-identical, including page_lsn and crc32"
        );
        g.unpin(id);
    }

    // 独立句柄读同一页也必须通过 checksum 校验(完整帧,而非半页)。
    let mut pager = Pager::open(&dir.data()).unwrap();
    let reread = read_page(&mut pager, id);
    assert_eq!(&reread[..], &expected[..], "second handle sees the same bytes");

    // 重读后 btree 仍能逐键命中,并且整树审计与模型一致。
    let mut stats = ExecStats::default();
    for index in 0..cell_count {
        let found = core.search(index, &mut stats).expect("leaf survives eviction");
        assert_eq!(found, cells[index as usize].value, "row {index} after eviction");
    }
    core.flush();
    let audit = audit_dir(dir.path(), core.root);
    let expected_model: BTreeMap<Vec<u8>, Vec<u8>> = cells
        .iter()
        .map(|cell| (cell.key.clone(), cell.value.clone()))
        .collect();
    audit_matches_model(&audit, &expected_model);
}

/// 提交超过池容量的真实 B+Tree(分裂/换根/多层),验证 clock 驱逐后每次读都来自
/// 磁盘且逐键与内存模型一致;并验证缓冲池命中率不低于 R02 的 60% 口径。
#[test]
fn large_tree_stays_correct_after_clock_eviction_and_rereads_from_disk() {
    let dir = TempDir::new("evict-tree");
    let seed = 20_269_991;
    let rows: Vec<(u64, usize)> = (0..900u64).map(|row| (row, 1000)).collect();
    let mut core = Core::create(dir.path(), CAP_PAGES, 1 << 20);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    for chunk in rows.chunks(15) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }

    let stats = core.stats();
    assert!(
        stats.pages_written > 0,
        "a 900 x 1 KiB tree exceeds {CAP_PAGES} frames, so eviction must have written pages back: {stats:?}"
    );
    assert!(
        core.page_count() > CAP_PAGES as u64,
        "the tree must actually exceed the pool capacity to test eviction"
    );

    // 逐键重读:全部键都要命中模型,且必须有相当比例的读来自磁盘。
    core.reset_stats();
    let mut exec = ExecStats::default();
    for (row, _) in &rows {
        let found = core.search(*row, &mut exec).unwrap_or_else(|| panic!("row {row} lost"));
        assert_eq!(
            found,
            model[&key_of(*row)],
            "row {row} read back different bytes after eviction"
        );
    }
    let after = core.stats();
    assert!(
        after.misses > 100,
        "re-reading a tree larger than the pool must go through the pager: {after:?}"
    );
    let total = after.hits + after.misses;
    let rate = after.hits as f64 / total as f64;
    assert!(
        rate >= 0.60,
        "R02: buffer pool hit ratio must stay >= 60% with a warm working set, got {rate:.3} ({after:?})"
    );

    // 落盘完整性:flush 之后整树审计与模型逐键相等。
    core.flush();
    let audit = audit_dir(dir.path(), core.root);
    audit_matches_model(&audit, &model);
    assert!(
        audit.internals.len() >= 2,
        "900 x 1 KiB rows must have produced a multi-level tree, got {:?}",
        audit.internals.len()
    );
}

// ---------------------------------------------------------------------------
// 2. no-steal:未提交帧既不写回也不能被驱逐
// ---------------------------------------------------------------------------

/// WAL 契约第 5 节:不得提前写未提交脏页(dirty-before-write)。未提交事务超过
/// 池容量时必须给出有界的 ResourceLimit(而不是死锁/静默覆盖),回滚后已提交数据
/// 完全可用,且数据文件字节不变;回滚后可以继续提交。
#[test]
fn uncommitted_pages_are_never_written_back_and_oversized_txns_are_bounded() {
    let dir = TempDir::new("no-steal");
    let seed = 777;
    let mut core = Core::create(dir.path(), CAP_PAGES, 1 << 20);
    let committed: Vec<(u64, usize)> = (0..60u64).map(|row| (row, 64)).collect();
    core.insert_batch(&committed, seed);
    core.flush();
    let durable_before = fs::read(dir.data()).unwrap();
    let root_before = core.root;

    // 单个未提交事务,写入量远超缓冲池容量。
    let txn = core.next_txn;
    let mut undo = core.begin();
    let mut stats = ExecStats::default();
    let mut oversized = None;
    {
        let pool = core.pool.clone();
        let mut g = pool.lock().unwrap();
        for row in 60u64..4_000 {
            let value = payload(seed, row, 1000);
            if let Err(err) = btree_insert(
                &mut g,
                &mut core.root,
                &key_of(row),
                &value,
                txn,
                &mut undo,
                &mut stats,
            ) {
                oversized = Some(err);
                break;
            }
        }
    }
    let err = oversized.expect("a transaction larger than the pool must fail with a bounded error");
    assert!(
        matches!(err, DbError::ResourceLimit(_)),
        "expected ResourceLimit for an unbounded workset, got {err:?}"
    );

    // no-steal:数据文件里已存在页的字节必须完全不变(未提交像不得越过池)。
    let durable_mid = fs::read(dir.data()).unwrap();
    assert!(
        durable_mid.len() >= durable_before.len(),
        "allocate_page may only append pages beyond the durable high-water mark"
    );
    assert_eq!(
        &durable_mid[..durable_before.len()],
        &durable_before[..],
        "no uncommitted page image may reach pages that were already durable"
    );
    assert!(
        durable_mid[durable_before.len()..].iter().all(|byte| *byte == 0),
        "pages appended by an uncommitted transaction must stay zero-filled placeholders"
    );

    core.rollback_txn(&mut undo);
    core.root = root_before;

    // 回滚后已提交数据仍然完整可读,并且数据文件回到提交时的高水位。
    assert_eq!(
        fs::read(dir.data()).unwrap(),
        durable_before,
        "rollback must truncate the uncommitted append and leave committed bytes untouched"
    );
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut stats = ExecStats::default();
    for (row, len) in &committed {
        let found = core.search(*row, &mut stats).unwrap_or_else(|| panic!("row {row} lost after rollback"));
        assert_eq!(found, payload(seed, *row, *len), "row {row} body changed by rollback");
        model.insert(key_of(*row), found);
    }
    let pool = core.guard();
    assert!(
        pool.dirty_of(txn).is_empty(),
        "rollback must clear the aborted transaction's ownership"
    );
    drop(pool);

    // 回滚后可以继续正常提交,并且重启后看到的就是这些提交。
    let more: Vec<(u64, usize)> = (60..90u64).map(|row| (row, 64)).collect();
    for (row, len) in &more {
        model.insert(key_of(*row), payload(seed, *row, *len));
    }
    core.insert_batch(&more, seed);
    core.flush();
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);

    let outcome = recover(dir.path(), &config_for(1 << 20)).unwrap();
    let mut core = Core::attach(dir.path(), 1 << 20, outcome);
    assert_eq!(
        core.range_rows(None, None).len(),
        90,
        "only committed rows may survive recovery"
    );
    let mut stats = ExecStats::default();
    for (key, value) in model.iter() {
        let root = core.root;
        let mut g = core.guard();
        let found = btree_search(&mut g, root, key, &mut stats).unwrap();
        assert_eq!(
            found.as_deref(),
            Some(value.as_slice()),
            "row {} after restart",
            row_of_key(key)
        );
    }
}

/// 提交若干只属于 QA 的叶子页,用来把目标帧挤出时钟淘汰的驻留集。
fn fill_committed_leaves(core: &mut Core, count: usize, tag: u8) {
    for index in 0..count {
        let txn = core.next_txn;
        let mut undo = core.begin();
        let id = core.allocate_page(&mut undo, txn);
        let cells = vec![QaCell {
            key: vec![0x03, tag, index as u8, (index >> 8) as u8, 0, 0, 0, 0, 0],
            kind: 0,
            value: vec![tag; 48],
        }];
        let mut image = [0u8; PAGE_SIZE];
        qa_encode_leaf(&mut image, 0, &cells, 0);
        core.write_frame(id, &image);
        core.commit(&mut undo);
    }
}

// ---------------------------------------------------------------------------
// 3. B+Tree 重启一致性
// ---------------------------------------------------------------------------

/// 只有 WAL、检查点前的重启:恢复必须完全靠重放把内存态搬到磁盘,重启后
/// 逐行(含溢出链)与内存模型一致,并且能继续写入。
#[test]
fn restart_replays_wal_commits_and_keeps_the_btree_identical_to_the_model() {
    let dir = TempDir::new("restart-wal-only");
    let seed = 987_654_321;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    // 阶段 A:乱序插入,包含会走溢出链的长行(> MAX_INLINE_ROW)。
    let mut rng = Rng::new(seed);
    let mut ordered: Vec<u64> = (0..240u64).collect();
    for index in (1..ordered.len()).rev() {
        let swap = rng.below(index + 1);
        ordered.swap(index, swap);
    }
    let mut staged: Vec<(u64, usize)> = Vec::new();
    for row in ordered {
        let len = if row % 11 == 0 { 300 } else { 64 };
        staged.push((row, len));
    }
    for chunk in staged.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }

    // 阶段 B:覆盖写(短 -> 长,改变 value_kind)与删除。
    let overwritten: Vec<(u64, usize)> = vec![(5, 600), (17, 600), (33, 20)];
    for chunk in [overwritten.as_slice()] {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    let removed: Vec<u64> = vec![3, 4, 100, 101, 102, 239];
    for row in &removed {
        model.remove(&key_of(*row));
    }
    core.delete_batch(&removed);

    // 重启前:没有任何检查点,数据文件必须还停留在创建时的 meta(no-steal 前提:
    // 只有 WAL 里有这些提交,重放是唯一恢复途径)。
    let pool_root_before = core.pool_meta().catalog_root;
    assert_eq!(pool_root_before, core.root, "the in-pool meta must already carry the root");
    let meta_before = core.durable_meta();
    assert_eq!(meta_before.last_checkpoint_lsn, 0, "no checkpoint has run yet");
    assert_eq!(
        meta_before.catalog_root, 0,
        "without a checkpoint data.gdb must still hold the create-time catalog_root"
    );
    assert_eq!(
        meta_before.total_pages, 1,
        "without a checkpoint data.gdb must still hold the create-time total_pages"
    );
    let expected_lsn = core.next_lsn;
    let expected_txn = core.next_txn;
    let wal_bytes_before = core.wal.total_bytes();
    assert!(wal_bytes_before > 0, "committed transactions must be in the WAL");

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    assert_eq!(outcome.next_lsn, expected_lsn, "recovery must report the next lsn");
    assert_eq!(outcome.next_txn_id, expected_txn, "recovery must report the next txn id");
    let mut core = Core::attach(dir.path(), segment, outcome);
    assert_eq!(
        core.root, pool_root_before,
        "WAL replay must restore the published B+Tree root"
    );

    // 重启后:池内树与磁盘树都必须逐行等于模型(含溢出与覆盖写)。
    let scanned = core.range_rows(None, None);
    let expected_rows: Vec<(u64, Vec<u8>)> = model
        .iter()
        .map(|(key, value)| (row_of_key(key), value.clone()))
        .collect();
    assert_eq!(scanned, expected_rows, "full range scan after restart");
    core.flush();
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);

    // 溢出链独立复核:长行必须仍是 kind=1 + 完整链。
    for (row, len) in overwritten.iter().filter(|(_, len)| *len > MAX_INLINE_ROW as usize) {
        let value = core.search(*row, &mut ExecStats::default()).unwrap();
        assert_eq!(value.len(), *len, "overflow row {row} lost bytes");
        assert_eq!(value, payload(seed, *row, *len));
    }
    for row in &removed {
        assert!(core.search(*row, &mut ExecStats::default()).is_none(), "deleted row {row} reappeared");
    }

    // 重启后必须能继续写,并再次通过恢复。
    let more: Vec<(u64, usize)> = (1000..1040u64).map(|row| (row, 64)).collect();
    for (row, len) in &more {
        model.insert(key_of(*row), payload(seed, *row, *len));
    }
    core.insert_batch(&more, seed);
    drop(core);

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    assert_eq!(core.range_rows(None, None), expected_rows_iter(&model).collect::<Vec<_>>());
}

fn expected_rows_iter(model: &BTreeMap<Vec<u8>, Vec<u8>>) -> impl Iterator<Item = (u64, Vec<u8>)> {
    model.iter().map(|(key, value)| (row_of_key(key), value.clone()))
}

/// 检查点之后又有新提交,然后重启:已发布页来自数据文件,尾巴来自 WAL。
#[test]
fn restart_combines_the_published_checkpoint_with_the_wal_tail() {
    let dir = TempDir::new("restart-ckpt-tail");
    let seed = 5150;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    let base: Vec<(u64, usize)> = (0..120u64).map(|row| (row, 64)).collect();
    for chunk in base.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    let checkpoint_lsn = core.durable_meta().last_checkpoint_lsn;
    assert!(checkpoint_lsn >= 1, "the checkpoint must publish its anchor");
    let data_after_checkpoint = fs::read(dir.data()).unwrap();

    // 检查点之后的尾巴:插入 + 删除。
    let tail: Vec<(u64, usize)> = (120..180u64).map(|row| (row, 64)).collect();
    for chunk in tail.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    let removed: Vec<u64> = (0..10u64).collect();
    for row in &removed {
        model.remove(&key_of(*row));
    }
    core.delete_batch(&removed);

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    let scanned = core.range_rows(None, None);
    assert_eq!(scanned, expected_rows_iter(&model).collect::<Vec<_>>());
    assert_eq!(
        core.durable_meta().last_checkpoint_lsn,
        checkpoint_lsn,
        "recovery must not move the published checkpoint anchor"
    );

    // 检查点确实把当时的页发布了:把 WAL 全部删掉也只能丢尾巴,不丢检查点前的页。
    let shadow = TempDir::new("restart-ckpt-tail-noWAL");
    fs::write(shadow.data(), &data_after_checkpoint).unwrap();
    let mut pager = Pager::open(&shadow.data()).unwrap();
    let meta = pager.read_meta().unwrap();
    assert_eq!(meta.last_checkpoint_lsn, checkpoint_lsn);
    let audit = audit_pages(&mut pager, meta.catalog_root);
    for (row, len) in &base {
        let found = audit
            .entries
            .iter()
            .find(|(key, _)| *key == key_of(*row))
            .unwrap_or_else(|| panic!("checkpoint-only restart lost row {row}"))
            .1
            .clone();
        assert_eq!(found, payload(seed, *row, *len), "checkpoint-only restart changed row {row}");
    }
    for row in &removed {
        // 这些行在检查点时仍然存在,删除只发生在尾巴上。
        assert!(
            audit.entries.iter().any(|(key, _)| *key == key_of(*row)),
            "row {row} must still be present in the published checkpoint"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. 检查点:发布 / 旧段回收 / 页重用
// ---------------------------------------------------------------------------

/// 检查点四阶段必须把当时全部已提交状态发布到数据文件(删掉 WAL 也能重启),
/// 发布 meta 锚点,并只回收被覆盖的旧段且不留序号空洞(R03)。
#[test]
fn checkpoint_publishes_the_tree_and_reclaims_covered_segments() {
    let dir = TempDir::new("ckpt-publish");
    let seed = 31_337;
    let segment = 8 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let rows: Vec<(u64, usize)> = (0..160u64).map(|row| (row, 64)).collect();
    for chunk in rows.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    let last_lsn = core.next_lsn - 1;
    let segments_before = segment_seqs(dir.path());
    assert!(
        segments_before.len() >= 3,
        "160 rows must span several wal segments to test reclamation: {segments_before:?}"
    );

    core.checkpoint().unwrap();
    let meta = core.durable_meta();
    assert_eq!(
        meta.last_checkpoint_lsn, last_lsn,
        "phase B/C must publish the last committed lsn as the anchor"
    );
    assert_eq!(meta.catalog_root, core.root, "the published root must be the live root");
    assert_eq!(
        meta.total_pages,
        core.page_count(),
        "at a checkpoint meta.total_pages must match the data file length"
    );

    // 发布完整性:整树审计只读 data.gdb,完全不碰 WAL。
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);

    // 旧段回收:被覆盖的段必须删除,序号连续,边界检查点记录仍在 WAL 里。
    let segments_after = segment_seqs(dir.path());
    assert!(
        segments_after.len() < segments_before.len(),
        "phase D must reclaim covered segments: before {segments_before:?}, after {segments_after:?}"
    );
    assert_no_segment_gap(dir.path());
    let scanned = WalV1::scan(dir.path()).unwrap();
    assert!(
        scanned
            .records
            .iter()
            .any(|record| matches!(record, Record::Checkpoint(c) if c.checkpoint_lsn == last_lsn)),
        "the boundary checkpoint record must survive reclamation"
    );

    // 删掉整个 WAL 后,只靠 data.gdb 也必须能重启到检查点状态。
    let shadow = TempDir::new("ckpt-publish-noWAL");
    fs::write(shadow.data(), fs::read(dir.data()).unwrap()).unwrap();
    let outcome = recover(shadow.path(), &config_for(segment)).unwrap();
    let mut shadow_core = Core::attach(shadow.path(), segment, outcome);
    assert_eq!(
        shadow_core.range_rows(None, None),
        expected_rows_iter(&model).collect::<Vec<_>>(),
        "a checkpoint must be self-contained without any WAL"
    );
    assert_eq!(shadow_core.durable_meta().last_checkpoint_lsn, last_lsn);
    drop(shadow_core);

    // 原目录重启:检查点之后的新提交继续叠加,数据不丢。
    drop(core);
    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    let more: Vec<(u64, usize)> = (160..200u64).map(|row| (row, 96)).collect();
    for (row, len) in &more {
        model.insert(key_of(*row), payload(seed, *row, *len));
    }
    core.insert_batch(&more, seed);
    let removed: Vec<u64> = vec![0, 1, 2];
    for row in &removed {
        model.remove(&key_of(*row));
    }
    core.delete_batch(&removed);
    core.checkpoint().unwrap();
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);
    assert_eq!(
        core.durable_meta().last_checkpoint_lsn,
        core.next_lsn - 1,
        "the second checkpoint must move the anchor forward"
    );
}

/// 反复检查点:段序号必须连续、每次检查点都可独立重启,不得因回收而破坏 WAL。
#[test]
fn repeated_checkpoints_keep_recovery_possible_every_round() {
    let dir = TempDir::new("ckpt-repeat");
    let seed = 4_242_242;
    let segment = 8 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    for round in 0..5u64 {
        let rows: Vec<(u64, usize)> = ((round * 40)..(round * 40 + 40))
            .map(|row| (row, 64))
            .collect();
        for chunk in rows.chunks(20) {
            for (row, len) in chunk {
                model.insert(key_of(*row), payload(seed, *row, *len));
            }
            core.insert_batch(chunk, seed);
        }
        core.checkpoint()
            .unwrap_or_else(|err| panic!("checkpoint round {round} failed: {err}"));
        assert_no_segment_gap(dir.path());
        let meta = core.durable_meta();
        assert_eq!(meta.last_checkpoint_lsn, core.next_lsn - 1, "round {round} anchor");
        audit_matches_model(&audit_dir(dir.path(), core.root), &model);
        // 每轮都必须能真的从这个目录重启。
        let outcome = recover(dir.path(), &config_for(segment)).unwrap();
        let mut probe = Core::attach(dir.path(), segment, outcome);
        assert_eq!(
            probe.range_rows(None, None),
            expected_rows_iter(&model).collect::<Vec<_>>(),
            "restart after checkpoint round {round}"
        );
        drop(probe);
    }
}

/// 删除释放的页必须经 freelist 复用,重启后文件不再无界增长(R03 回收口径)。
#[test]
fn freed_pages_are_reused_across_restarts_instead_of_growing_the_file() {
    let dir = TempDir::new("freelist-reuse");
    let seed = 60_606;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let rows: Vec<(u64, usize)> = (0..240u64).map(|row| (row, 1000)).collect();
    for chunk in rows.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    let pages_after_build = core.durable_meta().total_pages;
    let tree = audit_dir(dir.path(), core.root);
    // 240 行 x 1 KiB ≈ 每叶 3 格,分裂半满也应有 >=40 个叶子可回收。
    assert!(
        tree.leaves.len() >= 40,
        "the fixture tree must hold enough leaves to test reuse, got {:?}",
        tree.leaves.len()
    );

    // 删空整棵树:非根叶子必须进入 freelist。
    let all: Vec<u64> = (0..240u64).collect();
    for chunk in all.chunks(40) {
        for row in chunk {
            model.remove(&key_of(*row));
        }
        core.delete_batch(chunk);
    }
    let freed = core.pool_meta().freelist_count;
    assert!(
        freed >= 20,
        "deleting every row must return the tree's leaves to the freelist, got {freed}"
    );
    core.flush();
    core.checkpoint().unwrap();
    let mut pager = Pager::open(&dir.data()).unwrap();
    let meta = pager.read_meta().unwrap();
    let free_pages = walk_freelist(&mut pager, &meta);
    assert_eq!(
        free_pages.len(),
        meta.freelist_count as usize,
        "the published freelist must be walkable end to end"
    );
    drop(pager);

    // 重新插入同样多的行:必须复用 freelist,而不是将文件无界撑大。
    let mut core = {
        let outcome = recover(dir.path(), &config_for(segment)).unwrap();
        Core::attach(dir.path(), segment, outcome)
    };
    assert_eq!(core.range_rows(None, None), Vec::<(u64, Vec<u8>)>::new(), "the tree must be empty");
    for chunk in rows.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed + 1, *row, *len));
        }
        core.insert_batch(chunk, seed + 1);
    }
    core.checkpoint().unwrap();
    let pages_after_reuse = core.durable_meta().total_pages;
    assert!(
        pages_after_reuse <= pages_after_build,
        "re-inserting the same row count must reuse freed pages: {pages_after_build} -> {pages_after_reuse}"
    );
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);
    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    assert_eq!(
        core.range_rows(None, None),
        expected_rows_iter(&model).collect::<Vec<_>>(),
        "rows re-inserted into reused pages must survive a restart"
    );
}

/// `free_tree` (DROP TABLE 的内核动作) + meta.catalog_root 归零必须能重启,
/// 且整棵树的页都回到 freelist。
#[test]
fn free_tree_returns_every_page_to_the_freelist_across_restart() {
    let dir = TempDir::new("free-tree");
    let seed = 12_345;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let rows: Vec<(u64, usize)> = (0..120u64).map(|row| (row, 1000)).collect();
    for chunk in rows.chunks(20) {
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    let before = audit_dir(dir.path(), core.root);
    assert!(
        before.pages() >= 3,
        "fixture must build a real tree, got {} pages: {before:?}",
        before.pages()
    );
    let mut tree_pages: Vec<PageId> = before.leaves.clone();
    tree_pages.extend(before.internals.iter().copied());
    tree_pages.extend(before.overflow.iter().copied());
    tree_pages.sort_unstable();
    tree_pages.dedup();
    assert_eq!(
        tree_pages.len(),
        before.pages(),
        "the audit must list every page the tree occupies"
    );

    // DROP:释放整棵树并把根置 0(btree.md 第 1 节)。
    let txn = core.next_txn;
    let mut undo = core.begin();
    {
        let pool = core.pool.clone();
        let mut g = pool.lock().unwrap();
        let mut stats = ExecStats::default();
        btree_free_tree(&mut g, core.root, txn, &mut undo, &mut stats).unwrap();
    }
    core.root = 0;
    core.persist_root(&mut undo, txn);
    core.commit(&mut undo);
    core.checkpoint().unwrap();

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    assert_eq!(core.root, 0, "catalog_root must be published as 0 after free_tree");
    assert_eq!(core.range_rows(None, None), Vec::<(u64, Vec<u8>)>::new(), "a dropped tree reads back empty");
    let mut pager = Pager::open(&dir.data()).unwrap();
    let meta = pager.read_meta().unwrap();
    let free_pages: Vec<PageId> = walk_freelist(&mut pager, &meta);
    for page in &tree_pages {
        assert!(
            free_pages.contains(page),
            "page {page} of the dropped tree must be on the freelist, got {free_pages:?}"
        );
    }
    let (leaf, internal, free, overflow) = count_page_types(dir.path(), meta.total_pages);
    assert_eq!((leaf, internal, overflow), (0, 0, 0), "no live tree pages may remain");
    assert_eq!(free, free_pages.len());
    drop(pager);

    // 释放后的页必须可被新表重用。
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let rebuild: Vec<(u64, usize)> = (0..120u64).map(|row| (row, 1000)).collect();
    for chunk in rebuild.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);
}

// ---------------------------------------------------------------------------
// 5. 完整帧 / 页损坏与 WAL 损坏
// ---------------------------------------------------------------------------

fn build_checkpointed_fixture(
    name: &str,
    seed: u64,
    rows: usize,
    value_len: usize,
    segment: u64,
) -> (TempDir, Core, BTreeMap<Vec<u8>, Vec<u8>>) {
    let dir = TempDir::new(name);
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let plan: Vec<(u64, usize)> = (0..rows as u64).map(|row| (row, value_len)).collect();
    for chunk in plan.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    (dir, core, model)
}

/// 整页被覆写(完整帧损坏)且没有 WAL 可以补齐时:读页必须报 PageCorrupted,
/// 重启后任何触达该页的查询也必须显式失败,绝不静默返回损坏数据。
#[test]
fn an_overwritten_data_page_fails_loudly_instead_of_serving_garbage() {
    let seed = 80_080;
    let segment = 8 * 1024;
    let (dir, core, model) = build_checkpointed_fixture("corrupt-page", seed, 160, 64, segment);
    let tree = audit_dir(dir.path(), core.root);
    assert!(tree.leaves.len() >= 3, "fixture needs several leaves: {tree:?}");
    let bad = tree.leaves[1];
    let slot = tree
        .leaf_first_key
        .iter()
        .position(|(id, _)| *id == bad)
        .expect("the audit must record every leaf");
    let lower = tree.leaf_first_key[slot].1.clone();
    let upper = tree
        .leaf_first_key
        .get(slot + 1)
        .map(|(_, key)| key.clone())
        .unwrap_or_else(|| vec![0xFF; 12]);
    let bad_rows: Vec<u64> = model.range(lower.clone()..upper.clone()).map(|(key, _)| row_of_key(key)).collect();
    assert!(!bad_rows.is_empty(), "the damaged leaf {bad} must hold rows");

    // 检查点已发布、段已回收:把 WAL 清空,让损坏无重放可补。
    for seq in segment_seqs(dir.path()) {
        fs::remove_file(dir.wal_dir().join(format!("wal-{seq:06}.log"))).unwrap();
    }

    // 整帧覆写:类型字节也一起变成垃圾。
    write_raw_data_page(&dir.data(), bad, &vec![0xE7; PAGE_SIZE]);

    // 1) pager 层:read_page 必须校验 checksum 并拒绝。
    let mut pager = Pager::open(&dir.data()).unwrap();
    let mut buffer = [0u8; PAGE_SIZE];
    let err = pager
        .read_page(bad, &mut buffer)
        .expect_err("an overwritten frame must not read back as a valid page");
    is_page_corrupted(&err, "Pager::read_page on a fully overwritten page");

    // 2) 全文件扫描:有且只有这一页损坏(证明损坏定位精确)。
    let meta = pager.read_meta().unwrap();
    let mut broken = Vec::new();
    for id in 1..meta.total_pages as PageId {
        if let Err(err) = pager.read_page(id, &mut buffer) {
            is_page_corrupted(&err, "page scan");
            broken.push(id);
        }
    }
    assert_eq!(broken, vec![bad], "exactly the overwritten page must be rejected");

    // 3) 重启:没有可重放的 WAL,恢复本身可以成功(只读 meta),但触达损坏页的
    //     查询必须显式失败,不得返回行、不得返回 None。
    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core_after = Core::attach(dir.path(), segment, outcome);
    assert_eq!(core_after.root, core.root, "root must still come from the published meta");
    let err = core_after
        .search_result(bad_rows[0])
        .expect_err("a search crossing the damaged page must fail");
    is_page_corrupted(&err, "btree::search across a damaged leaf");
    let err = try_range_rows(&core_after.pool(), core_after.root)
        .expect_err("a full scan crossing the damaged page must fail");
    is_page_corrupted(&err, "btree::range across a damaged leaf");

    // 4) 独立 pager 句柄同样拒绝(损坏不是某个句柄的偶发状态)。
    let mut other = Pager::open(&dir.data()).unwrap();
    assert!(matches!(
        other.read_page(bad, &mut buffer),
        Err(DbError::PageCorrupted(_))
    ));
    drop(core);
}

/// 单字节翻转(位翻转式损坏)也必须被 checksum 抓到。
#[test]
fn a_single_bit_flip_inside_a_page_is_detected_by_the_page_checksum() {
    let seed = 606;
    let segment = 8 * 1024;
    let (dir, core, model) = build_checkpointed_fixture("corrupt-bit", seed, 120, 64, segment);
    let tree = audit_dir(dir.path(), core.root);
    let target = *tree.leaves.last().unwrap();
    let mut page = read_page_at(&dir.data(), target);
    let row = row_of_key(&tree.leaf_first_key.last().unwrap().1);
    // 翻转载荷中间的一个位:长度、类型都不变,只有 crc32 能发现。
    page[2048] ^= 0x01;
    fs::write(dir.data(), splice(&fs::read(dir.data()).unwrap(), target, &page)).unwrap();

    let mut pager = Pager::open(&dir.data()).unwrap();
    let mut buffer = [0u8; PAGE_SIZE];
    let err = pager
        .read_page(target, &mut buffer)
        .expect_err("a one-bit flip must fail the page checksum");
    is_page_corrupted(&err, "single bit flip");

    // 该页还在 WAL 尾巴里吗?这里已检查点且段已回收,所以只能失败,不能静默。
    for seq in segment_seqs(dir.path()) {
        fs::remove_file(dir.wal_dir().join(format!("wal-{seq:06}.log"))).unwrap();
    }
    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut probe = Core::attach(dir.path(), segment, outcome);
    let err = probe
        .search_result(row)
        .expect_err("silent repair of an unreplayable page is not allowed");
    is_page_corrupted(&err, "search after an unreplayable bit flip");
    let _ = model;
    let _ = core.root;
}

/// meta 页(page 0)损坏:重启必须显式失败,不得重建空库,也不得改动任何文件。
#[test]
fn a_corrupted_meta_page_blocks_restart_without_rewriting_any_file() {
    let seed = 99;
    let segment = 8 * 1024;
    let (dir, core, _model) = build_checkpointed_fixture("corrupt-meta", seed, 100, 64, segment);
    let data_before = fs::read(dir.data()).unwrap();
    let wal_before: Vec<(u64, Vec<u8>)> = segment_seqs(dir.path())
        .into_iter()
        .map(|seq| (seq, read_segment(dir.path(), seq)))
        .collect();
    assert!(!wal_before.is_empty(), "the fixture must still have wal segments");

    // 整帧覆写 page 0(magic/checksum 一起坏)。
    let mut garbage = data_before.clone();
    garbage[..PAGE_SIZE].fill(0x5A);
    fs::write(dir.data(), &garbage).unwrap();

    let err = pager_open_err(&dir.data());
    is_page_corrupted(&err, "Pager::open with a destroyed meta page");

    let err = recover_err(dir.path(), &config_for(segment));
    is_page_corrupted(&err, "recover with a destroyed meta page");

    // 恢复第 1 步只读:文件字节必须完全不变(不得把"修不好"变成"清空")。
    assert_eq!(
        fs::read(dir.data()).unwrap(),
        garbage[..data_before.len()].to_vec(),
        "recovery must not rewrite a database it cannot validate"
    );
    let wal_after: Vec<(u64, Vec<u8>)> = segment_seqs(dir.path())
        .into_iter()
        .map(|seq| (seq, read_segment(dir.path(), seq)))
        .collect();
    assert_eq!(wal_after, wal_before, "recovery must not touch wal segment bytes");

    // 单字节翻转的 meta 也必须失败(而不是只看 magic)。
    let mut mild = data_before.clone();
    mild[30] ^= 0x08;
    fs::write(dir.data(), &mild).unwrap();
    let err = recover_err(dir.path(), &config_for(segment));
    is_page_corrupted(&err, "recover with a single flipped meta byte");
    assert_eq!(fs::read(dir.data()).unwrap(), mild, "meta bytes must be left as found");
    drop(core);
}

/// WAL 尾巴断裂(记录写到一半):只能丢这未确认的一笔,已提交数据全部保留,
/// 并且文件要落到最后一条完整记录的边界。
#[test]
fn a_torn_wal_tail_is_cut_at_the_record_boundary_and_only_the_unacked_commit_is_lost() {
    let dir = TempDir::new("wal-torn-tail");
    let seed = 246;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let batches: Vec<Vec<(u64, usize)>> = (0..6u64)
        .map(|batch| (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect())
        .collect();
    for batch in &batches {
        for (row, len) in batch {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(batch, seed);
    }
    let lost_lsn = core.next_lsn - 1;
    let lost_txn = core.next_txn - 1;
    let lost_rows: Vec<u64> = batches.last().unwrap().iter().map(|(row, _)| *row).collect();
    drop(core);

    let last_seq = *segment_seqs(dir.path()).last().unwrap();
    let bytes = read_segment(dir.path(), last_seq);
    let (start, len) = last_record_bounds(&bytes);
    assert!(len > 100, "the last commit record must be substantial");
    // 只写了一半记录就掉电:尾部残字节不足一条记录。
    fs::write(
        dir.path().join("wal").join(format!("wal-{last_seq:06}.log")),
        &bytes[..start + len / 2],
    )
    .unwrap();

    let scanned = WalV1::scan(dir.path()).unwrap();
    assert!(
        scanned.truncated_bytes > 0,
        "a torn tail must be reported as truncation"
    );
    assert_eq!(
        scanned.records.len(),
        batches.len() - 1,
        "only the torn record may be dropped"
    );
    assert_eq!(
        read_segment(dir.path(), last_seq).len(),
        start,
        "the segment must be cut back to the last complete record boundary"
    );

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    assert_eq!(outcome.next_lsn, lost_lsn, "the lsn counter must rewind to the lost commit");
    assert_eq!(
        outcome.next_txn_id, lost_txn,
        "the aborted txn id may be reused after losing its record"
    );
    let mut core = Core::attach(dir.path(), segment, outcome);
    let mut expected: BTreeMap<Vec<u8>, Vec<u8>> = model.clone();
    for row in &lost_rows {
        expected.remove(&key_of(*row));
        assert!(
            core.search(*row, &mut ExecStats::default()).is_none(),
            "row {row} of the unacked commit must not be visible"
        );
    }
    assert_eq!(
        core.range_rows(None, None),
        expected_rows_iter(&expected).collect::<Vec<_>>(),
        "every committed row before the torn record must survive"
    );
    core.flush();
    audit_matches_model(&audit_dir(dir.path(), core.root), &expected);

    // 截尾后仍可继续写并再次恢复。
    let next: Vec<(u64, usize)> = (500..520u64).map(|row| (row, 64)).collect();
    for (row, len) in &next {
        expected.insert(key_of(*row), payload(seed, *row, *len));
    }
    core.insert_batch(&next, seed);
    drop(core);
    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    let mut core = Core::attach(dir.path(), segment, outcome);
    assert_eq!(
        core.range_rows(None, None),
        expected_rows_iter(&expected).collect::<Vec<_>>(),
        "writes after a torn tail must persist"
    );
}

/// 记录头部长度字段被改坏:必须报 WalCorrupted,不得当成"尾巴断了"悄悄截掉,
/// 也不得改动 WAL 文件。
#[test]
fn a_damaged_record_length_is_not_disguised_as_a_torn_tail() {
    let dir = TempDir::new("wal-len");
    let seed = 1357;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    for batch in 0..5u64 {
        let rows: Vec<(u64, usize)> = (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect();
        for (row, len) in &rows {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(&rows, seed);
    }
    drop(core);

    let last_seq = *segment_seqs(dir.path()).last().unwrap();
    let mut bytes = read_segment(dir.path(), last_seq);
    let (start, len) = last_record_bounds(&bytes);
    // 把 record_len 改大:payload_len 交叉校验必须把它抓住。
    put_u32(&mut bytes, start, (len + 4_096) as u32);
    let record = &mut bytes[start..start + len];
    resign_record(record);
    write_segment(dir.path(), last_seq, &bytes);
    let wal_len_after_edit = read_segment(dir.path(), last_seq).len();

    let err = WalV1::scan(dir.path()).expect_err("an inconsistent record_len must be rejected");
    is_wal_corrupted(&err, "damaged record_len in the last record");
    assert_eq!(
        read_segment(dir.path(), last_seq).len(),
        wal_len_after_edit,
        "a structurally damaged record must not be truncated away"
    );

    let err = recover_err(dir.path(), &config_for(segment));
    is_wal_corrupted(&err, "recover with a damaged record_len");
    assert_eq!(model.len(), 100, "the model itself is unaffected");
}

/// 中间记录 magic 损坏:必须是 WalCorrupted,而不是把后面的记录全部丢弃。
#[test]
fn a_corrupted_magic_in_an_earlier_record_is_fatal_not_truncation() {
    let dir = TempDir::new("wal-magic");
    let seed = 2468;
    let segment = 32 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    for batch in 0..8u64 {
        let rows: Vec<(u64, usize)> = (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect();
        core.insert_batch(&rows, seed);
    }
    drop(core);

    let seqs = segment_seqs(dir.path());
    assert!(seqs.len() >= 2, "need several segments: {seqs:?}");
    let target = seqs[0];
    let mut bytes = read_segment(dir.path(), target);
    let (start, len) = last_record_bounds(&bytes);
    assert!(start > 0, "the target segment must hold more than one record");
    // 只破坏这一条记录的 magic 并重算记录校验和:checksum 不再是拦截手段。
    bytes[start + 4] ^= 0xFF;
    resign_record(&mut bytes[start..start + len]);
    write_segment(dir.path(), target, &bytes);

    let err = WalV1::scan(dir.path()).expect_err("bad magic must be rejected");
    is_wal_corrupted(&err, "corrupted magic in a middle record");
    let err = recover_err(dir.path(), &config_for(segment));
    is_wal_corrupted(&err, "recover with a corrupted middle record");
    // 记录仍在原处:不得被"截尾"抹掉后当作正常恢复。
    assert_eq!(read_segment(dir.path(), target).len(), bytes.len());
}

/// 记录本身校验和/结构都合法,但页后像是坏的:恢复必须报 PageCorrupted,
/// 且不得把坏像写到数据文件。
#[test]
fn a_damaged_page_image_in_a_valid_commit_record_is_page_corruption() {
    let dir = TempDir::new("wal-image");
    let seed = 11235;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    for batch in 0..4u64 {
        let rows: Vec<(u64, usize)> = (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect();
        for (row, len) in &rows {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(&rows, seed);
    }
    let last_lsn = core.next_lsn - 1;
    drop(core);

    let last_seq = *segment_seqs(dir.path()).last().unwrap();
    let bytes = read_segment(dir.path(), last_seq);
    let (start, len) = last_record_bounds(&bytes);
    // 通过解码定位最后一条提交里一个非 meta 页像的字节偏移。
    let scanned = WalV1::scan(dir.path()).unwrap();
    let commit = scanned
        .records
        .iter()
        .rev()
        .find_map(|record| match record {
            Record::Commit(commit) if commit.lsn == last_lsn => Some(commit),
            _ => None,
        })
        .expect("the last commit record must decode cleanly");
    let index = commit
        .pages
        .iter()
        .position(|(page_id, _)| *page_id != 0)
        .expect("the commit must carry at least one data page");
    let image_at = WAL_HEADER_LEN + 4 + index * (4 + PAGE_SIZE) + 4;
    assert!(start + image_at + 2_000 < start + len, "image offset inside the record");

    let mut bytes = bytes;
    bytes[start + image_at + 2_000] ^= 0x80;
    resign_record(&mut bytes[start..start + len]);
    write_segment(dir.path(), last_seq, &bytes);

    // 记录级校验仍然通过:说明页像校验是独立的一道关。
    let rescanned = WalV1::scan(dir.path())
        .expect("the record frame stays structurally valid");
    assert_eq!(rescanned.records.len(), scanned.records.len());

    let damaged_page = commit.pages[index].0;
    let before = fs::read(dir.data()).unwrap();
    let err = recover_err(dir.path(), &config_for(segment));
    is_page_corrupted(&err, "commit record with a damaged page image");
    assert!(
        format!("{err}").contains(&damaged_page.to_string()),
        "the error must name the offending page {damaged_page}: {err}"
    );
    let after = fs::read(dir.data()).unwrap();
    assert_eq!(after.len(), before.len(), "recovery must not grow the file");
    assert_ne!(
        raw_data_page(&dir.data(), damaged_page),
        commit.pages[index].1.to_vec(),
        "the damaged image must not be landed as the page content"
    );
}

/// 检查点后的尾巴能把被覆写的页补回来:这是 R04 "断写只可能是半页,重放补齐"
/// 的组件级验证。
#[test]
fn wal_replay_repairs_an_overwritten_page_held_by_a_later_commit() {
    let dir = TempDir::new("wal-repair");
    let seed = 4711;
    let segment = 16 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    let mut model: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let base: Vec<(u64, usize)> = (0..80u64).map(|row| (row, 64)).collect();
    for chunk in base.chunks(20) {
        for (row, len) in chunk {
            model.insert(key_of(*row), payload(seed, *row, *len));
        }
        core.insert_batch(chunk, seed);
    }
    core.checkpoint().unwrap();
    let tree_at_checkpoint = audit_dir(dir.path(), core.root);

    // 检查点之后的提交仍然持有这些页的完整后像。
    let update: Vec<(u64, usize)> = (0..80u64).map(|row| (row, 96)).collect();
    for (row, len) in &update {
        model.insert(key_of(*row), payload(seed + 1, *row, *len));
    }
    core.insert_batch(&update, seed + 1);
    let last_lsn = core.next_lsn - 1;
    // 取尾巴提交里的一个叶子后像:它既在检查点后被写到磁盘,又仍被 WAL 持有。
    let scanned = WalV1::scan(dir.path()).unwrap();
    let commit = scanned
        .records
        .iter()
        .rev()
        .find_map(|record| match record {
            Record::Commit(c) if c.lsn == last_lsn => Some(c),
            _ => None,
        })
        .expect("the tail commit record must exist");
    let (repaired, expected_image) = commit
        .pages
        .iter()
        .find(|(page_id, _)| *page_id != 0)
        .expect("the commit must carry a data page image");
    assert_eq!(expected_image[0], PAGE_LEAF, "the sampled image must be a leaf");
    assert!(
        tree_at_checkpoint.leaves.contains(repaired),
        "page {repaired} must already have been published by the checkpoint"
    );
    let repaired = *repaired;
    let expected_image = expected_image.clone();
    drop(core);

    // 模拟检查点阶段把某一页写成了半页/垃圾页。
    write_raw_data_page(&dir.data(), repaired, &vec![0x3C; PAGE_SIZE]);
    let mut pager = Pager::open(&dir.data()).unwrap();
    let mut buffer = [0u8; PAGE_SIZE];
    assert!(
        pager.read_page(repaired, &mut buffer).is_err(),
        "the fixture must really leave a broken frame behind"
    );
    drop(pager);

    let outcome = recover(dir.path(), &config_for(segment))
        .expect("the wal tail must be able to repair the damaged page");
    let mut core = Core::attach(dir.path(), segment, outcome);
    let mut pager = Pager::open(&dir.data()).unwrap();
    read_page(&mut pager, repaired);
    drop(pager);
    assert_eq!(
        core.range_rows(None, None),
        expected_rows_iter(&model).collect::<Vec<_>>(),
        "replay must present the repaired page's rows"
    );
    audit_matches_model(&audit_dir(dir.path(), core.root), &model);
    assert_eq!(
        raw_data_page(&dir.data(), repaired),
        expected_image.to_vec(),
        "replay must land the whole post-image over the damaged frame {repaired}"
    );
}

fn read_page_at(path: &Path, id: PageId) -> [u8; PAGE_SIZE] {
    let bytes = fs::read(path).unwrap();
    let mut page = [0u8; PAGE_SIZE];
    page.copy_from_slice(&bytes[id as usize * PAGE_SIZE..(id as usize + 1) * PAGE_SIZE]);
    page
}

fn splice(file: &[u8], id: PageId, page: &[u8]) -> Vec<u8> {
    let mut out = file.to_vec();
    let start = id as usize * PAGE_SIZE;
    out[start..start + PAGE_SIZE].copy_from_slice(page);
    out
}

/// 冻结契约 wal-checkpoint.md 第 5 节第 6 步要求恢复完成后
/// `wal.next_lsn = 最大记录 lsn + 1`,此后"反复检查点"必须仍能发布锚点并回收旧段
/// (R03)。重启后的显式检查点必须真的追加 Checkpoint 记录、更新 meta 锚点并回收
/// 被覆盖的旧段。
#[test]
fn checkpoint_after_restart_anchors_the_last_committed_lsn() {
    let dir = TempDir::new("ckpt-after-restart");
    let seed = 1_000;
    let segment = 8 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    for batch in 0..4u64 {
        let rows: Vec<(u64, usize)> = (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect();
        core.insert_batch(&rows, seed);
    }
    let last_lsn = core.next_lsn - 1;
    drop(core);

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    assert_eq!(outcome.next_lsn, last_lsn + 1, "recovery must know the last commit");
    let segments_before = segment_seqs(dir.path());
    let mut core = Core::attach(dir.path(), segment, outcome);

    core.checkpoint()
        .expect("an explicit checkpoint on a restarted database must succeed");

    // 检查点是否真 append 的证明应是日志里出现锚定到 last_lsn 的 Checkpoint
    // 记录,而不是 WAL 字节数增长:第 4 阶段 D 会回收被覆盖的旧段,总字节数
    // 在回收后通常会下降,不能据此反推是否发生了 append。
    let checkpoint_written = WalV1::scan(dir.path())
        .expect("the post-checkpoint wal must remain scannable")
        .records
        .iter()
        .any(|record| {
            matches!(
                record,
                Record::Checkpoint(checkpoint) if checkpoint.checkpoint_lsn == last_lsn
            )
        });
    assert!(
        checkpoint_written,
        "trigger: recover() then run_checkpoint() on a directory holding {last_lsn} \
         committed records. expected (wal-checkpoint.md §5 step 6 + §4 phase B): \
         recovery seeds wal.next_lsn = max record lsn + 1 and the explicit checkpoint \
         appends a Checkpoint record anchored at {last_lsn}; actual: no Checkpoint \
         record for lsn {last_lsn} in the surviving wal"
    );
    assert_eq!(
        core.durable_meta().last_checkpoint_lsn,
        last_lsn,
        "trigger/expected: the restarted database must publish its anchor"
    );
    assert_no_segment_gap(dir.path());
    assert!(
        segment_seqs(dir.path()).len() < segments_before.len(),
        "trigger: checkpoint on a restarted database. expected (R03 + §4 phase D): the segments \
         covered by the new anchor are reclaimed; actual: {segments_before:?} still present"
    );
}

// ---------------------------------------------------------------------------
// 6. 已知缺陷证据(RED,保留给返修,不计入通过项)
// ---------------------------------------------------------------------------

/// 证据测试(RED,根因见 F-1):wal-checkpoint.md 第 5 节第 6 步要求恢复完成后
/// `wal.next_lsn = 最大记录 lsn + 1`;`recover` 只把这个值放进 `Recovered`,
/// `WalV1::open` 依旧从 1 起算,也没有任何公开的写入路径。照
/// transactions.md 第 2 节 `lsn = wal.next_lsn()` 取号的写者,重启后必然写出
/// 比已有记录更小的 lsn,违反第 5 节第 3.e 步"lsn 严格递增":实测追加一条提交后
/// 下一次 `recover` 直接失败
/// (`WalCorrupted("record lsn 1 violates ordering against previous lsn 3")`),
/// 已提交数据变成打不开的库。本测试保留为返修证据,根因断言在前,
/// 后果探针在后(修好根因后两段都应通过)。
#[test]
fn wal_writer_lsn_continues_after_restart() {
    let dir = TempDir::new("wal-lsn-after-restart");
    let seed = 3_333;
    let segment = 8 * 1024;
    let mut core = Core::create(dir.path(), CAP_PAGES, segment);
    for batch in 0..3u64 {
        let rows: Vec<(u64, usize)> = (batch * 20..batch * 20 + 20).map(|row| (row, 64)).collect();
        core.insert_batch(&rows, seed);
    }
    let last_lsn = core.next_lsn - 1;
    drop(core);

    let outcome = recover(dir.path(), &config_for(segment)).unwrap();
    assert_eq!(
        outcome.next_lsn,
        last_lsn + 1,
        "recover must report the lsn after the last durable record"
    );

    // 根因:重新打开的写者句柄不知道自己接在一个非空日志后面。
    let mut reopened = WalV1::open(dir.path(), segment).unwrap();
    assert_eq!(
        reopened.next_lsn(),
        outcome.next_lsn,
        "trigger: reopen the wal writer after recover() on a directory whose last record is lsn {}. \
         expected (wal-checkpoint.md §5 step 6): wal.next_lsn = {}, so the documented \
         `lsn = wal.next_lsn()` keeps the log strictly increasing. actual: WalV1::open reports {} \
         and exposes no way to seed it",
        last_lsn,
        outcome.next_lsn,
        reopened.next_lsn()
    );

    // 后果:取号之后追加一条真实提交,数据库必须仍然打得开。
    let collision = reopened.next_lsn();
    let mut pager = Pager::open(&dir.data()).unwrap();
    let mut image = [0u8; PAGE_SIZE];
    pager.read_page(1, &mut image).unwrap();
    drop(pager);
    put_u64(&mut image, 4, collision);
    resign(&mut image);
    reopened
        .append_commit(&CommitRecord {
            txn_id: outcome.next_txn_id,
            lsn: collision,
            pages: vec![(1, Box::new(image))],
        })
        .unwrap();
    drop(reopened);
    let err = recover(dir.path(), &config_for(segment)).err().map(|e| format!("{e:?}"));
    assert!(
        err.is_none(),
        "trigger: commit one more transaction with the lsn the restarted handle reports \
         ({collision} <= {last_lsn}). expected: the committed state stays readable, or the bad lsn \
         is rejected at append time. actual: {err:?} — the whole database became unopenable"
    );
}

// ---------------------------------------------------------------------------
// 7. 中断/失败路径:子进程在注入边界真实 abort(独立子进程 SIGABRT)
// ---------------------------------------------------------------------------
//
// failpoint 只能 abort 当前进程,所以父进程先用同一套组件把"崩溃前状态"写好
// (若干批提交 + 检查点),再带着 GEEKDB_FAILPOINT 启动子进程重放这条路径:
// 接上恢复结果 → 提交尾巴事务 → 跑检查点。父进程用独立模型断言这一刀切下去
// 之后重启究竟看到什么,并把"数据库必须还能继续写"一并验证。
//
// 边界与契约预期(wal-checkpoint.md 第 2/4/5 节):
//   v1_wal_mid_write           记录写到一半 → 尾部落在记录边界,该提交丢失,
//                              更早的提交一条都不能少
//   v1_wal_after_sync          记录完整且已 fsync 但未返回客户端 → 已提交,
//                              恢复必须重放(不得当成未提交丢弃)
//   v1_pager_mid_flush         检查点 A 阶段半页 → 尾巴 WAL 必须把该页修回整像
//   v1_checkpoint_after_flush  A 完成 B 未做 → 锚点不前移、旧段不回收、数据完整
//   v1_checkpoint_after_publish B 完成 C 未做 → 磁盘 meta 落后一跳,恢复必须
//                              采纳 WAL 里那条 checkpoint 的 meta 后像
//   v1_checkpoint_before_delete C 完成 D 未做 → 锚点已发布、旧段仍在,回收必须
//                              可重入(重启后再跑一次仍能回收)
//
// 注:`v1_pager_mid_flush` / `v1_checkpoint_*` 之外不注入恢复期崩溃;
// `v1_pager_mid_flush` 的父进程状态刻意做到"无待重放记录",让 abort 精确落在
// 检查点 A 阶段的第一次非零页写盘上,而不是落在恢复重放里。

#[cfg(feature = "failpoints")]
mod crash_boundaries {
    use super::*;

    const CHILD: &str = "crash_boundaries::storage_core_crash_child";
    const ENV_DIR: &str = "GEEKDB_V1_CORE_CRASH_DIR";
    const ENV_CASE: &str = "GEEKDB_V1_CORE_CRASH_CASE";
    const ENV_SEED: &str = "GEEKDB_V1_CORE_CRASH_SEED";
    // 每条提交记录都比段大,保证段轮转/回收有真实工作量。
    const SEGMENT: u64 = 8 * 1024;
    const EXTRA_SEED: u64 = 0xE4B0;

    const BOUNDARIES: [&str; 6] = [
        "v1_wal_mid_write",
        "v1_wal_after_sync",
        "v1_pager_mid_flush",
        "v1_checkpoint_after_flush",
        "v1_checkpoint_after_publish",
        "v1_checkpoint_before_delete",
    ];

    /// R04 的固定 seed 纪律:每个边界至少跑 3 个不同数据形态。
    const SEEDS: [u64; 3] = [7, 101, 2024];

    struct Plan {
        pre_batches: usize,
        pre_rows: usize,
        pre_len: usize,
        post_batches: usize,
        tail_rows: usize,
        tail_len: usize,
    }

    fn plan(seed: u64) -> Plan {
        let slot = SEEDS
            .iter()
            .position(|s| *s == seed)
            .expect("only the fixed seeds may be used here") as u64;
        Plan {
            pre_batches: 3 + slot as usize,
            pre_rows: 40 + 20 * slot as usize,
            pre_len: 32 + 8 * slot as usize,
            post_batches: 2 + slot as usize,
            tail_rows: 20 + 10 * slot as usize,
            tail_len: 96 + 32 * slot as usize,
        }
    }

    fn tail_seed(seed: u64) -> u64 {
        seed ^ 0x5EED
    }

    /// 检查点边界要有"锚点之后、尚未回收"的记录可回收;WAL 写入边界与
    /// v1_pager_mid_flush 则要求恢复期没有待重放记录,以免 abort 落点漂移。
    fn keeps_pending_tail(case: &str) -> bool {
        case.starts_with("v1_checkpoint_")
    }

    fn rows_from(start: u64, count: usize, len: usize) -> Vec<(u64, usize)> {
        (0..count as u64).map(|i| (start + i, len)).collect()
    }

    fn committed_row_count(plan: &Plan, case: &str) -> usize {
        plan.pre_batches * plan.pre_rows
            + if keeps_pending_tail(case) {
                plan.post_batches * plan.pre_rows
            } else {
                0
            }
    }

    fn tail_workload(plan: &Plan, case: &str) -> Vec<(u64, usize)> {
        rows_from(
            committed_row_count(plan, case) as u64,
            plan.tail_rows,
            plan.tail_len,
        )
    }

    struct Expectation {
        /// 子进程动手之前已经提交并可恢复的行。
        committed: BTreeMap<Vec<u8>, Vec<u8>>,
        /// 尾巴事务提交成功时应得的行。
        with_tail: BTreeMap<Vec<u8>, Vec<u8>>,
        tail_lsn: Lsn,
        anchor_before: Lsn,
        segments_before: Vec<u64>,
    }

    fn build_parent_state(dir: &Path, seed: u64, case: &str) -> Expectation {
        let plan = plan(seed);
        let mut core = Core::create(dir, CAP_PAGES, SEGMENT);
        let mut committed: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

        let pre = rows_from(0, plan.pre_batches * plan.pre_rows, plan.pre_len);
        for chunk in pre.chunks(plan.pre_rows) {
            for (row, len) in chunk {
                committed.insert(key_of(*row), payload(seed, *row, *len));
            }
            core.insert_batch(chunk, seed);
        }
        core.checkpoint().unwrap();
        let anchor_before = core.durable_meta().last_checkpoint_lsn;
        assert_eq!(
            anchor_before,
            plan.pre_batches as Lsn,
            "the pre-crash checkpoint must publish its anchor (seed {seed})"
        );
        audit_matches_model(&audit_dir(dir, core.root), &committed);

        let mut batches_done = plan.pre_batches;
        if keeps_pending_tail(case) {
            let start = (plan.pre_batches * plan.pre_rows) as u64;
            let post = rows_from(start, plan.post_batches * plan.pre_rows, plan.pre_len);
            for chunk in post.chunks(plan.pre_rows) {
                for (row, len) in chunk {
                    committed.insert(key_of(*row), payload(seed, *row, *len));
                }
                core.insert_batch(chunk, seed);
            }
            batches_done += plan.post_batches;
            // 锚点仍停在第一次检查点:尾巴记录必须留在新段里等回收。
            assert_eq!(core.durable_meta().last_checkpoint_lsn, anchor_before);
        }

        let segments_before = segment_seqs(dir);
        assert!(!segments_before.is_empty(), "the wal must hold records");
        let tail_lsn = batches_done as Lsn + 1;
        assert_eq!(committed.len(), committed_row_count(&plan, case));
        let tail_rows = tail_workload(&plan, case);
        let mut with_tail = committed.clone();
        for (row, len) in &tail_rows {
            with_tail.insert(key_of(*row), payload(tail_seed(seed), *row, *len));
        }
        Expectation {
            committed,
            with_tail,
            tail_lsn,
            anchor_before,
            segments_before,
        }
    }

    /// 子进程入口:接上父进程的目录,提交尾巴事务,然后跑检查点。
    #[test]
    fn storage_core_crash_child() {
        let Some(dir) = std::env::var_os(ENV_DIR) else {
            return;
        };
        let case = std::env::var(ENV_CASE).expect("crash case");
        let seed: u64 = std::env::var(ENV_SEED)
            .expect("crash seed")
            .parse()
            .unwrap();
        let dir = PathBuf::from(dir);
        let plan = plan(seed);
        let outcome = recover(&dir, &config_for(SEGMENT)).expect("child must recover the parent state");
        let mut core = Core::attach(&dir, SEGMENT, outcome);
        core.insert_batch(&tail_workload(&plan, &case), tail_seed(seed));
        if case == "v1_wal_mid_write" || case == "v1_wal_after_sync" {
            panic!("child survived the {case} injection");
        }
        let _ = core.checkpoint();
        panic!("child survived the {case} injection");
    }

    fn spawn_child(dir: &Path, case: &str, seed: u64) -> std::process::Output {
        std::process::Command::new(std::env::current_exe().expect("path to the test binary"))
            .arg("--exact")
            .arg(CHILD)
            .arg("--nocapture")
            .env("GEEKDB_FAILPOINT", case)
            .env(ENV_DIR, dir)
            .env(ENV_CASE, case)
            .env(ENV_SEED, seed.to_string())
            .output()
            .expect("spawn the storage-core crash child")
    }

    fn expect_aborted_at(output: &std::process::Output, case: &str) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "expected an abort at {case}, got success; stderr:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("GEEKDB_FAILPOINT:{case}")),
            "expected stderr to report GEEKDB_FAILPOINT:{case}, got:\n{stderr}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(
                output.status.signal(),
                Some(6),
                "expected SIGABRT at {case}, got {:?}; stderr:\n{stderr}",
                output.status
            );
        }
    }

    fn wal_has_checkpoint(dir: &Path, lsn: Lsn) -> bool {
        WalV1::scan(dir)
            .unwrap()
            .records
            .iter()
            .any(|record| matches!(record, Record::Checkpoint(c) if c.checkpoint_lsn == lsn))
    }

    fn disk_meta(dir: &Path) -> Meta {
        Pager::open(&dir.join("data.gdb"))
            .unwrap()
            .read_meta()
            .unwrap()
    }

    fn segment_bytes_total(dir: &Path) -> u64 {
        segment_seqs(dir)
            .iter()
            .map(|seq| read_segment(dir, *seq).len() as u64)
            .sum()
    }

    fn assert_still_writable(dir: &Path, seed: u64, case: &str, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
        let plan = plan(seed);
        let extra = rows_from(4096, plan.tail_rows, plan.tail_len);
        let mut expected = model.clone();
        for (row, len) in &extra {
            expected.insert(key_of(*row), payload(EXTRA_SEED, *row, *len));
        }
        let lsn = {
            let outcome = recover(dir, &config_for(SEGMENT))
                .unwrap_or_else(|err| panic!("{case}/{seed}: reopen for writing failed: {err:?}"));
            let mut core = Core::attach(dir, SEGMENT, outcome);
            let lsn = core.insert_batch(&extra, EXTRA_SEED);
            let next = core.next_lsn;
            assert_eq!(next, lsn + 1, "the writer must continue after the last lsn");
            drop(core);
            lsn
        };
        let outcome = recover(dir, &config_for(SEGMENT))
            .unwrap_or_else(|err| panic!("{case}/{seed}: recovery after the extra commit failed: {err:?}"));
        assert_eq!(
            outcome.next_lsn,
            lsn + 1,
            "{case}/{seed}: the extra commit must be the newest record"
        );
        let mut core = Core::attach(dir, SEGMENT, outcome);
        assert_eq!(
            core.range_rows(None, None),
            expected_rows_iter(&expected).collect::<Vec<_>>(),
            "{case}/{seed}: the database must keep serving writes after the crash"
        );
        audit_matches_model(&audit_dir(dir, core.root), &expected);
    }

    #[test]
    fn crash_at_every_wal_and_checkpoint_boundary_recovers_the_composition() {
        for case in BOUNDARIES {
            for seed in SEEDS {
                let dir = TempDir::new(&format!("crash-{case}-{seed}"));
                let exp = build_parent_state(dir.path(), seed, case);
                let bytes_before = segment_bytes_total(dir.path());
                let child = spawn_child(dir.path(), case, seed);
                expect_aborted_at(&child, case);
                let bytes_after_crash = segment_bytes_total(dir.path());

                let lost = case == "v1_wal_mid_write";
                let published =
                    matches!(case, "v1_checkpoint_after_publish" | "v1_checkpoint_before_delete");
                let model = if lost { &exp.committed } else { &exp.with_tail };

                // 崩溃瞬间的磁盘事实:哪些阶段真的走完了。
                let expected_anchor_before_recovery =
                    if case == "v1_checkpoint_before_delete" {
                        exp.tail_lsn
                    } else {
                        exp.anchor_before
                    };
                assert_eq!(
                    disk_meta(dir.path()).last_checkpoint_lsn,
                    expected_anchor_before_recovery,
                    "trigger: abort at {case} (seed {seed}). expected the on-disk anchor to be {}, \
                     i.e. phase C is the only boundary that publishes it",
                    expected_anchor_before_recovery
                );
                assert_eq!(
                    wal_has_checkpoint(dir.path(), exp.tail_lsn),
                    published,
                    "trigger: abort at {case} (seed {seed}). expected a checkpoint record at lsn {} \
                     only after phase B completed",
                    exp.tail_lsn
                );
                let still_there = segment_seqs(dir.path());
                for seq in &exp.segments_before {
                    assert!(
                        still_there.contains(seq),
                        "trigger: abort at {case} (seed {seed}). expected segment {seq} to survive, \
                         got {still_there:?} (only phase D removes segments)"
                    );
                }

                let outcome = recover(dir.path(), &config_for(SEGMENT)).unwrap_or_else(|err| {
                    panic!("trigger: abort at {case} (seed {seed}). expected recovery to finish, got {err:?}")
                });
                assert_eq!(
                    outcome.next_lsn,
                    if lost { exp.tail_lsn } else { exp.tail_lsn + 1 },
                    "trigger: abort at {case} (seed {seed}). the wal writer must resume right after \
                     the last durable record"
                );
                let mut core = Core::attach(dir.path(), SEGMENT, outcome);
                assert_eq!(
                    core.range_rows(None, None),
                    expected_rows_iter(model).collect::<Vec<_>>(),
                    "trigger: abort at {case} (seed {seed}). the served rows must equal the QA model"
                );
                audit_matches_model(&audit_dir(dir.path(), core.root), model);
                // 恢复只把已经发布出去的 checkpoint 采纳回 page 0(第 5 节第 5 步),
                // 没跑完 B 的边界不许凭空多出一个锚点。
                let anchor = core.durable_meta().last_checkpoint_lsn;
                let expected_anchor_after_recovery = if published {
                    exp.tail_lsn
                } else {
                    exp.anchor_before
                };
                assert_eq!(
                    anchor,
                    expected_anchor_after_recovery,
                    "trigger: abort at {case} (seed {seed}). expected the post-recovery anchor to be \
                     {expected_anchor_after_recovery} (B published = {published}); recovery must not \
                     invent an anchor for a checkpoint that never reached phase B"
                );
                assert_no_segment_gap(dir.path());

                // 只有半途那条记录允许被切;任何完整记录都不许被当成残缺尾部丢掉。
                let bytes_after_recovery = segment_bytes_total(dir.path());
                if lost {
                    assert_eq!(
                        bytes_after_recovery, bytes_before,
                        "trigger: abort inside a record write (seed {seed}). recovery must cut the \
                         wal back to the last complete record boundary, i.e. keep exactly the \
                         {bytes_before} bytes that were complete before the child ran"
                    );
                } else {
                    assert_eq!(
                        bytes_after_recovery, bytes_after_crash,
                        "trigger: abort at {case} (seed {seed}). every record on disk is complete, \
                         so recovery must not truncate a single byte"
                    );
                }
                if case == "v1_pager_mid_flush" {
                    let scanned = WalV1::scan(dir.path()).unwrap();
                    let commit = scanned
                        .records
                        .iter()
                        .rev()
                        .find_map(|record| match record {
                            Record::Commit(c) if c.lsn == exp.tail_lsn => Some(c),
                            _ => None,
                        })
                        .expect("the tail commit record must survive the torn page write");
                    for (page_id, image) in &commit.pages {
                        if *page_id == 0 {
                            continue;
                        }
                        assert_eq!(
                            raw_data_page(&dir.data(), *page_id),
                            image.to_vec(),
                            "trigger: torn page during the checkpoint flush. replay must land the \
                             whole post-image of page {page_id} from lsn {}",
                            exp.tail_lsn
                        );
                    }
                }
                if case == "v1_checkpoint_before_delete" {
                    let before = segment_seqs(dir.path());
                    let mut wal = WalV1::open(dir.path(), SEGMENT).unwrap();
                    wal.delete_segments_below(anchor).unwrap();
                    drop(wal);
                    let after = segment_seqs(dir.path());
                    assert!(
                        after.len() < before.len(),
                        "trigger: abort between phase C and D (seed {seed}). re-running the reclaim \
                         must remove the covered segments, got {before:?} -> {after:?}"
                    );
                    assert_no_segment_gap(dir.path());
                    drop(core);
                    let outcome = recover(dir.path(), &config_for(SEGMENT)).unwrap();
                    let mut reopened = Core::attach(dir.path(), SEGMENT, outcome);
                    assert_eq!(
                        reopened.range_rows(None, None),
                        expected_rows_iter(model).collect::<Vec<_>>(),
                        "trigger: reclaim after a phase C/D abort. the tree must stay readable"
                    );
                    audit_matches_model(&audit_dir(dir.path(), reopened.root), model);
                    drop(reopened);
                    continue;
                }
                drop(core);
                assert_still_writable(dir.path(), seed, case, model);
            }
        }
    }
}
