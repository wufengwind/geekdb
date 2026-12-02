//! Application-level acceptance tests for the GeekDB v1 engine (R12).
//!
//! Everything in this file goes through the **public** v1 surface only:
//! `geekdb::v1::{Database, Config, Session, PreparedStatement, Rows,
//! ExecOutcome, OutcomeKind, ExecStats}` plus `geekdb::{Value, DbError}` — no
//! crate-internal module, no `#[doc(hidden)]` hook, no private helper. A green
//! run here is evidence that a real application can be built on the published
//! API.
//!
//! The scenario is a small order/inventory shop (customers, products, orders,
//! order_items) driven the way an application would drive it: schema plus
//! constraints plus indexes, transactional checkout, reporting queries,
//! constraint violations, read-only sessions, prepared statements, concurrent
//! transfers, memory limits, restart/recovery and deliberately damaged files.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use geekdb::v1::{Config, Database, ExecOutcome, OutcomeKind, Session};
use geekdb::{DbError, Value};

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// Unique temporary directory, removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1app-{tag}-{}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
            nanos
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn last_wal_segment(&self) -> PathBuf {
        let mut segs: Vec<PathBuf> = fs::read_dir(self.path.join("wal"))
            .expect("wal directory")
            .map(|e| e.expect("wal entry").path())
            .filter(|p| p.to_string_lossy().ends_with(".log"))
            .collect();
        segs.sort();
        segs.pop().expect("at least one wal segment")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn open(dir: &Path) -> Database {
    match Database::open(dir) {
        Ok(db) => db,
        Err(e) => panic!("open v1 database failed: {e}"),
    }
}

fn open_with(dir: &Path, config: Config) -> Database {
    match Database::open_with_config(dir, config) {
        Ok(db) => db,
        Err(e) => panic!("open v1 database with config failed: {e}"),
    }
}

fn config(pool_bytes: usize, lock_timeout: Duration) -> Config {
    Config {
        buffer_pool_bytes: pool_bytes,
        lock_timeout,
        ..Config::default()
    }
}

fn exec(session: &mut Session, sql: &str) -> ExecOutcome {
    match session.execute(sql) {
        Ok(outcome) => outcome,
        Err(error) => panic!("expected {sql:?} to succeed, got {error}"),
    }
}

fn exec_err(session: &mut Session, sql: &str) -> DbError {
    match session.execute(sql) {
        Err(error) => error,
        Ok(outcome) => panic!(
            "expected {sql:?} to fail, got {:?} with {} row(s)",
            outcome.kind,
            outcome.rows.len()
        ),
    }
}

/// Rows of a SELECT, as the application reads them.
fn rows_of(session: &mut Session, sql: &str) -> Vec<Vec<Value>> {
    exec(session, sql).rows
}

fn plan_of(session: &mut Session, sql: &str) -> String {
    exec(session, &format!("EXPLAIN {sql}"))
        .explain
        .expect("EXPLAIN fills ExecOutcome::explain")
}

fn scalar_i64(session: &mut Session, sql: &str) -> i64 {
    let rows = rows_of(session, sql);
    match rows.first().and_then(|r| r.first()) {
        Some(Value::BigInt(n)) => *n,
        other => panic!("expected one BIGINT from {sql:?}, got {other:?}"),
    }
}

fn bigint(n: i64) -> Value {
    Value::BigInt(n)
}

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

/// Order rows by their BIGINT first column (the tests only use it on rows whose
/// key is a unique BIGINT).
fn by_id(rows: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let mut rows = rows;
    rows.sort_by(|a, b| match (a.first(), b.first()) {
        (Some(Value::BigInt(x)), Some(Value::BigInt(y))) => x.cmp(y),
        _ => panic!("by_id expects BIGINT keys, got {a:?} / {b:?}"),
    });
    rows
}

/// v1 has one writer at a time and `Config::lock_timeout` bounds the wait, so an
/// application retries instead of giving up. Returns the number of retries.
fn begin_write(session: &mut Session, budget: Duration) -> usize {
    let deadline = Instant::now() + budget;
    let mut retries = 0;
    loop {
        match session.begin() {
            Ok(()) => return retries,
            Err(DbError::LockTimeout) if Instant::now() < deadline => {
                retries += 1;
                thread::sleep(Duration::from_millis(1));
            }
            Err(other) => panic!("BEGIN failed: {other}"),
        }
    }
}

// ---------------------------------------------------------------------------
// the shop schema and its seed data
// ---------------------------------------------------------------------------

const SCHEMA: &str = "
CREATE TABLE customers (
    id BIGINT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    region TEXT NOT NULL
);
CREATE TABLE products (
    sku BIGINT PRIMARY KEY,
    name TEXT NOT NULL,
    price_cents BIGINT NOT NULL CHECK (price_cents >= 0),
    stock BIGINT NOT NULL CHECK (stock >= 0),
    note TEXT
);
CREATE TABLE orders (
    id BIGINT PRIMARY KEY,
    customer_id BIGINT NOT NULL REFERENCES customers(id),
    total_cents BIGINT NOT NULL CHECK (total_cents >= 0),
    placed BOOLEAN NOT NULL
);
CREATE TABLE order_items (
    id BIGINT PRIMARY KEY,
    order_id BIGINT NOT NULL REFERENCES orders(id),
    sku BIGINT NOT NULL REFERENCES products(sku),
    quantity BIGINT NOT NULL CHECK (quantity > 0),
    unit_cents BIGINT NOT NULL CHECK (unit_cents >= 0)
);
CREATE INDEX idx_orders_customer ON orders (customer_id);
CREATE INDEX idx_items_order ON order_items (order_id);
CREATE INDEX idx_items_sku ON order_items (sku);
";

/// Historical state of the shop: three customers, three products, three placed
/// orders with four line items. Every expectation below is derived by hand from
/// exactly this seed.
const SEED: &str = "
INSERT INTO customers VALUES
    (1, 'ada', 'eu'),
    (2, 'linus', 'eu'),
    (3, 'ken', 'us');
INSERT INTO products VALUES
    (1000, 'widget', 500, 37, NULL),
    (1001, 'gadget', 1200, 9, 'bulk'),
    (1002, 'doohickey', 99, 6, NULL);
INSERT INTO orders VALUES
    (7001, 1, 2200, TRUE),
    (7002, 1, 500, TRUE),
    (7003, 2, 198, TRUE);
INSERT INTO order_items VALUES
    (8001, 7001, 1000, 2, 500),
    (8002, 7001, 1001, 1, 1200),
    (8003, 7002, 1000, 1, 500),
    (8004, 7003, 1002, 2, 99);
";

fn setup(session: &mut Session) {
    // Session::execute takes exactly one statement, so the multi-statement
    // schema and seed go through the script API.
    exec(session, "BEGIN");
    session.execute_script(SCHEMA).expect("schema script");
    session.execute_script(SEED).expect("seed script");
    exec(session, "COMMIT");
}

fn shop(dir: &Path) -> (Database, Session) {
    let db = open(dir);
    let mut session = db.session().expect("session");
    setup(&mut session);
    (db, session)
}

// ---------------------------------------------------------------------------
// 1. schema, seeded state and the reporting queries an application runs
// ---------------------------------------------------------------------------

#[test]
fn seeded_shop_answers_reporting_queries_exactly() {
    let dir = TempDir::new("report");
    let (_db, mut s) = shop(dir.path());

    // Constraints and indexes really exist: a duplicate name is rejected and an
    // equality lookup runs through idx_items_order.
    assert!(matches!(
        exec_err(&mut s, "INSERT INTO customers VALUES (4, 'ada', 'eu')"),
        DbError::UniqueViolation { .. }
    ));
    let plan = plan_of(&mut s, "SELECT id FROM order_items WHERE order_id = 7001");
    assert!(
        plan.contains("IndexScan") && plan.contains("idx_items_order"),
        "expected an index scan on idx_items_order, got: {plan}"
    );

    // Revenue per customer (INNER JOIN + GROUP BY + SUM).
    assert_eq!(
        rows_of(
            &mut s,
            "SELECT c.name, COUNT(o.id), SUM(o.total_cents) \
             FROM orders AS o JOIN customers AS c ON o.customer_id = c.id \
             GROUP BY c.name ORDER BY c.name"
        ),
        vec![
            vec![text("ada"), bigint(2), bigint(2700)],
            vec![text("linus"), bigint(1), bigint(198)],
        ]
    );

    // LEFT JOIN keeps the customer without orders, counted as 0.
    assert_eq!(
        rows_of(
            &mut s,
            "SELECT c.name, COUNT(o.id) FROM customers AS c \
             LEFT JOIN orders AS o ON o.customer_id = c.id \
             GROUP BY c.name ORDER BY c.name"
        ),
        vec![
            vec![text("ada"), bigint(2)],
            vec![text("ken"), bigint(0)],
            vec![text("linus"), bigint(1)],
        ]
    );

    // Non-correlated IN subquery: only order 7001 totals above 500 cents.
    assert_eq!(
        rows_of(
            &mut s,
            "SELECT oi.sku, SUM(oi.quantity) FROM order_items AS oi \
             WHERE oi.order_id IN (SELECT o.id FROM orders AS o WHERE o.total_cents > 500) \
             GROUP BY oi.sku ORDER BY oi.sku"
        ),
        vec![vec![bigint(1000), bigint(2)], vec![bigint(1001), bigint(1)]]
    );

    // HAVING filters aggregate groups: gadget (1 unit) drops out.
    assert_eq!(
        rows_of(
            &mut s,
            "SELECT oi.sku, SUM(oi.quantity) FROM order_items AS oi \
             GROUP BY oi.sku HAVING SUM(oi.quantity) > 1 ORDER BY oi.sku"
        ),
        vec![vec![bigint(1000), bigint(3)], vec![bigint(1002), bigint(2)]]
    );

    // ORDER BY + LIMIT/OFFSET pagination.
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items ORDER BY id LIMIT 2 OFFSET 1"),
        vec![vec![bigint(8002)], vec![bigint(8003)]]
    );

    // The clustered primary key answers a range predicate from the index.
    let plan = plan_of(&mut s, "SELECT sku FROM products WHERE sku >= 1001 ORDER BY sku");
    assert!(
        plan.contains("IndexScan") && plan.contains("PRIMARY_KEY"),
        "expected a primary key range scan, got: {plan}"
    );
    assert_eq!(
        rows_of(&mut s, "SELECT sku FROM products WHERE sku >= 1001 ORDER BY sku"),
        vec![vec![bigint(1001)], vec![bigint(1002)]]
    );

    // NULL handling: only gadget carries a note.
    assert_eq!(
        rows_of(&mut s, "SELECT sku FROM products WHERE note IS NULL ORDER BY sku"),
        vec![vec![bigint(1000)], vec![bigint(1002)]]
    );

    // COUNT(DISTINCT), AVG (integer truncation), MIN and MAX.
    assert_eq!(
        rows_of(
            &mut s,
            "SELECT COUNT(DISTINCT customer_id), AVG(total_cents), MIN(total_cents), MAX(total_cents) FROM orders"
        ),
        vec![vec![bigint(2), bigint(966), bigint(198), bigint(2200)]]
    );

    // A scalar subquery in the projection.
    assert_eq!(
        rows_of(&mut s, "SELECT id, (SELECT COUNT(*) FROM order_items) FROM orders WHERE id = 7001"),
        vec![vec![bigint(7001), bigint(4)]]
    );

    // Streaming cursor (Session::query) yields the same rows as execute().
    let streamed = {
        let mut cursor = s
            .query("SELECT id, quantity FROM order_items ORDER BY id")
            .expect("query opens a cursor");
        let labels: Vec<String> = cursor.columns().iter().map(|c| c.label.clone()).collect();
        assert_eq!(labels, vec!["id".to_string(), "quantity".to_string()]);
        let mut out = Vec::new();
        while let Some(row) = cursor.next() {
            out.push(row.expect("streamed row"));
        }
        assert_eq!(cursor.stats().rows_returned, 4);
        out
    };
    assert_eq!(
        streamed,
        vec![
            vec![bigint(8001), bigint(2)],
            vec![bigint(8002), bigint(1)],
            vec![bigint(8003), bigint(1)],
            vec![bigint(8004), bigint(2)],
        ]
    );

    // Streaming can stop before the end of the result.
    {
        let mut partial = s
            .query("SELECT id FROM order_items ORDER BY id DESC")
            .expect("query opens a cursor");
        let first = partial.next().expect("at least one row").expect("first row");
        assert_eq!(first, vec![bigint(8004)]);
    }
}

// ---------------------------------------------------------------------------
// 2. checkout: one transaction, atomic, visible only after commit
// ---------------------------------------------------------------------------

#[test]
fn checkout_transaction_is_atomic_and_visible_after_commit() {
    let dir = TempDir::new("checkout");
    // A short lock timeout keeps the blocked-reader/writer assertions quick.
    let db = open_with(
        dir.path(),
        config(8 * 1024 * 1024, Duration::from_millis(300)),
    );
    let mut clerk = db.session().expect("clerk session");
    setup(&mut clerk);

    // Establish the committed pre-checkout state before the writer takes the
    // exclusive latch. A read transaction cannot coexist with that writer.
    let mut observer = db.session().expect("pre-commit observer");
    observer.begin_read().expect("begin pre-commit read");
    assert_eq!(
        scalar_i64(&mut observer, "SELECT stock FROM products WHERE sku = 1000"),
        37
    );
    assert!(
        rows_of(
            &mut observer,
            "SELECT id FROM order_items WHERE order_id = 7100"
        )
        .is_empty()
    );
    observer.commit().expect("commit pre-commit read");
    drop(observer);

    begin_write(&mut clerk, Duration::from_secs(10));
    exec(&mut clerk, "INSERT INTO orders VALUES (7100, 3, 1500, TRUE)");
    exec(
        &mut clerk,
        "INSERT INTO order_items VALUES (8100, 7100, 1000, 3, 500)",
    );
    exec(&mut clerk, "UPDATE products SET stock = 34 WHERE sku = 1000");

    // Read-your-own-writes inside the transaction.
    assert_eq!(
        scalar_i64(&mut clerk, "SELECT stock FROM products WHERE sku = 1000"),
        34
    );
    assert_eq!(
        scalar_i64(
            &mut clerk,
            "SELECT COUNT(*) FROM order_items WHERE order_id = 7100"
        ),
        1
    );

    // The writer latch is exclusive: a second session cannot even BEGIN a write
    // transaction while the clerk holds it.
    let mut competitor = db.session().expect("competitor session");
    let blocked = competitor.begin().unwrap_err();
    assert!(
        matches!(blocked, DbError::LockTimeout),
        "expected the second writer to be blocked, got {blocked}"
    );

    let reader_started = std::sync::atomic::AtomicBool::new(false);
    let lock_timeouts = std::sync::atomic::AtomicUsize::new(0);
    let samples = std::sync::atomic::AtomicUsize::new(0);
    let observed = Mutex::new(Vec::<(i64, usize)>::new());

    thread::scope(|scope| {
        let reader_started = &reader_started;
        let lock_timeouts = &lock_timeouts;
        let samples = &samples;
        let observed = &observed;
        scope.spawn(|| {
            let mut reader = db.session().expect("reader session");
            let deadline = Instant::now() + Duration::from_secs(10);
            reader_started.store(true, Ordering::SeqCst);
            loop {
                match reader.begin_read() {
                    Ok(()) => {
                        let stock = rows_of(
                            &mut reader,
                            "SELECT stock FROM products WHERE sku = 1000",
                        );
                        let lines = rows_of(
                            &mut reader,
                            "SELECT id FROM order_items WHERE order_id = 7100",
                        );
                        let stock = match stock.first().and_then(|r| r.first()) {
                            Some(Value::BigInt(n)) => *n,
                            other => panic!("unexpected stock value {other:?}"),
                        };
                        reader.commit().expect("commit read");
                        observed.lock().unwrap().push((stock, lines.len()));
                        samples.fetch_add(1, Ordering::SeqCst);
                        break;
                    }
                    Err(DbError::LockTimeout) => {
                        lock_timeouts.fetch_add(1, Ordering::SeqCst);
                        assert!(
                            Instant::now() < deadline,
                            "reader stayed blocked after the writer committed"
                        );
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(other) => panic!("BEGIN READ failed: {other}"),
                }
            }
        });

        // Wait for a real bounded conflict before committing. The reader can
        // only acquire its shared latch afterwards, so it must see the complete
        // post-commit state and can never observe a half-applied order.
        let start_deadline = Instant::now() + Duration::from_secs(5);
        while !reader_started.load(Ordering::SeqCst) && Instant::now() < start_deadline {
            thread::yield_now();
        }
        assert!(reader_started.load(Ordering::SeqCst), "reader did not start");
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock_timeouts.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            lock_timeouts.load(Ordering::SeqCst) > 0,
            "the reader was not blocked by the active writer"
        );
        exec(&mut clerk, "COMMIT");
        assert!(!clerk.in_transaction());
    });

    assert_eq!(samples.load(Ordering::SeqCst), 1);
    assert_eq!(*observed.lock().unwrap(), vec![(34, 1)]);

    // The blocked session can write now that the latch is free.
    begin_write(&mut competitor, Duration::from_secs(10));
    exec(&mut competitor, "INSERT INTO customers VALUES (42, 'zuse', 'de')");
    exec(&mut competitor, "COMMIT");

    // Post-commit truth.
    assert_eq!(
        scalar_i64(&mut clerk, "SELECT stock FROM products WHERE sku = 1000"),
        34
    );
    assert_eq!(
        rows_of(
            &mut clerk,
            "SELECT o.id, c.name, o.total_cents FROM orders AS o \
             JOIN customers AS c ON o.customer_id = c.id WHERE o.id = 7100"
        ),
        vec![vec![bigint(7100), text("ken"), bigint(1500)]]
    );

    // A plain reopen (no checkpoint first) must replay the commit from the WAL.
    drop(competitor);
    drop(clerk);
    drop(db);
    let db = open(dir.path());
    let mut s = db.session().unwrap();
    assert_eq!(
        scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1000"),
        34
    );
    assert_eq!(
        scalar_i64(
            &mut s,
            "SELECT COUNT(*) FROM order_items WHERE order_id = 7100"
        ),
        1
    );
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), 4);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 4);
}

// ---------------------------------------------------------------------------
// 3. rollback and aborted statements
// ---------------------------------------------------------------------------

#[test]
fn rollback_and_failed_statements_leave_no_partial_order() {
    let dir = TempDir::new("rollback");
    let (_db, mut s) = shop(dir.path());

    let orders_before = scalar_i64(&mut s, "SELECT COUNT(*) FROM orders");

    // An order line for a product that does not exist: the FK violation kills
    // that statement only; the application then rolls the whole transaction back.
    exec(&mut s, "BEGIN");
    exec(&mut s, "INSERT INTO orders VALUES (7200, 1, 100, TRUE)");
    let fk = exec_err(&mut s, "INSERT INTO order_items VALUES (8200, 7200, 9999, 1, 100)");
    assert!(
        matches!(fk, DbError::ForeignKeyViolation { .. }),
        "expected an FK violation, got {fk}"
    );
    assert!(s.in_transaction(), "a failed statement must keep the transaction open");
    // The half-inserted order is visible to this session until it rolls back.
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), orders_before + 1);
    exec(&mut s, "ROLLBACK");
    assert!(!s.in_transaction());

    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), orders_before);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM order_items WHERE id = 8200"), 0);
    assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1000"), 37);

    // A rollback after a partially applied stock update leaves nothing behind,
    // even though the failing UPDATE is a CHECK violation.
    exec(&mut s, "BEGIN");
    exec(&mut s, "UPDATE products SET stock = 0 WHERE sku = 1000");
    let check = exec_err(&mut s, "UPDATE products SET stock = -1 WHERE sku = 1001");
    assert!(matches!(check, DbError::CheckViolation { .. }), "{check}");
    exec(&mut s, "ROLLBACK");
    assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1000"), 37);
    assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1001"), 9);

    // Auto-committed statements still apply normally afterwards.
    exec(&mut s, "INSERT INTO customers VALUES (9, 'grace', 'us')");
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 4);

    // execute_script is all-or-nothing: a script with a syntax error in its last
    // statement runs nothing at all.
    let script = "INSERT INTO customers VALUES (10, 'hopper', 'us'); \
                  INSERT INTO customers VALUES (11, 'kay', 'us'); \
                  THIS IS NOT SQL;";
    let err = s.execute_script(script).unwrap_err();
    assert!(matches!(err, DbError::Syntax(_)), "{err}");
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 4);
    let good = "INSERT INTO customers VALUES (12, 'knuth', 'eu'); \
                INSERT INTO customers VALUES (13, 'lamport', 'eu');";
    let outcomes = s.execute_script(good).expect("script runs");
    assert_eq!(outcomes.len(), 2);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 6);
}

// ---------------------------------------------------------------------------
// 4. every constraint family is reported as its own error type
// ---------------------------------------------------------------------------

#[test]
fn constraint_violations_are_typed_and_leave_data_intact() {
    let dir = TempDir::new("constraints");
    let (_db, mut s) = shop(dir.path());

    // PRIMARY KEY (duplicate clustered key).
    let e = exec_err(&mut s, "INSERT INTO customers VALUES (1, 'impostor', 'eu')");
    assert!(matches!(e, DbError::PrimaryKeyViolation { .. }), "{e}");

    // UNIQUE (table-level UNIQUE on customers.name builds an index).
    let e = exec_err(&mut s, "INSERT INTO customers VALUES (77, 'linus', 'eu')");
    assert!(
        matches!(&e, DbError::UniqueViolation { index, .. } if index == "customers_name_unique"),
        "{e}"
    );

    // NOT NULL (one good row plus one bad row in the same statement).
    let e = exec_err(
        &mut s,
        "INSERT INTO products VALUES (2000, 'thing', 100, 5, NULL), (2001, NULL, 1, 1, NULL)",
    );
    assert!(matches!(e, DbError::NotNullViolation { .. }), "{e}");

    // CHECK, including the exact expression text in the error.
    let e = exec_err(&mut s, "INSERT INTO products VALUES (2002, 'free', -5, 1, NULL)");
    assert!(matches!(&e, DbError::CheckViolation { expr, .. } if expr == "price_cents>=0"), "{e}");
    let e = exec_err(&mut s, "INSERT INTO order_items VALUES (8999, 7001, 1000, 0, 500)");
    assert!(matches!(&e, DbError::CheckViolation { expr, .. } if expr == "quantity>0"), "{e}");

    // REFERENCES: unknown parent, and RESTRICT when the parent is in use.
    let e = exec_err(&mut s, "INSERT INTO orders VALUES (7300, 42, 10, TRUE)");
    assert!(matches!(&e, DbError::ForeignKeyViolation { column, .. } if column == "customer_id"), "{e}");
    let e = exec_err(&mut s, "DELETE FROM customers WHERE id = 1");
    assert!(matches!(e, DbError::ForeignKeyViolation { .. }), "{e}");

    // A parent with no children may be removed.
    exec(&mut s, "INSERT INTO customers VALUES (55, 'orphan', 'eu')");
    exec(&mut s, "DELETE FROM customers WHERE id = 55");

    // Type errors and unknown objects are errors, never silent results.
    let e = exec_err(&mut s, "INSERT INTO products VALUES (2003, 'x', 'cheap', 1, NULL)");
    assert!(matches!(e, DbError::TypeMismatch { .. }), "{e}");
    let e = exec_err(&mut s, "SELECT * FROM nosuch");
    assert!(matches!(&e, DbError::UnknownTable(t) if t == "nosuch"), "{e}");
    let e = exec_err(&mut s, "SELECT nope FROM products");
    assert!(matches!(e, DbError::UnknownColumn(_)), "{e}");
    let e = exec_err(&mut s, "SELECT EXISTS (SELECT 1 FROM customers)");
    assert!(matches!(e, DbError::Syntax(_)), "EXISTS outside WHERE: {e}");
    let e = exec_err(&mut s, "SELECT id FROM orders AS o WHERE EXISTS (SELECT 1 FROM customers AS c WHERE c.id = o.customer_id)");
    assert!(matches!(&e, DbError::Unsupported(what) if what.contains("correlated")), "{e}");

    // None of the failed statements touched the seeded data.
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 3);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM products"), 3);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), 3);
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM order_items"), 4);
    assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1000"), 37);
}

// ---------------------------------------------------------------------------
// 5. secondary indexes stay correct and can be dropped
// ---------------------------------------------------------------------------

#[test]
fn secondary_indexes_track_writes_and_match_full_scans() {
    let dir = TempDir::new("indexes");
    let (db, mut s) = shop(dir.path());

    // A UNIQUE index added to an existing column is built from the stored rows.
    exec(&mut s, "CREATE UNIQUE INDEX idx_products_name ON products (name)");
    let e = exec_err(&mut s, "INSERT INTO products VALUES (1003, 'widget', 10, 1, NULL)");
    assert!(
        matches!(&e, DbError::UniqueViolation { index, .. } if index == "idx_products_name"),
        "{e}"
    );
    let e = exec_err(&mut s, "CREATE INDEX idx_items_order ON order_items (order_id)");
    assert!(matches!(e, DbError::IndexAlreadyExists(_)), "{e}");

    let plan = plan_of(&mut s, "SELECT id, order_id, sku, quantity FROM order_items WHERE sku = 1000");
    assert!(
        plan.contains("IndexScan") && plan.contains("idx_items_sku"),
        "expected idx_items_sku to be used, got: {plan}"
    );
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items WHERE sku = 1000 ORDER BY id"),
        vec![vec![bigint(8001)], vec![bigint(8003)]]
    );

    // Add real order history so the full scan spans several pages. Comparing an
    // index lookup with a one-leaf table would not establish an I/O advantage.
    let filler: Vec<String> = (0..200)
        .map(|i| format!("({}, 7001, 1001, 1, 1200)", 10_000 + i))
        .collect();
    let added = exec(
        &mut s,
        &format!("INSERT INTO order_items VALUES {}", filler.join(",")),
    );
    assert_eq!(added.affected, 200);

    // The index answer must equal the rows a full scan finds, and it must read
    // fewer pages than scanning the multi-page table.
    let indexed = exec(
        &mut s,
        "SELECT id, order_id, sku, quantity FROM order_items WHERE sku = 1002",
    );
    let scan = exec(&mut s, "SELECT id, order_id, sku, quantity FROM order_items");
    let via_index = by_id(indexed.rows.clone());
    let via_scan = by_id(
        scan.rows
            .iter()
            .filter(|r| r[2] == bigint(1002))
            .cloned()
            .collect(),
    );
    assert_eq!(via_index, via_scan, "index and scan disagree");
    assert_eq!(via_index, vec![vec![bigint(8004), bigint(7003), bigint(1002), bigint(2)]]);
    assert!(
        indexed.stats.pages_read < scan.stats.pages_read,
        "index scan read {} pages vs full scan {} pages",
        indexed.stats.pages_read,
        scan.stats.pages_read
    );

    // Writes keep every index in sync: an UPDATE that moves a row to another
    // key, an INSERT, and a DELETE.
    exec(&mut s, "UPDATE order_items SET sku = 1002 WHERE id = 8003");
    exec(&mut s, "INSERT INTO order_items VALUES (8005, 7003, 1000, 1, 500)");
    exec(&mut s, "DELETE FROM order_items WHERE id = 8001");
    let moved = vec![vec![bigint(8005)]];
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items WHERE sku = 1000 ORDER BY id"),
        moved
    );
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items WHERE sku = 1002 ORDER BY id"),
        vec![vec![bigint(8003)], vec![bigint(8004)]]
    );
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM order_items"), 204);

    // DROP INDEX changes only the access path, never the answer.
    exec(&mut s, "DROP INDEX idx_items_sku");
    let plan = plan_of(&mut s, "SELECT id FROM order_items WHERE sku = 1000");
    assert!(
        plan.contains("Scan table=order_items") && !plan.contains("idx_items_sku"),
        "expected a plain scan after DROP INDEX, got: {plan}"
    );
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items WHERE sku = 1000 ORDER BY id"),
        moved
    );

    // Checkpoint, reopen: the surviving indexes are rebuilt from the data and
    // still answer correctly, and the dropped index stays dropped.
    db.checkpoint().expect("checkpoint");
    drop(s);
    drop(db);
    let db = open(dir.path());
    let mut s = db.session().unwrap();
    assert_eq!(
        rows_of(&mut s, "SELECT id FROM order_items WHERE order_id = 7003 ORDER BY id"),
        vec![vec![bigint(8004)], vec![bigint(8005)]]
    );
    let e = exec_err(&mut s, "DROP INDEX idx_items_sku");
    assert!(matches!(e, DbError::UnknownIndex(_)), "{e}");
    let e = exec_err(&mut s, "INSERT INTO products VALUES (1004, 'gadget', 1, 1, NULL)");
    assert!(matches!(e, DbError::UniqueViolation { .. }), "{e}");
}

// ---------------------------------------------------------------------------
// 6. read-only transactions
// ---------------------------------------------------------------------------

#[test]
fn read_only_transaction_rejects_writes_without_touching_data() {
    let dir = TempDir::new("readonly");
    let (_db, mut reporter) = shop(dir.path());

    exec(&mut reporter, "BEGIN READ");
    assert!(reporter.in_transaction());
    assert_eq!(scalar_i64(&mut reporter, "SELECT COUNT(*) FROM orders"), 3);
    for sql in [
        "INSERT INTO customers VALUES (60, 'x', 'eu')",
        "UPDATE products SET stock = 1 WHERE sku = 1000",
        "DELETE FROM order_items WHERE id = 8001",
        "CREATE TABLE nope (id BIGINT PRIMARY KEY)",
        "DROP INDEX idx_items_order",
    ] {
        let e = exec_err(&mut reporter, sql);
        assert!(matches!(e, DbError::ReadOnlyTransaction), "{sql} => {e}");
    }
    // The transaction is still open and read-only after the failed writes.
    assert_eq!(scalar_i64(&mut reporter, "SELECT COUNT(*) FROM customers"), 3);
    exec(&mut reporter, "COMMIT");
    assert!(!reporter.in_transaction());

    // A rolled-back read-only transaction behaves the same.
    exec(&mut reporter, "BEGIN READ");
    let e = exec_err(&mut reporter, "INSERT INTO customers VALUES (60, 'x', 'eu')");
    assert!(matches!(e, DbError::ReadOnlyTransaction), "{e}");
    exec(&mut reporter, "ROLLBACK");
    assert_eq!(scalar_i64(&mut reporter, "SELECT COUNT(*) FROM customers"), 3);

    // Outside the read-only transaction the same write is allowed again.
    exec(&mut reporter, "INSERT INTO customers VALUES (60, 'x', 'eu')");
    assert_eq!(scalar_i64(&mut reporter, "SELECT COUNT(*) FROM customers"), 4);

    // Nested transaction requests are refused with typed errors.
    exec(&mut reporter, "BEGIN");
    let e = exec_err(&mut reporter, "BEGIN");
    assert!(matches!(e, DbError::TransactionAlreadyActive), "{e}");
    let e = exec_err(&mut reporter, "BEGIN READ");
    assert!(matches!(e, DbError::TransactionAlreadyActive), "{e}");
    exec(&mut reporter, "COMMIT");
    let e = exec_err(&mut reporter, "COMMIT");
    assert!(matches!(e, DbError::NoActiveTransaction), "{e}");
    let e = exec_err(&mut reporter, "ROLLBACK");
    assert!(matches!(e, DbError::NoActiveTransaction), "{e}");
}

// ---------------------------------------------------------------------------
// 7. prepared statements and parameter binding
// ---------------------------------------------------------------------------

#[test]
fn prepared_statements_reuse_plans_and_validate_parameters() {
    let dir = TempDir::new("prepared");
    let (_db, mut s) = shop(dir.path());

    let mut insert = s
        .prepare("INSERT INTO order_items VALUES (?, ?, ?, ?, ?)")
        .expect("prepare");
    assert_eq!(insert.param_count(), 5);

    // Wrong arity is a typed error, not a panic.
    let e = insert
        .bind(&[bigint(9001), bigint(7003), bigint(1002)])
        .unwrap_err();
    assert!(matches!(e, DbError::ParameterCount { expected: 5, found: 3 }), "{e}");

    // Re-binding a taken key surfaces as a constraint error at execute time.
    insert
        .bind(&[bigint(8004), bigint(7001), bigint(1000), bigint(1), bigint(500)])
        .expect("bind");
    let e = insert.execute(&mut s).unwrap_err();
    assert!(matches!(e, DbError::PrimaryKeyViolation { .. }), "{e}");

    exec(&mut s, "INSERT INTO orders VALUES (7010, 3, 1700, TRUE)");
    for (id, order, sku, qty, unit) in [(9001, 7010, 1000, 1, 500), (9002, 7010, 1001, 1, 1200)] {
        insert
            .bind(&[bigint(id), bigint(order), bigint(sku), bigint(qty), bigint(unit)])
            .expect("bind");
        let outcome = insert.execute(&mut s).expect("insert");
        assert_eq!(outcome.kind, OutcomeKind::Insert);
        assert_eq!(outcome.affected, 1);
    }
    assert_eq!(
        scalar_i64(&mut s, "SELECT COUNT(*) FROM order_items WHERE order_id = 7010"),
        2
    );

    // A prepared SELECT can be re-bound, executed and streamed.
    let mut lookup = s
        .prepare("SELECT quantity, unit_cents FROM order_items WHERE order_id = ? ORDER BY id")
        .expect("prepare");
    assert_eq!(lookup.param_count(), 1);
    assert_eq!(lookup.columns().len(), 2);
    lookup.bind(&[bigint(7001)]).expect("bind");
    assert_eq!(
        lookup.execute(&mut s).expect("execute").rows,
        vec![vec![bigint(2), bigint(500)], vec![bigint(1), bigint(1200)]]
    );
    lookup.bind(&[bigint(7010)]).expect("bind");
    let streamed = {
        let mut rows = lookup.query(&mut s).expect("query");
        let mut out = Vec::new();
        while let Some(row) = rows.next() {
            out.push(row.expect("row"));
        }
        assert_eq!(rows.stats().rows_returned, 2);
        out
    };
    assert_eq!(
        streamed,
        vec![vec![bigint(1), bigint(500)], vec![bigint(1), bigint(1200)]]
    );

    // A prepared EXPLAIN reports the index access path.
    let mut explain = s
        .prepare("EXPLAIN SELECT id FROM order_items WHERE order_id = ?")
        .expect("prepare");
    explain.bind(&[bigint(7001)]).expect("bind");
    let plan = explain.execute(&mut s).expect("explain").explain.unwrap();
    assert!(plan.contains("IndexScan"), "{plan}");

    // Parameters are typed: a TEXT key for a BIGINT column is a type error.
    let mut bad = s.prepare("INSERT INTO customers VALUES (?, ?, ?)").expect("prepare");
    bad.bind(&[text("not-a-number"), text("zuse"), text("de")])
        .expect("bind");
    let e = bad.execute(&mut s).unwrap_err();
    assert!(matches!(e, DbError::TypeMismatch { .. }), "{e}");
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 3);
}

// ---------------------------------------------------------------------------
// 8. concurrent sessions: transfers serialise and conserve the total
// ---------------------------------------------------------------------------

#[test]
fn concurrent_transfers_conserve_the_total_balance() {
    let dir = TempDir::new("concurrent");
    let db = Arc::new(open_with(
        dir.path(),
        config(8 * 1024 * 1024, Duration::from_millis(200)),
    ));
    {
        let mut s = db.session().unwrap();
        exec(
            &mut s,
            "CREATE TABLE accounts (id BIGINT PRIMARY KEY, owner TEXT NOT NULL, \
             balance BIGINT NOT NULL CHECK (balance >= 0))",
        );
        exec(&mut s, "INSERT INTO accounts VALUES (1,'a',1000),(2,'b',1000),(3,'c',1000),(4,'d',1000)");
    }

    const WORKERS: usize = 8;
    const TRANSFERS: usize = 20;
    let failures = Mutex::new(Vec::<String>::new());
    let busy_waits = Mutex::new(0usize);
    let active_writers = std::sync::atomic::AtomicUsize::new(0);
    let overlapped = std::sync::atomic::AtomicBool::new(false);

    thread::scope(|scope| {
        let failures = &failures;
        let busy_waits = &busy_waits;
        let active_writers = &active_writers;
        let overlapped = &overlapped;
        for worker in 0..WORKERS {
            let db = Arc::clone(&db);
            scope.spawn(move || {
                let mut session = db.session().expect("worker session");
                for step in 0..TRANSFERS {
                    let from = (worker % 4) as i64 + 1;
                    let to = ((worker + step + 1) % 4) as i64 + 1;
                    if from == to {
                        continue;
                    }
                    let waits = match begin_write_or_none(&mut session) {
                        Ok(waits) => waits,
                        Err(why) => {
                            failures.lock().unwrap().push(why);
                            return;
                        }
                    };
                    *busy_waits.lock().unwrap() += waits;
                    if active_writers.fetch_add(1, Ordering::SeqCst) > 0 {
                        overlapped.store(true, Ordering::SeqCst);
                    }
                    // Hold the latch briefly so contention is guaranteed to show up.
                    thread::sleep(Duration::from_millis(1));

                    let rows = rows_of(
                        &mut session,
                        &format!("SELECT balance FROM accounts WHERE id = {from} OR id = {to} ORDER BY id"),
                    );
                    if rows.len() != 2 {
                        active_writers.fetch_sub(1, Ordering::SeqCst);
                        session.rollback().ok();
                        failures.lock().unwrap().push("missing accounts".into());
                        return;
                    }
                    let (mut a, mut b) = (
                        match rows[0][0] {
                            Value::BigInt(n) => n,
                            ref v => panic!("expected BIGINT, got {v:?}"),
                        },
                        match rows[1][0] {
                            Value::BigInt(n) => n,
                            ref v => panic!("expected BIGINT, got {v:?}"),
                        },
                    );
                    // The ids are ordered, so rows[0] is `from` only when from < to.
                    if from > to {
                        (a, b) = (b, a);
                    }
                    let amount = a.min(50);
                    if amount == 0 {
                        active_writers.fetch_sub(1, Ordering::SeqCst);
                        session.rollback().ok();
                        continue;
                    }
                    let outcome = session.execute(&format!(
                        "UPDATE accounts SET balance = {new} WHERE id = {id}",
                        new = a - amount,
                        id = from
                    ));
                    if let Err(e) = outcome {
                        active_writers.fetch_sub(1, Ordering::SeqCst);
                        session.rollback().ok();
                        failures.lock().unwrap().push(format!("debit: {e}"));
                        return;
                    }
                    if let Err(e) = session.execute(&format!(
                        "UPDATE accounts SET balance = {new} WHERE id = {id}",
                        new = b + amount,
                        id = to
                    )) {
                        active_writers.fetch_sub(1, Ordering::SeqCst);
                        session.rollback().ok();
                        failures.lock().unwrap().push(format!("credit: {e}"));
                        return;
                    }
                    // Stop accounting before COMMIT releases the latch. Doing it
                    // afterwards lets a successor BEGIN and increment before the
                    // predecessor decrements, which is not overlapping writers.
                    active_writers.fetch_sub(1, Ordering::SeqCst);
                    let committed = session.commit();
                    if let Err(e) = committed {
                        failures.lock().unwrap().push(format!("commit: {e}"));
                        return;
                    }
                }
            });
        }
    });

    assert!(
        failures.lock().unwrap().is_empty(),
        "worker failures: {:?}",
        *failures.lock().unwrap()
    );

    let mut s = db.session().unwrap();
    let balances = rows_of(&mut s, "SELECT id, balance FROM accounts ORDER BY id");
    let total: i64 = balances
        .iter()
        .map(|r| match r[1] {
            Value::BigInt(n) => n,
            ref v => panic!("expected BIGINT balance, got {v:?}"),
        })
        .sum();
    assert_eq!(total, 4000, "transfers must conserve money, rows: {balances:?}");
    for row in &balances {
        match row[1] {
            Value::BigInt(n) => assert!(n >= 0, "negative balance {}", n),
            ref v => panic!("expected BIGINT balance, got {v:?}"),
        }
    }
    // Contention really happened, and two write transactions never coexisted.
    assert!(
        !overlapped.load(Ordering::SeqCst),
        "two write transactions held the writer latch at the same time"
    );
    assert!(
        *busy_waits.lock().unwrap() > 0,
        "expected at least one bounded lock wait under contention"
    );
    // Every statement in a committed transaction survived.
    assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM accounts"), 4);
}

/// `begin_write_or_none` retries `BEGIN` while the single writer latch is held by
/// another session, and reports how long it had to wait.
fn begin_write_or_none(session: &mut Session) -> Result<usize, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut waits = 0;
    loop {
        match session.begin() {
            Ok(()) => return Ok(waits),
            Err(DbError::LockTimeout) if Instant::now() < deadline => {
                waits += 1;
                thread::sleep(Duration::from_millis(1));
            }
            Err(other) => return Err(format!("BEGIN failed: {other}")),
        }
    }
}

// ---------------------------------------------------------------------------
// 9. restart, checkpoint and WAL tail damage
// ---------------------------------------------------------------------------

#[test]
fn committed_data_survives_restart_and_checkpoint() {
    let dir = TempDir::new("restart");

    // Phase 1: write a transactional batch, close without an explicit checkpoint.
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        setup(&mut s);
        exec(&mut s, "BEGIN");
        exec(&mut s, "INSERT INTO orders VALUES (7400, 1, 999, TRUE)");
        exec(&mut s, "INSERT INTO order_items VALUES (8400, 7400, 1002, 1, 99)");
        exec(&mut s, "UPDATE products SET stock = 5 WHERE sku = 1002");
        exec(&mut s, "COMMIT");
        // An uncommitted transaction must not come back.
        exec(&mut s, "BEGIN");
        exec(&mut s, "INSERT INTO customers VALUES (88, 'ghost', 'eu')");
        drop(s);
        drop(db);
    }

    // Phase 2: reopen (pure WAL replay) and verify both the batch and the gap.
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), 4);
        assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1002"), 5);
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 3);
        assert_eq!(
            rows_of(&mut s, "SELECT id, quantity FROM order_items WHERE order_id = 7400"),
            vec![vec![bigint(8400), bigint(1)]]
        );
        // The reopened database is writable again.
        exec(&mut s, "INSERT INTO customers VALUES (89, 'newbie', 'us')");
        // Config is a property of the open handle.
        assert_eq!(db.config().buffer_pool_bytes, 8 * 1024 * 1024);
        db.checkpoint().expect("checkpoint");
    }

    // Phase 3: reopen again, now reading from the checkpointed data file.
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 4);
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM orders"), 4);
        assert_eq!(scalar_i64(&mut s, "SELECT stock FROM products WHERE sku = 1002"), 5);
        let data_size = fs::metadata(dir.path().join("data.gdb")).expect("data.gdb").len();
        assert!(data_size > 4096, "data.gdb should hold the checkpointed pages");
        // A checkpoint does not lose the ability to write.
        exec(&mut s, "INSERT INTO customers VALUES (90, 'post', 'us')");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 5);
    }
}

#[test]
fn wal_tail_damage_is_recovered_or_refused_never_silently_wrong() {
    // (a) An unreadable tail (< 32 bytes) is cut at the last complete record:
    //     every acknowledged transaction survives and the database is writable.
    let dir = TempDir::new("walshort");
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        setup(&mut s);
        exec(&mut s, "BEGIN READ");
        exec(&mut s, "COMMIT");
        drop(s);
        drop(db);
        let tail = dir.last_wal_segment();
        fs::OpenOptions::new()
            .append(true)
            .open(&tail)
            .expect("open segment")
            .write_all(b"junk")
            .expect("append junk");
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM order_items"), 4);
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 3);
        exec(&mut s, "INSERT INTO customers VALUES (91, 'after-torn', 'eu')");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM customers"), 4);
    }

    // (b) A tail whose record header is readable but invalid is corruption, not
    //     a torn tail: open must fail and must not rewrite the file.
    let dir = TempDir::new("walbadmagic");
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        setup(&mut s);
        drop(s);
        drop(db);
        let tail = dir.last_wal_segment();
        let original = fs::read(&tail).expect("read segment");
        fs::OpenOptions::new()
            .append(true)
            .open(&tail)
            .expect("open segment")
            .write_all(&[0u8; 512])
            .expect("append bogus record");
        match Database::open(dir.path()) {
            Ok(_) => panic!("a record with a bad magic must not open"),
            Err(DbError::WalCorrupted(msg)) => {
                assert!(msg.contains("magic"), "unexpected message: {msg}");
            }
            Err(other) => panic!("expected WalCorrupted, got {other}"),
        }
        assert_eq!(
            fs::read(&tail).expect("reread segment").len(),
            original.len() + 512,
            "recovery must not disguise corruption as truncation"
        );
    }

    // (c) Cutting the segment mid-record loses at most the last acknowledged
    //     transaction; what remains is a consistent prefix and writable.
    let dir = TempDir::new("walcut");
    {
        let db = open_with(dir.path(), config(8 * 1024 * 1024, Duration::from_secs(2)));
        let mut s = db.session().unwrap();
        exec(&mut s, "CREATE TABLE ledger (id BIGINT PRIMARY KEY, v BIGINT NOT NULL)");
        for i in 0..200 {
            exec(&mut s, &format!("INSERT INTO ledger VALUES ({i}, {i})"));
        }
        drop(s);
        drop(db);
        let tail = dir.last_wal_segment();
        let bytes = fs::read(&tail).expect("read segment");
        let cut = bytes.len() - 40;
        fs::write(&tail, &bytes[..cut]).expect("truncate segment");
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        let count = scalar_i64(&mut s, "SELECT COUNT(*) FROM ledger");
        assert!(
            (198..=200).contains(&count),
            "expected at most the last transaction to be lost, got {count} rows"
        );
        // The surviving rows are exactly the prefix 0..count: no holes.
        assert_eq!(
            scalar_i64(&mut s, "SELECT MAX(id) FROM ledger"),
            count - 1,
            "surviving rows must form a prefix"
        );
        exec(&mut s, &format!("INSERT INTO ledger VALUES ({count}, {count})"));
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM ledger"), count + 1);
        // Re-opening a third time still works (recovery is idempotent).
        drop(s);
        drop(db);
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM ledger"), count + 1);
    }
}

// ---------------------------------------------------------------------------
// 10. a physically damaged page is reported, never guessed at
// ---------------------------------------------------------------------------

#[test]
fn damaged_page_is_reported_instead_of_returning_wrong_rows() {
    let dir = TempDir::new("pagecorrupt");
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        setup(&mut s);
        for i in 0..500 {
            exec(
                &mut s,
                &format!("INSERT INTO customers VALUES ({}, 'bulk-{}', 'eu')", 1000 + i, i),
            );
        }
        db.checkpoint().expect("checkpoint so rows live in data.gdb");
        drop(s);
        drop(db);
    }

    // Flip a byte inside a leaf page of the data file.
    let data = dir.path().join("data.gdb");
    let mut bytes = fs::read(&data).expect("read data.gdb");
    let offset = 3 * 4096 + 40;
    assert!(offset < bytes.len(), "the data file is too small for this test");
    bytes[offset] ^= 0xFF;
    fs::write(&data, &bytes).expect("write damaged data.gdb");

    // Recovery validates reachable pages, so the damage may be rejected either
    // while opening or by the first query that reads the page (R04).
    match Database::open(dir.path()) {
        Err(DbError::PageCorrupted(msg)) => assert!(
            msg.contains("checksum") || msg.contains("corrupt"),
            "unexpected message: {msg}"
        ),
        Err(other) => panic!("expected PageCorrupted while opening, got {other}"),
        Ok(db) => {
            let mut s = db.session().unwrap();
            match s.execute("SELECT COUNT(*) FROM customers") {
                Err(DbError::PageCorrupted(msg)) => assert!(
                    msg.contains("checksum") || msg.contains("corrupt"),
                    "unexpected message: {msg}"
                ),
                Err(other) => panic!("expected PageCorrupted while reading, got {other}"),
                Ok(outcome) => panic!(
                    "a damaged page returned {} seemingly valid row(s)",
                    outcome.rows.len()
                ),
            }
        }
    }
    // Refusing a damaged page must not "repair" the file by guessing.
    assert_eq!(fs::read(&data).expect("reread data.gdb"), bytes);
}

// ---------------------------------------------------------------------------
// 11. memory limits are bounded and recoverable
// ---------------------------------------------------------------------------

#[test]
fn memory_limits_are_bounded_and_recoverable() {
    let dir = TempDir::new("memlimit");
    let small = config(1024 * 1024, Duration::from_secs(2));

    // (a) One transaction whose uncommitted working set exceeds the pool must
    //     fail with ResourceLimit instead of growing without bound; after the
    //     rollback the same session keeps working.
    {
        let db = open_with(dir.path(), small.clone());
        let mut s = db.session().unwrap();
        exec(&mut s, "CREATE TABLE blobs (id BIGINT PRIMARY KEY, payload TEXT)");
        exec(&mut s, "BEGIN");
        let mut error = None;
        for i in 0..4000i64 {
            let payload = "x".repeat(400);
            if let Err(e) = s.execute(&format!("INSERT INTO blobs VALUES ({i}, '{payload}')")) {
                error = Some(e);
                break;
            }
        }
        let e = error.expect("a 4000-row transaction must exceed a 1 MiB pool");
        assert!(matches!(e, DbError::ResourceLimit(_)), "expected ResourceLimit, got {e}");
        // ResourceLimit aborts the whole transaction (api.md error table), so
        // nothing of the failed batch may remain.
        assert!(!s.in_transaction(), "the transaction must be closed after ResourceLimit");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM blobs"), 0);
        exec(&mut s, "INSERT INTO blobs VALUES (1, 'small')");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM blobs"), 1);
    }

    // (b) A blocking operator (ORDER BY) that does not fit the workspace budget
    //     is a ResourceLimit; the database stays usable, and a bigger pool
    //     completes the very same query.
    {
        let db = open_with(dir.path(), small.clone());
        let mut s = db.session().unwrap();
        exec(&mut s, "CREATE TABLE wide (id BIGINT PRIMARY KEY, payload TEXT)");
        let payload = "y".repeat(300);
        let mut inserted = 0;
        while inserted < 3000 {
            let mut values = String::new();
            for i in inserted..(inserted + 200) {
                if !values.is_empty() {
                    values.push(',');
                }
                values.push_str(&format!("({i}, '{payload}')"));
            }
            exec(&mut s, &format!("INSERT INTO wide VALUES {values}"));
            inserted += 200;
        }
        let e = exec_err(&mut s, "SELECT payload FROM wide ORDER BY payload");
        assert!(matches!(e, DbError::ResourceLimit(_)), "expected ResourceLimit, got {e}");
        let msg = e.to_string();
        assert!(msg.contains("workspace") || msg.contains("spill"), "{msg}");
        // The failed query left no transaction behind and the table is intact.
        assert!(!s.in_transaction());
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM wide"), 3000);
    }
    // Same directory, bigger pool: the sort now succeeds.
    {
        let db = open_with(dir.path(), config(16 * 1024 * 1024, Duration::from_secs(2)));
        let mut s = db.session().unwrap();
        // payload values are identical, so id breaks the ties deterministically.
        let outcome = exec(&mut s, "SELECT id FROM wide ORDER BY payload, id LIMIT 3");
        assert_eq!(
            outcome.rows,
            vec![vec![bigint(0)], vec![bigint(1)], vec![bigint(2)]]
        );
        assert_eq!(outcome.stats.rows_returned, 3);
    }
}

// ---------------------------------------------------------------------------
// 12. bulk load in bounded batches, then verify through the indexes
// ---------------------------------------------------------------------------

#[test]
fn batched_bulk_load_is_complete_and_queryable() {
    let dir = TempDir::new("bulk");
    let rows = 5000usize;
    let batch = 250usize;
    {
        let db = open_with(dir.path(), config(1024 * 1024, Duration::from_secs(2)));
        let mut s = db.session().unwrap();
        exec(&mut s, "CREATE TABLE events (seq BIGINT PRIMARY KEY, kind BIGINT NOT NULL, tag TEXT)");
        exec(&mut s, "CREATE INDEX idx_events_kind ON events (kind)");
        let start = Instant::now();
        let mut done = 0;
        while done < rows {
            let mut values = String::new();
            for i in done..(done + batch).min(rows) {
                if !values.is_empty() {
                    values.push(',');
                }
                values.push_str(&format!("({i}, {}, 'tag-{}')", i % 7, i % 13));
            }
            exec(&mut s, &format!("INSERT INTO events VALUES {values}"));
            done += batch;
        }
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(120), "bulk load took {elapsed:?}");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM events"), rows as i64);

        // Aggregation over the whole loaded table.
        assert_eq!(
            rows_of(
                &mut s,
                "SELECT kind, COUNT(*) FROM events GROUP BY kind ORDER BY kind"
            ),
            vec![
                vec![bigint(0), bigint(715)],
                vec![bigint(1), bigint(715)],
                vec![bigint(2), bigint(714)],
                vec![bigint(3), bigint(714)],
                vec![bigint(4), bigint(714)],
                vec![bigint(5), bigint(714)],
                vec![bigint(6), bigint(714)],
            ]
        );

        // The index answers an equality lookup and agrees with a full scan.
        let indexed = exec(&mut s, "SELECT seq FROM events WHERE kind = 3");
        let via_index = by_id(indexed.rows);
        assert_eq!(via_index.len(), 714);
        assert_eq!(via_index.first(), Some(&vec![bigint(3)]));
        assert_eq!(via_index.last(), Some(&vec![bigint(4994)]));
        // The same answer falls out of a full scan.
        let all = exec(&mut s, "SELECT seq FROM events WHERE kind = 3 OR kind = 3");
        assert_eq!(by_id(all.rows), via_index);

        // Explicit checkpoint, then reopen and re-verify.
        db.checkpoint().expect("checkpoint");
    }
    {
        let db = open(dir.path());
        let mut s = db.session().unwrap();
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM events"), rows as i64);
        let plan = plan_of(&mut s, "SELECT seq FROM events WHERE kind = 5");
        assert!(plan.contains("idx_events_kind"), "{plan}");
        assert_eq!(scalar_i64(&mut s, "SELECT COUNT(*) FROM events WHERE tag = 'tag-12'"), 384);
    }
}
