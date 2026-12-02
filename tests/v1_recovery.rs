//! R04 —— 崩溃与损坏恢复独立验收。
//!
//! 冻结入口:`spec/v1/acceptance-map.md` R04 = 本文件,
//! 命令:`cargo test --test v1_recovery --features failpoints`。
//! 同一份源码也被 `tests/v1_storage_acceptance.rs` 以 `#[path]` 模块方式引入,
//! 使 release 口径(`cargo test --release --test v1_storage_acceptance`)跑到同一矩阵,
//! 不存在两份实现漂移。
//!
//! ## 诚实声明(必须随验收记录一并交付)
//!
//! 本文件用 **真实独立子进程 + `std::process::abort()`(SIGABRT,信号 6)** 中断数据库
//! 进程,验证的是**进程中断**边界:用户态代码在指定指令处消失,已 `write()` 的字节仍
//! 留在 page cache,内核不会丢。因此这 **不等价于真实掉电 / 内核崩溃**(write 重排、
//! 掉盘、`fsync` 语义被违反等),后者需要 dm-flakecow、QEMU 电源故障或坏线注入。
//! 该限制同时写在 `docs/v1-storage.md` 与 R16 文档口径中,不得省略。
//!
//! ## 被验证的六个边界(spec/v1/wal-checkpoint.md §2/§4/§5)
//!
//! | 边界 | 中断位置 | 已确认提交 | 在途事务 |
//! |---|---|---|---|
//! | `v1_wal_mid_write` | Commit 记录写到一半 | 可见 | 不可见(残缺尾记录被截断) |
//! | `v1_wal_after_sync` | 记录已 sync、未发布/未返回 | 可见 | **必须可见**(§4:同步完成后崩溃事务存在) |
//! | `v1_pager_mid_flush` | 检查点/淘汰写数据页一半 | 可见 | 可见(已提交),撕裂页由 WAL 重做修复 |
//! | `v1_checkpoint_after_flush` | 阶段 A 之后 | 可见 | 可见 |
//! | `v1_checkpoint_after_publish` | 阶段 B 之后、落 meta 前 | 可见 | 可见(meta 仍是旧锚点,靠 WAL) |
//! | `v1_checkpoint_before_delete` | 阶段 C 之后、阶段 D 删段中 | 可见 | 可见(回收可重入) |
//!
//! 每个边界跑满固定种子组 `0x0400_0000 + i, i ∈ [0,20)`,共 120 次独立子进程崩溃,
//! 不允许删减种子。每次崩溃后都用**新进程**验证可见性、可续写、二次恢复,并用测试侧
//! 独立 WAL/页解析器做字节级审计。

use geekdb::v1::{Config, Database};
use geekdb::{DbError, Value};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// 冻结常量(spec/v1/storage-format.md、spec/v1/wal-checkpoint.md)。
// 这些数值来自契约,不是从实现里“抄出来”的期望值。
// ---------------------------------------------------------------------------

const PAGE_SIZE: usize = 4096;
#[allow(dead_code)]
const PAGE_META: u8 = 1;
const PAGE_LEAF: u8 = 4;
#[allow(dead_code)]
const META_MAGIC: u32 = 0x3142_4447;

const WAL_MAGIC: u32 = 0x4C41_5747;
const WAL_VERSION: u16 = 2;
const WAL_HEADER_LEN: usize = 32;
const RECORD_COMMIT: u8 = 1;
const RECORD_CHECKPOINT: u8 = 2;

/// 冻结口径(R04):六个边界,一个都不能少。
#[allow(dead_code)]
const R04_BOUNDARIES: [&str; 6] = [
    "v1_wal_mid_write",
    "v1_wal_after_sync",
    "v1_pager_mid_flush",
    "v1_checkpoint_after_flush",
    "v1_checkpoint_after_publish",
    "v1_checkpoint_before_delete",
];

/// 冻结口径:每边界 20 个固定种子,基址 0x0400_0000。
#[allow(dead_code)]
const R04_SEED_BASE: u64 = 0x0400_0000;
#[allow(dead_code)]
const R04_SEEDS_PER_BOUNDARY: u64 = 20;

/// 恢复后续写事务(T4)的行数。
#[allow(dead_code)]
const R04_T4_ROWS: u64 = 25;

// ---------------------------------------------------------------------------
// 测试侧独立工具:确定性数据、CRC、WAL 解析、子进程驱动
// ---------------------------------------------------------------------------

fn crc32_table() -> &'static [u32; 256] {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for i in 0..256u32 {
            let mut c = i;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            t[i as usize] = c;
        }
        t
    })
}

/// crc32(IEEE, init 0, 结果取反),与 storage-format.md §5 /
/// wal-checkpoint.md §2 的口径一致;测试侧独立实现,不复用产品代码。
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let table = crc32_table();
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// storage-format.md §3.2:校验和覆盖 [0,12) 与 [16,4096)。
fn page_checksum(page: &[u8]) -> u32 {
    let mut buf = Vec::with_capacity(page.len());
    buf.extend_from_slice(&page[0..12]);
    buf.extend_from_slice(&page[16..]);
    crc32_ieee(&buf)
}

/// wal-checkpoint.md §3:checksum 覆盖 [4, len-4)。
fn wal_record_checksum(body: &[u8]) -> u32 {
    crc32_ieee(body)
}

fn u16_at(p: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([p[o], p[o + 1]])
}
fn u32_at(p: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]])
}
fn u64_at(p: &[u8], o: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&p[o..o + 8]);
    u64::from_le_bytes(b)
}

/// 确定性 payload:只由 (seed, id, len) 决定,只用 [a-z0-9],无引号歧义。
fn r04_payload(seed: u64, id: u64, len: usize) -> String {
    const ALPHA: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut st = seed ^ id.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        st = st
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push(ALPHA[((st >> 33) as usize) % ALPHA.len()] as char);
    }
    out
}

fn sql_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("gdb_r04_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

/// R04 子进程配置:8 MiB 池(有界)、4 KiB 段(下限,保证每个边界都真的有
/// “可回收的旧段”——否则阶段 D 无事可做,`v1_checkpoint_before_delete` 不会触发)、
/// 关闭自动检查点(检查点只由显式 `db.checkpoint()` 驱动,注入点确定)。
fn r04_config() -> Config {
    Config {
        buffer_pool_bytes: 8 * 1024 * 1024,
        lock_timeout: std::time::Duration::from_millis(5000),
        wal_segment_bytes: 4096,
        wal_checkpoint_threshold_bytes: 0,
    }
}

fn err_tag(e: &DbError) -> String {
    match e {
        DbError::PageCorrupted(_) => "PageCorrupted".to_string(),
        DbError::WalCorrupted(_) => "WalCorrupted".to_string(),
        other => format!("{other:?}"),
    }
}

fn open_expect_err(dir: &Path, cfg: Config, what: &str) -> DbError {
    match Database::open_with_config(dir, cfg) {
        Ok(_) => panic!("R04: {what}, but open succeeded"),
        Err(e) => e,
    }
}

fn must_exec(s: &mut geekdb::v1::Session, sql: &str) {
    if let Err(e) = s.execute(sql) {
        panic!("R04 child: statement failed: {e}\nSQL: {sql}");
    }
}

fn rows_of(s: &mut geekdb::v1::Session, sql: &str) -> Vec<Vec<Value>> {
    match s.execute(sql) {
        Ok(o) => o.rows,
        Err(e) => panic!("R04 child: query failed: {e}\nSQL: {sql}"),
    }
}

fn count_of(s: &mut geekdb::v1::Session, sql: &str) -> i64 {
    match rows_of(s, sql).first().and_then(|r| r.first()) {
        Some(Value::BigInt(v)) => *v,
        other => panic!("R04 child: expected a single BIGINT, got {other:?}"),
    }
}

/// 测试侧 WAL 视图:按冻结格式独立解析全部段。
struct R04Wal {
    segs: Vec<(u64, PathBuf, u64)>,
    records: Vec<R04Rec>,
    /// 第一个不完整/CRC 失败/头部非法的位置(段号, 段内偏移)。
    torn: Option<(u64, usize)>,
}

struct R04Rec {
    seg: u64,
    offset: usize,
    len: usize,
    kind: u8,
    lsn: u64,
    pages: Vec<u32>,
    checkpoint_lsn: Option<u64>,
}

impl R04Wal {
    fn load(dir: &Path) -> R04Wal {
        let wal_dir = dir.join("wal");
        let mut segs = Vec::new();
        if wal_dir.exists() {
            for e in fs::read_dir(&wal_dir).expect("read wal dir") {
                let path = e.expect("wal entry").path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let Some(rest) = name.strip_prefix("wal-") else { continue };
                let Some(num) = rest.strip_suffix(".log") else { continue };
                let seq: u64 = num.parse().expect("wal segment sequence");
                let len = fs::metadata(&path).expect("wal segment size").len();
                segs.push((seq, path, len));
            }
        }
        segs.sort();
        let mut records = Vec::new();
        let mut torn = None;
        'outer: for (seq, path, _) in &segs {
            let bytes = fs::read(path).expect("read segment");
            let mut off = 0usize;
            while off < bytes.len() {
                if off + WAL_HEADER_LEN + 4 > bytes.len() {
                    torn = Some((*seq, off));
                    break 'outer;
                }
                let len = u32_at(&bytes, off) as usize;
                let magic = u32_at(&bytes, off + 4);
                let version = u16_at(&bytes, off + 8);
                let kind = bytes[off + 10];
                let lsn = u64_at(&bytes, off + 20);
                let payload_len = u32_at(&bytes, off + 28) as usize;
                let header_ok = len >= WAL_HEADER_LEN + 4
                    && len == WAL_HEADER_LEN + payload_len + 4
                    && magic == WAL_MAGIC
                    && version == WAL_VERSION
                    && (kind == RECORD_COMMIT || kind == RECORD_CHECKPOINT)
                    && off + len <= bytes.len();
                if !header_ok {
                    torn = Some((*seq, off));
                    break 'outer;
                }
                let body = &bytes[off + 4..off + len - 4];
                if wal_record_checksum(body) != u32_at(&bytes, off + len - 4) {
                    torn = Some((*seq, off));
                    break 'outer;
                }
                let payload = &bytes[off + WAL_HEADER_LEN..off + WAL_HEADER_LEN + payload_len];
                let mut pages = Vec::new();
                let mut checkpoint_lsn = None;
                if kind == RECORD_COMMIT {
                    let n = u32_at(payload, 0) as usize;
                    let mut p = 4usize;
                    for _ in 0..n {
                        if p + 4 + PAGE_SIZE > payload.len() {
                            torn = Some((*seq, off));
                            break 'outer;
                        }
                        pages.push(u32_at(payload, p));
                        p += 4 + PAGE_SIZE;
                    }
                    if p != payload.len() {
                        torn = Some((*seq, off));
                        break 'outer;
                    }
                } else {
                    if payload.len() < 8 + PAGE_SIZE {
                        torn = Some((*seq, off));
                        break 'outer;
                    }
                    checkpoint_lsn = Some(u64_at(payload, 0));
                }
                records.push(R04Rec {
                    seg: *seq,
                    offset: off,
                    len,
                    kind,
                    lsn,
                    pages,
                    checkpoint_lsn,
                });
                off += len;
            }
        }
        R04Wal { segs, records, torn }
    }

    fn total_bytes(&self) -> u64 {
        self.segs.iter().map(|(_, _, l)| *l).sum()
    }
    fn ids(&self) -> Vec<u64> {
        self.segs.iter().map(|(s, _, _)| *s).collect()
    }
}

/// 读 data.gdb 的第 `id` 页(独立于产品代码)。
fn read_data_page(path: &Path, id: u32) -> Vec<u8> {
    let mut f = fs::File::open(path).expect("open data.gdb");
    let mut buf = vec![0u8; PAGE_SIZE];
    f.seek(SeekFrom::Start(u64::from(id) * PAGE_SIZE as u64))
        .expect("seek page");
    f.read_exact(&mut buf).expect("read page");
    buf
}

struct R04Child {
    lines: Vec<String>,
    stderr: String,
    status: std::process::ExitStatus,
}

/// 子进程测试名:本文件既作为独立测试二进制,也作为 storage 验收文件的模块,
/// 两种情况下 libtest 全名不同,由 module_path!() 推导,保证 --exact 命中唯一一个。
fn r04_child_test_name() -> String {
    let mp = module_path!();
    match mp.split_once("::") {
        Some((_, rest)) => format!("{rest}::acc_r04_child"),
        None => "acc_r04_child".to_string(),
    }
}

/// 组装子进程环境(公共部分)。
fn r04_env<'a>(
    dir: &Path,
    steps: &Path,
    manifest: &Path,
    seed: u64,
    extra: &[(&'a str, &'a str)],
) -> Vec<(&'a str, String)> {
    let mut v: Vec<(&'a str, String)> = vec![
        ("GEEKDB_R04_DIR", dir.to_string_lossy().into_owned()),
        ("GEEKDB_R04_STEPS", steps.to_string_lossy().into_owned()),
        ("GEEKDB_R04_MANIFEST", manifest.to_string_lossy().into_owned()),
        ("GEEKDB_R04_SEED", seed.to_string()),
    ];
    for (k, val) in extra {
        v.push((*k, val.to_string()));
    }
    v
}

fn run_r04_child(env: &[(&str, String)]) -> R04Child {
    let mut child = {
        let mut cmd = std::process::Command::new(std::env::current_exe().expect("current_exe"));
        cmd.arg("--exact")
            .arg(r04_child_test_name())
            .arg("--nocapture")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.spawn().expect("spawn R04 child")
    };
    let so = child.stdout.take().expect("child stdout");
    let se = child.stderr.take().expect("child stderr");
    let err_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = Read::read_to_string(&mut std::io::BufReader::new(se), &mut s);
        s
    });
    let lines: Vec<String> = std::io::BufRead::lines(std::io::BufReader::new(so))
        .map(|l| l.expect("read child stdout line"))
        .collect();
    let status = child.wait().expect("wait child");
    let stderr = err_handle.join().expect("join stderr");
    R04Child {
        lines,
        stderr,
        status,
    }
}

fn r04_mark(path: &Path, tag: &str) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("open evidence file");
    writeln!(f, "{tag}").expect("write evidence");
    f.flush().expect("flush evidence");
    f.sync_all().expect("sync evidence");
}

// ---------------------------------------------------------------------------
// 崩溃子进程入口(独立进程,由父测试通过环境变量驱动)
// ---------------------------------------------------------------------------

/// 父测试用 `--exact acc_r04_child` 启动本函数;未设置 GEEKDB_R04_ACTION 时直接返回,
/// 因此在普通 `cargo test` 里它是一个空占位用例。
#[test]
fn acc_r04_child() {
    acc_r04_child_body();
}

fn acc_r04_child_body() {
    let Ok(action) = std::env::var("GEEKDB_R04_ACTION") else {
        return;
    };
    let dir = PathBuf::from(std::env::var("GEEKDB_R04_DIR").expect("GEEKDB_R04_DIR"));
    let steps = PathBuf::from(std::env::var("GEEKDB_R04_STEPS").expect("GEEKDB_R04_STEPS"));
    let manifest = PathBuf::from(std::env::var("GEEKDB_R04_MANIFEST").expect("GEEKDB_R04_MANIFEST"));
    let seed: u64 = std::env::var("GEEKDB_R04_SEED")
        .expect("GEEKDB_R04_SEED")
        .parse()
        .expect("seed must be a number");
    let (n1, n2, n3, plen) = r04_sizes(seed);

    let db = match Database::open_with_config(&dir, r04_config()) {
        Ok(d) => d,
        Err(e) => {
            println!("R4-OPEN-ERR={}", err_tag(&e));
            r04_mark(&steps, "open_failed");
            return;
        }
    };
    println!("R4-OPEN=Ok seed={seed} action={action}");
    let mut s = db.session().expect("child session");

    match action.as_str() {
        // 基线进程:建表 + 两个已确认提交(逐个写入证据清单)+ 显式检查点。
        "baseline" => {
            must_exec(&mut s, "CREATE TABLE R4 (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)");
            must_exec(&mut s, "CREATE INDEX R4_GRP ON R4 (grp)");
            r04_mark(&steps, "ddl_committed");
            r04_insert_txn(&mut s, seed, 1, n1, plen);
            r04_mark(&manifest, &format!("T1 {n1}"));
            r04_mark(&steps, "t1_committed");
            r04_insert_txn(&mut s, seed, n1 + 1, n2, plen);
            r04_mark(&manifest, &format!("T2 {n2}"));
            r04_mark(&steps, "t2_committed");
            db.checkpoint().expect("baseline checkpoint");
            r04_mark(&steps, "baseline_checkpointed");
            println!("R4-BASELINE={}", n1 + n2);
        }
        // 崩溃进程:确认 T3 提交,然后在指定边界 abort。
        "crash" => {
            let pre = count_of(&mut s, "SELECT COUNT(*) FROM R4");
            println!("R4-PRE-COUNT={pre}");
            assert_eq!(pre, (n1 + n2) as i64, "crashing process must see both confirmed commits");
            r04_insert_txn(&mut s, seed, n1 + n2 + 1, n3, plen);
            // 只有 commit() 真正返回后才写“已确认提交”清单。
            r04_mark(&manifest, &format!("T3 {n3}"));
            r04_mark(&steps, "t3_acked");
            println!("R4-T3-ACKED={n3}");
            // 以下检查点/刷盘边界会在这里 abort;T3 已同步。
            db.checkpoint().expect("post-T3 checkpoint");
            r04_mark(&steps, "checkpoint_done");
            println!("R4-DONE=Ok");
        }
        // 恢复进程 / 二次恢复进程。
        "verify" | "recheck" => {
            let expect_t3 = std::env::var("GEEKDB_R04_EXPECT_T3").as_deref() == Ok("visible");
            let expect_t4 = std::env::var("GEEKDB_R04_EXPECT_T4").as_deref() == Ok("visible");
            let write_t4 = std::env::var("GEEKDB_R04_WRITE_T4").as_deref() == Ok("yes");
            let manifest_rows = r04_read_manifest(&manifest);
            let t1_acked = manifest_rows.contains_key("T1");
            let t2_acked = manifest_rows.contains_key("T2");
            let t3_acked = manifest_rows.contains_key("T3");

            let got = r04_full_scan(&mut s);
            let mut bad_payload = 0usize;
            let mut sets = [0usize; 4];
            for (id, payload) in &got {
                if payload != &r04_payload(seed, *id, plen as usize) {
                    bad_payload += 1;
                }
                if *id <= n1 {
                    sets[0] += 1;
                } else if *id <= n1 + n2 {
                    sets[1] += 1;
                } else if *id <= n1 + n2 + n3 {
                    sets[2] += 1;
                } else {
                    sets[3] += 1;
                }
            }
            println!(
                "R4-RECOVERY rows={} t1={}/{} t2={}/{} t3={}/{} t4={}/{} bad_payload={bad_payload} expect_t3={}",
                got.len(),
                sets[0],
                n1,
                sets[1],
                n2,
                sets[2],
                n3,
                sets[3],
                R04_T4_ROWS,
                if expect_t3 { "visible" } else { "invisible" }
            );
            assert_eq!(bad_payload, 0, "R04: {bad_payload} recovered rows differ from the deterministic generator");
            // 已确认提交清单里的每一个事务都必须完整可见(一个都不许丢)。
            assert_eq!(sets[0], if t1_acked { n1 as usize } else { 0 }, "R04: confirmed commit T1 must survive recovery");
            assert_eq!(sets[1], if t2_acked { n2 as usize } else { 0 }, "R04: confirmed commit T2 must survive recovery");
            // T3:清单里有 → 必须可见;清单里没有但边界是 after_sync → 契约规定仍必须可见;
            // 其余(记录未同步)必须完全不可见,连半行都不许出现。
            let want_t3 = if expect_t3 { n3 as usize } else { 0 };
            assert_eq!(sets[2], want_t3, "R04: T3 visibility violated (acked={t3_acked}, expected visible={expect_t3})");
            assert_eq!(sets[3], if expect_t4 { R04_T4_ROWS as usize } else { 0 }, "R04: post-recovery commit T4 visibility");
            // 只统计已确认部分,防止“多写也算对”。
            let mut want_total = 0u64;
            if t1_acked {
                want_total += n1;
            }
            if t2_acked {
                want_total += n2;
            }
            want_total += want_t3 as u64;
            if expect_t4 {
                want_total += R04_T4_ROWS;
            }
            assert_eq!(got.len() as u64, want_total, "R04: recovered row set is not exactly the confirmed set");

            // 二级索引必须与主表一致(索引页同样经历 redo)。
            let grp = (seed % 17) as i64;
            let via_index: Vec<u64> = rows_of(&mut s, &format!("SELECT id FROM R4 WHERE grp = {grp}"))
                .into_iter()
                .map(|r| match &r[0] {
                    Value::BigInt(v) => *v as u64,
                    other => panic!("expected BIGINT, got {other:?}"),
                })
                .collect();
            let brute: Vec<u64> = got
                .iter()
                .filter(|(id, _)| (*id % 17) as i64 == grp)
                .map(|(id, _)| *id)
                .collect();
            println!("EVIDENCE R04 index-vs-scan grp={grp} index={} brute={}", via_index.len(), brute.len());
            assert_eq!(via_index, brute, "R04: secondary index disagrees with the recovered heap");
            let explain = s
                .execute(&format!("EXPLAIN SELECT id FROM R4 WHERE grp = {grp}"))
                .ok()
                .and_then(|o| o.explain)
                .unwrap_or_default();
            assert!(
                explain.contains("IndexScan table=r4 index=r4_grp"),
                "R04: after recovery the equality probe must still use the secondary index; EXPLAIN = {explain}"
            );

            if write_t4 {
                r04_insert_txn(&mut s, seed, R04_T4_BASE, R04_T4_ROWS, plen);
                r04_mark(&manifest, &format!("T4 {R04_T4_ROWS}"));
                db.checkpoint().expect("post-recovery checkpoint");
                r04_mark(&steps, "t4_checkpointed");
                println!("R4-T4-WRITTEN={R04_T4_ROWS}");
            }
            println!("R4-VERIFY=Ok");
        }
        other => panic!("unknown R04 action {other}"),
    }
    drop(s);
    drop(db);
}

/// T4 的行号起点要跳过 T3,同时不能被 T3 的上界覆盖;用独立基址。
#[allow(dead_code)]
const R04_T4_BASE: u64 = 1_000_000;

fn r04_sizes(seed: u64) -> (u64, u64, u64, u64) {
    (
        120 + seed % 60,
        40 + seed % 35,
        30 + seed % 20,
        400 + seed % 220,
    )
}

fn r04_insert_txn(s: &mut geekdb::v1::Session, seed: u64, start: u64, n: u64, plen: u64) {
    let ids = start..start + n;
    s.begin().expect("R04 child: begin");
    for id in ids {
        must_exec(
            s,
            &format!(
                "INSERT INTO R4 VALUES ({id}, {}, {})",
                id % 17,
                sql_quote(&r04_payload(seed, id, plen as usize))
            ),
        );
    }
    s.commit().expect("R04 child: commit");
}

fn r04_read_manifest(path: &Path) -> std::collections::BTreeMap<String, u64> {
    let mut out = std::collections::BTreeMap::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            let mut it = line.split_whitespace();
            if let (Some(tag), Some(rows)) = (it.next(), it.next()) {
                if let Ok(n) = rows.parse::<u64>() {
                    out.insert(tag.to_string(), n);
                }
            }
        }
    }
    out
}

/// 全表扫描 (id, payload);按主键升序返回,用于逐行比对。
fn r04_full_scan(s: &mut geekdb::v1::Session) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    for r in rows_of(s, "SELECT id, payload FROM R4") {
        match (&r[0], &r[1]) {
            (Value::BigInt(i), Value::Text(p)) => out.push((*i as u64, p.clone())),
            other => panic!("R04: unexpected row shape {other:?}"),
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// R04 主矩阵:6 边界 × 20 固定种子
// ---------------------------------------------------------------------------

#[cfg(feature = "failpoints")]
#[test]
fn r04_crash_boundary_recovery_matrix() {
    use std::os::unix::process::ExitStatusExt;

    let mut total_runs = 0usize;
    for boundary in R04_BOUNDARIES {
        // T3 是否在崩溃后必须可见。
        // 冻结提交协议:记录 sync 完成即视为提交点,因此 after_sync 之后(含)都可见;
        // mid_write 只有半条记录,必须被当成截断尾部丢弃。
        let t3_visible = boundary != "v1_wal_mid_write";
        // 崩溃是否发生在 commit() 返回之前:仅两个 WAL 边界。
        let abort_inside_commit = boundary == "v1_wal_mid_write" || boundary == "v1_wal_after_sync";
        let mut evid = Vec::new();
        for i in 0..R04_SEEDS_PER_BOUNDARY {
            let seed = R04_SEED_BASE + i as u64;
            let (n1, n2, n3, plen) = r04_sizes(seed);
            let run = temp_dir("matrix");
            let db_dir = run.join("db");
            fs::create_dir_all(&db_dir).expect("create db dir");
            let steps = run.join("steps.log");
            let manifest = run.join("commits.manifest");
            fs::write(&steps, "").expect("init steps");
            fs::write(&manifest, "").expect("init manifest");
            total_runs += 1;

            // 1) 基线进程(无注入)。
            let base = run_r04_child(&r04_env(&db_dir, &steps, &manifest, seed, &[("GEEKDB_R04_ACTION", "baseline")]));
            assert!(
                base.status.success(),
                "R04 [{boundary} seed {seed}:#0 baseline]: child failed: {}\nstdout={:?}\nstderr={}",
                base.status,
                base.lines,
                base.stderr
            );
            assert!(base.lines.iter().any(|l| l.starts_with("R4-BASELINE=")), "baseline produced no protocol output: {:?}", base.lines);

            // 2) 崩溃进程。
            let mut crash_env = r04_env(&db_dir, &steps, &manifest, seed, &[("GEEKDB_R04_ACTION", "crash")]);
            crash_env.push(("GEEKDB_FAILPOINT", boundary.to_string()));
            let crash = run_r04_child(&crash_env);
            assert!(
                !crash.status.success(),
                "R04 [{boundary} seed {seed}]: the injected process must not exit normally (status {:?}); \
                 the failpoint did not fire — such a run may not be counted as a pass",
                crash.status
            );
            assert!(
                crash.stderr.contains(&format!("GEEKDB_FAILPOINT:{boundary}")),
                "R04 [{boundary} seed {seed}]: stderr must name the injection point, got:\n{}",
                crash.stderr
            );
            assert_eq!(
                crash.status.signal(),
                Some(6),
                "R04 [{boundary} seed {seed}]: abort() must surface as SIGABRT(6), got {:?}",
                crash.status
            );

            // 3) 崩溃确实发生在预期阶段。
            let steps_txt = fs::read_to_string(&steps).expect("read steps");
            let reached: Vec<&str> = steps_txt.lines().collect();
            assert!(reached.contains(&"t2_committed"), "R04 [{boundary} seed {seed}]: baseline commits missing: {reached:?}");
            if abort_inside_commit {
                assert!(!reached.contains(&"t3_acked"), "R04 [{boundary} seed {seed}]: this boundary aborts inside commit(), so the client must NOT have received an ack: {reached:?}");
            } else {
                assert!(reached.contains(&"t3_acked"), "R04 [{boundary} seed {seed}]: this boundary is after the commit protocol: {reached:?}");
                assert!(!reached.contains(&"checkpoint_done"), "R04 [{boundary} seed {seed}]: the crash must land inside the checkpoint: {reached:?}");
            }

            // 4) 崩溃现场的独立 WAL 审计。
            let wal = R04Wal::load(&db_dir);
            match (&wal.torn, boundary) {
                (Some(_), "v1_wal_mid_write") => {}
                (None, "v1_wal_mid_write") => panic!(
                    "R04 [{boundary} seed {seed}]: a half-written commit record must leave a torn tail, got an intact WAL"
                ),
                (Some((seg, off)), _) => panic!(
                    "R04 [{boundary} seed {seed}]: only v1_wal_mid_write may leave an incomplete record; \
                     segment {seg} offset {off} is not a legal record boundary"
                ),
                (None, _) => {}
            }
            let ids = wal.ids();
            for w in ids.windows(2) {
                assert_eq!(w[1], w[0] + 1, "R04 [{boundary} seed {seed}]: WAL segment ids must be contiguous, got {ids:?}");
            }
            // lsn 口径(冻结契约的组合读法):
            //   §1 记录头 lsn「全局单调递增」→ 整体不得回退;
            //   §4 阶段 B 明确 Checkpoint 记录的 lsn = 最后提交 lsn,
            //     所以 Checkpoint 与前一条 Commit 同 lsn 是**规范要求的**状态
            //     (正是 B/C 崩溃窗口必须能被恢复的前提);若按“逐记录严格”字面执行,
            //     §4 承诺的 B 后崩溃反而无法打开,故严格性只作用于 Commit 之间。
            //   §5e 的「lsn 严格递增」据此判定为 Commit 序列严格 + 整体不回退。
            let mut last_commit_lsn = 0u64;
            let mut last_any = 0u64;
            let mut latest_checkpoint_lsn: Option<u64> = None;
            for rec in &wal.records {
                assert!(rec.lsn >= 1, "R04 [{boundary} seed {seed}]: WAL lsn must start at 1");
                assert!(rec.lsn >= last_any, "R04 [{boundary} seed {seed}]: lsn must never regress, got {:?}", wal.records.iter().map(|r| r.lsn).collect::<Vec<_>>());
                if rec.kind == RECORD_COMMIT {
                    assert!(rec.lsn > last_commit_lsn, "R04 [{boundary} seed {seed}]: commit record lsns must strictly increase, got {:?}", wal.records.iter().map(|r| (r.kind, r.lsn)).collect::<Vec<_>>());
                    last_commit_lsn = rec.lsn;
                } else {
                    let cl = rec.checkpoint_lsn.expect("checkpoint record must carry checkpoint_lsn");
                    assert_eq!(rec.lsn, cl, "R04 [{boundary} seed {seed}]: §4B — the checkpoint record's header lsn must be the lsn it covers");
                    // 只有当被覆盖的 Commit 记录仍留在 WAL 里时才能直接比较;若阶段 D
                    // 已回收那些段(本用例段大小 4 KiB),checkpoint 记录可以合法地打头。
                    if last_commit_lsn > 0 {
                        assert!(cl <= last_commit_lsn, "R04 [{boundary} seed {seed}]: §4B — checkpoint_lsn must be the last committed lsn, got {cl} > {last_commit_lsn}");
                    }
                    latest_checkpoint_lsn = Some(latest_checkpoint_lsn.map_or(cl, |p| p.max(cl)));
                }
                last_any = rec.lsn;
            }
            // §4B/C 的口径应该对「最新」那条 Checkpoint 记录成立:旧 Checkpoint
            // 记录可能仍留在段里,而 page 0 已被更晚的 C 阶段推进,不能逐条拿
            // 当前 page 0 anchor 与旧记录比较。B 后 C 前崩溃时 page 0 落后,
            // C 后崩溃时 page 0 已等于最新 checkpoint_lsn。
            if let Some(latest_cl) = latest_checkpoint_lsn {
                let meta_page = read_data_page(&db_dir.join("data.gdb"), 0);
                let disk_anchor = u64_at(&meta_page, 48);
                assert!(
                    disk_anchor <= latest_cl,
                    "R04 [{boundary} seed {seed}]: §4B/C — page 0 anchor must be the published checkpoint lsn or an older one (B landed, C not yet), got {disk_anchor} > {latest_cl}"
                );
            }
            // 只有 mid_write 会让 T3 的 commit 记录消失。
            let commits = wal.records.iter().filter(|r| r.kind == RECORD_COMMIT).count();
            println!(
                "EVIDENCE R04 {boundary} seed {seed} rows={} torn={:?} segments={:?} commits={} wal_bytes={} t3_visible={t3_visible}",
                n1 + n2 + if t3_visible { n3 } else { 0 },
                wal.torn,
                ids,
                commits,
                wal.total_bytes(),
            );

            // 5) 恢复进程:可见性 + 索引一致性 + 续写 T4 + 检查点。
            let verify = run_r04_child(&r04_env(
                &db_dir,
                &steps,
                &manifest,
                seed,
                &[
                    ("GEEKDB_R04_ACTION", "verify"),
                    ("GEEKDB_R04_EXPECT_T3", if t3_visible { "visible" } else { "invisible" }),
                    ("GEEKDB_R04_WRITE_T4", "yes"),
                ],
            ));
            assert!(
                verify.status.success(),
                "R04 [{boundary} seed {seed}]: recovery process failed: {}\nstdout={:?}\nstderr={}",
                verify.status,
                verify.lines,
                verify.stderr
            );
            assert!(verify.lines.iter().any(|l| l.starts_with("R4-OPEN=Ok")), "R04 [{boundary} seed {seed}]: the recovered database must open cleanly");
            assert!(verify.lines.iter().any(|l| l.starts_with("R4-T4-WRITTEN=")), "R04 [{boundary} seed {seed}]: database must accept new commits after recovery");

            // 6) 崩溃现场的段集合 + 恢复后重入回收。
            let after = R04Wal::load(&db_dir);
            println!(
                "EVIDENCE R04 {boundary} seed {seed}: segments {} -> {} (reclaim reentrant), wal bytes {} -> {}",
                ids.len(),
                after.ids().len(),
                wal.total_bytes(),
                after.total_bytes()
            );
            assert!(after.torn.is_none(), "R04 [{boundary} seed {seed}]: the WAL must be intact after recovery, got {:?}", after.torn);
            let after_ids = after.ids();
            for w in after_ids.windows(2) {
                assert_eq!(w[1], w[0] + 1, "R04 [{boundary} seed {seed}]: post-recovery segments must stay contiguous: {after_ids:?}");
            }
            if boundary == "v1_checkpoint_before_delete" {
                // 阶段 C 已完成、阶段 D 未执行:崩溃时旧段还在,恢复重入后必须回收。
                assert!(
                    ids.len() >= 2,
                    "R04 [{boundary} seed {seed}]: the fixture must actually leave reclaimable old segments behind, got {ids:?}"
                );
                assert!(
                    after_ids.len() < ids.len(),
                    "R04 [{boundary} seed {seed}]: reentrant reclaim must delete the stale segments ({ids:?} -> {after_ids:?})"
                );
            }

            // 7) 二次恢复进程:确认恢复后续写的 T4 仍然持久。
            let recheck = run_r04_child(&r04_env(
                &db_dir,
                &steps,
                &manifest,
                seed,
                &[
                    ("GEEKDB_R04_ACTION", "recheck"),
                    ("GEEKDB_R04_EXPECT_T3", if t3_visible { "visible" } else { "invisible" }),
                    ("GEEKDB_R04_EXPECT_T4", "visible"),
                ],
            ));
            assert!(
                recheck.status.success(),
                "R04 [{boundary} seed {seed}]: second recovery failed: {}\nstdout={:?}\nstderr={}",
                recheck.status,
                recheck.lines,
                recheck.stderr
            );

            // 8) 最终状态:只允许“已确认”的行存在。
            let final_db = Database::open_with_config(&db_dir, r04_config()).expect("final open");
            let mut fs_ = final_db.session().expect("final session");
            let want_rows = n1 + n2 + if t3_visible { n3 } else { 0 } + R04_T4_ROWS;
            let rows = count_of(&mut fs_, "SELECT COUNT(*) FROM R4");
            assert_eq!(rows as u64, want_rows, "R04 [{boundary} seed {seed}]: final row count (plen {plen} bytes/row)");
            // 磁盘审计:恢复后每个可达页的校验和必须合法。
            let meta = read_data_page(&db_dir.join("data.gdb"), 0);
            assert_eq!(&meta[0..1], &[PAGE_META], "R04 [{boundary} seed {seed}]: page 0 must stay a meta page");
            assert_eq!(u32_at(&meta, 16), META_MAGIC, "R04 [{boundary} seed {seed}]: meta magic");
            assert_eq!(u32_at(&meta, 12), page_checksum(&meta), "R04 [{boundary} seed {seed}]: recovered page 0 checksum");
            let total_pages = u64_at(&meta, 56) as u32;
            let mut torn_pages = 0usize;
            for pid in 1..total_pages {
                let p = read_data_page(&db_dir.join("data.gdb"), pid);
                if p[0] == PAGE_LEAF && page_checksum(&p) != u32_at(&p, 12) {
                    torn_pages += 1;
                }
            }
            assert_eq!(torn_pages, 0, "R04 [{boundary} seed {seed}]: no reachable data page may stay torn after recovery");
            println!("EVIDENCE R04 {boundary} seed {seed}: final rows={rows} data pages={total_pages}");
            evid.push(seed);
            let _ = fs::remove_dir_all(&run);
        }
        assert_eq!(evid.len() as u64, R04_SEEDS_PER_BOUNDARY, "R04 [{boundary}]: every fixed seed must run");
        println!("EVIDENCE R04 boundary {boundary}: {}/{} seeds completed", evid.len(), R04_SEEDS_PER_BOUNDARY);
    }
    assert_eq!(total_runs, 120, "R04: 6 boundaries x 20 seeds = 120 crash runs");
    println!("EVIDENCE R04 matrix: 120 subprocess aborts across 6 boundaries (process interruption, NOT real power loss)");
}

// ---------------------------------------------------------------------------
// R04 损坏场景:必须显式失败,不得静默
// ---------------------------------------------------------------------------

#[test]
fn r04_explicit_corruption_failures() {
    let dir = temp_dir("corrupt");
    fs::create_dir_all(&dir).expect("create db dir");
    {
        let db = Database::open_with_config(&dir, r04_config()).expect("open fixture");
        let mut s = db.session().unwrap();
        must_exec(&mut s, "CREATE TABLE C4 (id BIGINT PRIMARY KEY, payload TEXT)");
        for round in 0..6u64 {
            s.begin().expect("begin");
            for i in 0..40u64 {
                let id = round * 40 + i + 1;
                must_exec(
                    &mut s,
                    &format!("INSERT INTO C4 VALUES ({id}, {})", sql_quote(&r04_payload(4, id, 700))),
                );
            }
            s.commit().expect("commit");
        }
        assert_eq!(count_of(&mut s, "SELECT COUNT(*) FROM C4"), 240);
    }
    let wal = R04Wal::load(&dir);
    println!(
        "EVIDENCE R04 corruption fixture: segments {:?} records {} wal bytes {} data pages {}",
        wal.ids(),
        wal.records.len(),
        wal.total_bytes(),
        fs::metadata(dir.join("data.gdb")).unwrap().len() / PAGE_SIZE as u64
    );
    assert!(wal.records.len() >= 7, "fixture must retain several intact WAL records");
    assert!(wal.torn.is_none(), "fixture WAL must be intact before injection");

    // a) meta 页比特翻转 → open 必须 PageCorrupted,并且不得改动文件。
    {
        let path = dir.join("data.gdb");
        let mut injected = fs::read(&path).unwrap();
        injected[5] ^= 0x40; // 页头 flags(必检字段区)
        fs::write(&path, &injected).unwrap();
        let err = open_expect_err(&dir, r04_config(), "a damaged meta page must refuse to open");
        println!("EVIDENCE R04 corrupt meta page -> {}", err_tag(&err));
        assert!(matches!(err, DbError::PageCorrupted(_)), "R04: a damaged meta page must be PageCorrupted, got {err:?}");
        assert_eq!(fs::read(&path).unwrap(), injected, "R04: refusing to open must not touch the corrupted file");
        // 后续分支需要干净夹具:损坏的 page 0 无法“修复”(校验和不可重算而不碰产品代码),
        // 因此重建同名目录,避免把损坏状态带进下一个分支。
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        rebuild_corrupt_fixture_at(&dir);
    }

    // b) 检查点之后翻掉一个可达叶子页 → 读该页必须 PageCorrupted,不得静默返回数据。
    {
        let path = dir.join("data.gdb");
        let db = Database::open_with_config(&dir, r04_config()).expect("reopen fixture");
        db.checkpoint().expect("checkpoint so the rows live in data.gdb");
        // 进程级 fcntl 锁:同一进程第二次 open 会被拒(DatabaseBusy,见 R06),
        // 因此先释放检查点句柄。
        drop(db);
        let meta = read_data_page(&path, 0);
        let total = u64_at(&meta, 56) as u32;
        let catalog_root = u32_at(&meta, 28);
        let mut victim = None;
        for pid in 1..total {
            let p = read_data_page(&path, pid);
            if p[0] == PAGE_LEAF && pid != catalog_root && page_checksum(&p) == u32_at(&p, 12) {
                victim = Some(pid);
                break;
            }
        }
        let pid = victim.expect("fixture must contain intact leaf pages");
        let mut bytes = fs::read(&path).unwrap();
        let off = pid as usize * PAGE_SIZE + 512;
        bytes[off] ^= 0x80; // 行内容区
        fs::write(&path, &bytes).unwrap();
        let db2 = Database::open_with_config(&dir, r04_config()).expect("open must not prevalidate every page");
        let mut s2 = db2.session().unwrap();
        let err = match s2.execute("SELECT COUNT(*) FROM C4") {
            Ok(o) => panic!("R04: a corrupted leaf page silently returned {:?} — silent data loss", o.rows),
            Err(e) => e,
        };
        println!("EVIDENCE R04 corrupt leaf page {pid} (after checkpoint) -> {}", err_tag(&err));
        assert!(matches!(err, DbError::PageCorrupted(_)), "R04: reading a corrupted data page must be PageCorrupted, got {err:?}");
        drop(s2);
        drop(db2);
    }

    // c) WAL 头部 record_len 篡改(中段)→ 必须 WalCorrupted,不得当成截尾。
    {
        let d = temp_dir("wal_len");
        rebuild_corrupt_fixture_at(&d);
        let (seg, off) = first_commit_record(&d);
        let mut bytes = fs::read(&seg).unwrap();
        bytes[off] ^= 0x01; // record_len 低字节
        fs::write(&seg, &bytes).unwrap();
        let err = open_expect_err(&d, r04_config(), "a broken record_len must be reported");
        println!("EVIDENCE R04 wal record_len corruption -> {}", err_tag(&err));
        assert!(matches!(err, DbError::WalCorrupted(_)), "R04: wal-checkpoint.md §3 — record_len 损坏不得伪装成截尾, got {err:?}");
        let _ = fs::remove_dir_all(&d);
    }

    // d1) 记录 payload 结构被篡改(page_count 与 payload_len 不符)并重算 CRC →
    //     wal-checkpoint.md §3e:checksum 通过但 payload 结构非法,必须 WalCorrupted。
    {
        let d = temp_dir("wal_struct");
        rebuild_corrupt_fixture_at(&d);
        let (seg, off) = first_commit_record(&d);
        let mut bytes = fs::read(&seg).unwrap();
        let len = u32_at(&bytes, off) as usize;
        {
            let rec = &mut bytes[off..off + len];
            rec[WAL_HEADER_LEN] ^= 0x01; // page_count 低字节
            let n = rec.len();
            let crc = wal_record_checksum(&rec[4..n - 4]);
            rec[n - 4..].copy_from_slice(&crc.to_le_bytes());
        }
        fs::write(&seg, &bytes).unwrap();
        // 先自证:改写后的记录 CRC 是合法的,因此失败只可能来自结构校验。
        let chk = {
            let rec = &bytes[off..off + len];
            wal_record_checksum(&rec[4..rec.len() - 4]) == u32_at(rec, rec.len() - 4)
        };
        assert!(chk, "sanity: the injected record must stay CRC-valid so the structure check is what fails");
        let err = open_expect_err(&d, r04_config(), "an inconsistent page_count must be rejected");
        println!("EVIDENCE R04 wal payload structure corruption (crc still valid) -> {}", err_tag(&err));
        assert!(matches!(err, DbError::WalCorrupted(_)), "R04: wal-checkpoint.md §3e — payload 结构不符必须 WalCorrupted, got {err:?}");
        let _ = fs::remove_dir_all(&d);
    }

    // d2) 记录内页镜像的 page_type 被篡改并重算 CRC → 页级字段非法,
    //     按 storage-format.md §3.2/§3.3 归类为 PageCorrupted(同样不得静默)。
    {
        let d = temp_dir("wal_img");
        rebuild_corrupt_fixture_at(&d);
        let (seg, off) = first_commit_record(&d);
        let mut bytes = fs::read(&seg).unwrap();
        let len = u32_at(&bytes, off) as usize;
        {
            let rec = &mut bytes[off..off + len];
            rec[WAL_HEADER_LEN + 8] ^= 0x04; // 第一个页镜像的 page_type 位
            let n = rec.len();
            let crc = wal_record_checksum(&rec[4..n - 4]);
            rec[n - 4..].copy_from_slice(&crc.to_le_bytes());
        }
        fs::write(&seg, &bytes).unwrap();
        let err = open_expect_err(&d, r04_config(), "an illegal page type inside a WAL image must be caught");
        println!("EVIDENCE R04 wal page-image type corruption -> {}", err_tag(&err));
        assert!(
            matches!(err, DbError::PageCorrupted(_) | DbError::WalCorrupted(_)),
            "R04: a tampered page image must fail explicitly, got {err:?}"
        );
        assert_eq!(err_tag(&err), "PageCorrupted", "R04: 页类型字段非法按 storage-format.md §3.3 归类为 PageCorrupted");
        let _ = fs::remove_dir_all(&d);
    }

    // e) 中间段缺失 → §3 要求段号严格连续,必须 WalCorrupted。
    {
        let d = temp_dir("wal_hole");
        rebuild_corrupt_fixture_at(&d);
        let w = R04Wal::load(&d);
        let ids = w.ids();
        assert!(ids.len() >= 3, "fixture needs >= 3 segments to carve a hole, got {ids:?}");
        let hole = ids[1];
        fs::remove_file(d.join("wal").join(format!("wal-{hole:06}.log"))).expect("delete middle segment");
        let err = open_expect_err(&d, r04_config(), "a missing middle segment must be detected");
        println!("EVIDENCE R04 missing middle segment {hole} -> {}", err_tag(&err));
        assert!(matches!(err, DbError::WalCorrupted(_)), "R04: wal-checkpoint.md §3 — 段序号缺号必须 WalCorrupted, got {err:?}");
        let _ = fs::remove_dir_all(&d);
    }

    // f) LSN 回退并重算 CRC(不是校验和能发现的问题)→ 结构校验必须失败。
    {
        let d = temp_dir("wal_lsn");
        rebuild_corrupt_fixture_at(&d);
        let w = R04Wal::load(&d);
        let commits: Vec<&R04Rec> = w.records.iter().filter(|r| r.kind == RECORD_COMMIT).collect();
        assert!(commits.len() >= 3, "fixture needs >= 3 commit records");
        let target = commits[2];
        let seg = d.join("wal").join(format!("wal-{:06}.log", target.seg));
        let mut bytes = fs::read(&seg).unwrap();
        {
            let rec = &mut bytes[target.offset..target.offset + target.len];
            rec[20..28].copy_from_slice(&commits[0].lsn.to_le_bytes());
            let n = rec.len();
            let crc = wal_record_checksum(&rec[4..n - 4]);
            rec[n - 4..].copy_from_slice(&crc.to_le_bytes());
        }
        fs::write(&seg, &bytes).unwrap();
        let err = open_expect_err(&d, r04_config(), "an LSN regression with a valid CRC must still fail");
        println!("EVIDENCE R04 lsn regression (crc recomputed) -> {}", err_tag(&err));
        assert!(matches!(err, DbError::WalCorrupted(_)), "R04: wal-checkpoint.md §3 — lsn 严格递增校验必须生效, got {err:?}");
        let _ = fs::remove_dir_all(&d);
    }

    let _ = fs::remove_dir_all(&dir);
}

fn rebuild_corrupt_fixture_at(dir: &Path) {
    {
        let db = Database::open_with_config(dir, r04_config()).expect("open wal fixture");
        let mut s = db.session().unwrap();
        must_exec(&mut s, "CREATE TABLE C4 (id BIGINT PRIMARY KEY, payload TEXT)");
        for round in 0..6u64 {
            s.begin().expect("begin");
            for i in 0..20u64 {
                let id = round * 20 + i + 1;
                must_exec(
                    &mut s,
                    &format!("INSERT INTO C4 VALUES ({id}, {})", sql_quote(&r04_payload(4, id, 900))),
                );
            }
            s.commit().expect("commit");
        }
        assert_eq!(count_of(&mut s, "SELECT COUNT(*) FROM C4"), 120);
    }
    let w = R04Wal::load(dir);
    println!("EVIDENCE R04 wal fixture: segments {:?} records {}", w.ids(), w.records.len());
    assert!(w.torn.is_none(), "fixture WAL must be intact before injection");
}

fn first_commit_record(dir: &Path) -> (PathBuf, usize) {
    let w = R04Wal::load(dir);
    let r = w
        .records
        .iter()
        .find(|r| r.kind == RECORD_COMMIT)
        .expect("fixture commit record");
    (dir.join("wal").join(format!("wal-{:06}.log", r.seg)), r.offset)
}
