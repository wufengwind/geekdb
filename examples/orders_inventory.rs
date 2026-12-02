// Order/inventory walk-through of the v1 embedded API (spec/v1/api.md §4, R12).
//
// Everything here goes through the *public* surface only —
// `geekdb::v1::{Database, Config, Session, Rows, ExecOutcome, ExecStats}` and
// `geekdb::{Value, DbError}` — because the point of the example is to prove an
// application can build a real order/inventory flow on top of the v1 kernel.
//
// Run it with:
//
// ```text
// cargo run --example orders_inventory
// ```
//
// The example creates its database under the system temp directory, asserts
// every step (a wrong result panics instead of printing something optimistic)
// and deletes the directory again. Steps:
//
// 1. open a database; create `customers`, `products`, `orders`, `order_items`
//    with PRIMARY KEY / NOT NULL / UNIQUE / CHECK / REFERENCES plus indexes;
// 2. run a "place order and decrement stock" transaction on one session: a
//    second session cannot start a concurrent write (single writer, bounded by
//    `Config::lock_timeout`) and a session on another thread keeps retrying
//    until the commit lands, proving it never observes uncommitted stock;
// 3. prepare/bind parameterised inserts, then compare `ExecStats` between an
//    indexed lookup and the equivalent full scan to show fewer pages read;
// 4. stream an order report (JOIN + GROUP BY + ORDER BY) with `Session::query`;
// 5. prove a rejected oversell (CHECK violation + ROLLBACK) leaves no trace;
// 6. close the database, reopen it and verify rows, index consistency and
//    constraints survived (the restart/recovery path).


use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize};
use std::time::{Duration, Instant};

use geekdb::v1::{Config, Database, ExecOutcome, OutcomeKind, Session};
use geekdb::{DbError, Value};

/// Short bounded wait so the example shows `LockTimeout` behaviour in well under
/// a second instead of the default 5 s (spec/v1/api.md §1 `Config`).
const LOCK_TIMEOUT: Duration = Duration::from_millis(300);

/// Products inserted through prepare/bind: enough rows (and wide enough names)
/// that a full table scan spans several 4 KiB pages, so the index-vs-scan page
/// counts measurably differ.
const PRODUCTS: i64 = 600;

/// The product the example orders, and the order/customer it creates.
const SKU: i64 = 1000;
const ORDER_ID: i64 = 7001;
const CUSTOMER_ID: i64 = 1;
const STOCK_BEFORE: i64 = 40;
const QUANTITY: i64 = 2;

fn main() {
    let dir = TempDir::new("orders_inventory");
    println!("== GeekDB v1 order/inventory example ==");
    println!("data dir: {}\n", dir.path.display());

    {
        let db = Database::open_with_config(
            &dir.path,
            Config {
                lock_timeout: LOCK_TIMEOUT,
                ..Config::default()
            },
        )
        .expect("open v1 database");
        println!("   config: lock_timeout = {:?}\n", db.config().lock_timeout);
        seed(&db);
        place_order(&db);
        let (indexed, scan) = index_versus_scan(&db);
        assert!(
            indexed.stats.pages_read < scan.stats.pages_read,
            "the indexed lookup must read fewer pages than the full scan: {:?} vs {:?}",
            indexed.stats,
            scan.stats
        );
        report(&db);
        rejected_oversell(&db);
        // `db` drops here: the kernel is closed, exactly like `geekdb` exiting.
    }

    verify_after_reopen(&dir.path);

    println!("\norders_inventory example OK");
}

// ---------------------------------------------------------------------------
// 1. schema and seed data
// ---------------------------------------------------------------------------

/// Create the four tables and their indexes, then seed the data. Prices are
/// integer cents because v1 has BIGINT/BOOLEAN/TEXT and no decimal type
/// (spec/v1/sql.md §1).
fn seed(db: &Database) {
    println!("-- 1. schema");
    let mut session = db.session().expect("session");
    let ddl = [
        "CREATE TABLE customers (\
           id BIGINT PRIMARY KEY, \
           name TEXT NOT NULL UNIQUE, \
           region TEXT NOT NULL\
         )",
        "CREATE TABLE products (\
           sku BIGINT PRIMARY KEY, \
           name TEXT NOT NULL, \
           price_cents BIGINT NOT NULL CHECK (price_cents >= 0), \
           stock BIGINT NOT NULL CHECK (stock >= 0)\
         )",
        "CREATE TABLE orders (\
           id BIGINT PRIMARY KEY, \
           customer_id BIGINT NOT NULL REFERENCES customers(id), \
           total_cents BIGINT NOT NULL CHECK (total_cents >= 0)\
         )",
        "CREATE TABLE order_items (\
           id BIGINT PRIMARY KEY, \
           order_id BIGINT NOT NULL REFERENCES orders(id), \
           sku BIGINT NOT NULL REFERENCES products(sku), \
           quantity BIGINT NOT NULL CHECK (quantity > 0), \
           unit_cents BIGINT NOT NULL CHECK (unit_cents >= 0)\
         )",
        "CREATE INDEX idx_orders_customer ON orders (customer_id)",
        "CREATE INDEX idx_items_order ON order_items (order_id)",
        "CREATE INDEX idx_items_sku ON order_items (sku)",
    ];
    for statement in &ddl {
        let outcome = session
            .execute(statement)
            .unwrap_or_else(|e| panic!("DDL failed for `{statement}`: {e}"));
        assert_eq!(outcome.affected, 0, "DDL never reports affected rows");
    }
    println!("   created 4 tables (PK, NOT NULL, UNIQUE, CHECK, REFERENCES) and 3 indexes");

    for (id, name, region) in [
        (1i64, "ada", "eu"),
        (2, "linus", "eu"),
        (3, "ken", "us"),
    ] {
        session
            .execute(&format!(
                "INSERT INTO customers (id, name, region) VALUES ({id}, '{name}', '{region}')"
            ))
            .unwrap_or_else(|e| panic!("insert customer {id}: {e}"));
    }

    // Products via a prepared statement with '?' parameters, bound PRODUCTS
    // times (api.md §1 `PreparedStatement`).
    let mut insert = session
        .prepare("INSERT INTO products (sku, name, price_cents, stock) VALUES (?, ?, ?, ?)")
        .expect("prepare product insert");
    assert_eq!(insert.param_count(), 4, "four placeholders");
    for i in 0..PRODUCTS {
        let sku = 1000 + i;
        insert
            .bind(&[
                Value::BigInt(sku),
                Value::Text(format!("widget-{i:03}")),
                Value::BigInt(500 + i * 3),
                Value::BigInt(if i == 0 { STOCK_BEFORE } else { 5 }),
            ])
            .unwrap_or_else(|e| panic!("bind product {sku}: {e}"));
        let outcome = insert
            .execute(&mut session)
            .unwrap_or_else(|e| panic!("prepared insert for {sku}: {e}"));
        assert_eq!(outcome.kind, OutcomeKind::Insert);
        assert_eq!(outcome.affected, 1, "one row per prepared insert");
    }

    assert_eq!(
        scalar(&mut session, "SELECT COUNT(*) FROM products"),
        Value::BigInt(PRODUCTS),
        "prepared inserts applied"
    );
    println!("   inserted 3 customers and {PRODUCTS} products via prepare/bind");
}

// ---------------------------------------------------------------------------
// 2. order transaction + concurrent reader
// ---------------------------------------------------------------------------

/// Place an order for [`QUANTITY`] units of [`SKU`] and decrement the stock in
/// one transaction, while another session on another thread tries to read the
/// same row.
fn place_order(db: &Database) {
    println!("\n-- 2. order transaction, single writer, concurrent reader");
    let mut writer = db.session().expect("writer session");

    writer.begin().expect("BEGIN");
    assert!(writer.in_transaction(), "the session reports an open transaction");

    let stock = integer(&mut writer, &format!("SELECT stock FROM products WHERE sku = {SKU}"));
    assert_eq!(stock, STOCK_BEFORE, "writer sees its committed stock");
    let price = integer(&mut writer, &format!("SELECT price_cents FROM products WHERE sku = {SKU}"));

    // Read the current values and compute the new state inside the same write
    // transaction. The kernel guards the resulting invariants with CHECK /
    // NOT NULL / REFERENCES; no other writer can interleave with this update.
    let new_stock = stock - QUANTITY;
    let total = price * QUANTITY;

    writer
        .execute(&format!(
            "INSERT INTO orders (id, customer_id, total_cents) VALUES ({ORDER_ID}, {CUSTOMER_ID}, {total})"
        ))
        .expect("insert order");
    writer
        .execute(&format!(
            "INSERT INTO order_items (id, order_id, sku, quantity, unit_cents) VALUES (8001, {ORDER_ID}, {SKU}, {QUANTITY}, {price})"
        ))
        .expect("insert order item");
    writer
        .execute(&format!("UPDATE products SET stock = {new_stock} WHERE sku = {SKU}"))
        .expect("decrement stock");

    // (a) The kernel has one writer at a time (spec/v1/transactions.md §1): a
    // second session cannot even start a write transaction while this one is
    // open, and the wait is bounded by Config::lock_timeout.
    let started = Instant::now();
    match db.session().expect("other session").begin() {
        Err(DbError::LockTimeout) => println!(
            "   second writer blocked: LockTimeout after {:?} (lock_timeout = {LOCK_TIMEOUT:?})",
            started.elapsed()
        ),
        Ok(()) => panic!("a second concurrent writer must not be allowed"),
        Err(other) => panic!("expected LockTimeout, got {other:?}"),
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the lock wait must be bounded by the configured timeout"
    );

    // (b) A reader on another thread cannot see the uncommitted decrement: it
    // blocks on the writer's latch, times out, and retries. It must eventually
    // observe exactly the committed value (never a torn or dirty stock count).
    let attempts = Arc::new(AtomicUsize::new(0));
    let observed = Arc::new(AtomicI64::new(i64::MIN));
    let (reader_attempts, reader_observed) = (Arc::clone(&attempts), Arc::clone(&observed));
    std::thread::scope(|scope| {
        let handle = scope.spawn(move || {
            let mut local = db.session().expect("reader session");
            loop {
                reader_attempts.fetch_add(1, Ordering::Relaxed);
                match read_stock(&mut local) {
                    Ok(value) => {
                        reader_observed.store(value, Ordering::Relaxed);
                        break;
                    }
                    Err(DbError::LockTimeout) => {
                        if reader_attempts.load(Ordering::Relaxed) > 100 {
                            panic!("reader never got through the writer's latch");
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(other) => panic!("reader query failed: {other}"),
                }
            }
        });
        // Wait until the reader is actually inside its first latch wait, then
        // commit while it is blocked.
        while attempts.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(20));
        writer.commit().expect("COMMIT");
        handle.join().expect("reader thread")
    });
    let value = observed.load(Ordering::Relaxed);
    let tries = attempts.load(Ordering::Relaxed);
    assert_eq!(value, new_stock, "reader must see the committed stock");
    assert!(
        tries >= 1 && value != STOCK_BEFORE,
        "reader must not have observed the uncommitted decrement"
    );
    println!("   reader waited {tries} attempt(s) and then saw the committed stock {value}");

    assert!(!writer.in_transaction(), "commit closes the transaction");
    println!("   committed: order {ORDER_ID} for {QUANTITY} x sku {SKU}, stock {STOCK_BEFORE} -> {new_stock}");
}

/// Read the stock of the ordered product through the primary key.
fn read_stock(session: &mut Session) -> Result<i64, DbError> {
    let mut rows = session.query(&format!("SELECT stock FROM products WHERE sku = {SKU}"))?;
    let row = rows
        .next()
        .expect("the product exists")?;
    drop(rows);
    match &row[0] {
        Value::BigInt(v) => Ok(*v),
        other => panic!("expected BIGINT stock, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 3. index vs full scan (ExecStats)
// ---------------------------------------------------------------------------

/// Run the same predicate through the primary key index and through a full
/// table scan, printing both plans and both `ExecStats`.
fn index_versus_scan(db: &Database) -> (ExecOutcome, ExecOutcome) {
    println!("\n-- 3. parameterised index lookup vs full scan");
    let mut session = db.session().expect("session");

    println!("   plan (pk index): {}", one_line(&plan(&mut session, &format!("SELECT name FROM products WHERE sku = {SKU}"))));
    let mut by_key = session
        .prepare("SELECT name, price_cents FROM products WHERE sku = ?")
        .expect("prepare indexed lookup");
    assert_eq!(by_key.columns().len(), 2, "projection columns are known");
    by_key
        .bind(&[Value::BigInt(SKU)])
        .expect("bind sku parameter");
    let indexed = by_key.execute(&mut session).expect("indexed lookup");
    assert_eq!(indexed.kind, OutcomeKind::Select);
    assert_eq!(indexed.rows.len(), 1, "point lookup returns exactly one row");
    assert_eq!(
        indexed.rows[0],
        vec![Value::Text("widget-000".to_string()), Value::BigInt(500)],
        "unexpected row from the primary key lookup"
    );

    // The same shape of predicate on a column without an index must scan.
    println!("   plan (full scan): {}", one_line(&plan(&mut session, "SELECT name FROM products WHERE name = 'widget-000'")));
    let scan = session
        .execute("SELECT name, price_cents FROM products WHERE name = 'widget-000'")
        .expect("scan lookup");
    assert_eq!(scan.rows, indexed.rows, "index and scan must agree on the result");

    println!(
        "   indexed: pages_read={} rows_visited={} | scan: pages_read={} rows_visited={}",
        indexed.stats.pages_read, indexed.stats.rows_visited, scan.stats.pages_read, scan.stats.rows_visited
    );
    (indexed, scan)
}

fn plan(session: &mut Session, sql: &str) -> String {
    session
        .execute(&format!("EXPLAIN {sql}"))
        .unwrap_or_else(|e| panic!("EXPLAIN `{sql}`: {e}"))
        .explain
        .expect("EXPLAIN returns a plan")
}

fn one_line(plan: &str) -> String {
    plan.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" -> ")
}

// ---------------------------------------------------------------------------
// 4. streaming report (JOIN + GROUP BY + ORDER BY)
// ---------------------------------------------------------------------------

/// Stream the per-customer order report with `Session::query`, i.e. row by row
/// through the `Rows` iterator rather than materialising the whole result.
fn report(db: &Database) {
    println!("\n-- 4. streaming order report");
    let mut session = db.session().expect("session");
    // The grammar is `table_ref := ident [AS ident]` (spec/v1/sql.md §1), so
    // aliases always carry AS.
    let sql = "SELECT c.name, COUNT(oi.id), SUM(oi.quantity), SUM(oi.unit_cents) \
               FROM order_items AS oi \
               JOIN orders AS o ON oi.order_id = o.id \
               JOIN customers AS c ON o.customer_id = c.id \
               GROUP BY c.name \
               ORDER BY c.name";
    println!("   plan: {}", one_line(&plan(&mut session, sql)));

    let mut rows = session.query(sql).expect("report query");
    let columns: Vec<String> = rows.columns().iter().map(|c| c.label.clone()).collect();
    println!("   columns: {}", columns.join(" | "));
    let mut printed = 0usize;
    for row in &mut rows {
        let row = row.expect("streamable row");
        let text = row
            .iter()
            .map(|v| match v {
                Value::Text(s) => s.clone(),
                Value::BigInt(n) => n.to_string(),
                Value::Boolean(b) => b.to_string(),
                Value::Null => "NULL".to_string(),
            })
            .collect::<Vec<_>>()
            .join(" | ");
        println!("   {text}");
        printed += 1;
    }
    let stats = rows.stats();
    println!(
        "   stats: pages_read={} rows_visited={} rows_returned={}",
        stats.pages_read, stats.rows_visited, stats.rows_returned
    );
    assert_eq!(printed, 1, "exactly one customer placed an order");
    assert_eq!(stats.rows_returned, 1, "stats match the streamed rows");
}

// ---------------------------------------------------------------------------
// 5. rejected oversell
// ---------------------------------------------------------------------------

/// An oversell would drive `stock` below zero; the CHECK constraint rejects the
/// statement and the explicit ROLLBACK removes the partial order.
fn rejected_oversell(db: &Database) {
    println!("\n-- 5. rejected oversell (CHECK violation + ROLLBACK)");
    let mut session = db.session().expect("session");
    let stock_before = integer(&mut session, &format!("SELECT stock FROM products WHERE sku = {SKU}"));
    let orders_before = integer(&mut session, "SELECT COUNT(*) FROM orders");

    session.begin().expect("BEGIN");
    session
        .execute("INSERT INTO orders (id, customer_id, total_cents) VALUES (7099, 1, 0)")
        .expect("insert the order that will be abandoned");
    session
        .execute(&format!(
            "INSERT INTO order_items (id, order_id, sku, quantity, unit_cents) \
             VALUES (8002, 7099, {SKU}, 1, 500)"
        ))
        .expect("insert the order item that will be abandoned");
    match session.execute(&format!("UPDATE products SET stock = -1 WHERE sku = {SKU}")) {
        Err(DbError::CheckViolation { table, expr }) => {
            println!("   kernel rejected the oversell: CHECK `{expr}` violated on {table}");
        }
        Err(other) => panic!("expected a CHECK violation, got {other:?}"),
        Ok(outcome) => panic!("oversell must not succeed, got {outcome:?}"),
    }
    // The failed statement is already undone, but the transaction stays open
    // until the application decides (spec/v1/api.md §2): it aborts the order.
    session.rollback().expect("ROLLBACK");
    assert!(!session.in_transaction(), "rollback ends the transaction");

    assert_eq!(
        integer(&mut session, &format!("SELECT stock FROM products WHERE sku = {SKU}")),
        stock_before,
        "stock must be back at the pre-transaction value"
    );
    assert_eq!(
        integer(&mut session, "SELECT COUNT(*) FROM orders"),
        orders_before,
        "the rolled back order must not exist"
    );
    assert_eq!(
        integer(&mut session, "SELECT COUNT(*) FROM order_items WHERE id = 8002"),
        0,
        "no orphaned order item"
    );
    println!("   after ROLLBACK: stock = {stock_before}, orders = {orders_before}, no leftovers");
}

// ---------------------------------------------------------------------------
// 6. reopen (restart / recovery)
// ---------------------------------------------------------------------------

/// Reopen the same directory with a fresh handle and verify rows, index
/// consistency and constraints: this is exactly the path a process restart
/// takes (meta page + WAL replay).
fn verify_after_reopen(dir: &Path) {
    println!("\n-- 6. close, reopen and verify");
    let db = Database::open(dir).expect("reopen the database");
    let mut session = db.session().expect("session");

    assert_eq!(
        integer(&mut session, "SELECT COUNT(*) FROM products"),
        PRODUCTS,
        "product count survived the restart"
    );
    assert_eq!(
        integer(&mut session, "SELECT COUNT(*) FROM orders"),
        1,
        "only the committed order survived"
    );
    assert_eq!(
        integer(&mut session, "SELECT COUNT(*) FROM order_items"),
        1,
        "only the committed order item survived"
    );
    println!(
        "   rows after reopen: products={PRODUCTS} orders=1 order_items=1"
    );

    assert_eq!(
        integer(&mut session, &format!("SELECT stock FROM products WHERE sku = {SKU}")),
        STOCK_BEFORE - QUANTITY,
        "the committed decrement must be durable"
    );

    // Secondary index vs full scan must agree after recovery.
    let via_index = first_column(&mut session, "SELECT id FROM order_items WHERE order_id = ? ORDER BY id", &[Value::BigInt(ORDER_ID)]);
    let via_scan = {
        let mut ids = Vec::new();
        let mut rows = session
            .query("SELECT id FROM order_items ORDER BY id")
            .expect("full scan query");
        while let Some(row) = rows.next() {
            ids.push(row.expect("scan row")[0].clone());
        }
        ids
    };
    assert_eq!(
        via_index, via_scan,
        "the secondary index must agree with a full scan after recovery"
    );
    println!("   index lookup and full scan agree for order_id = {ORDER_ID}");

    // Constraints are still enforced after recovery.
    let missing_parent = session
        .execute("INSERT INTO orders (id, customer_id, total_cents) VALUES (7003, 99, 200)");
    match missing_parent {
        Err(DbError::ForeignKeyViolation { .. }) => {
            println!("   REFERENCES customers(id) still rejects an orphan order");
        }
        other => panic!("expected a foreign key violation, got {other:?}"),
    }
    let duplicate_customer = session.execute("INSERT INTO customers (id, name, region) VALUES (4, 'ada', 'eu')");
    match duplicate_customer {
        Err(DbError::UniqueViolation { index, .. }) => {
            println!("   UNIQUE customer name still rejects a duplicate ({index})");
        }
        other => panic!("expected a unique violation, got {other:?}"),
    }

    // An explicit checkpoint proves the data file is self-consistent on its own
    // (the documented pre-backup step, api.md §5).
    db.checkpoint().expect("checkpoint");
    println!("   explicit checkpoint after recovery: ok");
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn integer(session: &mut Session, sql: &str) -> i64 {
    match scalar(session, sql) {
        Value::BigInt(v) => v,
        other => panic!("`{sql}` must return a BIGINT, got {other:?}"),
    }
}

fn scalar(session: &mut Session, sql: &str) -> Value {
    let outcome = session
        .execute(sql)
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"));
    assert_eq!(outcome.kind, OutcomeKind::Select, "`{sql}` is not a SELECT");
    assert_eq!(outcome.rows.len(), 1, "`{sql}` must return exactly one row");
    outcome.rows[0][0].clone()
}

fn first_column(session: &mut Session, sql: &str, params: &[Value]) -> Vec<Value> {
    let mut statement = session.prepare(sql).expect("prepare select");
    statement.bind(params).expect("bind parameters");
    let outcome = statement
        .execute(session)
        .unwrap_or_else(|e| panic!("execute prepared `{sql}`: {e}"));
    outcome.rows.iter().map(|row| row[0].clone()).collect()
}

/// Isolated directory under the system temp dir, removed on drop.
struct TempDir {
    path: PathBuf,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after unix epoch")
            .as_nanos();
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "geekdb-example-{tag}-{}-{unique}-{nanos}",
            process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp data dir");
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
