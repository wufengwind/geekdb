// zz_probe_tmp.rs — temporary QA probe (delete before commit).
#![allow(dead_code)]

use geekdb::v1::{Config, Database, ExecStats, OutcomeKind};
use geekdb::{DbError, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PAGE_SIZE: usize = 4096;

// ----------------------------------------------------------------- crc32 (IEEE)
fn crc32_ieee(bytes: &[u8]) -> u32 {
    fn table() -> [u32; 256] {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut j = 0;
            while j < 8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                j += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    }
    static mut TABLE: [u32; 256] = [0; 256];
    // simple, avoid unsafe: rebuild each call is fine for probes; final test uses OnceLock.
    let t = table();
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc = t[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

struct Disk {
    file: File,
    pages: u64,
}

impl Disk {
    fn open(path: &Path) -> Disk {
        let file = OpenOptions::new().read(true).open(path).unwrap();
        let len = file.metadata().unwrap().len();
        Disk { file, pages: len / PAGE_SIZE as u64 }
    }
    fn page(&mut self, id: u32) -> Option<[u8; PAGE_SIZE]> {
        if id as u64 >= self.pages {
            return None;
        }
        self.file.seek(SeekFrom::Start(id as u64 * PAGE_SIZE as u64)).unwrap();
        let mut buf = [0u8; PAGE_SIZE];
        self.file.read_exact(&mut buf).unwrap();
        Some(buf)
    }
}

fn u16b(p: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(p[o..o + 2].try_into().unwrap())
}
fn u32b(p: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(p[o..o + 4].try_into().unwrap())
}
fn u64b(p: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(p[o..o + 8].try_into().unwrap())
}

fn checksum_ok(p: &[u8; PAGE_SIZE]) -> bool {
    let stored = u32b(p, 12);
    let mut buf = Vec::with_capacity(4084);
    buf.extend_from_slice(&p[0..12]);
    buf.extend_from_slice(&p[16..]);
    stored == crc32_ieee(&buf)
}

#[derive(Debug)]
#[allow(dead_code)]
struct MetaDisk {
    magic: u32,
    version: u16,
    page_size: u32,
    catalog_root: u32,
    freelist_head: u32,
    freelist_count: u32,
    next_table_id: u64,
    last_checkpoint_lsn: u64,
    total_pages: u64,
}

fn parse_meta(p: &[u8; PAGE_SIZE]) -> MetaDisk {
    MetaDisk {
        magic: u32b(p, 16),
        version: u16b(p, 20),
        page_size: u32b(p, 24),
        catalog_root: u32b(p, 28),
        freelist_head: u32b(p, 32),
        freelist_count: u32b(p, 36),
        next_table_id: u64b(p, 40),
        last_checkpoint_lsn: u64b(p, 48),
        total_pages: u64b(p, 56),
    }
}

#[derive(Debug, Clone)]
enum KeyVal {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
}

fn decode_key(bytes: &[u8]) -> Vec<KeyVal> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            0x00 => {
                out.push(KeyVal::Null);
                i += 1;
            }
            0x01 => {
                out.push(KeyVal::Bool(false));
                i += 1;
            }
            0x02 => {
                out.push(KeyVal::Bool(true));
                i += 1;
            }
            0x03 => {
                let raw = u64::from_be_bytes(bytes[i + 1..i + 9].try_into().unwrap());
                out.push(KeyVal::Int(((raw ^ 0x8000_0000_0000_0000) as i64)));
                i += 9;
            }
            0x04 => {
                i += 1;
                let mut raw = Vec::new();
                while i < bytes.len() && bytes[i] != 0x00 {
                    if bytes[i] == 0x00 && i + 1 < bytes.len() && bytes[i + 1] == 0xFF {
                        raw.push(0u8);
                        i += 2;
                    } else {
                        raw.push(bytes[i]);
                        i += 1;
                    }
                }
                i += 1;
                out.push(KeyVal::Text(String::from_utf8_lossy(&raw).into_owned()));
            }
            tag => panic!("bad key tag {tag:#04x} at {i}"),
        }
    }
    out
}

fn encode_bigint(v: i64) -> Vec<u8> {
    let mut out = vec![0x03];
    out.extend_from_slice(&((v as u64) ^ 0x8000_0000_0000_0000).to_be_bytes());
    out
}

#[derive(Debug)]
enum RawValue {
    Inline(Vec<u8>),
    Overflow { first: u32, total: u32 },
}

fn leaf_cells(p: &[u8; PAGE_SIZE]) -> Vec<(Vec<u8>, RawValue)> {
    let count = u16b(p, 16) as usize;
    let mut out = Vec::with_capacity(count);
    for slot in 0..count {
        let off = u16b(p, 28 + slot * 2) as usize;
        let klen = u16b(p, off) as usize;
        let key = p[off + 2..off + 2 + klen].to_vec();
        let kind = p[off + 2 + klen];
        let vlen = u32b(p, off + 3 + klen) as usize;
        let vbytes = &p[off + 7 + klen..off + 7 + klen + vlen];
        out.push((
            key,
            match kind {
                0 => RawValue::Inline(vbytes.to_vec()),
                1 => RawValue::Overflow {
                    first: u32b(vbytes, 0),
                    total: u32b(vbytes, 4),
                },
                k => panic!("bad value kind {k}"),
            },
        ));
    }
    out
}

fn internal_cells(p: &[u8; PAGE_SIZE]) -> (Vec<(Vec<u8>, u32)>, u32) {
    let count = u16b(p, 16) as usize;
    let rightmost = u32b(p, 20);
    let mut out = Vec::with_capacity(count);
    for slot in 0..count {
        let off = u16b(p, 28 + slot * 2) as usize;
        let klen = u16b(p, off) as usize;
        let key = p[off + 2..off + 2 + klen].to_vec();
        let child = u32b(p, off + 2 + klen);
        out.push((key, child));
    }
    (out, rightmost)
}

fn read_value(disk: &mut Disk, raw: &RawValue) -> Vec<u8> {
    match raw {
        RawValue::Inline(b) => b.clone(),
        RawValue::Overflow { first, total } => {
            let mut out = Vec::new();
            let mut next = *first;
            while next != 0 {
                let page = disk.page(next).expect("overflow page");
                let n = u32b(&page, 16);
                let len = u16b(&page, 20) as usize;
                out.extend_from_slice(&page[24..24 + len]);
                next = n;
            }
            assert_eq!(out.len(), *total as usize);
            out
        }
    }
}

// ----------------------------------------------------------------- WAL reader
#[derive(Debug)]
struct WalRec {
    seq: u64,
    record_len: usize,
    record_type: u8,
    txn_id: u64,
    lsn: u64,
    payload_len: usize,
    page_ids: Vec<u32>,
    checkpoint_lsn: Option<u64>,
    checksum_ok: bool,
    complete: bool,
}

fn wal_segments(dir: &Path) -> Vec<(u64, PathBuf, u64)> {
    let mut out = Vec::new();
    let wal = dir.join("wal");
    if !wal.exists() {
        return out;
    }
    for entry in fs::read_dir(&wal).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix("wal-") {
            if let Some(num) = rest.strip_suffix(".log") {
                out.push((num.parse::<u64>().unwrap(), path.clone(), fs::metadata(&path).unwrap().len()));
            }
        }
    }
    out.sort();
    out
}

fn wal_records(dir: &Path) -> Vec<WalRec> {
    let mut out = Vec::new();
    for (seq, path, size) in wal_segments(dir) {
        let bytes = fs::read(&path).unwrap();
        let mut off = 0usize;
        while off < bytes.len() {
            if off + 32 > bytes.len() {
                out.push(WalRec {
                    seq,
                    record_len: 0,
                    record_type: 0,
                    txn_id: 0,
                    lsn: 0,
                    payload_len: 0,
                    page_ids: vec![],
                    checkpoint_lsn: None,
                    checksum_ok: false,
                    complete: false,
                });
                break;
            }
            let record_len = u32b(&bytes, off) as usize;
            let magic = u32b(&bytes, off + 4);
            let record_type = bytes[off + 10];
            let txn_id = u64b(&bytes, off + 12);
            let lsn = u64b(&bytes, off + 20);
            let payload_len = u32b(&bytes, off + 28) as usize;
            let complete = record_len >= 36 && off + record_len <= bytes.len();
            let checksum_ok = complete && {
                let stored = u32b(&bytes, off + record_len - 4);
                stored == crc32_ieee(&bytes[off + 4..off + record_len - 4])
            };
            let mut page_ids = Vec::new();
            let mut checkpoint_lsn = None;
            if complete && magic == 0x4C41_5747 {
                let payload = &bytes[off + 32..off + 32 + payload_len];
                if record_type == 1 {
                    let count = u32b(payload, 0);
                    let mut p = 4usize;
                    for _ in 0..count {
                        page_ids.push(u32b(payload, p));
                        p += 4 + PAGE_SIZE;
                    }
                } else if record_type == 2 {
                    checkpoint_lsn = Some(u64b(payload, 0));
                }
            }
            out.push(WalRec {
                seq,
                record_len,
                record_type,
                txn_id,
                lsn,
                payload_len,
                page_ids,
                checkpoint_lsn,
                checksum_ok,
                complete,
            });
            if !complete {
                break;
            }
            off += record_len;
        }
        let _ = size;
    }
    out
}

fn wal_total_bytes(dir: &Path) -> u64 {
    wal_segments(dir).iter().map(|(_, _, len)| len).sum()
}

fn temp(label: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("geekdb_zzp_{}_{}", label, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn drain_stats(s: &mut geekdb::v1::Session, sql: &str) -> (ExecStats, usize) {
    let mut rows = s.query(sql).unwrap();
    let mut n = 0usize;
    while let Some(_) = rows.next() {
        n += 1;
    }
    (rows.stats(), n)
}

#[test]
fn probe_stats_and_errors() {
    let dir = temp("stats");
    let db = Database::open_with_config(
        &dir,
        Config {
            buffer_pool_bytes: 8 * 1024 * 1024,
            wal_segment_bytes: 8192,
            wal_checkpoint_threshold_bytes: 0,
            lock_timeout: Duration::from_millis(200),
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = db.session().unwrap();
    s.execute("CREATE TABLE t (id BIGINT PRIMARY KEY, g BIGINT, u BIGINT UNIQUE, p TEXT)")
        .unwrap();
    s.begin().unwrap();
    for i in 1..=3000i64 {
        s.execute(
            &format!(
                "INSERT INTO t VALUES ({}, {}, {}, 'x{:050}')",
                i,
                i % 20,
                i,
                i
            ),
        )
        .unwrap();
    }
    s.commit().unwrap();
    db.checkpoint().unwrap();

    println!("--- EXPLAIN outputs");
    for sql in [
        "EXPLAIN SELECT id FROM t WHERE id = 5",
        "EXPLAIN SELECT id FROM t WHERE id >= 5 AND id < 10",
        "EXPLAIN SELECT id FROM t WHERE g = 3",
        "EXPLAIN SELECT id FROM t WHERE g > 3 AND g < 5",
        "EXPLAIN SELECT id FROM t WHERE u = 7",
        "EXPLAIN SELECT id FROM t",
        "EXPLAIN SELECT id, p FROM t ORDER BY id LIMIT 10",
        "EXPLAIN SELECT COUNT(*) FROM t",
        "EXPLAIN SELECT id FROM t WHERE id = 5 AND g = 1",
    ] {
        let o = s.execute(sql).unwrap();
        println!("EXPLAIN {sql}\n{}", o.explain.clone().unwrap_or_default());
        assert_eq!(o.kind, OutcomeKind::Explain);
    }

    println!("--- stats");
    let mut ps = s.prepare("SELECT id FROM t WHERE id = ?").unwrap();
    ps.bind(&[Value::BigInt(1234)]).unwrap();
    let (point_stats, n) = {
        let mut rows = ps.query(&mut s).unwrap();
        let mut n = 0;
        while let Some(_) = rows.next() {
            n += 1;
        }
        let st = rows.stats();
        drop(rows);
        (st, n)
    };
    println!("point lookup: {point_stats:?} rows={n}");
    let (full, nf) = drain_stats(&mut s, "SELECT id FROM t");
    println!("full scan: {full:?} rows={nf}");
    let (sec, ns) = drain_stats(&mut s, "SELECT id FROM t WHERE g = 3");
    println!("secondary eq: {sec:?} rows={ns}");
    let (rng, nr) = drain_stats(&mut s, "SELECT id FROM t WHERE id > 100 AND id <= 200");
    println!("pk range: {rng:?} rows={nr}");
    let (ordered, no) = drain_stats(&mut s, "SELECT id FROM t ORDER BY id");
    println!("ordered scan: {ordered:?} rows={no}");

    println!("--- wal layout before update");
    for r in wal_records(&dir) {
        println!(
            "  seg={} len={} ty={} txn={} lsn={} payload={} pages={:?} ckpt={:?} ok={} complete={}",
            r.seq, r.record_len, r.record_type, r.txn_id, r.lsn, r.payload_len, r.page_ids, r.checkpoint_lsn, r.checksum_ok, r.complete
        );
    }
    let base = wal_total_bytes(&dir);
    let data_len_before = fs::metadata(dir.join("data.gdb")).unwrap().len();
    s.execute("UPDATE t SET p = 'updated' WHERE id = 1500").unwrap();
    println!(
        "single-row UPDATE wal delta = {} data delta = {}",
        wal_total_bytes(&dir) - base,
        fs::metadata(dir.join("data.gdb")).unwrap().len() - data_len_before
    );
    let recs = wal_records(&dir);
    let last = recs.last().unwrap();
    println!("last record: ty={} lsn={} len={} pages={:?}", last.record_type, last.lsn, last.record_len, last.page_ids);
    let mut disk = Disk::open(&dir.join("data.gdb"));
    let meta = parse_meta(&disk.page(0).unwrap());
    println!("meta = {meta:?}");
    // walk catalog tree
    let mut stack = vec![meta.catalog_root];
    let mut catalog_pages = Vec::new();
    while let Some(p) = stack.pop() {
        catalog_pages.push(p);
        let page = disk.page(p).unwrap();
        if page[0] == 3 {
            let (cells, right) = internal_cells(&page);
            for (_, child) in cells {
                stack.push(child);
            }
            stack.push(right);
        }
    }
    println!("catalog pages = {catalog_pages:?}");
    println!("overlap with last record: {:?}", last.page_ids.iter().filter(|id| catalog_pages.contains(id)).collect::<Vec<_>>());
    // find row root for table t through catalog leaf values
    for &p in &catalog_pages {
        let page = disk.page(p).unwrap();
        if page[0] == 4 {
            for (key, val) in leaf_cells(&page) {
                let kv = decode_key(&key);
                let v = read_value(&mut disk, &val);
                println!("catalog cell key={kv:?} value={}", String::from_utf8_lossy(&v));
            }
        }
    }

    println!("--- errors");
    fn check(s: &mut geekdb::v1::Session, sql: &str) {
        match s.execute(sql) {
            Ok(o) => println!("  OK   {sql} -> affected={}", o.affected),
            Err(e) => println!("  ERR  {sql} -> {e:?}"),
        }
    }
    check(&mut s, "INSERT INTO t VALUES (1, 1, 1, 'dup')");
    check(&mut s, "INSERT INTO t VALUES (3001, 1, 5, 'dupuniq')");
    check(&mut s, "INSERT INTO t VALUES (3002, 1, NULL, 'n1')");
    check(&mut s, "INSERT INTO t VALUES (3003, 1, NULL, 'n2')");
    check(&mut s, "INSERT INTO t VALUES (3004, 'text', 3004, 'x')");
    check(&mut s, "INSERT INTO nope VALUES (1)");
    check(&mut s, "SELECT * FRM t");
    check(&mut s, "SELECT 1/0");
    check(&mut s, "SELECT id FROM t WHERE id = ?");
    check(&mut s, "SELECT MAX(id) + 9223372036854775807 FROM t");
    check(&mut s, "UPDATE t SET g = 3 WHERE id = 5");
    let o = s.execute("SELECT COUNT(*) FROM t").unwrap();
    println!("  count after errors = {:?}", o.rows);
    s.begin().unwrap();
    s.execute("INSERT INTO t VALUES (4000, 7, 4000, 'after')").unwrap();
    s.commit().unwrap();
    println!("  post-error txn ok");

    println!("--- delete/freelist");
    let m0 = parse_meta(&Disk::open(&dir.join("data.gdb")).page(0).unwrap());
    let o = s.execute("DELETE FROM t WHERE id > 2000 AND id <= 2600").unwrap();
    println!("  deleted affected={}", o.affected);
    let m1 = parse_meta(&Disk::open(&dir.join("data.gdb")).page(0).unwrap());
    println!(
        "  freelist {} -> {} total_pages {} -> {}",
        m0.freelist_count, m1.freelist_count, m0.total_pages, m1.total_pages
    );
    db.checkpoint().unwrap();
    let m2 = parse_meta(&Disk::open(&dir.join("data.gdb")).page(0).unwrap());
    println!("  after checkpoint freelist={} total_pages={}", m2.freelist_count, m2.total_pages);
    let len_before = fs::metadata(dir.join("data.gdb")).unwrap().len();
    s.begin().unwrap();
    for i in 5000..5600i64 {
        s.execute(&format!("INSERT INTO t VALUES ({i}, 1, {i}, 'y{:050}')", i)).unwrap();
    }
    s.commit().unwrap();
    println!("  reinsert file growth = {}", fs::metadata(dir.join("data.gdb")).unwrap().len() - len_before);

    println!("--- locking");
    let mut h = db.session().unwrap();
    h.begin_read().unwrap();
    let start = Instant::now();
    let mut w = db.session().unwrap();
    let r = w.begin();
    println!("  writer begin while reader active: {:?} in {:?}", r, start.elapsed());
    drop(h);
    let start = Instant::now();
    w.begin().unwrap();
    println!("  writer begin after reader drop ok in {:?}", start.elapsed());
    w.rollback().unwrap();

    println!("--- second open same process");
    match Database::open(&dir) {
        Ok(_) => println!("  second open SUCEEDED (unexpected)"),
        Err(e) => println!("  second open err {e:?}"),
    }

    println!("--- drop session rollback");
    {
        let mut tx = db.session().unwrap();
        tx.begin().unwrap();
        tx.execute("INSERT INTO t VALUES (9999, 1, 9999, 'ghost')").unwrap();
        drop(tx);
    }
    let o = s.execute("SELECT COUNT(*) FROM t WHERE id = 9999").unwrap();
    println!("  ghost rows after drop = {:?}", o.rows);

    println!("--- resource limit (1 MiB pool, separate dir)");
    let dir2 = temp("reslimit");
    let db2 = Database::open_with_config(
        &dir2,
        Config {
            buffer_pool_bytes: 1024 * 1024,
            wal_checkpoint_threshold_bytes: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s2 = db2.session().unwrap();
    s2.execute("CREATE TABLE big (id BIGINT PRIMARY KEY, p TEXT)").unwrap();
    let mut outcome = None;
    s2.begin().unwrap();
    for round in 0..2000 {
        if let Err(e) = s2.execute(&format!("INSERT INTO big VALUES ({round}, '{}')", "z".repeat(400))) {
            println!("  failure at round {round}: {e:?}");
            outcome = Some(format!("{e:?}"));
            break;
        }
    }
    println!("  in_transaction after failure = {}", s2.in_transaction());
    match s2.execute("SELECT COUNT(*) FROM big") {
        Ok(o) => println!("  count right after failure = {:?}", o.rows),
        Err(e) => println!("  count right after failure err {e:?}"),
    }
    drop(s2);
    let mut s3 = db2.session().unwrap();
    match s3.execute("INSERT INTO big VALUES (1, 'again')") {
        Ok(o) => println!("  post-failure write ok affected={}", o.affected),
        Err(e) => println!("  post-failure write err {e:?}"),
    }
    println!("  count now = {:?}", s3.execute("SELECT COUNT(*) FROM big").unwrap().rows);
    drop(s3);
    drop(db2);

    // reopen main dir and confirm restart consistency of stats
    drop(s);
    let data_len = fs::metadata(dir.join("data.gdb")).unwrap().len();
    println!("  data.gdb = {data_len} bytes, wal total = {}", wal_total_bytes(&dir));
    drop(db);

    println!("--- second process busy");
    let dir3 = temp("busy");
    {
        let db3 = Database::open(&dir3).unwrap();
        let mut s = db3.session().unwrap();
        s.execute("CREATE TABLE z (a BIGINT)").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("probe_child_open")
            .arg("--nocapture")
            .env("GEEKDB_ZZ_DIR", &dir3)
            .output()
            .unwrap();
        println!(
            "  child status={} stdout={} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")
        );
        s.execute("INSERT INTO z VALUES (1)").unwrap();
        println!("  parent still writable after child attempt");
    }
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
    let _ = fs::remove_dir_all(&dir3);
    let _: Option<DbError> = None;
}

#[test]
fn probe_child_open() {
    let Some(dir) = std::env::var_os("GEEKDB_ZZ_DIR") else {
        return;
    };
    match Database::open(Path::new(&dir)) {
        Ok(_) => println!("CHILD: opened successfully (BAD)"),
        Err(e) => println!("CHILD: err {e:?}"),
    }
}
