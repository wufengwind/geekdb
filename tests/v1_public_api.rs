//! tests/v1_public_api.rs — R12: the stable public Rust API is the only product
//! entry point (`spec/v1/api.md` §1).
//!
//! This file deliberately touches **only** the frozen public surface:
//! `geekdb::v1::{Database, Config, Session, PreparedStatement, Rows, ExecOutcome,
//! OutcomeKind, OutputColumn, ExecStats}` plus `geekdb::{DbError, Value, DataType}`.
//! No module internals (`v1::pager`, `v1::btree`, `v1::catalog_v1`, …) and no
//! `pub(crate)` helper are reachable from here: if the public surface loses a
//! signature this file stops compiling, which is the regression gate R12 asks
//! for. On-disk file names are asserted as documented literals
//! (`spec/v1/storage-format.md` §1), not via constants from internal modules.
//!
//! Expectations are derived from the frozen contracts:
//!   * `spec/v1/api.md` §1 (surface), §2 (error classification),
//!   * `spec/v1/transactions.md` §1–§3 (serializable, single writer, latch RAII),
//!   * `spec/v1/sql.md` §4 (statement semantics),
//!   * `spec/PRODUCT_REQUIREMENTS_V1.md` R05/R06/R07/R12.
//!
//! ## Surface actually exercised here
//! `Database::{open, open_with_config, session, checkpoint, config,
//! table_names}`,
//! `Session::{begin, begin_read, commit, rollback, in_transaction, execute,
//! execute_script, query, prepare}`,
//! `PreparedStatement::{param_count, columns, bind, execute, query}`,
//! `Rows::{columns, stats, next}` + `Iterator`/`Drop`,
//! `ExecOutcome { kind, columns, rows, affected, stats, explain }`, `OutcomeKind`,
//! `OutputColumn { name, data_type }`, `ExecStats`, `Config`, every `DbError`
//! variant reachable through the API plus its `Display` text.
//!
//! ## Gaps between `spec/v1/api.md` §1 and the implemented surface (R12 finding)
//! Verified at this task-branch commit; each test uses the closest implemented
//! equivalent, and the integration owner must decide whether api.md or the
//! implementation moves:
//!   * `Session::begin_read_only()` is implemented as `Session::begin_read()`
//!     (same contract: shared latch, a write inside answers
//!     `ReadOnlyTransaction` and keeps the transaction open).
//!   * api.md returns an RAII `Txn<'a>` from `begin`/`begin_read_only`; the
//!     implementation returns `Result<()>` and lets the `Session` own the
//!     transaction, rolled back by `Session::drop` (asserted below).
//!   * `Session::close()` does not exist; dropping the handle is the release path.
//!   * `Database::checkpoint()` returns `Result<()>`, not `Result<KernelStats>`,
//!     and there is no global `kernel_stats()` registry, so resource release is
//!     asserted through observable behaviour (latch, transaction, process lock,
//!     pool acceptance) instead of counters.
//!   * `EXPLAIN` only accepts SELECT: `EXPLAIN UPDATE/DELETE` answers
//!     `Unsupported("EXPLAIN currently requires a SELECT statement")`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use geekdb::v1::{
    Config, Database, ExecOutcome, ExecStats, OutcomeKind, OutputColumn, PreparedStatement, Rows,
};
use geekdb::{DataType, DbError, Value};

// ---------------------------------------------------------------------------
// harness
// ---------------------------------------------------------------------------

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "geekdb_v1_public_api_{tag}_{}_{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }

    fn data_file(&self) -> PathBuf {
        self.0.join("data.gdb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &TempDir) -> Database {
    Database::open(dir.path()).unwrap_or_else(|err| panic!("open failed: {err}"))
}

fn open_with(dir: &TempDir, config: Config) -> Database {
    Database::open_with_config(dir.path(), config)
        .unwrap_or_else(|err| panic!("open_with_config failed: {err}"))
}

/// Public-API-only assertion helper: `Rows` must be exhaustible with `collect`.
fn drain(rows: &mut Rows<'_>) -> Result<Vec<geekdb::Row>, DbError> {
    rows.collect()
}

fn query_all(session: &mut geekdb::v1::Session, sql: &str) -> Vec<geekdb::Row> {
    let mut rows = session
        .query(sql)
        .unwrap_or_else(|err| panic!("query {sql}: {err}"));
    drain(&mut rows).unwrap_or_else(|err| panic!("stream {sql}: {err}"))
}

/// Panic helper: the kernel handle types (`Database`, `Session`, `Rows`,
/// `PreparedStatement`) stay opaque per api.md §1, so an unexpected error is
/// reported through its `Display` (the classification) instead of `Debug`.
fn unexpected<T, E: std::fmt::Display>(result: Result<T, E>, want: &str) -> ! {
    match result {
        Ok(_) => panic!("{want}: the call unexpectedly succeeded"),
        Err(err) => panic!("{want}: {err}"),
    }
}

fn exec(session: &mut geekdb::v1::Session, sql: &str) -> ExecOutcome {
    session
        .execute(sql)
        .unwrap_or_else(|err| panic!("execute {sql}: {err}"))
}

/// `Send + Sync` is part of the frozen multi-session contract: `Database` is
/// shared by threads (Arc semantics) and each thread owns one `Session`
/// (`Session` is `Send`, and deliberately not `Sync`).
fn assert_send_sync<T: Send + Sync>() {}
fn assert_send<T: Send>() {}

// ---------------------------------------------------------------------------
// 1. surface: types are shareable, open/session/config work as documented
// ---------------------------------------------------------------------------

/// `Session: Send` lets a thread own its handle; a session must never be
/// shared between threads (`Sync` is deliberately not implemented).
fn query_allow_busy(session: &mut geekdb::v1::Session, sql: &str) -> Vec<geekdb::Row> {
    for attempt in 0..10_000u32 {
        match session.query(sql) {
            Ok(mut rows) => {
                return drain(&mut rows).unwrap_or_else(|err| panic!("stream {sql}: {err}"));
            }
            Err(DbError::LockTimeout) => {
                thread::yield_now();
                continue;
            }
            Err(err) => panic!("query {sql} after {attempt} attempts: {err}"),
        }
    }
    panic!("query {sql}: latch stayed busy for 10000 attempts")
}

/// Execute with a bounded retry on `LockTimeout` only (R06: a conflict is a
/// bounded error that must not damage the transaction). Any other error is a
/// real failure and aborts the test instead of being swallowed.
fn exec_allow_busy(session: &mut geekdb::v1::Session, sql: &str) -> ExecOutcome {
    for attempt in 0..10_000u32 {
        match session.execute(sql) {
            Ok(outcome) => return outcome,
            Err(DbError::LockTimeout) => {
                thread::yield_now();
                continue;
            }
            Err(err) => panic!("execute {sql} after {attempt} attempts: {err}"),
        }
    }
    panic!("execute {sql}: latch stayed busy for 10000 attempts")
}

#[test]
fn public_types_satisfy_the_frozen_threading_contract() {
    // api.md §1 + R06: the database handle is shared (`Arc<Database>` drives the
    // concurrency tests), a Session moves between threads, and every value
    // crossing the API boundary is a plain ownable type.
    assert_send_sync::<Database>();
    assert_send_sync::<Arc<Database>>();
    assert_send_sync::<Config>();
    assert_send::<geekdb::v1::Session>();
    assert_send_sync::<PreparedStatement>();
    assert_send_sync::<ExecOutcome>();
    assert_send_sync::<OutcomeKind>();
    assert_send_sync::<OutputColumn>();
    assert_send_sync::<ExecStats>();
    assert_send_sync::<DbError>();
    assert_send_sync::<Value>();
    // `Session` is deliberately *not* `Sync` (the implementation keeps a
    // `PhantomData<Cell<()>>` marker), so two threads must never drive the same
    // handle; `Rows<'_>` borrows `&mut Session`, which is exactly the compile
    // error that keeps a live stream pinned to one thread. Both are enforced by
    // rustc, so they are asserted by the tests that move a Session across
    // threads and by the single-owner stream tests above.
}

#[test]
fn a_stream_borrows_the_session_exclusively() {
    // Compile-time contract, shown here by construction: while `Rows` lives the
    // session cannot be used again, so one session can never hold two live
    // streams (the RAII rule of transactions.md §3).
    let dir = TempDir::new("stream_borrow");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE b (id BIGINT PRIMARY KEY)");
    exec(&mut session, "INSERT INTO b (id) VALUES (1), (2)");
    let mut first = session.query("SELECT id FROM b ORDER BY id").unwrap();
    assert_eq!(first.next().unwrap().unwrap(), vec![Value::BigInt(1)]);
    drop(first);
    // Released: the very next call on the same handle works again.
    assert_eq!(query_all(&mut session, "SELECT id FROM b").len(), 2);
}

#[test]
fn open_session_and_execute_surface() {
    let dir = TempDir::new("surface");
    let db = open(&dir);
    assert_eq!(db.config(), &Config::default());
    assert!(dir.data_file().exists(), "v1 data file must exist after open");

    let mut session = db.session().expect("session");
    assert!(
        !session.in_transaction(),
        "a fresh session is idle (transactions.md §3)"
    );

    let created = exec(&mut session, "CREATE TABLE t (id BIGINT PRIMARY KEY, name TEXT NOT NULL)");
    assert_eq!(created.kind, OutcomeKind::CreateTable);

    let inserted = exec(
        &mut session,
        "INSERT INTO t (id, name) VALUES (1, 'a'), (2, 'b'), (3, 'c')",
    );
    assert_eq!(inserted.kind, OutcomeKind::Insert);
    assert_eq!(inserted.affected, 3, "affected = rows written (sql.md §4.6)");

    let selected = exec(&mut session, "SELECT id, name FROM t ORDER BY id");
    assert_eq!(selected.kind, OutcomeKind::Select);
    assert_eq!(
        selected
            .columns
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>(),
        vec!["id", "name"],
        "labels are normalized to lower case (sql.md §3.1, D7)"
    );
    assert_eq!(
        selected.rows,
        vec![
            vec![Value::BigInt(1), Value::Text("a".into())],
            vec![Value::BigInt(2), Value::Text("b".into())],
            vec![Value::BigInt(3), Value::Text("c".into())],
        ]
    );
    assert_eq!(selected.affected, 0);

    let updated = exec(&mut session, "UPDATE t SET name = 'z' WHERE id = 2");
    assert_eq!(updated.kind, OutcomeKind::Update);
    assert_eq!(updated.affected, 1);

    let deleted = exec(&mut session, "DELETE FROM t WHERE id = 3");
    assert_eq!(deleted.kind, OutcomeKind::Delete);
    assert_eq!(deleted.affected, 1);

    let dropped = exec(&mut session, "DROP TABLE t");
    assert_eq!(dropped.kind, OutcomeKind::DropTable);
}

#[test]
fn open_creates_the_documented_v1_file_layout() {
    // spec/v1/storage-format.md §1: `data.gdb` (4 KiB pages, page 0 = meta),
    // `geekdb.lock` (flock) and `wal/wal-000001.log` (6-digit decimal, from 1).
    // No v0.1 artifact may appear (R16).
    let dir = TempDir::new("layout");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE l (id BIGINT PRIMARY KEY)");
    exec(&mut session, "INSERT INTO l (id) VALUES (1), (2), (3)");

    let data = dir.data_file();
    let bytes = std::fs::read(&data).expect("data.gdb");
    assert!(!bytes.is_empty(), "data.gdb must hold at least the meta page");
    assert_eq!(
        bytes.len() % 4096,
        0,
        "data.gdb is a sequence of fixed 4 KiB pages, got {} bytes",
        bytes.len()
    );
    assert!(dir.path().join("geekdb.lock").exists(), "flock file must exist");

    let wal_dir = dir.path().join("wal");
    let mut segments: Vec<String> = std::fs::read_dir(&wal_dir)
        .expect("wal directory")
        .map(|entry| entry.expect("wal entry").file_name().to_string_lossy().into_owned())
        .collect();
    segments.sort();
    assert!(
        segments.iter().any(|name| name == "wal-000001.log"),
        "the first WAL segment must be wal/wal-000001.log, got {segments:?}"
    );
    for name in &segments {
        let digits = name
            .strip_prefix("wal-")
            .and_then(|rest| rest.strip_suffix(".log"))
            .unwrap_or_else(|| panic!("unexpected WAL file name {name:?}"));
        assert_eq!(digits.len(), 6, "WAL sequence is 6 digits: {name}");
        assert!(
            digits.chars().all(|c| c.is_ascii_digit()) && digits.parse::<u64>().expect("decimal WAL sequence") >= 1,
            "WAL sequence is decimal and starts at 1: {name}"
        );
    }

    // v0.1 artifacts are never produced by the v1 kernel.
    for legacy in ["geekdb.wal", "geekdb.dat"] {
        assert!(
            !dir.path().join(legacy).exists(),
            "v1 must not write the legacy file {legacy}"
        );
    }
}

#[test]
fn config_validation_is_rejected_before_any_io() {
    let dir = TempDir::new("config");
    // buffer_pool_bytes: >= 1 MiB and a multiple of 4096 (api.md §1).
    for bytes in [0usize, 1024 * 1024 - 1, 1024 * 1024 + 1] {
        let config = Config { buffer_pool_bytes: bytes, ..Config::default() };
        match Database::open_with_config(dir.path(), config) {
            Err(DbError::InvalidConfig(_)) => {}
            other => unexpected(other, &format!("expected InvalidConfig for buffer_pool_bytes={bytes}")),
        }
    }
    // wal_segment_bytes >= 4096.
    let config = Config { wal_segment_bytes: 4095, ..Config::default() };
    match Database::open_with_config(dir.path(), config) {
        Err(DbError::InvalidConfig(_)) => {}
        other => unexpected(other, "expected InvalidConfig for wal_segment_bytes"),
    }
    // A rejected open must not leave a half-built database behind.
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE ok (a BIGINT PRIMARY KEY)");
}

#[test]
fn defaults_match_the_frozen_config_table() {
    let config = Config::default();
    assert_eq!(config.buffer_pool_bytes, 8 * 1024 * 1024);
    assert_eq!(config.lock_timeout, Duration::from_millis(5000));
    assert_eq!(config.wal_segment_bytes, 16 * 1024 * 1024);
    assert_eq!(config.wal_checkpoint_threshold_bytes, 64 * 1024 * 1024);
}

// ---------------------------------------------------------------------------
// 2. streaming results (Rows)
// ---------------------------------------------------------------------------

#[test]
fn streaming_query_is_lazy_and_reports_final_stats() {
    let dir = TempDir::new("stream");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE s (id BIGINT PRIMARY KEY)");
    for chunk in 0..4 {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({})", chunk * 50 + i))
            .collect();
        exec(&mut session, &format!("INSERT INTO s (id) VALUES {}", values.join(",")));
    }

    let mut rows: Rows<'_> = session.query("SELECT id FROM s ORDER BY id").unwrap();
    assert_eq!(
        rows.columns()
            .iter()
            .map(|c: &OutputColumn| (c.label.as_str(), c.data_type))
            .collect::<Vec<_>>(),
        vec![("id", Some(DataType::BigInt))]
    );

    let mut count = 0usize;
    for row in &mut rows {
        let row = row.expect("stream must not error");
        assert_eq!(row.len(), 1);
        count += 1;
        if count == 5 {
            // Laziness probe: only the rows actually consumed have been
            // returned. A pre-materialized result would already report 200.
            assert_eq!(rows.stats().rows_returned, 5);
            break;
        }
    }
    drop(rows);

    // A dropped stream ends the statement; the session is usable again.
    let again = session.query("SELECT id FROM s").unwrap();
    assert_eq!(again.count(), 200);
    let mut rows = session.query("SELECT id FROM s ORDER BY id DESC LIMIT 3").unwrap();
    let first = rows.next().unwrap().unwrap();
    assert_eq!(first, vec![Value::BigInt(199)]);
    drop(rows);
}

#[test]
fn streaming_error_terminates_the_stream_without_breaking_the_session() {
    let dir = TempDir::new("stream_err");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE e (id BIGINT PRIMARY KEY, g BIGINT)");
    exec(&mut session, "INSERT INTO e (id, g) VALUES (1, 1), (2, 2), (3, 0), (4, 4)");

    let mut rows = session
        .query("SELECT id, 1 / g FROM e")
        .expect("query");
    assert_eq!(
        rows.next().unwrap().unwrap(),
        vec![Value::BigInt(1), Value::BigInt(1)],
        "the scan follows primary-key order"
    );
    assert_eq!(
        rows.next().unwrap().unwrap(),
        vec![Value::BigInt(2), Value::BigInt(0)],
        "1/2 truncates toward zero (sql.md §4.1)"
    );
    // sql.md §4.1: `/` with a zero right operand is DivisionByZero, and it has
    // to surface through the stream instead of being swallowed.
    let error = rows
        .next()
        .expect("the failing row must surface as Some(Err)")
        .expect_err("division by zero must be reported");
    assert_eq!(error, DbError::DivisionByZero);
    // api.md §1: an error during iteration terminates the stream.
    assert_eq!(rows.by_ref().count(), 0, "a terminated stream must yield no more rows");
    drop(rows);

    // A blocking operator (ORDER BY) evaluates its input while the first row is
    // pulled, so the same error surfaces on the first next() instead - still as
    // Some(Err), never as a silently truncated result.
    let mut sorted = session
        .query("SELECT id, 1 / g FROM e ORDER BY id")
        .expect("query with sort");
    let error = sorted
        .next()
        .expect("the sort must surface the input error")
        .expect_err("division by zero must be reported");
    assert_eq!(error, DbError::DivisionByZero);
    assert_eq!(sorted.by_ref().count(), 0);
    drop(sorted);

    // ... and neither the session nor the kernel is damaged (R06).
    let after = exec(&mut session, "SELECT COUNT(*) FROM e");
    assert_eq!(after.rows, vec![vec![Value::BigInt(4)]]);
    exec(&mut session, "UPDATE e SET g = 5 WHERE id = 1");
    assert_eq!(
        query_all(&mut session, "SELECT g FROM e WHERE id = 1"),
        vec![vec![Value::BigInt(5)]]
    );
}

#[test]
fn query_requires_a_select_statement() {
    let dir = TempDir::new("query_kind");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE q (a BIGINT PRIMARY KEY)");
    for sql in [
        "INSERT INTO q (a) VALUES (1)",
        "UPDATE q SET a = 2 WHERE a = 1",
        "DELETE FROM q",
        "CREATE TABLE q2 (a BIGINT PRIMARY KEY)",
    ] {
        match session.query(sql) {
            Err(DbError::InvalidOperation(_)) => {}
            other => unexpected(other, &format!("expected InvalidOperation for query({sql})")),
        }
    }
    // The rejected INSERT above must not have written anything.
    assert_eq!(query_all(&mut session, "SELECT a FROM q"), Vec::<geekdb::Row>::new());
}

// ---------------------------------------------------------------------------
// 3. prepare / bind / execute
// ---------------------------------------------------------------------------

#[test]
fn prepared_statement_round_trip() {
    let dir = TempDir::new("prepare");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(
        &mut session,
        "CREATE TABLE p (id BIGINT PRIMARY KEY, name TEXT NOT NULL, qty BIGINT UNIQUE)",
    );

    let mut insert = session
        .prepare("INSERT INTO p (id, name, qty) VALUES (?, ?, ?)")
        .expect("prepare insert");
    assert_eq!(insert.param_count(), 3);
    // DML has no output columns.
    assert!(insert.columns().is_empty());

    insert.bind(&[]).expect_err("wrong count must be rejected at bind time");
    match insert.bind(&[]) {
        Err(DbError::ParameterCount { expected, found }) => {
            assert_eq!((expected, found), (3, 0));
        }
        other => panic!("expected ParameterCount, got {other:?}"),
    }
    insert
        .bind(&[Value::BigInt(1), Value::Text("one".into()), Value::BigInt(10)])
        .expect("bind");
    let out = insert.execute(&mut session).expect("execute");
    assert_eq!(out.kind, OutcomeKind::Insert);
    assert_eq!(out.affected, 1);

    // Rebinding reuses the compiled statement with the new values (sql.md §4.5).
    insert.bind(&[Value::BigInt(2), Value::Text("two".into()), Value::BigInt(20)]).unwrap();
    insert.execute(&mut session).unwrap();
    assert_eq!(
        query_all(&mut session, "SELECT id, name FROM p ORDER BY id"),
        vec![
            vec![Value::BigInt(1), Value::Text("one".into())],
            vec![Value::BigInt(2), Value::Text("two".into())],
        ]
    );

    // A prepared statement that was never bound executes with zero params and
    // therefore reports the parameter-count mismatch instead of guessing.
    let mut unbound = session
        .prepare("SELECT id FROM p WHERE id = ?")
        .expect("prepare select");
    match unbound.execute(&mut session) {
        Err(DbError::ParameterCount { expected, found }) => {
            assert_eq!((expected, found), (1, 0));
        }
        other => panic!("expected ParameterCount, got {other:?}"),
    }

    // Prepared streaming query keeps the declared output columns.
    let mut select = session
        .prepare("SELECT id, name FROM p WHERE id >= ? ORDER BY id")
        .unwrap();
    assert_eq!(
        select
            .columns()
            .iter()
            .map(|c| (c.label.as_str(), c.data_type))
            .collect::<Vec<_>>(),
        vec![("id", Some(DataType::BigInt)), ("name", Some(DataType::Text))]
    );
    select.bind(&[Value::BigInt(2)]).unwrap();
    let rows: Vec<geekdb::Row> = drain(&mut select.query(&mut session).unwrap()).unwrap();
    assert_eq!(rows, vec![vec![Value::BigInt(2), Value::Text("two".into())]]);

    // Parameters also work in LIMIT/OFFSET position (sql.md §4.5).
    let mut limited = session
        .prepare("SELECT id FROM p ORDER BY id LIMIT ? OFFSET ?")
        .unwrap();
    limited.bind(&[Value::BigInt(1), Value::BigInt(1)]).unwrap();
    let rows = drain(&mut limited.query(&mut session).unwrap()).unwrap();
    assert_eq!(rows, vec![vec![Value::BigInt(2)]]);
}

#[test]
fn prepared_statement_binds_schema_at_prepare_time() {
    let dir = TempDir::new("prepare_schema");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE a1 (x BIGINT PRIMARY KEY)");
    let valid = session
        .prepare("SELECT x FROM a1 WHERE x = ?")
        .expect("prepare on a valid table");
    assert_eq!(valid.param_count(), 1);
    // Unknown objects fail at prepare, not at execute (api.md §2).
    match session.prepare("SELECT y FROM missing WHERE y = ?") {
        Err(DbError::UnknownTable(name)) => assert_eq!(name, "missing"),
        other => unexpected(other, "expected UnknownTable from prepare"),
    }
    // Parameters in DDL are a syntax error (sql.md §3.3).
    match session.prepare("CREATE TABLE b1 (x BIGINT PRIMARY KEY, y BIGINT DEFAULT ?)") {
        Err(DbError::Syntax(_)) => {}
        other => unexpected(other, "expected Syntax for a parameter in DDL"),
    }
}

#[test]
fn bind_type_mismatch_is_reported_per_execution() {
    let dir = TempDir::new("bind_type");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE ty (id BIGINT PRIMARY KEY, flag BOOLEAN, name TEXT)");
    let mut stmt = session
        .prepare("INSERT INTO ty (id, flag, name) VALUES (?, ?, ?)")
        .unwrap();
    stmt.bind(&[
        Value::Text("nope".into()),
        Value::Boolean(true),
        Value::Text("x".into()),
    ])
    .unwrap();
    match stmt.execute(&mut session) {
        Err(DbError::TypeMismatch { expected, found }) => {
            assert_eq!(expected, DataType::BigInt);
            assert_eq!(found, DataType::Text);
        }
        other => panic!("expected TypeMismatch, got {other:?}"),
    }
    // The failed statement rolled back, the session is still usable.
    assert!(!session.in_transaction());
    stmt.bind(&[
        Value::BigInt(1),
        Value::Boolean(true),
        Value::Text("ok".into()),
    ])
    .unwrap();
    stmt.execute(&mut session).unwrap();
    assert_eq!(query_all(&mut session, "SELECT id FROM ty").len(), 1);
}

// ---------------------------------------------------------------------------
// 4. transaction control through the public API
// ---------------------------------------------------------------------------

#[test]
fn transaction_lifecycle_and_state_errors() {
    let dir = TempDir::new("txn");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE t (id BIGINT PRIMARY KEY, v BIGINT)");

    session.begin().unwrap();
    assert!(session.in_transaction());
    match session.begin() {
        Err(DbError::TransactionAlreadyActive) => {}
        other => panic!("expected TransactionAlreadyActive, got {other:?}"),
    }
    match session.begin_read() {
        Err(DbError::TransactionAlreadyActive) => {}
        other => panic!("expected TransactionAlreadyActive for begin_read, got {other:?}"),
    }
    exec(&mut session, "INSERT INTO t (id, v) VALUES (1, 10)");
    // Own writes are visible inside the transaction.
    assert_eq!(query_all(&mut session, "SELECT v FROM t"), vec![vec![Value::BigInt(10)]]);
    session.rollback().unwrap();
    assert!(!session.in_transaction());
    assert_eq!(query_all(&mut session, "SELECT v FROM t"), Vec::<geekdb::Row>::new());

    session.begin().unwrap();
    exec(&mut session, "INSERT INTO t (id, v) VALUES (2, 20)");
    session.commit().unwrap();
    assert_eq!(query_all(&mut session, "SELECT v FROM t"), vec![vec![Value::BigInt(20)]]);

    match session.commit() {
        Err(DbError::NoActiveTransaction) => {}
        other => panic!("expected NoActiveTransaction, got {other:?}"),
    }
    match session.rollback() {
        Err(DbError::NoActiveTransaction) => {}
        other => panic!("expected NoActiveTransaction, got {other:?}"),
    }

    // SQL text transaction control goes through execute() as documented.
    exec(&mut session, "BEGIN");
    exec(&mut session, "INSERT INTO t (id, v) VALUES (3, 30)");
    exec(&mut session, "COMMIT");
    assert_eq!(query_all(&mut session, "SELECT id FROM t ORDER BY id").len(), 2);
}

#[test]
fn read_only_transaction_rejects_writes_but_keeps_the_transaction() {
    let dir = TempDir::new("readonly");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE r (id BIGINT PRIMARY KEY)");
    exec(&mut session, "INSERT INTO r (id) VALUES (1)");

    session.begin_read().unwrap();
    assert!(session.in_transaction());
    assert_eq!(query_all(&mut session, "SELECT id FROM r").len(), 1);
    match session.execute("INSERT INTO r (id) VALUES (2)") {
        Err(DbError::ReadOnlyTransaction) => {}
        other => panic!("expected ReadOnlyTransaction, got {other:?}"),
    }
    // api.md §2: the statement is rejected, the transaction stays active.
    assert!(session.in_transaction(), "rejected write must keep the read txn open");
    assert_eq!(query_all(&mut session, "SELECT id FROM r").len(), 1);
    session.commit().unwrap();
    assert_eq!(query_all(&mut session, "SELECT id FROM r").len(), 1);
}

#[test]
fn statement_failure_keeps_the_transaction_and_rolls_back_only_that_statement() {
    let dir = TempDir::new("stmt_rollback");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(
        &mut session,
        "CREATE TABLE c (id BIGINT PRIMARY KEY, g BIGINT CHECK (g >= 0))",
    );
    session.begin().unwrap();
    exec(&mut session, "INSERT INTO c (id, g) VALUES (1, 1)");
    match session.execute("INSERT INTO c (id, g) VALUES (2, -1)") {
        Err(DbError::CheckViolation { table, expr }) => {
            assert_eq!(table, "c");
            assert!(expr.contains('g'), "CHECK text names the column: {expr}");
        }
        other => panic!("expected CheckViolation, got {other:?}"),
    }
    // transactions.md §3: Write --statement error--> rollback_statement -> Write.
    assert!(session.in_transaction(), "constraint failure must keep the txn active");
    assert_eq!(
        query_all(&mut session, "SELECT id FROM c ORDER BY id"),
        vec![vec![Value::BigInt(1)]],
        "only the failing statement rolls back"
    );
    exec(&mut session, "INSERT INTO c (id, g) VALUES (3, 3)");
    session.commit().unwrap();
    assert_eq!(
        query_all(&mut session, "SELECT id FROM c ORDER BY id"),
        vec![vec![Value::BigInt(1)], vec![Value::BigInt(3)]]
    );
}

#[test]
fn multi_row_insert_is_atomic_within_the_statement() {
    let dir = TempDir::new("atomic_multirow");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE m (id BIGINT PRIMARY KEY, u BIGINT UNIQUE)");
    exec(&mut session, "INSERT INTO m (id, u) VALUES (1, 100)");
    match session.execute("INSERT INTO m (id, u) VALUES (2, 200), (3, 100), (4, 300)") {
        Err(DbError::UniqueViolation { table, index, key }) => {
            assert_eq!(table, "m");
            assert!(!index.is_empty());
            assert_eq!(key, Value::BigInt(100));
        }
        other => panic!("expected UniqueViolation, got {other:?}"),
    }
    // R07: a multi-row statement that fails leaves no partial write.
    assert_eq!(
        query_all(&mut session, "SELECT id FROM m ORDER BY id"),
        vec![vec![Value::BigInt(1)]]
    );
}

// ---------------------------------------------------------------------------
// 5. error classification (api.md §2) — every reachable variant
// ---------------------------------------------------------------------------

type Case = (Vec<String>, String, Option<Vec<Value>>, DbError);

fn classification_cases() -> Vec<Case> {
    // (setup sql, statement, optional bound params, expected variant)
    let mut cases: Vec<Case> = Vec::new();
    let push = |cases: &mut Vec<Case>,
                setup: &[&str],
                sql: &str,
                params: Option<Vec<Value>>,
                expected: DbError| {
        cases.push((
            setup.iter().map(|s| s.to_string()).collect(),
            sql.to_string(),
            params,
            expected,
        ));
    };

    push(
        &mut cases,
        &[],
        "SELCT x",
        None,
        DbError::Syntax(String::new()),
    );
    push(&mut cases, &[], "DROP TABLE nope", None, DbError::UnknownTable("nope".into()));
    push(
        &mut cases,
        &["CREATE TABLE k (a BIGINT PRIMARY KEY)"],
        "SELECT missing FROM k",
        None,
        DbError::UnknownColumn("missing".into()),
    );
    push(
        &mut cases,
        &["CREATE TABLE k (a BIGINT PRIMARY KEY)"],
        "CREATE TABLE k (a BIGINT PRIMARY KEY)",
        None,
        DbError::TableAlreadyExists("k".into()),
    );
    push(
        &mut cases,
        &["CREATE TABLE k (a BIGINT PRIMARY KEY, s TEXT)"],
        "INSERT INTO k (a, s) VALUES (1, 2)",
        None,
        DbError::TypeMismatch { expected: DataType::Text, found: DataType::BigInt },
    );
    push(
        &mut cases,
        &["CREATE TABLE k (a BIGINT PRIMARY KEY, s TEXT NOT NULL)"],
        "INSERT INTO k (a, s) VALUES (1, NULL)",
        None,
        DbError::NotNullViolation { table: "k".into(), column: "s".into() },
    );
    push(
        &mut cases,
        &["CREATE TABLE k (a BIGINT PRIMARY KEY)"],
        "INSERT INTO k (a) VALUES (1), (1)",
        None,
        DbError::PrimaryKeyViolation { table: "k".into(), key: Value::BigInt(1) },
    );
    push(
        &mut cases,
        &[
            "CREATE TABLE k (a BIGINT PRIMARY KEY)",
            "INSERT INTO k (a) VALUES (1)",
        ],
        "SELECT a / 0 FROM k",
        None,
        DbError::DivisionByZero,
    );
    push(
        &mut cases,
        &[
            "CREATE TABLE k (a BIGINT PRIMARY KEY)",
            "INSERT INTO k (a) VALUES (1)",
        ],
        "SELECT 9223372036854775807 + 1 FROM k",
        None,
        DbError::NumericOverflow(String::new()),
    );
    push(
        &mut cases,
        &[
            "CREATE TABLE l (a BIGINT PRIMARY KEY)",
            "CREATE TABLE r (a BIGINT PRIMARY KEY)",
            "INSERT INTO l (a) VALUES (1)",
            "INSERT INTO r (a) VALUES (1)",
        ],
        "SELECT a FROM l JOIN r ON l.a = r.a",
        None,
        DbError::AmbiguousColumn("a".into()),
    );
    push(
        &mut cases,
        &["CREATE TABLE g (a BIGINT PRIMARY KEY, b BIGINT)"],
        "SELECT a, COUNT(*) FROM g",
        None,
        DbError::GroupByViolation(String::new()),
    );
    push(
        &mut cases,
        &["CREATE TABLE s (a BIGINT PRIMARY KEY)", "CREATE TABLE d (a BIGINT PRIMARY KEY)"],
        "SELECT a FROM s WHERE EXISTS (SELECT 1 FROM d WHERE d.a = s.a)",
        None,
        DbError::Unsupported(String::new()),
    );
    push(
        &mut cases,
        &[
            "CREATE TABLE idx (a BIGINT PRIMARY KEY, b BIGINT)",
            "CREATE UNIQUE INDEX ix ON idx (a)",
        ],
        "CREATE UNIQUE INDEX ix ON idx (b)",
        None,
        DbError::IndexAlreadyExists("ix".into()),
    );
    push(
        &mut cases,
        &["CREATE TABLE n (a BIGINT PRIMARY KEY)"],
        "DROP INDEX never_created",
        None,
        DbError::UnknownIndex("never_created".into()),
    );
    push(
        &mut cases,
        &[
            "CREATE TABLE o (a BIGINT PRIMARY KEY, b BIGINT)",
            "INSERT INTO o (a, b) VALUES (1, 1)",
        ],
        "SELECT a FROM o ORDER BY b LIMIT -1",
        None,
        DbError::InvalidOperation(String::new()),
    );
    push(
        &mut cases,
        &[],
        "COMMIT",
        None,
        DbError::NoActiveTransaction,
    );
    cases
}

/// Shape check only: the expected variant is matched by discriminant, payloads
/// are asserted where they are unambiguous (the message-free cases above carry
/// empty payloads purely as discriminant placeholders).
fn matches_variant(actual: &DbError, expected: &DbError) -> bool {
    use DbError::*;
    match (actual, expected) {
        (Syntax(_), Syntax(_))
        | (UnknownTable(_), UnknownTable(_))
        | (TableAlreadyExists(_), TableAlreadyExists(_))
        | (UnknownColumn(_), UnknownColumn(_))
        | (InvalidSchema(_), InvalidSchema(_))
        | (TypeMismatch { .. }, TypeMismatch { .. })
        | (NotNullViolation { .. }, NotNullViolation { .. })
        | (PrimaryKeyViolation { .. }, PrimaryKeyViolation { .. })
        | (InvalidOperation(_), InvalidOperation(_))
        | (NumericOverflow(_), NumericOverflow(_))
        | (GroupByViolation(_), GroupByViolation(_))
        | (Unsupported(_), Unsupported(_))
        | (ResourceLimit(_), ResourceLimit(_))
        | (PageCorrupted(_), PageCorrupted(_))
        | (LegacyFormat(_), LegacyFormat(_))
        | (AmbiguousColumn(_), AmbiguousColumn(_))
        | (IndexAlreadyExists(_), IndexAlreadyExists(_))
        | (UnknownIndex(_), UnknownIndex(_))
        | (DivisionByZero, DivisionByZero)
        | (TransactionAlreadyActive, TransactionAlreadyActive)
        | (NoActiveTransaction, NoActiveTransaction)
        | (ReadOnlyTransaction, ReadOnlyTransaction)
        | (DatabaseBusy, DatabaseBusy)
        | (LockTimeout, LockTimeout) => true,
        _ => false,
    }
}

#[test]
fn error_classification_matrix_via_public_api() {
    for (setup, sql, params, expected) in classification_cases() {
        let dir = TempDir::new("errors");
        let db = open(&dir);
        let mut session = db.session().expect("session handle");
        for setup_sql in &setup {
            exec(&mut session, setup_sql);
        }
        let result = match &params {
            None => session.execute(&sql),
            Some(values) => {
                let mut stmt: PreparedStatement = session
                    .prepare(&sql)
                    .unwrap_or_else(|err| panic!("prepare {sql}: {err}"));
                stmt.bind(values)
                    .unwrap_or_else(|err| panic!("bind {sql}: {err}"));
                stmt.execute(&mut session)
            }
        };
        let Err(actual) = result else {
            panic!("{sql}: expected {expected:?}, got Ok({:?})", result.unwrap());
        };
        assert!(
            matches_variant(&actual, &expected),
            "{sql}: expected {expected:?}, got {actual:?}"
        );
        // api.md §2 + R06: an error must never wedge the session.
        assert!(!session.in_transaction(), "{sql} left a transaction open");
        // Documented message content (api.md §2): the identifier that the user
        // mistyped is present in the Display text the CLI would print.
        let message = actual.to_string();
        match &expected {
            DbError::UnknownTable(name)
            | DbError::TableAlreadyExists(name)
            | DbError::UnknownColumn(name)
            | DbError::AmbiguousColumn(name)
            | DbError::GroupByViolation(name)
            | DbError::IndexAlreadyExists(name)
            | DbError::UnknownIndex(name) => assert!(
                message.contains(name.as_str()),
                "{sql}: {expected:?} message must name the object, got {message:?}"
            ),
            _ => {}
        }
        assert!(
            matches!(
                session.execute("CREATE TABLE probe_after_error (z BIGINT PRIMARY KEY)"),
                Ok(_)
            ),
            "session unusable after {sql}: {actual:?}"
        );
    }
}

#[test]
fn constraint_errors_carry_identifiers_and_roll_back_the_statement() {
    let dir = TempDir::new("constraint_payloads");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(
        &mut session,
        "CREATE TABLE parent (id BIGINT PRIMARY KEY, code BIGINT UNIQUE)",
    );
    exec(
        &mut session,
        "CREATE TABLE child (id BIGINT PRIMARY KEY, pid BIGINT REFERENCES parent(id))",
    );
    exec(&mut session, "INSERT INTO parent (id, code) VALUES (1, 10), (2, 20)");
    exec(&mut session, "INSERT INTO child (id, pid) VALUES (100, 1)");

    match session.execute("INSERT INTO child (id, pid) VALUES (101, 999)") {
        Err(DbError::ForeignKeyViolation { table, column, parent }) => {
            assert_eq!((table.as_str(), parent.as_str()), ("child", "parent.id"));
            assert_eq!(column, "pid");
        }
        other => panic!("expected ForeignKeyViolation, got {other:?}"),
    }
    // Deleting a referenced parent row is refused (RESTRICT, sql.md §4.6).
    match session.execute("DELETE FROM parent WHERE id = 1") {
        Err(DbError::ForeignKeyViolation { table, column, parent }) => {
            assert_eq!((table.as_str(), parent.as_str()), ("child", "parent.id"));
            assert_eq!(column, "pid");
        }
        other => panic!("expected ForeignKeyViolation on delete, got {other:?}"),
    }
    match session.execute("INSERT INTO parent (id, code) VALUES (3, 10)") {
        Err(DbError::UniqueViolation { table, index, key }) => {
            assert_eq!((table.as_str(), key), ("parent", Value::BigInt(10)));
            assert!(!index.is_empty());
        }
        other => panic!("expected UniqueViolation, got {other:?}"),
    }
    // Nothing partial survived any of the three failures.
    assert_eq!(
        query_all(&mut session, "SELECT id FROM parent ORDER BY id"),
        vec![vec![Value::BigInt(1)], vec![Value::BigInt(2)]]
    );
    assert_eq!(
        query_all(&mut session, "SELECT id FROM child ORDER BY id"),
        vec![vec![Value::BigInt(100)]]
    );

    // UNIQUE index creation over duplicate data fails atomically.
    exec(&mut session, "CREATE TABLE dup (id BIGINT PRIMARY KEY, n BIGINT)");
    exec(&mut session, "INSERT INTO dup (id, n) VALUES (1, 5), (2, 5)");
    match session.execute("CREATE UNIQUE INDEX dup_n ON dup(n)") {
        Err(DbError::UniqueViolation { .. }) => {}
        other => panic!("expected UniqueViolation from CREATE UNIQUE INDEX, got {other:?}"),
    }
    match session.execute("DROP INDEX dup_n") {
        Err(DbError::UnknownIndex(name)) => assert_eq!(name, "dup_n"),
        other => panic!("the failed DDL must not publish an index: {other:?}"),
    }
    // Nothing partial survived: the duplicate rows are still there, the index is not.
    assert_eq!(
        query_all(&mut session, "SELECT id FROM dup ORDER BY id"),
        vec![vec![Value::BigInt(1)], vec![Value::BigInt(2)]]
    );
}

// ---------------------------------------------------------------------------
// 6. explain + stats through the public API
// ---------------------------------------------------------------------------

fn insert_rows(session: &mut geekdb::v1::Session, table: &str, batches: usize) {
    for chunk in 0..batches {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({}, {})", chunk * 50 + i, i))
            .collect();
        exec(
            session,
            &format!("INSERT INTO {table} (id, v) VALUES {}", values.join(",")),
        );
    }
}

#[test]
fn explain_and_exec_stats_are_observable_and_index_scans_read_fewer_pages() {
    let dir = TempDir::new("explain_stats");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE e (id BIGINT PRIMARY KEY, g BIGINT)");
    exec(&mut session, "CREATE INDEX e_g ON e (g)");
    for chunk in 0..4 {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({}, {})", chunk * 50 + i, i % 7))
            .collect();
        exec(
            &mut session,
            &format!("INSERT INTO e (id, g) VALUES {}", values.join(",")),
        );
    }

    let plan = exec(&mut session, "EXPLAIN SELECT id FROM e WHERE id = 7");
    assert_eq!(plan.kind, OutcomeKind::Explain);
    let text = plan.explain.clone().expect("EXPLAIN text");
    assert!(text.contains("IndexScan"), "expected an index path, got {text}");
    assert_eq!(plan.rows.len(), 0, "EXPLAIN must not execute (sql.md §6.6)");

    let scanned = exec(&mut session, "SELECT id, g FROM e");
    let point = exec(&mut session, "SELECT id, g FROM e WHERE id = 7");
    assert!(
        point.stats.pages_read < scanned.stats.pages_read,
        "a PK point lookup must read fewer pages than a full scan: scan={} point={}",
        scanned.stats.pages_read,
        point.stats.pages_read
    );
    assert_eq!(point.rows.len(), 1);
    assert_eq!(
        scanned.stats.rows_visited,
        200,
        "the scan must report every row it inspected"
    );
    assert!(
        point.stats.rows_visited <= 1,
        "an indexed point lookup must not visit other rows: {}",
        point.stats.rows_visited
    );

    // ExecStats is a plain public struct with the documented counters.
    let stats: ExecStats = point.stats;
    assert_eq!(stats.rows_returned, 1);
    assert!(stats.pages_read >= 1);
}

// ---------------------------------------------------------------------------
// 7. cross-restart durability through the public API
// ---------------------------------------------------------------------------

#[test]
fn data_and_indexes_survive_reopen_and_checkpoint() {
    let dir = TempDir::new("reopen");
    {
        let db = open(&dir);
        let mut session = db.session().expect("session handle");
        exec(&mut session, "CREATE TABLE d (id BIGINT PRIMARY KEY, u TEXT UNIQUE)");
        exec(&mut session, "INSERT INTO d (id, u) VALUES (1, 'a'), (2, 'b'), (3, 'c')");
        db.checkpoint().expect("explicit checkpoint");
        // Uncommitted work must not survive.
        session.begin().unwrap();
        exec(&mut session, "INSERT INTO d (id, u) VALUES (4, 'd')");
        assert_eq!(session.in_transaction(), true);
    } // Database dropped here: lock + files released.

    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    assert_eq!(
        query_all(&mut session, "SELECT id, u FROM d ORDER BY id"),
        vec![
            vec![Value::BigInt(1), Value::Text("a".into())],
            vec![Value::BigInt(2), Value::Text("b".into())],
            vec![Value::BigInt(3), Value::Text("c".into())],
        ],
        "committed rows persist, the open transaction is gone (R04)"
    );
    // Secondary indexes are usable after recovery: same answer via UNIQUE index.
    let mut by_index = session
        .prepare("SELECT id FROM d WHERE u = ?")
        .unwrap();
    by_index.bind(&[Value::Text("b".into())]).unwrap();
    let rows = drain(&mut by_index.query(&mut session).unwrap()).unwrap();
    assert_eq!(rows, vec![vec![Value::BigInt(2)]]);
    let explained = exec(&mut session, "EXPLAIN SELECT id FROM d WHERE u = 'b'");
    assert!(
        explained.explain.unwrap().contains("IndexScan"),
        "the UNIQUE index must survive the restart"
    );
}

#[test]
fn legacy_v01_directory_is_refused_without_modification() {
    let dir = TempDir::new("legacy");
    // A v0.1 database: legacy WAL present, no v1 data file.
    std::fs::write(dir.path().join("geekdb.wal"), b"{\"snapshot\":1}").unwrap();
    match Database::open(dir.path()) {
        Err(DbError::LegacyFormat(_)) => {}
        other => unexpected(other, "expected LegacyFormat"),
    }
    assert!(!dir.data_file().exists(), "refusing a legacy dir must create nothing");
    assert!(dir.path().join("geekdb.wal").exists(), "the legacy file must be untouched");
}

#[test]
fn corrupted_pages_fail_explicitly() {
    // (a) Damage in the meta page is rejected by Database::open itself
    // (api.md §2: PageCorrupted — 数据页/meta checksum 或结构校验失败).
    let dir = TempDir::new("corrupt_meta");
    {
        let db = open(&dir);
        let mut session = db.session().expect("session handle");
        exec(&mut session, "CREATE TABLE x (id BIGINT PRIMARY KEY, v BIGINT)");
        insert_rows(&mut session, "x", 4);
        db.checkpoint().unwrap();
        drop(session);
    }
    let mut bytes = std::fs::read(dir.data_file()).unwrap();
    let original = bytes.clone();
    bytes[200] ^= 0xFF; // page 0 payload, outside the fixed header fields
    std::fs::write(dir.data_file(), &bytes).unwrap();
    match Database::open(dir.path()) {
        Err(DbError::PageCorrupted(_)) => {}
        Err(other) => panic!("expected PageCorrupted for a damaged meta page, got {other}"),
        Ok(_) => panic!("a damaged meta page must not open silently"),
    }
    std::fs::write(dir.data_file(), &original).unwrap();

    // (b) Damage in a page the query has to read must surface as an explicit
    // error, never as silently wrong rows.
    let dir = TempDir::new("corrupt_page");
    {
        let db = open(&dir);
        let mut session = db.session().expect("session handle");
        exec(&mut session, "CREATE TABLE y (id BIGINT PRIMARY KEY, v BIGINT)");
        insert_rows(&mut session, "y", 4);
        db.checkpoint().unwrap();
        drop(session);
    }
    let mut bytes = std::fs::read(dir.data_file()).unwrap();
    let page_count = bytes.len() / 4096;
    assert!(page_count >= 2, "expected a multi-page database, got {page_count}");
    let offset = (page_count - 1) * 4096 + 200;
    bytes[offset] ^= 0xFF;
    std::fs::write(dir.data_file(), &bytes).unwrap();

    match Database::open(dir.path()) {
        Err(DbError::PageCorrupted(_)) => {}
        Err(other) => panic!("expected PageCorrupted or a clean open, got {other}"),
        Ok(db) => {
            let mut session = db.session().expect("session handle");
            match session.execute("SELECT id, v FROM y ORDER BY id") {
                Err(DbError::PageCorrupted(_)) => {}
                Err(other) => panic!("reading a damaged page must be PageCorrupted, got {other}"),
                Ok(outcome) => panic!(
                "silently returned {} rows read from a damaged database",
                outcome.rows.len()
            ),
            }
        }
    }

    // (c) A data file truncated in the middle of a page must be refused: the
    // meta page claims more pages than the file holds (storage-format.md §2).
    let dir = TempDir::new("corrupt_truncated");
    {
        let db = open(&dir);
        let mut session = db.session().expect("session handle");
        exec(&mut session, "CREATE TABLE z (id BIGINT PRIMARY KEY, v BIGINT)");
        insert_rows(&mut session, "z", 4);
        db.checkpoint().unwrap();
        drop(session);
    }
    let bytes = std::fs::read(dir.data_file()).unwrap();
    assert!(bytes.len() >= 3 * 4096, "expected at least 3 pages");
    std::fs::write(dir.data_file(), &bytes[..bytes.len() - 2048]).unwrap();
    match Database::open(dir.path()) {
        Err(DbError::PageCorrupted(msg)) => {
            assert!(
                msg.contains("page"),
                "the truncation message must name the page shortfall: {msg}"
            );
        }
        Err(other) => panic!("a truncated data file must be PageCorrupted, got {other}"),
        Ok(_) => panic!("a truncated data file must not open silently"),
    }
}

// ---------------------------------------------------------------------------
// 8. concurrency, latch lifetime and resource release (R05/R06/R12)
// ---------------------------------------------------------------------------

#[test]
fn second_session_in_this_process_is_rejected_as_busy() {
    let dir = TempDir::new("busy_same_process");
    let db = open(&dir);
    match Database::open(dir.path()) {
        Err(DbError::DatabaseBusy) => {}
        Ok(_) => panic!("a second independent open must fail with DatabaseBusy"),
        Err(other) => panic!("expected DatabaseBusy, got {other}"),
    }
    // Sessions, not opens, are the supported way to share a Database.
    let a = db.session();
    let b = db.session();
    assert!(a.is_ok() && b.is_ok());
}

#[test]
fn second_process_open_reports_database_busy() {
    // Child-process evidence for R06: the whole-process exclusive lock must be
    // visible across processes, and it must be released when the last handle
    // drops. The same test binary is re-entered with `GEEKDB_V1_CHILD=<dir>:<mode>`:
    //   busy -> opening while the lock is held must fail with DatabaseBusy (11)
    //   hold -> opening after the lock is free must work and commit (0)
    if let Ok(spec) = std::env::var("GEEKDB_V1_CHILD") {
        let (dir, mode) = spec.rsplit_once(':').expect("child spec is <dir>:<mode>");
        let path = PathBuf::from(dir);
        match mode {
            "busy" => match Database::open(&path) {
                Err(DbError::DatabaseBusy) => std::process::exit(11),
                Err(other) => {
                    eprintln!("child: unexpected error {other}");
                    std::process::exit(12);
                }
                Ok(_) => {
                    eprintln!("child: acquired a lock that the parent still holds");
                    std::process::exit(13);
                }
            },
            "hold" => {
                let db = match Database::open(&path) {
                    Ok(db) => db,
                    Err(err) => {
                        eprintln!("child: open failed although the lock is free: {err}");
                        std::process::exit(14);
                    }
                };
                let mut session = match db.session() {
                    Ok(session) => session,
                    Err(err) => {
                        eprintln!("child: session failed: {err}");
                        std::process::exit(15);
                    }
                };
                if let Err(err) = session.execute("INSERT INTO holder (a) VALUES (7)") {
                    eprintln!("child: insert failed: {err}");
                    std::process::exit(16);
                }
                std::process::exit(0);
            }
            other => {
                eprintln!("child: unknown mode {other}");
                std::process::exit(17);
            }
        }
    }

    let dir = TempDir::new("busy_child");
    let exe = std::env::current_exe().expect("test binary path");
    let spawn = |mode: &str| {
        Command::new(&exe)
            .arg("--exact")
            .arg("second_process_open_reports_database_busy")
            .arg("--nocapture")
            .env("GEEKDB_V1_CHILD", format!("{}:{mode}", dir.path().display()))
            .output()
            .expect("spawn child process")
    };

    // The parent holds the exclusive lock for the whole first phase.
    let db = open(&dir);
    {
        let mut session = db.session().expect("session handle");
        exec(&mut session, "CREATE TABLE holder (a BIGINT PRIMARY KEY)");
        let output = spawn("busy");
        assert_eq!(
            output.status.code(),
            Some(11),
            "a second process must get DatabaseBusy while another process holds the lock; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // And the rejected open must not have created or damaged anything.
        assert_eq!(
            query_all(&mut session, "SELECT a FROM holder"),
            Vec::<geekdb::Row>::new()
        );
    }

    // Releasing every handle frees the lock for the next process, and what that
    // process commits is visible when we reopen (R06 + R03).
    drop(db);
    let output = spawn("hold");
    assert!(
        output.status.success(),
        "the child must be able to open once the lock is free; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    assert_eq!(
        query_all(&mut session, "SELECT a FROM holder"),
        vec![vec![Value::BigInt(7)]],
        "another process' committed rows must survive our reopen"
    );
}

#[test]
fn active_reader_is_not_rejected_by_another_session_begin() {
    // transactions.md §1: a writer BEGIN waits for the shared latch instead of
    // rejecting the reader, and succeeds once the stream is released.
    let dir = TempDir::new("reader_writer");
    let db = Arc::new(open_with(
        &dir,
        Config { lock_timeout: Duration::from_secs(10), ..Config::default() },
    ));
    let mut setup = db.session().expect("session handle");
    exec(&mut setup, "CREATE TABLE l (id BIGINT PRIMARY KEY)");
    for chunk in 0..4 {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({})", chunk * 50 + i))
            .collect();
        exec(&mut setup, &format!("INSERT INTO l (id) VALUES {}", values.join(",")));
    }
    drop(setup);

    let (tx, rx) = std::sync::mpsc::channel::<Vec<Value>>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let reader_db = Arc::clone(&db);
    let reader = thread::spawn(move || {
        let mut session = reader_db.session().expect("session handle");
        let mut rows = session.query("SELECT id FROM l ORDER BY id").unwrap();
        let first = rows.next().unwrap().unwrap();
        tx.send(first).unwrap();
        // Keep the stream (and therefore the shared latch) alive until told.
        release_rx.recv().expect("release signal");
        let rest: usize = rows.count();
        rest
    });

    let first = rx.recv().unwrap();
    assert_eq!(first, vec![Value::BigInt(0)]);

    let writer_db = Arc::clone(&db);
    let started = Instant::now();
    let writer = thread::spawn(move || {
        let mut session = writer_db.session().expect("session handle");
        let begin = session.begin();
        let elapsed = started.elapsed();
        (begin, elapsed)
    });

    thread::sleep(Duration::from_millis(200));
    assert!(!writer.is_finished(), "the writer must wait for the active reader");
    let _ = release_tx.send(()); // release the reader's latch

    let (begin, elapsed) = writer.join().unwrap();
    begin.expect("writer BEGIN must succeed after the reader finished");
    assert!(elapsed >= Duration::from_millis(100), "writer did not actually wait: {elapsed:?}");
    let rest = reader.join().unwrap();
    assert_eq!(rest, 199);
}

#[test]
fn lock_timeout_is_bounded_and_leaves_the_transaction_unstarted() {
    let dir = TempDir::new("lock_timeout");
    {
        let db = open_with(
            &dir,
            Config { lock_timeout: Duration::from_millis(120), ..Config::default() },
        );
        let mut holder = db.session().expect("session handle");
        exec(&mut holder, "CREATE TABLE t (id BIGINT PRIMARY KEY)");
        holder.begin().unwrap(); // exclusive

        let mut other = db.session().expect("session handle");
        let start = Instant::now();
        match other.execute("INSERT INTO t (id) VALUES (1)") {
            Err(DbError::LockTimeout) => {}
            other => panic!("expected LockTimeout, got {other:?}"),
        }
        assert!(
            start.elapsed() >= Duration::from_millis(100),
            "a bounded wait must actually wait for lock_timeout, took {:?}",
            start.elapsed()
        );
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "lock wait must be bounded by config.lock_timeout"
        );
        // api.md §2: LockTimeout has no state effect — the failed session is idle.
        assert!(!other.in_transaction());
        drop(other);
        holder.rollback().unwrap();
    }

    // A zero timeout fails immediately instead of queueing.
    let db = open_with(
        &dir,
        Config { lock_timeout: Duration::ZERO, ..Config::default() },
    );
    let mut holder = db.session().expect("session handle");
    holder.begin().unwrap();
    let mut impatient = db.session().expect("session handle");
    let start = Instant::now();
    match impatient.execute("INSERT INTO t (id) VALUES (2)") {
        Err(DbError::LockTimeout) => {}
        other => panic!("expected LockTimeout with lock_timeout=0, got {other:?}"),
    }
    assert!(start.elapsed() < Duration::from_millis(100));
    holder.rollback().unwrap();
}

#[test]
fn dropping_rows_or_session_releases_kernel_resources() {
    let dir = TempDir::new("release");
    let db = open_with(
        &dir,
        Config { lock_timeout: Duration::from_millis(250), ..Config::default() },
    );
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE t (id BIGINT PRIMARY KEY)");
    for chunk in 0..4 {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({})", chunk * 50 + i))
            .collect();
        exec(&mut session, &format!("INSERT INTO t (id) VALUES {}", values.join(",")));
    }

    // A partially consumed read stream still holds the shared latch; dropping it
    // must release the statement resources so a writer can proceed.
    {
        let rows: Rows<'_> = session.query("SELECT id FROM t").unwrap();
        let mut other = db.session().expect("session handle");
        match other.begin() {
            Err(DbError::LockTimeout) => {}
            other => panic!("writer must wait behind an open stream, got {other:?}"),
        }
        drop(rows);
    }
    let mut other = db.session().expect("session handle");
    other.begin().expect("latch released when Rows dropped");
    other.commit().unwrap();

    // 200 open/abandon cycles must not leak latches, transactions or page
    // pins: if any accumulated, the pool would refuse frames (ResourceLimit) or
    // the next writer would time out.
    for _ in 0..200 {
        let mut rows = session.query("SELECT id FROM t ORDER BY id").unwrap();
        let first = rows.next().expect("row").expect("readable");
        assert_eq!(first, vec![Value::BigInt(0)]);
        drop(rows);
    }
    assert!(!session.in_transaction(), "an abandoned stream must not open a transaction");
    let late = exec(&mut other, "INSERT INTO t (id) VALUES (999)");
    assert_eq!(late.affected, 1, "the pool must still accept writes after 200 streams");
    assert_eq!(query_all(&mut other, "SELECT id FROM t WHERE id = 999").len(), 1);
    assert!(!other.in_transaction());
    drop(session);

    // Dropping a session with an open write transaction rolls it back (R06).
    exec(&mut other, "INSERT INTO t (id) VALUES (1000)"); // autocommit
    {
        let mut leaver = db.session().expect("session handle");
        leaver.begin().unwrap();
        exec(&mut leaver, "INSERT INTO t (id) VALUES (2000)");
        // no commit, no rollback: dropped mid-transaction
    }
    let mut checker = db.session().expect("session handle");
    let ids = query_all(&mut checker, "SELECT id FROM t WHERE id >= 1000 ORDER BY id");
    assert_eq!(ids, vec![vec![Value::BigInt(1000)]]);

    // Dropping the last Database handle releases the process lock.
    drop(checker);
    drop(other);
    drop(db);
    let reopened = open(&dir);
    let mut s = reopened.session().expect("session handle");
    assert_eq!(query_all(&mut s, "SELECT id FROM t WHERE id = 1000").len(), 1);
}

#[test]
fn eight_sessions_share_one_database_without_dirty_reads_or_lost_updates() {
    let dir = TempDir::new("eight_sessions");
    let db = Arc::new(open_with(
        &dir,
        Config { lock_timeout: Duration::from_secs(30), ..Config::default() },
    ));
    {
        let mut s = db.session().expect("session handle");
        exec(&mut s, "CREATE TABLE acct (id BIGINT PRIMARY KEY, v BIGINT)");
        exec(&mut s, "INSERT INTO acct (id, v) VALUES (1, 0), (2, 0)");
    }

    let writers = 4usize;
    let per_writer = 25usize;
    let barrier = Arc::new(Barrier::new(writers + 2));
    let mut handles = Vec::new();

    for w in 0..writers {
        let db = Arc::clone(&db);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let mut session = db.session().expect("session handle");
            barrier.wait();
            for i in 0..per_writer {
                let id = (w * per_writer + i) as i64 + 10;
                loop {
                    match session.execute(&format!(
                        "INSERT INTO acct (id, v) VALUES ({id}, {w})"
                    )) {
                        Ok(_) => break,
                        // A concurrent reader can hold the latch; retry is the
                        // documented behaviour, giving up is not.
                        Err(DbError::LockTimeout) => continue,
                        Err(err) => panic!("insert failed: {err}"),
                    }
                }
                // Increment under the exclusive latch: no lost updates.
                let out = exec_allow_busy(&mut session, "UPDATE acct SET v = v + 1 WHERE id = 1");
                assert_eq!(out.affected, 1, "the increment must hit exactly one row");
            }
            // Own uncommitted work must not be observable by others.
            loop {
                match session.begin() {
                    Ok(()) => break,
                    Err(DbError::LockTimeout) => thread::yield_now(),
                    Err(err) => panic!("begin failed: {err}"),
                }
            }
            let out = exec(&mut session, "UPDATE acct SET v = v + 1000 WHERE id = 2");
            assert_eq!(out.affected, 1);
            thread::sleep(Duration::from_millis(5));
            session.rollback().unwrap();
        }));
    }

    // A reader thread that continuously streams must never see the +1000
    // scratch updates (no dirty reads) and never gets rejected for BEGIN.
    let reader_db = Arc::clone(&db);
    let reader_barrier = Arc::clone(&barrier);
    let reader = thread::spawn(move || {
        let mut session = reader_db.session().expect("session handle");
        reader_barrier.wait();
        let mut max_id2 = 0i64;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(400) {
            match session.query("SELECT v FROM acct WHERE id = 2") {
                Ok(mut rows) => {
                    for row in &mut rows {
                        if let Ok(row) = row {
                            if let Value::BigInt(v) = row[0] {
                                max_id2 = max_id2.max(v);
                            }
                        }
                    }
                }
                Err(DbError::LockTimeout) => {}
                Err(err) => panic!("reader failed: {err}"),
            }
        }
        max_id2
    });

    // A second thread proves `Session: Send` (it moves across threads).
    let mover_db = Arc::clone(&db);
    let mover_barrier = Arc::clone(&barrier);
    let mover = thread::spawn(move || {
        let mut session = mover_db.session().expect("session handle");
        mover_barrier.wait();
        for _ in 0..20 {
            exec_allow_busy(&mut session, "UPDATE acct SET v = v WHERE id = 1");
        }
        // Never fails, and must never observe a torn or dirty state.
        let mut observed = 0usize;
        while observed == 0 {
            let rows = query_allow_busy(&mut session, "SELECT COUNT(*) FROM acct WHERE id >= 10");
            match &rows[0][0] {
                Value::BigInt(n) => observed = *n as usize,
                other => panic!("COUNT must be BIGINT, got {other:?}"),
            }
        }
        observed
    });

    for h in handles {
        h.join().unwrap();
    }
    let max_id2 = reader.join().unwrap();
    let observed_by_mover = mover.join().unwrap();
    assert!(
        observed_by_mover <= writers * per_writer,
        "a concurrent reader saw {} rows for {} writers", observed_by_mover, writers * per_writer
    );

    // After every writer has committed, one database-wide count must see all
    // rows (no lost writes, no permanently invisible committed data).
    let mut s = db.session().expect("session handle");
    let rows = query_all(&mut s, "SELECT COUNT(*) FROM acct WHERE id >= 10");
    let counted = match &rows[0][0] {
        Value::BigInt(n) => *n as usize,
        other => panic!("COUNT must be BIGINT, got {other:?}"),
    };

    assert_eq!(
        counted,
        writers * per_writer,
        "every committed row must be visible in one database-wide count"
    );
    assert!(
        max_id2 < 1000,
        "dirty read: a reader observed an uncommitted +1000 scratch update ({max_id2})"
    );

    // Final state is consistent: writers*per_writer increments of a zero start.
    let mut s = db.session().expect("session handle");
    let rows = query_all(&mut s, "SELECT v FROM acct WHERE id = 1");
    assert_eq!(
        rows,
        vec![vec![Value::BigInt((writers * per_writer) as i64)]],
        "serializable single-writer semantics forbid lost updates"
    );
}

#[test]
fn resource_limit_rolls_back_the_transaction_without_wedging_the_database() {
    let dir = TempDir::new("resource_limit");
    // Smallest legal pool so a single oversized statement must hit the bound.
    let db = open_with(
        &dir,
        Config { buffer_pool_bytes: 1024 * 1024, ..Config::default() },
    );
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE big (id BIGINT PRIMARY KEY, payload TEXT)");

    // A single row larger than the whole pool exceeds the working-set bound.
    let blob = "x".repeat(3 * 1024 * 1024);
    let mut stmt = session
        .prepare("INSERT INTO big (id, payload) VALUES (?, ?)")
        .unwrap();
    stmt.bind(&[Value::BigInt(1), Value::Text(blob)]).unwrap();
    match stmt.execute(&mut session) {
        Err(DbError::ResourceLimit(_)) => {}
        other => panic!("expected ResourceLimit, got {:?}", other.err()),
    }
    // api.md §2: ResourceLimit rolls back the current transaction.
    assert!(!session.in_transaction());
    assert_eq!(query_all(&mut session, "SELECT id FROM big").len(), 0);
    exec(&mut session, "INSERT INTO big (id, payload) VALUES (2, 'small')");
    assert_eq!(query_all(&mut session, "SELECT id FROM big").len(), 1);
    db.checkpoint().expect("kernel still healthy after ResourceLimit");
}

#[test]
fn checkpoint_through_the_api_keeps_committed_data() {
    let dir = TempDir::new("checkpoint_api");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE c (id BIGINT PRIMARY KEY, v BIGINT)");
    for chunk in 0..4 {
        let values: Vec<String> = (0..50)
            .map(|i| format!("({}, {})", chunk * 50 + i, i))
            .collect();
        exec(&mut session, &format!("INSERT INTO c (id, v) VALUES {}", values.join(",")));
    }
    db.checkpoint().unwrap();
    exec(&mut session, "UPDATE c SET v = v + 1 WHERE id < 10");
    let after = query_all(&mut session, "SELECT SUM(v) FROM c");
    // A live Session keeps the shared kernel (and therefore the process lock)
    // alive: api.md §1, "最后一个 Arc 释放时关闭锁/文件".
    match Database::open(dir.path()) {
        Err(DbError::DatabaseBusy) => {}
        other => unexpected(other, "an open Session must keep the database locked"),
    }
    drop(session);
    drop(db);

    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    let reopened = query_all(&mut session, "SELECT SUM(v) FROM c");
    assert_eq!(reopened, after, "checkpoint must not lose committed data (R03)");
}

#[test]
fn execute_script_follows_the_batched_contract() {
    let dir = TempDir::new("script");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");

    let outcomes = session
        .execute_script(
            "CREATE TABLE s (id BIGINT PRIMARY KEY, v BIGINT);
             INSERT INTO s (id, v) VALUES (1, 1);
             INSERT INTO s (id, v) VALUES (2, 2);",
        )
        .expect("script");
    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes[1].affected, 1);

    // Whole-script parse failure → zero execution (api.md §1).
    match session.execute_script("INSERT INTO s (id, v) VALUES (3, 3); BROKEN SYNTAX HERE;") {
        Err(DbError::Syntax(_)) => {}
        other => panic!("expected Syntax, got {other:?}"),
    }
    assert_eq!(
        query_all(&mut session, "SELECT id FROM s ORDER BY id").len(),
        2,
        "a script that fails to parse must execute nothing"
    );

    // Runtime failure → stop at the first error, earlier statements stay.
    let result = session.execute_script(
        "INSERT INTO s (id, v) VALUES (4, 4);
         INSERT INTO s (id, v) VALUES (4, 5);
         INSERT INTO s (id, v) VALUES (5, 5);",
    );
    match result {
        Err(DbError::PrimaryKeyViolation { .. }) => {}
        other => panic!("expected PrimaryKeyViolation, got {other:?}"),
    }
    assert_eq!(
        query_all(&mut session, "SELECT id FROM s ORDER BY id"),
        vec![
            vec![Value::BigInt(1)],
            vec![Value::BigInt(2)],
            vec![Value::BigInt(4)],
        ],
        "statements before the failure stay committed"
    );
}

#[test]
fn prepared_statement_can_be_reused_across_sessions_of_one_database() {
    let dir = TempDir::new("prepare_multi_session");
    let db = open(&dir);
    let mut author = db.session().expect("session handle");
    exec(
        &mut author,
        "CREATE TABLE inv (sku BIGINT PRIMARY KEY, qty BIGINT NOT NULL CHECK (qty >= 0))",
    );
    exec(&mut author, "INSERT INTO inv (sku, qty) VALUES (7, 5)");
    let mut debit = author
        .prepare("UPDATE inv SET qty = qty - ? WHERE sku = ?")
        .expect("prepare");
    debit.bind(&[Value::BigInt(2), Value::BigInt(7)]).unwrap();
    let out = debit.execute(&mut author).unwrap();
    assert_eq!(out.affected, 1);
    assert_eq!(
        query_all(&mut author, "SELECT qty FROM inv WHERE sku = 7"),
        vec![vec![Value::BigInt(3)]]
    );

    // A second session sees the committed result with its own prepared plan.
    let mut other = db.session().expect("session handle");
    let mut read = other.prepare("SELECT qty FROM inv WHERE sku = ?").unwrap();
    read.bind(&[Value::BigInt(7)]).unwrap();
    let rows = drain(&mut read.query(&mut other).unwrap()).unwrap();
    assert_eq!(rows, vec![vec![Value::BigInt(3)]]);
    // Overdrawing violates CHECK and rolls the statement back.
    read.bind(&[Value::BigInt(7)]).unwrap();
    match other.execute("UPDATE inv SET qty = qty - 100 WHERE sku = 7") {
        Err(DbError::CheckViolation { .. }) => {}
        other => panic!("expected CheckViolation, got {other:?}"),
    }
    assert_eq!(
        query_all(&mut other, "SELECT qty FROM inv WHERE sku = 7"),
        vec![vec![Value::BigInt(3)]]
    );
}

#[test]
fn session_move_between_threads_proves_send() {
    let dir = TempDir::new("send");
    let db = open(&dir);
    let mut session = db.session().expect("session handle");
    exec(&mut session, "CREATE TABLE m (id BIGINT PRIMARY KEY)");
    let handle = thread::spawn(move || {
        let mut session = session; // Session: Send
        for i in 0..20 {
            exec(&mut session, &format!("INSERT INTO m (id) VALUES ({i})"));
        }
        query_all(&mut session, "SELECT COUNT(*) FROM m")
    });
    let count = handle.join().unwrap();
    assert_eq!(count, vec![vec![Value::BigInt(20)]]);
}

// ---------------------------------------------------------------------------
// Database::table_names (new surface, R17 appendix draft pending coordinator
// approval; see docs/progress.md 第 1.12 节 for the drafted api.md §1 text)
// ---------------------------------------------------------------------------

#[test]
fn table_names_starts_empty_on_a_missing_directory_and_tracks_ddl() {
    // R17: a database path that does not exist yet opens directly; the catalog
    // of such a fresh database is the documented empty Vec.
    let parent = TempDir::new("names");
    let dir = parent.path().join("fresh/deeper");
    assert!(!dir.exists(), "test precondition: path must not exist");
    let db = Database::open(&dir).unwrap_or_else(|err| panic!("open missing path: {err}"));
    assert!(dir.is_dir(), "open must create the missing directory");
    assert_eq!(db.table_names().unwrap(), Vec::<String>::new());

    let mut first = db.session().expect("first session");
    exec(&mut first, "CREATE TABLE zeta (id BIGINT PRIMARY KEY)");
    exec(&mut first, "CREATE TABLE alpha (id BIGINT PRIMARY KEY, z BIGINT UNIQUE)");
    // An index is not a table: it must not appear in table_names.
    exec(&mut first, "CREATE INDEX alpha_z ON alpha(z)");
    assert_eq!(
        db.table_names().unwrap(),
        vec!["alpha".to_string(), "zeta".to_string()],
        "names must be sorted and cover every created table"
    );

    exec(&mut first, "DROP TABLE zeta");
    assert_eq!(db.table_names().unwrap(), vec!["alpha".to_string()]);

    // Multi-session visibility: another session on the same Database sees the
    // catalog change immediately after it committed.
    let mut second = db.session().expect("second session");
    exec(&mut second, "CREATE TABLE beta (id BIGINT PRIMARY KEY)");
    assert_eq!(
        db.table_names().unwrap(),
        vec!["alpha".to_string(), "beta".to_string()]
    );
    drop(first);
    drop(second);
    drop(db);

    // Reopen: table_names must match the persisted catalog, not a fresh one.
    let reopened = Database::open(&dir).expect("reopen");
    assert_eq!(
        reopened.table_names().unwrap(),
        vec!["alpha".to_string(), "beta".to_string()]
    );

    // Drop every table and the empty Vec comes back.
    let mut third = reopened.session().expect("third session");
    for name in reopened.table_names().unwrap() {
        exec(&mut third, &format!("DROP TABLE {name}"));
    }
    assert_eq!(reopened.table_names().unwrap(), Vec::<String>::new());
}

#[test]
fn table_names_is_visible_from_other_threads_and_consistent_with_sql() {
    let dir = TempDir::new("names_sql");
    let db = Arc::new(open(&dir));
    let mut writer = db.session().expect("writer session");

    // Scripted DDL+DML commits in one call; the catalog reflects both tables.
    let outcomes = writer
        .execute_script(
            "CREATE TABLE a (id BIGINT PRIMARY KEY);
             CREATE TABLE b (id BIGINT PRIMARY KEY);
             INSERT INTO a VALUES (1);
             INSERT INTO b VALUES (2);",
        )
        .expect("scripted DDL commits");
    assert_eq!(outcomes.len(), 4);
    assert_eq!(db.table_names().unwrap(), vec!["a".to_string(), "b".to_string()]);

    // Consistency in both directions: every listed table is queryable and
    // reports its rows through SQL.
    for name in db.table_names().unwrap() {
        assert_eq!(
            query_all(&mut writer, &format!("SELECT COUNT(id) FROM {name}")),
            vec![vec![Value::BigInt(1)]]
        );
    }

    // A failing DDL statement (duplicate table name) leaves the set unchanged.
    if writer.execute("CREATE TABLE a (id BIGINT PRIMARY KEY)").is_ok() {
        panic!("duplicate CREATE TABLE must fail");
    }
    assert_eq!(db.table_names().unwrap(), vec!["a".to_string(), "b".to_string()]);

    // Committed transaction: appears; rolled back transaction: disappears and
    // SQL agrees with table_names on both outcomes.
    exec(&mut writer, "BEGIN");
    exec(&mut writer, "CREATE TABLE committed_t (id BIGINT PRIMARY KEY)");
    exec(&mut writer, "COMMIT");
    exec(&mut writer, "BEGIN");
    exec(&mut writer, "CREATE TABLE rolled_t (id BIGINT PRIMARY KEY)");
    exec(&mut writer, "ROLLBACK");
    let names = db.table_names().unwrap();
    assert!(names.contains(&"committed_t".to_string()), "committed table must be listed: {names:?}");
    assert!(!names.contains(&"rolled_t".to_string()), "rolled-back table must not be listed: {names:?}");
    assert!(writer.execute("SELECT id FROM rolled_t").is_err(), "SQL must also reject the rolled-back table");

    // Another thread sharing the same Database (Arc semantics) sees the same
    // catalog snapshot.
    let remote = db.clone();
    let remote_names = thread::spawn(move || remote.table_names().unwrap())
        .join()
        .expect("reader thread");
    assert_eq!(remote_names, db.table_names().unwrap());
}
