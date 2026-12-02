use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use geekdb::v1::btree::{insert, search};
use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::checkpoint::{recover, run_checkpoint, Recovered};
use geekdb::v1::keycode::encode_key;
use geekdb::v1::pager::{page_checksum, Meta, Pager, PAGE_SIZE};
use geekdb::v1::stats::ExecStats;
use geekdb::v1::undo::UndoLog;
use geekdb::v1::wal_v1::{CommitRecord, WalV1};
use geekdb::v1::Config;
use geekdb::{DbError, Value};

const SEGMENT_BYTES: u64 = 5000;
const ROW_COUNT: u64 = 6;

fn test_config() -> Config {
    Config {
        buffer_pool_bytes: 1024 * 1024,
        lock_timeout: Duration::from_millis(5000),
        wal_segment_bytes: SEGMENT_BYTES,
        wal_checkpoint_threshold_bytes: 0,
    }
}

fn key(i: u64) -> Vec<u8> {
    encode_key(&[Value::BigInt(i as i64)])
}

fn value(i: u64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(b"row:");
    bytes.extend_from_slice(&i.to_le_bytes());
    bytes.resize(32, 0);
    bytes
}

// ---------------------------------------------------------------------------
// 提交协议(第 2 节)。与 session 尚未接线无关:测试侧按冻结顺序编码事务的全部
// 脏页后像,page_lsn=lsn,append_commit 后逐步 release_owner 并推进 durable_pages。
// ---------------------------------------------------------------------------
fn commit_txn(pool: &mut BufferPool, wal: &mut WalV1, undo: &mut UndoLog, owner: u64) -> u64 {
    let lsn = wal.next_lsn();
    let ids = pool.dirty_of(owner);
    let mut pages = Vec::with_capacity(ids.len());
    for id in &ids {
        pool.fetch(*id).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(*id).unwrap());
        pool.unpin(*id);
        image[4..12].copy_from_slice(&lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pages.push((*id, Box::new(image)));
    }
    wal.append_commit(&CommitRecord {
        txn_id: owner,
        lsn,
        pages,
    })
    .unwrap();
    for id in &ids {
        pool.release_owner(*id, lsn).unwrap();
    }
    let durable_pages = pool.pager().page_count();
    pool.pager().set_durable_pages(durable_pages);
    undo.commit_clear();
    lsn
}

/// 在空目录上建立一个已提交 B+Tree;root 恒为 1(不触发根分裂)。不刷盘。
fn build_committed_db(dir: &Path, rows: u64) -> (BufferPool, WalV1) {
    let data_path = dir.join("data.gdb");
    let pager = Pager::create(&data_path).unwrap();
    let mut pool = BufferPool::new(pager, 256).unwrap();
    let mut wal = WalV1::open(dir, SEGMENT_BYTES).unwrap();
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 0u32;
    for i in 0..rows {
        let owner = i + 1;
        undo.begin_statement(&pool);
        insert(
            &mut pool,
            &mut root,
            &key(i),
            &value(i),
            owner,
            &mut undo,
            &mut stats,
        )
        .unwrap();
        commit_txn(&mut pool, &mut wal, &mut undo, owner);
    }
    assert_eq!(root, 1, "this suite keeps the root at page 1");
    (pool, wal)
}

fn segment_seqs(dir: &Path) -> Vec<u64> {
    let wal_dir = dir.join("wal");
    let mut seqs: Vec<u64> = fs::read_dir(&wal_dir)
        .unwrap()
        .map(|entry| {
            let name = entry.unwrap().file_name();
            let name = name.to_str().unwrap().to_string();
            name.strip_prefix("wal-")
                .and_then(|rest| rest.strip_suffix(".log"))
                .and_then(|digits| digits.parse().ok())
                .unwrap_or_else(|| panic!("unexpected wal entry {name}"))
        })
        .collect();
    seqs.sort_unstable();
    seqs
}

fn assert_rows(recovered: &mut Recovered, from: u64, to: u64) {
    let mut stats = ExecStats::default();
    for i in from..to {
        assert_eq!(
            search(&mut recovered.pool, 1, &key(i), &mut stats).unwrap(),
            Some(value(i)),
            "row {i} must be visible"
        );
    }
}

fn data_len(dir: &Path) -> u64 {
    fs::metadata(dir.join("data.gdb")).unwrap().len()
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-checkpoint-{}-{}-{}",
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
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// ---------------------------------------------------------------------------
// 恢复:A-B-C-D 之外的正常恢复路径 / 截尾 / 计数器。
// ---------------------------------------------------------------------------

#[test]
fn recover_empty_directory_creates_fresh_database() {
    let dir = TempDir::new("recover-empty");
    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(recovered.next_lsn, 1);
    assert_eq!(recovered.next_txn_id, 1);
    assert_eq!(recovered.pool.capacity_pages(), 256);
    assert!(dir.path().join("data.gdb").is_file());
    assert!(dir.path().join("wal").is_dir());
    assert_eq!(segment_seqs(dir.path()), Vec::<u64>::new());

    // 空库可继续写(在 recover 之后显式用正确的 LSN/事务号重新驱动)。
    let mut wal = WalV1::open(dir.path(), SEGMENT_BYTES).unwrap();
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 0u32;
    let owner = recovered.next_txn_id;
    let lsn = recovered.next_lsn;
    undo.begin_statement(&recovered.pool);
    insert(
        &mut recovered.pool,
        &mut root,
        &key(0),
        &value(0),
        owner,
        &mut undo,
        &mut stats,
    )
    .unwrap();
    let ids = recovered.pool.dirty_of(owner);
    let mut pages = Vec::with_capacity(ids.len());
    for id in &ids {
        recovered.pool.fetch(*id).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(recovered.pool.read(*id).unwrap());
        recovered.pool.unpin(*id);
        image[4..12].copy_from_slice(&lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pages.push((*id, Box::new(image)));
    }
    wal.append_commit(&CommitRecord { txn_id: owner, lsn, pages })
        .unwrap();
    for id in &ids {
        recovered.pool.release_owner(*id, lsn).unwrap();
    }
    let durable_pages = recovered.pool.pager().page_count();
    recovered.pool.pager().set_durable_pages(durable_pages);
    undo.commit_clear();
    drop(recovered.pool);
    drop(wal);

    let mut reopened = recover(dir.path(), &test_config()).unwrap();
    let mut stats = ExecStats::default();
    assert_eq!(
        search(&mut reopened.pool, 1, &key(0), &mut stats).unwrap(),
        Some(value(0))
    );
}

#[test]
fn recover_replays_unflushed_commits_and_restores_counters() {
    let dir = TempDir::new("recover-replay");
    let (pool, wal) = build_committed_db(dir.path(), ROW_COUNT);
    drop(pool);
    drop(wal);

    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(recovered.next_lsn, ROW_COUNT + 1);
    assert_eq!(recovered.next_txn_id, ROW_COUNT + 1);
    assert_rows(&mut recovered, 0, ROW_COUNT);
    // 无未提交尾部时文件长度恰好为 meta.total_pages 页。
    let meta_pages = recovered.pool.pager().read_meta().unwrap().total_pages;
    assert_eq!(data_len(dir.path()), meta_pages * PAGE_SIZE as u64);
}

#[test]
fn checkpoint_flushes_pages_publishes_meta_and_reclaims_segments() {
    let dir = TempDir::new("checkpoint-phases");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    let checkpoint_lsn = wal.next_lsn() - 1;
    let segments_before = segment_seqs(dir.path());
    assert!(
        segments_before.len() > 1,
        "small segments force multiple WAL files, got {segments_before:?}"
    );

    run_checkpoint(&mut pool, &mut wal).unwrap();

    // A 全部已提交脏页已刷盘 + sync;可以直接从磁盘打开读到全部行。
    let verify_pager = Pager::open(&dir.path().join("data.gdb")).unwrap();
    let mut verify = BufferPool::new(verify_pager, 256).unwrap();
    let mut stats = ExecStats::default();
    for i in 0..ROW_COUNT {
        assert_eq!(
            search(&mut verify, 1, &key(i), &mut stats).unwrap(),
            Some(value(i))
        );
    }
    drop(verify);
    drop(pool);
    drop(wal);

    // B/C 已发布并落地:磁盘 meta.last_checkpoint_lsn == 最后提交 lsn。
    let mut pager = Pager::open(&dir.path().join("data.gdb")).unwrap();
    let meta = pager.read_meta().unwrap();
    assert_eq!(meta.last_checkpoint_lsn, checkpoint_lsn);

    // D 旧段已回收:只保留当前段(内含本次 checkpoint 记录)。
    let seqs = segment_seqs(dir.path());
    assert_eq!(seqs.len(), 1, "covered non-current segments reclaimed");
    drop(pager);

    // 重启:从检查点后恢复,提交仍可见;计数器从本段 WAL 得出。
    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(recovered.next_lsn, checkpoint_lsn + 1);
    assert_rows(&mut recovered, 0, ROW_COUNT);
}

#[test]
fn checkpoint_then_recover_applies_post_checkpoint_tail() {
    let dir = TempDir::new("checkpoint-tail-replay");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    run_checkpoint(&mut pool, &mut wal).unwrap();
    let checkpoint_lsn = wal.next_lsn() - 1;
    assert_eq!(segment_seqs(dir.path()).len(), 1);

    // 检查点之后继续提交,且不刷盘:数据文件里仍是检查点时的状态。
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 1u32;
    for i in ROW_COUNT..ROW_COUNT + 2 {
        let owner = i + 1;
        undo.begin_statement(&pool);
        insert(
            &mut pool,
            &mut root,
            &key(i),
            &value(i),
            owner,
            &mut undo,
            &mut stats,
        )
        .unwrap();
        commit_txn(&mut pool, &mut wal, &mut undo, owner);
    }

    // 未刷盘时磁盘仍只有 checkpoint 前的行。
    {
        let p = Pager::open(&dir.path().join("data.gdb")).unwrap();
        let mut verify = BufferPool::new(p, 256).unwrap();
        let mut st = ExecStats::default();
        assert_eq!(
            search(&mut verify, 1, &key(ROW_COUNT), &mut st).unwrap(),
            None,
            "tail commit must not be on the data file before recovery"
        );
        for i in 0..ROW_COUNT {
            assert_eq!(
                search(&mut verify, 1, &key(i), &mut st).unwrap(),
                Some(value(i))
            );
        }
    }

    drop(pool);
    drop(wal);

    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(recovered.next_lsn, ROW_COUNT + 2 + 1);
    assert_eq!(recovered.next_txn_id, ROW_COUNT + 2 + 1);
    assert_rows(&mut recovered, 0, ROW_COUNT + 2);
    // 最后提交 lsn 保持 checkpoint 之后的新提交号。
    let meta = recovered.pool.pager().read_meta().unwrap();
    assert_eq!(meta.last_checkpoint_lsn, checkpoint_lsn);
}

#[test]
fn recover_syncs_durable_pages_so_rollback_keeps_committed_pages() {
    let dir = TempDir::new("recover-durable-pages");
    // (a) Commit one row without flushing the data page: the WAL carries the
    // only copy of page 1 and the commit meta advances total_pages to 2.
    let (pool, wal) = build_committed_db(dir.path(), 1);
    drop(pool);
    drop(wal);

    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    let meta = recovered.pool.pager().read_meta().unwrap();
    assert_eq!(meta.total_pages, 2, "replayed commit adopts the larger total_pages");
    assert_eq!(
        recovered.pool.pager().durable_pages(),
        2,
        "durable_pages must mirror the adopted meta.total_pages after recovery"
    );

    // (b) Standard session path: a transaction that appends an overflow page,
    // then rolls back. The truncation boundary must be the committed 2 pages,
    // not the stale pre-replay durable_pages of 1.
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 1u32;
    let owner = recovered.next_txn_id;
    undo.begin_statement(&recovered.pool);
    insert(
        &mut recovered.pool,
        &mut root,
        &key(999),
        &vec![0xABu8; 10_000],
        owner,
        &mut undo,
        &mut stats,
    )
    .unwrap();
    undo.rollback_txn(&mut recovered.pool).unwrap();
    assert_eq!(recovered.pool.pager().page_count(), 2);
    drop(recovered.pool);

    // The committed page 1 must survive, so the database stays re-openable and
    // the committed row remains visible after the next recovery.
    let mut pager = Pager::open(&dir.path().join("data.gdb")).unwrap();
    let meta = pager.read_meta().unwrap();
    assert_eq!(meta.total_pages, 2);
    drop(pager);

    let mut reopened = recover(dir.path(), &test_config()).unwrap();
    assert_rows(&mut reopened, 0, 1);
}

#[test]
fn checkpoint_refreshes_page0_frame_so_later_commit_keeps_anchor() {
    let dir = TempDir::new("checkpoint-page0-refresh");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    run_checkpoint(&mut pool, &mut wal).unwrap();
    let checkpoint_lsn = wal.next_lsn() - 1;

    // Phase C lands page 0 on disk; the resident frame must carry the same
    // anchor, otherwise a later commit touching page 0 encodes a stale
    // last_checkpoint_lsn == 0 in its WAL post-image.
    {
        pool.fetch(0).unwrap();
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(0).unwrap());
        pool.unpin(0);
        let meta = Meta::decode(&image).unwrap();
        assert_eq!(meta.last_checkpoint_lsn, checkpoint_lsn);
    }

    // A subsequent allocation commit dirties page 0 and must not regress the
    // already-published checkpoint anchor.
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 1u32;
    let owner = ROW_COUNT + 1;
    let big = vec![0xCDu8; 3000];
    undo.begin_statement(&pool);
    insert(&mut pool, &mut root, &key(1000), &big, owner, &mut undo, &mut stats).unwrap();
    commit_txn(&mut pool, &mut wal, &mut undo, owner);
    drop(pool);
    drop(wal);

    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(recovered.next_lsn, ROW_COUNT + 2);
    assert_eq!(recovered.next_txn_id, ROW_COUNT + 2);
    assert_rows(&mut recovered, 0, ROW_COUNT);
    let mut st = ExecStats::default();
    assert_eq!(
        search(&mut recovered.pool, 1, &key(1000), &mut st).unwrap(),
        Some(big),
        "the post-checkpoint overflow row must be visible"
    );
    let meta = recovered.pool.pager().read_meta().unwrap();
    assert_eq!(
        meta.last_checkpoint_lsn, checkpoint_lsn,
        "a later commit must not roll the published checkpoint anchor backward"
    );
}

#[test]
fn recover_rejects_out_of_range_freelist_count_mismatch() {
    let dir = TempDir::new("recover-freelist-out-of-range");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    run_checkpoint(&mut pool, &mut wal).unwrap();
    drop(pool);
    drop(wal);

    let data_path = dir.path().join("data.gdb");
    {
        use std::io::{Read, Seek, SeekFrom, Write};

        let mut file = fs::OpenOptions::new().read(true).open(&data_path).unwrap();
        let mut page0 = [0u8; PAGE_SIZE];
        file.read_exact(&mut page0).unwrap();
        let total_pages = u64::from_le_bytes(page0[56..64].try_into().unwrap());
        assert!(total_pages >= 2, "suite requires page 1 to exist");
        drop(file);

        // page 1 becomes a free page whose next link points outside the file.
        let mut page1 = [0u8; PAGE_SIZE];
        page1[0] = 2; // PAGE_FREE
        page1[16..20].copy_from_slice(&999u32.to_le_bytes());
        let checksum = page_checksum(&page1);
        page1[12..16].copy_from_slice(&checksum.to_le_bytes());

        // page 0 claims a one-entry freelist but stamps the count as 5.
        page0[32..36].copy_from_slice(&1u32.to_le_bytes()); // freelist_head
        page0[36..40].copy_from_slice(&5u32.to_le_bytes()); // freelist_count
        let checksum = page_checksum(&page0);
        page0[12..16].copy_from_slice(&checksum.to_le_bytes());

        let mut file = fs::OpenOptions::new().write(true).open(&data_path).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&page0).unwrap();
        file.write_all(&page1).unwrap();
        file.sync_all().unwrap();
    }

    match recover(dir.path(), &test_config()) {
        Err(DbError::PageCorrupted(_)) => {}
        Err(other) => panic!("expected PageCorrupted, got {other:?}"),
        Ok(_) => panic!("recover unexpectedly accepted a freelist_count mismatch"),
    }

    // The surviving count must not be silently written back over the stated
    // corruption: recover has to fail rather than repair a lying count.
    {
        use std::io::Read;
        let mut file = fs::File::open(&data_path).unwrap();
        let mut page0 = [0u8; PAGE_SIZE];
        file.read_exact(&mut page0).unwrap();
        assert_eq!(u32::from_le_bytes(page0[32..36].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(page0[36..40].try_into().unwrap()), 5);
    }
}

#[test]
fn recover_truncates_uncommitted_allocation_tail() {
    let dir = TempDir::new("recover-truncate-tail");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    run_checkpoint(&mut pool, &mut wal).unwrap();
    let durable_pages = pool.pager().read_meta().unwrap().total_pages;
    let durable_len = durable_pages * PAGE_SIZE as u64;
    assert_eq!(data_len(dir.path()), durable_len);

    // 开启未提交事务,插入一个溢出行(追加新的 overflow 页),不提交直接崩溃。
    let mut undo = UndoLog::new();
    let mut stats = ExecStats::default();
    let mut root = 1u32;
    let owner = ROW_COUNT + 10;
    undo.begin_statement(&pool);
    let big_value = vec![0xABu8; 10_000];
    insert(
        &mut pool,
        &mut root,
        &key(999),
        &big_value,
        owner,
        &mut undo,
        &mut stats,
    )
    .unwrap();
    assert!(data_len(dir.path()) > durable_len, "allocation tail must extend the file");
    drop(pool);
    drop(wal);

    let mut recovered = recover(dir.path(), &test_config()).unwrap();
    assert_eq!(data_len(dir.path()), durable_len, "recovery truncates the uncommitted tail");
    assert_rows(&mut recovered, 0, ROW_COUNT);
    // 未提交的溢出行不可见。
    let mut st = ExecStats::default();
    assert_eq!(
        search(&mut recovered.pool, 1, &key(999), &mut st).unwrap(),
        None
    );
}

#[test]
fn recover_rejects_corrupt_data_page_meta_without_modifying_file() {
    let dir = TempDir::new("recover-corrupt-meta");
    let (mut pool, mut wal) = build_committed_db(dir.path(), ROW_COUNT);
    run_checkpoint(&mut pool, &mut wal).unwrap();
    drop(pool);
    drop(wal);

    // 翻转 page 0 的 format_version 字段并重签,制造完整页损坏。
    let data_path = dir.path().join("data.gdb");
    {
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&data_path)
            .unwrap();
        let mut page = [0u8; PAGE_SIZE];
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_exact(&mut page).unwrap();
        page[20] ^= 0x01; // format_version 第 2 字节
        let checksum = page_checksum(&page);
        page[12..16].copy_from_slice(&checksum.to_le_bytes());
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&page).unwrap();
        file.sync_all().unwrap();
    }
    let before = fs::read(&data_path).unwrap();

    match recover(dir.path(), &test_config()) {
        Err(DbError::PageCorrupted(_)) => {}
        Err(other) => panic!("expected PageCorrupted, got {other:?}"),
        Ok(_) => panic!("recover unexpectedly succeeded on corrupt page 0"),
    }
    assert_eq!(fs::read(&data_path).unwrap(), before, "corrupt file must not be modified");
}

// ---------------------------------------------------------------------------
// failpoints:检查点/刷盘/删除边界,独立子进程真实 abort 后重启校验。
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
mod failpoint_tests {
    use super::*;

    const FAILPOINT_CHILD: &str = "failpoint_tests::checkpoint_failpoint_child_build_and_run";

    #[test]
    fn checkpoint_failpoint_child_build_and_run() {
        let Some(dir) = std::env::var_os("GEEKDB_V1_CK_CRASH_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let (mut pool, mut wal) = build_committed_db(&dir, ROW_COUNT);
        let _ = run_checkpoint(&mut pool, &mut wal);
        panic!("failpoint child survived run_checkpoint; injection point did not fire");
    }

    fn spawn_failpoint_child(dir: &Path, failpoint: &str) -> std::process::Output {
        std::process::Command::new(std::env::current_exe().expect("path to the test binary"))
            .arg("--exact")
            .arg(FAILPOINT_CHILD)
            .arg("--nocapture")
            .env("GEEKDB_FAILPOINT", failpoint)
            .env("GEEKDB_V1_CK_CRASH_DIR", dir)
            .output()
            .expect("spawn checkpoint failpoint child process")
    }

    fn expect_crashed_at(output: &std::process::Output, failpoint: &str) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "expected crash at {failpoint}, got success; stderr:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("GEEKDB_FAILPOINT:{failpoint}")),
            "expected stderr to report GEEKDB_FAILPOINT:{failpoint}, got:\n{stderr}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(
                output.status.signal(),
                Some(6),
                "expected SIGABRT at {failpoint}, got {:?}; stderr:\n{stderr}",
                output.status
            );
        }
    }

    fn assert_recovered_rows_and_counters(dir: &Path, next_lsn: u64, next_txn_id: u64) {
        let mut recovered = recover(dir, &test_config()).unwrap();
        assert_eq!(recovered.next_lsn, next_lsn);
        assert_eq!(recovered.next_txn_id, next_txn_id);
        assert_rows(&mut recovered, 0, ROW_COUNT);
    }

    #[test]
    fn v1_pager_mid_flush_crash_is_recoverable() {
        let dir = TempDir::new("failpoint-pager-mid-flush");
        let child = spawn_failpoint_child(dir.path(), "v1_pager_mid_flush");
        expect_crashed_at(&child, "v1_pager_mid_flush");

        // A 中崩溃:meta 仍可读(WAL 完整),重放后全部提交可见。
        assert_recovered_rows_and_counters(dir.path(), ROW_COUNT + 1, ROW_COUNT + 1);
    }

    #[test]
    fn v1_checkpoint_after_flush_crash_is_recoverable() {
        let dir = TempDir::new("failpoint-after-flush");
        let child = spawn_failpoint_child(dir.path(), "v1_checkpoint_after_flush");
        expect_crashed_at(&child, "v1_checkpoint_after_flush");

        assert_recovered_rows_and_counters(dir.path(), ROW_COUNT + 1, ROW_COUNT + 1);
    }

    #[test]
    fn v1_checkpoint_after_publish_crash_is_recoverable() {
        let dir = TempDir::new("failpoint-after-publish");
        let child = spawn_failpoint_child(dir.path(), "v1_checkpoint_after_publish");
        expect_crashed_at(&child, "v1_checkpoint_after_publish");

        // B 后崩溃:磁盘 meta 落后,但 WAL 中存在新 checkpoint,恢复采纳其 meta 后像。
        let mut recovered = recover(dir.path(), &test_config()).unwrap();
        assert_eq!(recovered.next_lsn, ROW_COUNT + 1);
        assert_eq!(recovered.next_txn_id, ROW_COUNT + 1);
        assert_rows(&mut recovered, 0, ROW_COUNT);
        let meta = recovered.pool.pager().read_meta().unwrap();
        assert_eq!(meta.last_checkpoint_lsn, ROW_COUNT);
    }

    #[test]
    fn v1_checkpoint_before_delete_crash_is_recoverable() {
        let dir = TempDir::new("failpoint-before-delete");
        let child = spawn_failpoint_child(dir.path(), "v1_checkpoint_before_delete");
        expect_crashed_at(&child, "v1_checkpoint_before_delete");

        // C 后 D 前崩溃:meta 已指向新 checkpoint,旧段仍在;重启仍正确,
        // 且下一次检查点继续完成回收(安全重入)。
        let mut recovered = recover(dir.path(), &test_config()).unwrap();
        assert_eq!(recovered.next_lsn, ROW_COUNT + 1);
        assert_eq!(recovered.next_txn_id, ROW_COUNT + 1);
        assert_rows(&mut recovered, 0, ROW_COUNT);
        let meta = recovered.pool.pager().read_meta().unwrap();
        assert_eq!(meta.last_checkpoint_lsn, ROW_COUNT);

        // 旧段仍存在(证明 D 未执行);重新打开 wal 并执行下一次检查点回收它们。
        let mut wal = WalV1::open(dir.path(), SEGMENT_BYTES).unwrap();
        let before = wal.total_bytes();
        assert!(before > 0);
        wal.delete_segments_below(ROW_COUNT).unwrap();
        assert_eq!(segment_seqs(dir.path()).len(), 1, "reclaim continues after restart");
        drop(recovered.pool);
        drop(wal);
    }
}