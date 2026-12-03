//! Shared resource/perf harness for the R01/R02/R03/R15 acceptance tests.
//!
//! The thresholds and workload sizes below are copied from the frozen product
//! requirements and acceptance design; they are not derived from implementation
//! output.  Only the public `geekdb::v1` API is used.

#![allow(dead_code)]

use geekdb::v1::{Config, Database, ExecStats, Session};
use geekdb::{Row, Value};
use serde_json::{json, Value as Json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

// ===========================================================================
// Frozen threshold constants
// ===========================================================================

pub const MIB: u64 = 1024 * 1024;

/// R01: >=256 MiB user payload, 8 MiB pool, child peak RSS < 128 MiB.
pub const R01_MIN_USER_PAYLOAD_BYTES: u64 = 256 * MIB;
pub const R01_ROWS: u64 = 180_000;
pub const R01_PAYLOAD_LEN: usize = 1500;
pub const R01_BUFFER_POOL_BYTES: usize = 8 * 1024 * 1024;
pub const R01_MAX_RSS_KIB: u64 = 128 * 1024;
pub const R01_BATCH_ROWS: u64 = 200;
pub const R01_KEYSET_PAGE_ROWS: i64 = 2000;
pub const R01_SEED: u64 = 0x0101_0001;

/// R02: 100000 rows, 1000 primary-key lookups, lookup pages < 5% of full scan.
pub const R02_ROWS: u64 = 100_000;
pub const R02_POINT_LOOKUPS: u64 = 1000;
pub const R02_SEED: u64 = 0x0202_0002;

/// R03: >=100 MiB baseline, one-row update appends < 1 MiB of WAL.
pub const R03_MIN_USER_PAYLOAD_BYTES: u64 = 100 * MIB;
pub const R03_MAX_WAL_PER_COMMIT: u64 = 1 * MIB;
pub const R03_ROWS: u64 = 70_000;
pub const R03_PAYLOAD_LEN: usize = 1500;
pub const R03_SEED: u64 = 0x0303_0003;
pub const R03_EXTRA_TABLES: u64 = 64;

/// R15: fixed 100000-row workload, three rounds, five workload classes.
pub const PERF_SEED: u64 = 0x0F0F_000F;
pub const PERF_ROWS: u64 = 100_000;
pub const PERF_PAYLOAD_LEN: usize = 64;
pub const PERF_BATCH_ROWS: u64 = 500;
pub const PERF_RANDOM_READS: u64 = 10_000;
pub const PERF_RANGES: u64 = 100;
pub const PERF_RANGE_ROWS: u64 = 1_000;
pub const PERF_JOIN_SAMPLES: u64 = 10;
pub const PERF_CONCURRENT_SESSIONS: u64 = 8;
pub const PERF_CONCURRENT_WRITES: u64 = 50;
pub const PERF_CONCURRENT_READS: u64 = 150;
pub const PERF_ROUNDS: usize = 3;

static HEAVY_LOCK: Mutex<()> = Mutex::new(());
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Serialize the heavy acceptance tests inside one test binary so their
/// latency and RSS measurements are not distorted by parallel test threads.
pub fn heavy_lock() -> std::sync::MutexGuard<'static, ()> {
    HEAVY_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ===========================================================================
// Deterministic data helpers
// ===========================================================================

/// splitmix64: deterministic stream from a fixed seed.
pub fn rng_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Deterministic ASCII payload; only `(seed, key, len)` determine the bytes.
pub fn row_payload(seed: u64, key: u64, len: usize) -> String {
    let mut s = String::with_capacity(len + 8);
    let mut i = 0usize;
    while i < len.saturating_sub(2) {
        let n = ((seed ^ key.wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .rotate_left((7 + (i % 24)) as u32)
            >> (i % 17))
            ^ (i as u64).wrapping_mul(0x1000_0000_1B33);
        let letter = if i % 2 == 0 {
            (b'a' + (n % 26) as u8) as char
        } else {
            (b'A' + ((n >> 8) % 26) as u8) as char
        };
        s.push(letter);
        i += 1;
    }
    s.push_str(&format!("{:02X}", ((seed >> ((key % 4) * 8)) ^ key) as u8));
    s
}

fn payload_hash(payload: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in payload.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn fold_payload_checksum(acc: u64, payload: &str) -> u64 {
    acc.wrapping_mul(1_000_003) ^ payload_hash(payload)
}

pub fn sql_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

// ===========================================================================
// Environment / small helpers
// ===========================================================================

pub fn temp_root(tag: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("gdb_res_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

pub fn config_pool(pool_bytes: usize) -> Config {
    Config {
        buffer_pool_bytes: pool_bytes,
        ..Default::default()
    }
}

pub fn must_exec(s: &mut Session, sql: &str) -> geekdb::v1::ExecOutcome {
    match s.execute(sql) {
        Ok(o) => o,
        Err(e) => panic!("SQL failed: {sql}\nerror: {e:?}"),
    }
}

pub fn must_select(s: &mut Session, sql: &str) -> (Vec<Row>, ExecStats) {
    let mut rows = match s.query(sql) {
        Ok(r) => r,
        Err(e) => panic!("SELECT failed: {sql}\nerror: {e:?}"),
    };
    let mut out = Vec::new();
    while let Some(r) = rows.next() {
        match r {
            Ok(row) => out.push(row),
            Err(e) => panic!("SELECT row failed: {sql}\nerror: {e:?}"),
        }
    }
    let stats = rows.stats();
    (out, stats)
}

pub fn scalar(s: &mut Session, sql: &str) -> Value {
    let (rows, _) = must_select(s, sql);
    assert_eq!(rows.len(), 1, "expected exactly one row for: {sql}");
    rows[0][0].clone()
}

pub fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

pub fn wal_bytes(dir: &Path) -> u64 {
    let wal_dir = dir.join("wal");
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(&wal_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                total += file_len(&path);
            }
        }
    }
    total
}

pub fn data_bytes(dir: &Path) -> u64 {
    file_len(&dir.join("data.gdb"))
}

pub fn read_vm_hwm_kib(pid: u32) -> Option<u64> {
    let txt = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().trim_end_matches(" kB").trim().parse().ok();
        }
    }
    None
}

fn spawn_child(test_name: &str, env: &[(&str, String)]) -> Child {
    let exe = std::env::current_exe().expect("current_exe");
    let mut cmd = Command::new(exe);
    cmd.arg("--exact")
        .arg(test_name)
        .arg("--nocapture")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn child test process")
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn git_sha() -> String {
    std::env::var("GEEKDB_GIT_SHA")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| command_output("git", &["rev-parse", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn machine_info() -> String {
    let uname = command_output("uname", &["-a"]).unwrap_or_default();
    let mut cpu_model = String::new();
    let mut cpus = 0u64;
    if let Ok(txt) = fs::read_to_string("/proc/cpuinfo") {
        for line in txt.lines() {
            if line.starts_with("processor") {
                cpus += 1;
            } else if cpu_model.is_empty() {
                if let Some(rest) = line.strip_prefix("model name") {
                    cpu_model = rest.trim_start_matches(':').trim().to_string();
                }
            }
        }
    }
    let mem = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .map(|l| l.trim().to_string())
        })
        .unwrap_or_default();
    format!("uname=[{uname}] cpu=[{cpu_model}] cpus={cpus} {mem}")
}

pub fn tool_version(tool: &str) -> String {
    command_output(tool, &["--version"]).unwrap_or_else(|| "unknown".into())
}

pub fn percentile(samples: &[u64], p: f64) -> u64 {
    assert!(!samples.is_empty(), "percentile of empty sample set");
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let index = ((p * n as f64).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    sorted[index]
}

fn micros_per_sec(total_micros: u64, count: u64) -> f64 {
    if total_micros == 0 {
        0.0
    } else {
        count as f64 / (total_micros as f64 / 1_000_000.0)
    }
}

// ===========================================================================
// R01 - bounded-memory bulk load in a real child process
// ===========================================================================

#[derive(Default)]
struct BulkRun {
    batches: u64,
    inserted: u64,
    scanned: u64,
    checksum: u64,
    pages: u64,
    max_pages_read: u64,
    total_pages_read: u64,
    peak_rss_kib: u64,
    self_reported_kib: u64,
    samples: u64,
    status: Option<std::process::ExitStatus>,
    stdout: String,
    stderr: String,
}

pub fn r01_child_body() {
    let mode = std::env::var("GEEKDB_ACC_MODE").unwrap_or_default();
    if mode != "load" && mode != "scan" {
        return;
    }
    let dir = PathBuf::from(std::env::var("GEEKDB_ACC_DB").expect("GEEKDB_ACC_DB"));
    let batch_file = PathBuf::from(
        std::env::var("GEEKDB_ACC_BATCH_FILE").expect("GEEKDB_ACC_BATCH_FILE"),
    );
    let table = std::env::var("GEEKDB_ACC_TABLE").unwrap_or_else(|_| "F_BULK".into());
    let expect_rows: u64 = std::env::var("GEEKDB_ACC_EXPECT_ROWS")
        .expect("GEEKDB_ACC_EXPECT_ROWS")
        .parse()
        .unwrap();
    let pool_bytes: usize = std::env::var("GEEKDB_ACC_POOL")
        .unwrap_or_else(|_| R01_BUFFER_POOL_BYTES.to_string())
        .parse()
        .unwrap();
    let seed: u64 = std::env::var("GEEKDB_ACC_SEED")
        .unwrap_or_else(|_| R01_SEED.to_string())
        .parse()
        .unwrap();
    let plen: usize = std::env::var("GEEKDB_ACC_PLEN")
        .unwrap_or_else(|_| R01_PAYLOAD_LEN.to_string())
        .parse()
        .unwrap();

    let db = Database::open_with_config(&dir, config_pool(pool_bytes))
        .expect("child: open v1 database");
    let mut s = db.session().expect("child: session");

    if mode == "load" {
        must_exec(
            &mut s,
            &format!("CREATE TABLE {table} (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)"),
        );
        let file = File::open(&batch_file).expect("child: open batch file");
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        let mut batch_no = 0u64;
        let mut inserted = 0u64;
        loop {
            line.clear();
            if reader.read_line(&mut line).expect("child: read batch") == 0 {
                break;
            }
            let sql = line.trim_end();
            if sql.is_empty() {
                continue;
            }
            let outcome = must_exec(&mut s, sql);
            inserted += outcome.affected;
            batch_no += 1;
            println!(
                "ACC-BATCH {batch_no} {inserted} {}",
                read_vm_hwm_kib(std::process::id()).unwrap_or(0)
            );
            std::io::stdout().flush().unwrap();
        }
        println!("ACC-LOADED {batch_no} {inserted}");
        std::io::stdout().flush().unwrap();
        assert_eq!(inserted, expect_rows, "child: autocommit batch rows mismatch");
    }

    let mut scanned = 0u64;
    let mut checksum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut pages = 0u64;
    let mut max_pages_read = 0u64;
    let mut total_pages_read = 0u64;
    let mut cursor = 0i64;
    loop {
        let mut st = s
            .prepare(&format!(
                "SELECT id, payload FROM {table} WHERE id > ? ORDER BY id LIMIT {page_rows}",
                page_rows = R01_KEYSET_PAGE_ROWS
            ))
            .expect("child: prepare keyset page");
        st.bind(&[Value::BigInt(cursor)]).expect("child: bind cursor");
        let mut rows = st.query(&mut s).expect("child: keyset page query");
        let mut got = 0u64;
        let mut last = cursor;
        while let Some(row) = rows.next() {
            let row = row.expect("child: scan row");
            let id = match &row[0] {
                Value::BigInt(v) => *v,
                other => panic!("child: non-bigint primary key {other:?}"),
            };
            let payload = match &row[1] {
                Value::Text(t) => t.clone(),
                other => panic!("child: non-text payload {other:?}"),
            };
            let want = row_payload(seed, id as u64, plen);
            if payload != want {
                panic!(
                    "child: payload mismatch at id {id} (len {} != {})",
                    payload.len(),
                    want.len()
                );
            }
            checksum = fold_payload_checksum(checksum, &payload);
            last = id;
            got += 1;
        }
        let st_stats = rows.stats();
        total_pages_read += st_stats.pages_read;
        max_pages_read = max_pages_read.max(st_stats.pages_read);
        drop(rows);
        pages += 1;
        scanned += got;
        if got == 0 {
            break;
        }
        assert!(
            last > cursor,
            "child: keyset paging did not advance ({cursor} -> {last})"
        );
        cursor = last;
    }
    println!(
        "ACC-SCAN {scanned} {checksum} {pages} {max_pages_read} {total_pages_read} {}",
        read_vm_hwm_kib(std::process::id()).unwrap_or(0)
    );
    std::io::stdout().flush().unwrap();
    assert_eq!(scanned, expect_rows, "child: paged scan row count mismatch");

    println!(
        "ACC-END {}",
        read_vm_hwm_kib(std::process::id()).unwrap_or(0)
    );
    std::io::stdout().flush().unwrap();
    let mut gate = String::new();
    let _ = std::io::stdin().read_line(&mut gate);
    drop(s);
    drop(db);
}

fn drive_bulk_child(
    child_name: &str,
    mode: &str,
    db_dir: &Path,
    batch_file: &Path,
    table: &str,
    expect_rows: u64,
    pool: usize,
    seed: u64,
    plen: usize,
) -> BulkRun {
    let mut child = spawn_child(
        child_name,
        &[
            ("GEEKDB_ACC_MODE", mode.to_string()),
            ("GEEKDB_ACC_DB", db_dir.display().to_string()),
            ("GEEKDB_ACC_BATCH_FILE", batch_file.display().to_string()),
            ("GEEKDB_ACC_TABLE", table.to_string()),
            ("GEEKDB_ACC_EXPECT_ROWS", expect_rows.to_string()),
            ("GEEKDB_ACC_POOL", pool.to_string()),
            ("GEEKDB_ACC_SEED", seed.to_string()),
            ("GEEKDB_ACC_PLEN", plen.to_string()),
        ],
    );
    let pid = child.id();
    let mut stdin = child.stdin.take().expect("child stdin");
    let stdout = child.stdout.take().expect("child stdout");
    let mut stderr = child.stderr.take().expect("child stderr");

    let stop = Arc::new(AtomicBool::new(false));
    let peak = Arc::new(AtomicU64::new(0));
    let counted = Arc::new(AtomicU64::new(0));
    let (s_stop, s_peak, s_count) = (stop.clone(), peak.clone(), counted.clone());
    let sampler = std::thread::spawn(move || {
        while !s_stop.load(Ordering::SeqCst) {
            if let Some(v) = read_vm_hwm_kib(pid) {
                s_peak.fetch_max(v, Ordering::SeqCst);
                s_count.fetch_add(1, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let mut out = String::new();
    let mut acc = BulkRun::default();
    for line in BufReader::new(stdout).lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        out.push_str(&line);
        out.push('\n');
        if let Some(r) = line.strip_prefix("ACC-BATCH ") {
            let mut it = r.split_whitespace();
            let no: u64 = it.next().unwrap().parse().unwrap();
            let rows: u64 = it.next().unwrap().parse().unwrap();
            let hwm: u64 = it.next().unwrap().parse().unwrap();
            assert_eq!(no, acc.batches + 1, "child batch numbering broke: {out}");
            acc.batches = no;
            acc.inserted = rows;
            acc.self_reported_kib = acc.self_reported_kib.max(hwm);
        } else if let Some(r) = line.strip_prefix("ACC-SCAN ") {
            let mut it = r.split_whitespace();
            acc.scanned = it.next().unwrap().parse().unwrap();
            acc.checksum = it.next().unwrap().parse().unwrap();
            acc.pages = it.next().unwrap().parse().unwrap();
            acc.max_pages_read = it.next().unwrap().parse().unwrap();
            acc.total_pages_read = it.next().unwrap().parse().unwrap();
            acc.self_reported_kib = acc
                .self_reported_kib
                .max(it.next().unwrap().parse().unwrap());
        } else if let Some(r) = line.strip_prefix("ACC-LOADED ") {
            let mut it = r.split_whitespace();
            let b: u64 = it.next().unwrap().parse().unwrap();
            let rows: u64 = it.next().unwrap().parse().unwrap();
            assert_eq!(b, acc.batches, "child reported {b} batches, parent saw {}", acc.batches);
            assert_eq!(rows, acc.inserted, "child reported {rows} rows, parent saw {}", acc.inserted);
        } else if let Some(r) = line.strip_prefix("ACC-END ") {
            let hwm: u64 = r.trim().parse().unwrap_or(0);
            acc.self_reported_kib = acc.self_reported_kib.max(hwm);
            writeln!(stdin, "GO").expect("write GO");
            stdin.flush().expect("flush GO");
        }
    }

    let status = child.wait().expect("wait child");
    stop.store(true, Ordering::SeqCst);
    sampler.join().expect("join sampler");
    drop(stdin);
    let mut err = String::new();
    stderr.read_to_string(&mut err).ok();

    acc.peak_rss_kib = peak.load(Ordering::SeqCst).max(acc.self_reported_kib);
    acc.samples = counted.load(Ordering::SeqCst);
    acc.status = Some(status);
    acc.stdout = out;
    acc.stderr = err;
    acc
}

pub fn r01_parent(child_name: &str) {
    let _guard = heavy_lock();
    let user_payload = R01_ROWS * R01_PAYLOAD_LEN as u64;
    assert!(
        user_payload >= R01_MIN_USER_PAYLOAD_BYTES,
        "R01 requires >= {} bytes of user data, workload generates {user_payload}",
        R01_MIN_USER_PAYLOAD_BYTES
    );
    assert_eq!(
        R01_BUFFER_POOL_BYTES,
        8 * 1024 * 1024,
        "R01 fixes an 8 MiB buffer pool"
    );

    let run = temp_root("r01");
    let db_dir = run.join("db");
    fs::create_dir_all(&db_dir).unwrap();
    let batch_file = run.join("r01_batches.sql");

    let mut writer = BufWriter::new(File::create(&batch_file).expect("create batch file"));
    let mut expected_checksum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut batch = String::new();
    let mut batch_rows = 0u64;
    let mut total_batches = 0u64;
    for id in 1..=R01_ROWS {
        let payload = row_payload(R01_SEED, id, R01_PAYLOAD_LEN);
        assert_eq!(payload.len(), R01_PAYLOAD_LEN, "generated payload length drift");
        expected_checksum = fold_payload_checksum(expected_checksum, &payload);
        if batch_rows == 0 {
            batch.clear();
            batch.push_str("INSERT INTO F_BULK (id, grp, payload) VALUES ");
        } else {
            batch.push_str(", ");
        }
        batch.push_str(&format!("({}, {}, {})", id, id % 977, sql_quote(&payload)));
        batch_rows += 1;
        if batch_rows == R01_BATCH_ROWS {
            batch.push(';');
            writeln!(writer, "{batch}").unwrap();
            total_batches += 1;
            batch_rows = 0;
        }
    }
    if batch_rows > 0 {
        batch.push(';');
        writeln!(writer, "{batch}").unwrap();
        total_batches += 1;
    }
    writer.flush().unwrap();
    drop(writer);
    let expected_batches = (R01_ROWS + R01_BATCH_ROWS - 1) / R01_BATCH_ROWS;
    assert_eq!(total_batches, expected_batches);
    println!(
        "EVIDENCE R01 generated sql_file={} bytes payload={} bytes batches={}",
        file_len(&batch_file),
        user_payload,
        expected_batches
    );

    let load = drive_bulk_child(
        child_name,
        "load",
        &db_dir,
        &batch_file,
        "F_BULK",
        R01_ROWS,
        R01_BUFFER_POOL_BYTES,
        R01_SEED,
        R01_PAYLOAD_LEN,
    );
    let status = load.status.expect("R01 load subprocess did not exit");
    assert!(
        status.success(),
        "R01 load subprocess failed status={status:?}\nstdout:{}\nstderr:{}",
        load.stdout,
        load.stderr
    );
    assert_eq!(load.batches, expected_batches, "R01 batch count mismatch");
    assert_eq!(load.inserted, R01_ROWS, "R01 inserted rows != expected");
    assert_eq!(load.scanned, R01_ROWS, "R01 keyset scan row count mismatch");
    assert_eq!(
        load.checksum, expected_checksum,
        "R01 paged scan payload checksum mismatch"
    );

    let reopen = drive_bulk_child(
        child_name,
        "scan",
        &db_dir,
        &batch_file,
        "F_BULK",
        R01_ROWS,
        R01_BUFFER_POOL_BYTES,
        R01_SEED,
        R01_PAYLOAD_LEN,
    );
    let reopen_status = reopen.status.expect("R01 reopen subprocess did not exit");
    assert!(
        reopen_status.success(),
        "R01 reopen subprocess failed status={reopen_status:?}\nstdout:{}\nstderr:{}",
        reopen.stdout,
        reopen.stderr
    );
    assert_eq!(reopen.scanned, R01_ROWS, "R01 reopened row count mismatch");
    assert_eq!(
        reopen.checksum, expected_checksum,
        "R01 reopened checksum mismatch - data not durable"
    );

    let db_size = data_bytes(&db_dir);
    println!(
        "EVIDENCE R01 rows={} user_payload={} data.gdb={} wal={} pool={}MiB batches={} keyset_pages={} peak_rss_kib={} limit={} KiB samples={} child_self_reported_kib={} reopen_peak_rss_kib={}",
        R01_ROWS,
        user_payload,
        db_size,
        wal_bytes(&db_dir),
        R01_BUFFER_POOL_BYTES / (1024 * 1024),
        load.batches,
        load.pages,
        load.peak_rss_kib,
        R01_MAX_RSS_KIB,
        load.samples,
        load.self_reported_kib,
        reopen.peak_rss_kib
    );
    assert!(
        load.samples >= 20,
        "R01 RSS sampler collected only {} samples (<20)",
        load.samples
    );
    assert!(
        load.peak_rss_kib < R01_MAX_RSS_KIB,
        "R01: child peak RSS {} KiB >= {} KiB with {} bytes of user data and an 8 MiB pool",
        load.peak_rss_kib,
        R01_MAX_RSS_KIB,
        user_payload
    );
    assert!(
        reopen.peak_rss_kib < R01_MAX_RSS_KIB,
        "R01: reopened child peak RSS {} KiB >= {} KiB",
        reopen.peak_rss_kib,
        R01_MAX_RSS_KIB
    );
    assert!(
        db_size >= R01_MIN_USER_PAYLOAD_BYTES / 2,
        "R01: data.gdb is only {db_size} bytes for {user_payload} bytes of user payload"
    );

    let _ = fs::remove_dir_all(&run);
}

// ===========================================================================
// R02 - persistent B+Tree index and page-read threshold
// ===========================================================================

fn explain_of(s: &mut Session, sql: &str) -> String {
    let o = must_exec(s, &format!("EXPLAIN {sql}"));
    o.explain.expect("EXPLAIN output present")
}

pub fn r02_run() {
    let _guard = heavy_lock();
    let dir = temp_root("r02");
    let db = Database::open_with_config(&dir, config_pool(8 * 1024 * 1024))
        .expect("open r02 db");
    let mut s = db.session().unwrap();
    must_exec(
        &mut s,
        "CREATE TABLE F_BTREE (id BIGINT PRIMARY KEY, uniq BIGINT UNIQUE, grp BIGINT, payload TEXT)",
    );
    must_exec(&mut s, "CREATE INDEX idx_grp ON F_BTREE (grp)");

    let mut ids: Vec<u64> = (1..=R02_ROWS).collect();
    let mut rs = R02_SEED;
    for i in (1..ids.len()).rev() {
        let j = (rng_next(&mut rs) as usize) % (i + 1);
        ids.swap(i, j);
    }
    let load_start = Instant::now();
    for chunk in ids.chunks(500) {
        s.begin().expect("begin r02 txn");
        for &id in chunk {
            must_exec(
                &mut s,
                &format!(
                    "INSERT INTO F_BTREE VALUES ({}, {}, {}, {})",
                    id,
                    id + 1_000_000,
                    id % 50,
                    sql_quote(&row_payload(R02_SEED, id, 64))
                ),
            );
        }
        s.commit().expect("commit r02 txn");
    }
    println!(
        "EVIDENCE R02 loaded {} rows in {:?}",
        R02_ROWS,
        load_start.elapsed()
    );
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM F_BTREE"),
        Value::BigInt(R02_ROWS as i64)
    );

    let plan_pk = explain_of(&mut s, "SELECT id, payload FROM F_BTREE WHERE id = 4242");
    let plan_uniq = explain_of(&mut s, "SELECT id FROM F_BTREE WHERE uniq = 104242");
    let plan_sec = explain_of(&mut s, "SELECT id FROM F_BTREE WHERE grp = 7");
    assert!(
        plan_pk.contains("IndexScan") && plan_pk.contains("PRIMARY_KEY"),
        "R02: primary-key equality must use IndexScan(PRIMARY_KEY), got:\n{plan_pk}"
    );
    assert!(
        plan_uniq.contains("IndexScan") && plan_uniq.contains("uniq"),
        "R02: unique equality must use its index, got:\n{plan_uniq}"
    );
    assert!(
        plan_sec.contains("idx_grp"),
        "R02: secondary equality must use idx_grp, got:\n{plan_sec}"
    );

    let mut lookups: Vec<ExecStats> = Vec::new();
    let mut rs = R02_SEED ^ 0xABCD_EF01;
    for k in 0..R02_POINT_LOOKUPS {
        let id = if k % 2 == 0 {
            (rng_next(&mut rs) % R02_ROWS) + 1
        } else {
            k * 97 % R02_ROWS + 1
        };
        let mut ps = s
            .prepare("SELECT id, uniq, grp, payload FROM F_BTREE WHERE id = ?")
            .unwrap();
        ps.bind(&[Value::BigInt(id as i64)]).unwrap();
        let (stats, n) = {
            let mut rows = ps.query(&mut s).unwrap();
            let mut n = 0usize;
            while let Some(row) = rows.next() {
                let row = row.unwrap();
                assert_eq!(row[0], Value::BigInt(id as i64));
                assert_eq!(row[1], Value::BigInt((id + 1_000_000) as i64));
                assert_eq!(row[2], Value::BigInt((id % 50) as i64));
                match &row[3] {
                    Value::Text(p) => assert_eq!(p, &row_payload(R02_SEED, id, 64)),
                    other => panic!("R02 payload type {other:?}"),
                }
                n += 1;
            }
            let st = rows.stats();
            drop(rows);
            (st, n)
        };
        assert_eq!(n, 1, "point lookup for id {id} returned {n} rows");
        lookups.push(stats);
    }
    let (full_rows, full_stats) = must_select(&mut s, "SELECT id FROM F_BTREE");
    assert_eq!(full_rows.len(), R02_ROWS as usize);
    let max_lookup = lookups.iter().map(|x| x.pages_read).max().unwrap();
    let min_lookup = lookups.iter().map(|x| x.pages_read).min().unwrap();
    let avg_lookup: f64 =
        lookups.iter().map(|x| x.pages_read).sum::<u64>() as f64 / R02_POINT_LOOKUPS as f64;
    println!(
        "EVIDENCE R02 point_lookups={} pages_read_min={} max={} avg={:.2} full_scan_pages={} ratio={:.3}%",
        R02_POINT_LOOKUPS,
        min_lookup,
        max_lookup,
        avg_lookup,
        full_stats.pages_read,
        (max_lookup as f64 / full_stats.pages_read as f64) * 100.0
    );
    assert!(
        max_lookup * 20 < full_stats.pages_read,
        "R02: worst point lookup reads {max_lookup} pages, must be < 5% of full scan pages {}",
        full_stats.pages_read
    );
    assert!(
        lookups.iter().all(|x| x.rows_returned == 1),
        "R02: each point lookup must return exactly one row"
    );

    let dup_rows = (1..=R02_ROWS).filter(|i| i % 50 == 7).count();
    let (g_rows, _) = must_select(&mut s, "SELECT id, grp FROM F_BTREE WHERE grp = 7");
    assert_eq!(g_rows.len(), dup_rows, "R02 secondary equality row count");

    drop(s);
    drop(db);
    let db2 = Database::open_with_config(&dir, config_pool(8 * 1024 * 1024))
        .expect("reopen r02 db");
    let mut s2 = db2.session().unwrap();
    assert_eq!(
        scalar(&mut s2, "SELECT COUNT(*) FROM F_BTREE"),
        Value::BigInt(R02_ROWS as i64),
        "R02 row count after restart"
    );
    for id in [1u64, 2, 50_000, R02_ROWS - 1, R02_ROWS] {
        let mut ps = s2
            .prepare("SELECT payload FROM F_BTREE WHERE id = ?")
            .unwrap();
        ps.bind(&[Value::BigInt(id as i64)]).unwrap();
        let mut rows = ps.query(&mut s2).unwrap();
        let row = rows.next().expect("row after restart").unwrap();
        match &row[0] {
            Value::Text(p) => assert_eq!(p, &row_payload(R02_SEED, id, 64)),
            other => panic!("R02 restart payload type {other:?}"),
        }
    }
    drop(s2);
    drop(db2);
    let _ = fs::remove_dir_all(&dir);
}

// ===========================================================================
// R03 - incremental WAL after a one-row update on a >=100 MiB baseline
// ===========================================================================

pub fn r03_run() {
    let _guard = heavy_lock();
    let dir = temp_root("r03");
    let config = Config {
        buffer_pool_bytes: 8 * 1024 * 1024,
        lock_timeout: Duration::from_millis(5000),
        wal_segment_bytes: 4 * 1024 * 1024,
        wal_checkpoint_threshold_bytes: 0,
    };
    let db = Database::open_with_config(&dir, config).expect("open r03");
    let mut s = db.session().unwrap();

    let load_start = Instant::now();
    must_exec(
        &mut s,
        "CREATE TABLE T_MAIN (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)",
    );
    let mut user_payload = 0u64;
    for chunk_start in (1..=R03_ROWS).step_by(500) {
        let chunk_end = (chunk_start + 499).min(R03_ROWS);
        s.begin().expect("begin r03 load txn");
        for id in chunk_start..=chunk_end {
            let p = row_payload(R03_SEED, id, R03_PAYLOAD_LEN);
            user_payload += p.len() as u64;
            must_exec(
                &mut s,
                &format!(
                    "INSERT INTO T_MAIN VALUES ({id}, {}, {})",
                    id % 100,
                    sql_quote(&p)
                ),
            );
        }
        s.commit().expect("commit r03 load txn");
    }
    for t in 0..R03_EXTRA_TABLES {
        must_exec(
            &mut s,
            &format!("CREATE TABLE T_X{t} (id BIGINT PRIMARY KEY, v BIGINT, note TEXT)"),
        );
        must_exec(
            &mut s,
            &format!("INSERT INTO T_X{t} VALUES (1, {}, {})", t * 7, sql_quote(&format!("row-{t}-1"))),
        );
    }
    println!(
        "EVIDENCE R03 baseline rows={} tables={} user_payload={} elapsed={:?}",
        R03_ROWS,
        R03_EXTRA_TABLES + 1,
        user_payload,
        load_start.elapsed()
    );
    assert!(
        user_payload >= R03_MIN_USER_PAYLOAD_BYTES,
        "R03 baseline user payload {user_payload} < {R03_MIN_USER_PAYLOAD_BYTES}"
    );
    assert_eq!(
        scalar(&mut s, "SELECT COUNT(*) FROM T_MAIN"),
        Value::BigInt(R03_ROWS as i64)
    );

    db.checkpoint().expect("manual checkpoint after baseline");
    let wal_after_checkpoint = wal_bytes(&dir);
    assert!(wal_after_checkpoint > 0, "R03 checkpoint must leave a WAL segment");

    let target = 42_424u64;
    let before_update = wal_bytes(&dir);
    let update_start = Instant::now();
    must_exec(
        &mut s,
        &format!(
            "UPDATE T_MAIN SET payload = {} WHERE id = {target}",
            sql_quote(&row_payload(R03_SEED ^ 0x99, target, R03_PAYLOAD_LEN))
        ),
    );
    let after_update = wal_bytes(&dir);
    let delta = after_update.saturating_sub(before_update);
    println!(
        "EVIDENCE R03 one_row_update_baseline={}MiB wal_before={} wal_after={} delta={} limit={} elapsed={:?}",
        user_payload / MIB,
        before_update,
        after_update,
        delta,
        R03_MAX_WAL_PER_COMMIT,
        update_start.elapsed()
    );
    assert!(
        delta < R03_MAX_WAL_PER_COMMIT,
        "R03: one-row update appended {delta} WAL bytes, must be < {R03_MAX_WAL_PER_COMMIT}"
    );
    assert!(delta > 0, "R03: one-row update must append some WAL");

    let (rows, _) = must_select(
        &mut s,
        &format!("SELECT payload FROM T_MAIN WHERE id = {target}"),
    );
    assert_eq!(
        rows[0][0],
        Value::Text(row_payload(R03_SEED ^ 0x99, target, R03_PAYLOAD_LEN))
    );

    db.checkpoint().expect("manual checkpoint after update");
    let wal_after_second_checkpoint = wal_bytes(&dir);
    println!(
        "EVIDENCE R03 checkpoint_after_update wal={} (first_checkpoint={})",
        wal_after_second_checkpoint, wal_after_checkpoint
    );

    drop(s);
    drop(db);
    let db2 = Database::open_with_config(&dir, Config {
        buffer_pool_bytes: 8 * 1024 * 1024,
        lock_timeout: Duration::from_millis(5000),
        wal_segment_bytes: 4 * 1024 * 1024,
        wal_checkpoint_threshold_bytes: 0,
    })
    .expect("reopen r03");
    let mut s2 = db2.session().unwrap();
    assert_eq!(
        scalar(&mut s2, "SELECT COUNT(*) FROM T_MAIN"),
        Value::BigInt(R03_ROWS as i64),
        "R03 row count after restart"
    );
    let (row, _) = must_select(
        &mut s2,
        &format!("SELECT payload FROM T_MAIN WHERE id = {target}"),
    );
    assert_eq!(
        row[0][0],
        Value::Text(row_payload(R03_SEED ^ 0x99, target, R03_PAYLOAD_LEN)),
        "R03 committed update must survive checkpoint + restart"
    );
    drop(s2);
    drop(db2);
    let _ = fs::remove_dir_all(&dir);
}

// ===========================================================================
// R15 - repeatable release workload
// ===========================================================================

fn perf_expected_val_sum() -> i64 {
    (1..=PERF_ROWS).map(|id| (id % 97) as i64).sum()
}

pub fn perf_child_body() {
    if std::env::var("GEEKDB_PERF_CHILD").ok().as_deref() != Some("1") {
        return;
    }
    let base_dir = PathBuf::from(std::env::var("GEEKDB_PERF_DIR").expect("GEEKDB_PERF_DIR"));
    let out_file = PathBuf::from(
        std::env::var("GEEKDB_PERF_OUT_FILE").expect("GEEKDB_PERF_OUT_FILE"),
    );
    let rounds: usize = std::env::var("GEEKDB_PERF_ROUNDS")
        .unwrap_or_else(|_| PERF_ROUNDS.to_string())
        .parse()
        .unwrap();

    let mut round_results: Vec<Json> = Vec::new();
    let expected_val_sum = perf_expected_val_sum();

    for round in 1..=rounds {
        let dir = base_dir.join(format!("round-{round}"));
        fs::create_dir_all(&dir).expect("create perf round dir");
        let init_start = Instant::now();
        let db = Arc::new(
            Database::open_with_config(
                &dir,
                Config {
                    buffer_pool_bytes: 8 * 1024 * 1024,
                    // Concurrent sessions alternate short writes and reads.  A
                    // reader that has just committed queues behind waiting
                    // writers (writer priority), so allow enough bounded time
                    // for the whole 8-session mix instead of the 5 s default.
                    lock_timeout: Duration::from_secs(120),
                    ..Default::default()
                },
            )
            .expect("open perf db"),
        );
        let mut s = db.session().expect("perf session");

        must_exec(
            &mut s,
            "CREATE TABLE perf_dim (grp BIGINT PRIMARY KEY, label TEXT)",
        );
        for g in 0..10u64 {
            must_exec(
                &mut s,
                &format!("INSERT INTO perf_dim VALUES ({g}, {})", sql_quote(&format!("g{g}"))),
            );
        }
        must_exec(
            &mut s,
            "CREATE TABLE perf_kv (id BIGINT PRIMARY KEY, grp BIGINT, val BIGINT, payload TEXT)",
        );
        let init_micros = init_start.elapsed().as_micros() as u64;

        let mut batch_micros: Vec<u64> = Vec::with_capacity(
            ((PERF_ROWS + PERF_BATCH_ROWS - 1) / PERF_BATCH_ROWS) as usize,
        );
        let batch_start = Instant::now();
        let batches = (PERF_ROWS + PERF_BATCH_ROWS - 1) / PERF_BATCH_ROWS;
        for b in 0..batches {
            let first = b * PERF_BATCH_ROWS + 1;
            let last = (first + PERF_BATCH_ROWS - 1).min(PERF_ROWS);
            let mut sql = String::from(
                "INSERT INTO perf_kv (id, grp, val, payload) VALUES ",
            );
            for id in first..=last {
                if id > first {
                    sql.push_str(", ");
                }
                sql.push_str(&format!(
                    "({id}, {}, {}, {})",
                    id % 10,
                    id % 97,
                    sql_quote(&row_payload(PERF_SEED, id, PERF_PAYLOAD_LEN))
                ));
            }
            let t0 = Instant::now();
            let outcome = must_exec(&mut s, &sql);
            batch_micros.push(t0.elapsed().as_micros() as u64);
            assert_eq!(
                outcome.affected,
                last - first + 1,
                "R15 batch write affected count mismatch"
            );
        }
        let batch_total = batch_start.elapsed().as_micros() as u64;
        assert_eq!(
            scalar(&mut s, "SELECT COUNT(*) FROM perf_kv"),
            Value::BigInt(PERF_ROWS as i64)
        );

        let mut rs = PERF_SEED ^ 0xC0FFEE;
        let mut read_micros: Vec<u64> = Vec::with_capacity(PERF_RANDOM_READS as usize);
        let mut lookup_pages: Vec<u64> = Vec::new();
        {
            let mut ps = s
                .prepare("SELECT id, payload FROM perf_kv WHERE id = ?")
                .expect("prepare random read");
            for _ in 0..PERF_RANDOM_READS {
                let id = (rng_next(&mut rs) % PERF_ROWS) + 1;
                ps.bind(&[Value::BigInt(id as i64)]).unwrap();
                let t0 = Instant::now();
                let mut rows = ps.query(&mut s).expect("random read query");
                let mut n = 0usize;
                while let Some(row) = rows.next() {
                    let row = row.expect("random read row");
                    assert_eq!(row[0], Value::BigInt(id as i64));
                    match &row[1] {
                        Value::Text(p) => assert_eq!(
                            p,
                            &row_payload(PERF_SEED, id, PERF_PAYLOAD_LEN)
                        ),
                        other => panic!("R15 random read payload type {other:?}"),
                    }
                    n += 1;
                }
                let stats = rows.stats();
                read_micros.push(t0.elapsed().as_micros() as u64);
                lookup_pages.push(stats.pages_read);
                assert_eq!(n, 1, "R15 random read returned {n} rows for id {id}");
            }
        }

        let (_, full_stats) = must_select(&mut s, "SELECT id FROM perf_kv");
        let max_lookup_pages = lookup_pages.iter().copied().max().unwrap_or(0);
        assert!(
            max_lookup_pages * 20 < full_stats.pages_read,
            "R15/R02: worst point lookup reads {max_lookup_pages} pages, full scan {} pages",
            full_stats.pages_read
        );

        let mut range_micros: Vec<u64> = Vec::with_capacity(PERF_RANGES as usize);
        {
            let mut ps = s
                .prepare("SELECT id FROM perf_kv WHERE id >= ? AND id < ? ORDER BY id")
                .expect("prepare range scan");
            for r in 0..PERF_RANGES {
                let lo = r * PERF_RANGE_ROWS + 1;
                let hi = lo + PERF_RANGE_ROWS;
                ps.bind(&[Value::BigInt(lo as i64), Value::BigInt(hi as i64)])
                    .unwrap();
                let t0 = Instant::now();
                let mut rows = ps.query(&mut s).expect("range scan query");
                let mut n = 0u64;
                let mut prev = lo - 1;
                while let Some(row) = rows.next() {
                    let row = row.expect("range row");
                    let id = match &row[0] {
                        Value::BigInt(v) => *v as u64,
                        other => panic!("R15 range id type {other:?}"),
                    };
                    assert!(id > prev, "R15 range scan not ascending");
                    prev = id;
                    n += 1;
                }
                range_micros.push(t0.elapsed().as_micros() as u64);
                assert_eq!(n, PERF_RANGE_ROWS, "R15 range {r} row count");
            }
        }

        let mut join_micros: Vec<u64> = Vec::with_capacity(PERF_JOIN_SAMPLES as usize);
        for _ in 0..PERF_JOIN_SAMPLES {
            let t0 = Instant::now();
            let mut rows = s
                .query(
                    "SELECT d.label, COUNT(*), SUM(k.val) \
                     FROM perf_kv AS k JOIN perf_dim AS d ON k.grp = d.grp \
                     GROUP BY d.label ORDER BY d.label",
                )
                .expect("join/aggregate query");
            let mut groups = 0u64;
            let mut count_total = 0i64;
            let mut val_total = 0i64;
            while let Some(row) = rows.next() {
                let row = row.expect("join row");
                groups += 1;
                match row[1] {
                    Value::BigInt(v) => count_total += v,
                    ref other => panic!("R15 join count type {other:?}"),
                }
                match row[2] {
                    Value::BigInt(v) => val_total += v,
                    ref other => panic!("R15 join sum type {other:?}"),
                }
            }
            join_micros.push(t0.elapsed().as_micros() as u64);
            assert_eq!(groups, 10, "R15 join must produce 10 groups");
            assert_eq!(count_total, PERF_ROWS as i64, "R15 join count total");
            assert_eq!(val_total, expected_val_sum, "R15 join value sum");
        }

        let barrier = Arc::new(Barrier::new(PERF_CONCURRENT_SESSIONS as usize));
        let mut handles = Vec::new();
        let conc_start = Instant::now();
        for thread_id in 0..PERF_CONCURRENT_SESSIONS {
            let db = db.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let mut s = db.session().expect("concurrent session");
                let mut rs = PERF_SEED ^ (0x5000 + thread_id);
                let mut samples = Vec::with_capacity(
                    (PERF_CONCURRENT_WRITES + PERF_CONCURRENT_READS) as usize,
                );
                let mut ps = s
                    .prepare("SELECT val FROM perf_kv WHERE id = ?")
                    .expect("prepare concurrent read");
                barrier.wait();
                for op in 0..(PERF_CONCURRENT_WRITES + PERF_CONCURRENT_READS) {
                    let t0 = Instant::now();
                    if op < PERF_CONCURRENT_WRITES {
                        let key = 1 + thread_id * PERF_CONCURRENT_WRITES + op;
                        must_exec(
                            &mut s,
                            &format!("UPDATE perf_kv SET val = val + 1 WHERE id = {key}"),
                        );
                    } else {
                        let id = (rng_next(&mut rs) % PERF_ROWS) + 1;
                        ps.bind(&[Value::BigInt(id as i64)]).unwrap();
                        let mut rows = ps.query(&mut s).expect("concurrent read");
                        let mut n = 0u64;
                        while let Some(row) = rows.next() {
                            row.expect("concurrent read row");
                            n += 1;
                        }
                        assert_eq!(n, 1, "concurrent read returned {n} rows for id {id}");
                    }
                    samples.push(t0.elapsed().as_micros() as u64);
                }
                samples
            }));
        }
        let mut conc_micros = Vec::new();
        for h in handles {
            let mut samples = h.join().expect("concurrent session panicked");
            conc_micros.append(&mut samples);
        }
        let conc_wall = conc_start.elapsed().as_micros() as u64;

        let initial_sum: i64 = (1..=PERF_CONCURRENT_SESSIONS * PERF_CONCURRENT_WRITES)
            .map(|id| (id % 97) as i64)
            .sum();
        let expected_after = initial_sum + (PERF_CONCURRENT_SESSIONS * PERF_CONCURRENT_WRITES) as i64;
        let final_sum = scalar(
            &mut s,
            &format!(
                "SELECT SUM(val) FROM perf_kv WHERE id >= 1 AND id < {}",
                PERF_CONCURRENT_SESSIONS * PERF_CONCURRENT_WRITES + 1
            ),
        );
        assert_eq!(
            final_sum,
            Value::BigInt(expected_after),
            "R15 concurrent writes lost an update"
        );

        db.checkpoint().expect("perf checkpoint before size measurement");
        let db_bytes = data_bytes(&dir);
        let wal = wal_bytes(&dir);
        let conc_ops = conc_micros.len() as u64;
        drop(s);
        drop(db);

        round_results.push(json!({
            "round": round,
            "rows": PERF_ROWS,
            "user_payload_bytes": PERF_ROWS * PERF_PAYLOAD_LEN as u64,
            "init_micros": init_micros,
            "batch_micros": batch_micros,
            "batch_total_micros": batch_total,
            "rows_per_sec": micros_per_sec(batch_total, PERF_ROWS),
            "random_read_micros": read_micros,
            "range_micros": range_micros,
            "join_micros": join_micros,
            "concurrent_micros": conc_micros,
            "concurrent_wall_micros": conc_wall,
            "concurrent_ops": conc_ops,
            "concurrent_ops_per_sec": micros_per_sec(conc_wall, conc_ops),
            "full_scan_pages": full_stats.pages_read,
            "max_lookup_pages": max_lookup_pages,
            "db_bytes": db_bytes,
            "wal_bytes": wal,
        }));

        println!(
            "PERF-ROUND round={round} rows={} batch_total_micros={} rows_per_sec={:.1} random_n={} range_n={} join_n={} conc_ops={} conc_ops_per_sec={:.1} db_bytes={} wal_bytes={}",
            PERF_ROWS,
            batch_total,
            micros_per_sec(batch_total, PERF_ROWS),
            PERF_RANDOM_READS,
            PERF_RANGES,
            PERF_JOIN_SAMPLES,
            conc_ops,
            micros_per_sec(conc_wall, conc_ops),
            db_bytes,
            wal,
        );
        std::io::stdout().flush().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    let doc = json!({
        "machine": machine_info(),
        "git_sha": git_sha(),
        "rustc": tool_version("rustc"),
        "cargo": tool_version("cargo"),
        "rounds": round_results,
    });
    fs::write(&out_file, serde_json::to_string_pretty(&doc).unwrap())
        .expect("write perf result json");
    println!("PERF-DONE out={}", out_file.display());
    std::io::stdout().flush().unwrap();
    let mut gate = String::new();
    let _ = std::io::stdin().read_line(&mut gate);
}

fn json_u64_array(value: &Json, key: &str) -> Vec<u64> {
    value[key]
        .as_array()
        .unwrap_or_else(|| panic!("perf result missing array {key}"))
        .iter()
        .map(|v| v.as_u64().unwrap_or_else(|| panic!("non-u64 sample in {key}")))
        .collect()
}

pub fn perf_parent(child_name: &str) {
    let _guard = heavy_lock();
    let run = temp_root("perf");
    let out_file = run.join("perf.json");
    let db_base = run.join("db");
    fs::create_dir_all(&db_base).unwrap();

    let child = spawn_child(
        child_name,
        &[
            ("GEEKDB_PERF_CHILD", "1".to_string()),
            ("GEEKDB_PERF_DIR", db_base.display().to_string()),
            ("GEEKDB_PERF_OUT_FILE", out_file.display().to_string()),
            ("GEEKDB_PERF_ROUNDS", PERF_ROUNDS.to_string()),
        ],
    );
    let pid = child.id();
    let mut child = child;
    let mut stdin = child.stdin.take().expect("perf child stdin");
    let stdout = child.stdout.take().expect("perf child stdout");
    let mut stderr = child.stderr.take().expect("perf child stderr");

    let stop = Arc::new(AtomicBool::new(false));
    let peak = Arc::new(AtomicU64::new(0));
    let counted = Arc::new(AtomicU64::new(0));
    let (s_stop, s_peak, s_count) = (stop.clone(), peak.clone(), counted.clone());
    let sampler = std::thread::spawn(move || {
        while !s_stop.load(Ordering::SeqCst) {
            if let Some(v) = read_vm_hwm_kib(pid) {
                s_peak.fetch_max(v, Ordering::SeqCst);
                s_count.fetch_add(1, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let mut child_out = String::new();
    let mut self_reported = 0u64;
    for line in BufReader::new(stdout).lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        child_out.push_str(&line);
        child_out.push('\n');
        if let Some(rest) = line.strip_prefix("PERF-DONE") {
            let _ = rest;
            self_reported = read_vm_hwm_kib(pid).unwrap_or(self_reported);
            writeln!(stdin, "GO").expect("write GO");
            stdin.flush().expect("flush GO");
        }
    }
    let status = child.wait().expect("wait perf child");
    stop.store(true, Ordering::SeqCst);
    sampler.join().expect("join perf sampler");
    drop(stdin);
    let mut child_err = String::new();
    stderr.read_to_string(&mut child_err).ok();
    let peak_rss_kib = peak.load(Ordering::SeqCst).max(self_reported);
    let samples = counted.load(Ordering::SeqCst);

    assert!(
        status.success(),
        "R15 perf child failed status={status:?}\nstdout:\n{child_out}\nstderr:\n{child_err}"
    );
    assert!(
        samples >= 20,
        "R15 RSS sampler collected only {samples} samples (<20)"
    );
    assert!(peak_rss_kib > 0, "R15 peak RSS sample missing");

    let doc: Json = serde_json::from_str(
        &fs::read_to_string(&out_file).expect("read perf result json"),
    )
    .expect("parse perf result json");
    let rounds = doc["rounds"].as_array().expect("rounds array");
    assert_eq!(rounds.len(), PERF_ROUNDS, "R15 must run exactly three rounds");

    let expected_batches = (PERF_ROWS + PERF_BATCH_ROWS - 1) / PERF_BATCH_ROWS;
    let mut round_summaries = Vec::new();
    for round in rounds {
        let index = round["round"].as_u64().unwrap();
        let rows = round["rows"].as_u64().unwrap();
        let user_bytes = round["user_payload_bytes"].as_u64().unwrap();
        assert_eq!(rows, PERF_ROWS, "R15 round {index} row count");
        assert_eq!(
            user_bytes,
            PERF_ROWS * PERF_PAYLOAD_LEN as u64,
            "R15 round {index} user payload"
        );
        let batch = json_u64_array(round, "batch_micros");
        let reads = json_u64_array(round, "random_read_micros");
        let ranges = json_u64_array(round, "range_micros");
        let joins = json_u64_array(round, "join_micros");
        let conc = json_u64_array(round, "concurrent_micros");
        assert_eq!(batch.len() as u64, expected_batches, "R15 batch sample count");
        assert_eq!(reads.len() as u64, PERF_RANDOM_READS, "R15 read sample count");
        assert_eq!(ranges.len() as u64, PERF_RANGES, "R15 range sample count");
        assert_eq!(
            joins.len() as u64, PERF_JOIN_SAMPLES,
            "R15 join sample count"
        );
        assert_eq!(
            conc.len() as u64,
            PERF_CONCURRENT_SESSIONS * (PERF_CONCURRENT_WRITES + PERF_CONCURRENT_READS),
            "R15 concurrent sample count"
        );
        let batch_total = round["batch_total_micros"].as_u64().unwrap();
        let rows_per_sec = round["rows_per_sec"].as_f64().unwrap();
        let conc_ops = round["concurrent_ops"].as_u64().unwrap();
        let conc_ops_per_sec = round["concurrent_ops_per_sec"].as_f64().unwrap();
        let full_scan_pages = round["full_scan_pages"].as_u64().unwrap();
        let max_lookup_pages = round["max_lookup_pages"].as_u64().unwrap();
        let db_bytes = round["db_bytes"].as_u64().unwrap();
        let wal_bytes_v = round["wal_bytes"].as_u64().unwrap();
        assert!(batch_total > 0, "R15 batch total must be nonzero");
        assert!(rows_per_sec > 0.0, "R15 batch throughput must be nonzero");
        assert!(conc_ops > 0, "R15 concurrent ops must be nonzero");
        assert!(conc_ops_per_sec > 0.0, "R15 concurrent throughput must be nonzero");
        assert!(db_bytes > 0, "R15 db size must be nonzero");
        assert!(wal_bytes_v > 0, "R15 wal size must be nonzero");
        assert!(
            max_lookup_pages * 20 < full_scan_pages,
            "R15/R02 round {index}: lookup pages {max_lookup_pages}, full scan {full_scan_pages}"
        );

        let batch_p50 = percentile(&batch, 0.50);
        let batch_p95 = percentile(&batch, 0.95);
        let read_p50 = percentile(&reads, 0.50);
        let read_p95 = percentile(&reads, 0.95);
        let range_p50 = percentile(&ranges, 0.50);
        let range_p95 = percentile(&ranges, 0.95);
        let join_p50 = percentile(&joins, 0.50);
        let join_p95 = percentile(&joins, 0.95);
        let conc_p50 = percentile(&conc, 0.50);
        let conc_p95 = percentile(&conc, 0.95);
        assert!(batch_p50 <= batch_p95, "R15 batch p50 > p95");
        assert!(read_p50 <= read_p95, "R15 read p50 > p95");
        assert!(range_p50 <= range_p95, "R15 range p50 > p95");
        assert!(join_p50 <= join_p95, "R15 join p50 > p95");
        assert!(conc_p50 <= conc_p95, "R15 concurrent p50 > p95");

        println!(
            "EVIDENCE R15 round={index} rows={rows} user_payload={user_bytes} batches={} batch_p50_us={batch_p50} batch_p95_us={batch_p95} rows_per_sec={rows_per_sec:.1} read_p50_us={read_p50} read_p95_us={read_p95} range_p50_us={range_p50} range_p95_us={range_p95} join_p50_us={join_p50} join_p95_us={join_p95} conc_p50_us={conc_p50} conc_p95_us={conc_p95} conc_ops_per_sec={conc_ops_per_sec:.1} db_bytes={db_bytes} wal_bytes={wal_bytes_v} full_scan_pages={full_scan_pages} max_lookup_pages={max_lookup_pages}",
            batch.len()
        );
        round_summaries.push((
            index,
            batch_p50,
            batch_p95,
            read_p50,
            read_p95,
            range_p50,
            range_p95,
            join_p50,
            join_p95,
            conc_p50,
            conc_p95,
            rows_per_sec,
            conc_ops_per_sec,
            db_bytes,
            wal_bytes_v,
        ));
    }

    println!(
        "EVIDENCE R15 machine={} git_sha={} rustc={} cargo={} peak_rss_kib={} limit_kib={} samples={} rounds={}",
        machine_info(),
        git_sha(),
        tool_version("rustc"),
        tool_version("cargo"),
        peak_rss_kib,
        R01_MAX_RSS_KIB,
        samples,
        round_summaries.len()
    );
    assert!(
        peak_rss_kib < R01_MAX_RSS_KIB,
        "R15: child peak RSS {peak_rss_kib} KiB >= {R01_MAX_RSS_KIB} KiB"
    );

    let _ = fs::remove_dir_all(&run);
}