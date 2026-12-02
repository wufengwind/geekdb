use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use geekdb::v1::{Config, Database, OutcomeKind};
use geekdb::{DbError, Row, Value};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-executor-{}-{}-{label}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test directory");
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn int(value: i64) -> Value {
    Value::BigInt(value)
}

fn text(value: &str) -> Value {
    Value::Text(value.to_string())
}

fn boolean(value: bool) -> Value {
    Value::Boolean(value)
}

fn rows(database: &Database, sql: &str) -> Vec<Row> {
    let mut session = database.session().expect("query session");
    session.execute(sql).expect("query must succeed").rows
}

#[test]
fn crud_expressions_projection_and_prepared_reuse_use_the_real_database() {
    let dir = TempDir::new("crud");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");

    session
        .execute(
            "CREATE TABLE items (\
             id BIGINT PRIMARY KEY, name TEXT NOT NULL, qty BIGINT, active BOOLEAN)",
        )
        .expect("create items");
    let inserted = session
        .execute(
            "INSERT INTO items (id, name, qty, active) VALUES \
             (1, 'one', 2, TRUE), (2, 'two', 5, FALSE), (3, 'three', NULL, TRUE)",
        )
        .expect("multi-row insert");
    assert_eq!(inserted.kind, OutcomeKind::Insert);
    assert_eq!(inserted.affected, 3);

    let projected = session
        .execute(
            "SELECT id, name, qty * 2 + 1 AS calculated FROM items \
             WHERE id >= 2 ORDER BY id DESC",
        )
        .expect("project arithmetic expressions");
    assert_eq!(
        projected
            .columns
            .iter()
            .map(|column| column.label.as_str())
            .collect::<Vec<_>>(),
        ["id", "name", "calculated"]
    );
    assert_eq!(
        projected.rows,
        vec![
            vec![int(3), text("three"), Value::Null],
            vec![int(2), text("two"), int(11)],
        ]
    );

    let updated = session
        .execute("UPDATE items SET qty = qty + 1 WHERE id <= 2")
        .expect("update from pre-update rows");
    assert_eq!(updated.kind, OutcomeKind::Update);
    assert_eq!(updated.affected, 2);
    let deleted = session
        .execute("DELETE FROM items WHERE active = TRUE AND id = 3")
        .expect("delete with three-valued predicate");
    assert_eq!(deleted.kind, OutcomeKind::Delete);
    assert_eq!(deleted.affected, 1);

    session
        .execute("CREATE INDEX items_name_idx ON items(name)")
        .expect("build a secondary index over existing rows");
    let secondary = session
        .execute("SELECT id, qty FROM items WHERE name = 'two'")
        .expect("secondary-index lookup and row lookup");
    assert_eq!(secondary.rows, vec![vec![int(2), int(6)]]);
    assert!(secondary.stats.pages_read > 0);

    let mut prepared = session
        .prepare("SELECT id, qty + ? AS total FROM items WHERE id = ?")
        .expect("prepare parameterized expression");
    assert_eq!(prepared.param_count(), 2);
    assert_eq!(prepared.columns()[1].label, "total");
    assert_eq!(
        prepared.bind(&[int(10)]).unwrap_err(),
        DbError::ParameterCount { expected: 2, found: 1 }
    );

    prepared.bind(&[int(10), int(1)]).expect("first bind");
    assert_eq!(
        prepared.execute(&mut session).expect("first execute").rows,
        vec![vec![int(1), int(13)]]
    );
    prepared.bind(&[int(20), int(2)]).expect("second bind");
    {
        let mut stream = prepared.query(&mut session).expect("second execute streams");
        assert_eq!(stream.next().transpose().expect("row"), Some(vec![int(2), int(26)]));
        assert_eq!(stream.next().transpose().expect("end"), None);
        assert_eq!(stream.stats().rows_returned, 1);
    }

    drop(prepared);
    drop(session);
    drop(database);

    let database = Database::open(dir.path()).expect("recover committed rows");
    assert_eq!(
        rows(
            &database,
            "SELECT id, name, qty, active FROM items ORDER BY id",
        ),
        vec![
            vec![int(1), text("one"), int(3), boolean(true)],
            vec![int(2), text("two"), int(6), boolean(false)],
        ]
    );
    assert_eq!(
        rows(&database, "SELECT id FROM items WHERE name = 'two'"),
        vec![vec![int(2)]],
        "secondary index must survive WAL recovery"
    );
}

#[test]
fn inner_left_and_three_table_joins_preserve_outer_null_semantics() {
    let dir = TempDir::new("joins");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE dept (id BIGINT PRIMARY KEY, dname TEXT); \
             CREATE TABLE emp (id BIGINT PRIMARY KEY, ename TEXT, dept_id BIGINT, mgr_id BIGINT); \
             CREATE TABLE proj (id BIGINT PRIMARY KEY, pname TEXT, dept_id BIGINT); \
             INSERT INTO dept VALUES (1, 'eng'), (2, 'ops'), (3, 'empty'); \
             INSERT INTO emp VALUES \
               (10, 'ann', 1, NULL), (11, 'bob', 1, 10), \
               (12, 'cat', 2, 10), (13, 'dan', NULL, NULL), (14, 'eve', 3, 10); \
             INSERT INTO proj VALUES (100, 'alpha', 1), (101, 'beta', 2);",
        )
        .expect("join fixture");

    let joined = session
        .execute(
            "SELECT e.id, e.ename, d.dname, p.pname FROM emp AS e \
             INNER JOIN dept AS d ON e.dept_id = d.id \
             LEFT JOIN proj AS p ON p.dept_id = d.id ORDER BY e.id, p.id",
        )
        .expect("three-table join");
    assert_eq!(
        joined.rows,
        vec![
            vec![int(10), text("ann"), text("eng"), text("alpha")],
            vec![int(11), text("bob"), text("eng"), text("alpha")],
            vec![int(12), text("cat"), text("ops"), text("beta")],
            vec![int(14), text("eve"), text("empty"), Value::Null],
        ]
    );

    let on_predicate = session
        .execute(
            "SELECT e.id, p.pname FROM emp AS e \
             INNER JOIN dept AS d ON e.dept_id = d.id \
             LEFT JOIN proj AS p ON p.dept_id = d.id AND p.pname = 'beta' \
             ORDER BY e.id",
        )
        .expect("LEFT JOIN ON predicate");
    assert_eq!(
        on_predicate.rows,
        vec![
            vec![int(10), Value::Null],
            vec![int(11), Value::Null],
            vec![int(12), text("beta")],
            vec![int(14), Value::Null],
        ]
    );

    let where_predicate = session
        .execute(
            "SELECT e.id, p.pname FROM emp AS e \
             INNER JOIN dept AS d ON e.dept_id = d.id \
             LEFT JOIN proj AS p ON p.dept_id = d.id \
             WHERE p.pname = 'beta' ORDER BY e.id",
        )
        .expect("WHERE is applied after LEFT JOIN");
    assert_eq!(where_predicate.rows, vec![vec![int(12), text("beta")]]);

    assert_eq!(
        session.execute("SELECT id FROM emp AS e JOIN dept AS d ON e.dept_id = d.id"),
        Err(DbError::AmbiguousColumn("id".into()))
    );
}

#[test]
fn failed_statement_rolls_back_only_that_statement_and_keeps_transaction() {
    let dir = TempDir::new("atomicity");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute("CREATE TABLE kv (id BIGINT PRIMARY KEY, v BIGINT CHECK (v > 0))")
        .expect("create table");
    session.begin().expect("begin");
    session
        .execute("INSERT INTO kv VALUES (1, 10)")
        .expect("first statement in transaction");

    assert!(matches!(
        session.execute("INSERT INTO kv VALUES (2, 20), (3, 30), (1, 99)"),
        Err(DbError::PrimaryKeyViolation { .. })
    ));
    assert!(session.in_transaction(), "constraint error must not end transaction");
    assert_eq!(
        session.execute("SELECT id, v FROM kv ORDER BY id").unwrap().rows,
        vec![vec![int(1), int(10)]]
    );

    assert_eq!(
        session.execute("UPDATE kv SET v = v / 0 WHERE id = 1"),
        Err(DbError::DivisionByZero)
    );
    assert!(session.in_transaction());
    session
        .execute("INSERT INTO kv VALUES (2, 20)")
        .expect("transaction remains usable");
    session.commit().expect("commit");
    assert_eq!(
        rows(&database, "SELECT id, v FROM kv ORDER BY id"),
        vec![vec![int(1), int(10)], vec![int(2), int(20)]]
    );

    session.begin().expect("second transaction");
    session
        .execute("CREATE TABLE transient (id BIGINT PRIMARY KEY)")
        .expect("transactional DDL");
    session
        .execute("INSERT INTO transient VALUES (1)")
        .expect("write transient table");
    session.rollback().expect("rollback DDL and rows");
    assert_eq!(
        session.execute("SELECT * FROM transient"),
        Err(DbError::UnknownTable("transient".into()))
    );
}

#[test]
fn foreign_keys_and_primary_key_moves_preserve_statement_atomicity() {
    let dir = TempDir::new("foreign-keys");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE parent (id BIGINT PRIMARY KEY); \
             CREATE TABLE child (id BIGINT PRIMARY KEY, parent_id BIGINT REFERENCES parent(id)); \
             INSERT INTO parent VALUES (1), (2); \
             INSERT INTO child VALUES (10, 1);",
        )
        .expect("foreign-key fixture");

    session.begin().expect("begin");
    assert!(matches!(
        session.execute("DELETE FROM parent"),
        Err(DbError::ForeignKeyViolation { .. })
    ));
    assert!(session.in_transaction());
    assert_eq!(
        session.execute("SELECT id FROM parent ORDER BY id").unwrap().rows,
        vec![vec![int(1)], vec![int(2)]],
        "a later FK violation must roll back earlier deletes in the statement"
    );

    session
        .execute("UPDATE parent SET id = 3 WHERE id = 2")
        .expect("move an unreferenced primary key");
    session
        .execute("DELETE FROM child WHERE id = 10")
        .expect("remove the referencing row");
    session
        .execute("DELETE FROM parent")
        .expect("parents can be deleted after the child");
    session.commit().expect("commit");
    assert!(rows(&database, "SELECT id FROM parent").is_empty());
    assert!(rows(&database, "SELECT id FROM child").is_empty());
}

#[test]
fn dropping_a_stream_releases_the_shared_latch_without_materializing_results() {
    let dir = TempDir::new("streaming");
    let database = Database::open_with_config(
        dir.path(),
        Config {
            lock_timeout: Duration::from_millis(100),
            ..Config::default()
        },
    )
    .expect("open database");
    let mut writer = database.session().expect("writer");
    writer
        .execute("CREATE TABLE events (id BIGINT PRIMARY KEY, payload TEXT)")
        .expect("create events");
    let values = (1..=200)
        .map(|id| format!("({id}, 'payload-{id}')"))
        .collect::<Vec<_>>()
        .join(",");
    writer
        .execute(&format!("INSERT INTO events VALUES {values}"))
        .expect("insert events");

    let mut reader = database.session().expect("reader");
    {
        let mut stream = reader.query("SELECT id, payload FROM events").expect("stream");
        assert_eq!(stream.columns()[0].label, "id");
        assert!(stream.next().transpose().expect("first row").is_some());
        assert_eq!(stream.stats().rows_returned, 1);

        assert_eq!(
            writer.execute("UPDATE events SET payload = 'blocked' WHERE id = 1"),
            Err(DbError::LockTimeout),
            "an active stream must retain its snapshot latch"
        );
    }

    writer
        .execute("UPDATE events SET payload = 'released' WHERE id = 1")
        .expect("dropping Rows releases the latch");
    assert_eq!(
        writer
            .execute("SELECT payload FROM events WHERE id = 1")
            .unwrap()
            .rows,
        vec![vec![text("released")]]
    );
}

#[test]
fn check_constraints_keep_nested_expression_precedence() {
    let dir = TempDir::new("check-precedence");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute(
            "CREATE TABLE negated (\
             a BOOLEAN, b BOOLEAN, v BIGINT CHECK (NOT (a AND b)))",
        )
        .expect("create negated CHECK");
    session
        .execute("INSERT INTO negated VALUES (TRUE, FALSE, 1)")
        .expect("NOT (TRUE AND FALSE) is TRUE");
    assert!(matches!(
        session.execute("INSERT INTO negated VALUES (TRUE, TRUE, 2)"),
        Err(DbError::CheckViolation { .. })
    ));
    assert_eq!(
        rows(&database, "SELECT v FROM negated"),
        vec![vec![int(1)]]
    );

    session
        .execute(
            "CREATE TABLE grouped (\
             a BOOLEAN, b BOOLEAN, c BOOLEAN, v BIGINT CHECK ((a OR b) AND c))",
        )
        .expect("create grouped CHECK");
    assert!(matches!(
        session.execute("INSERT INTO grouped VALUES (TRUE, FALSE, FALSE, 1)"),
        Err(DbError::CheckViolation { .. })
    ));
    session
        .execute("INSERT INTO grouped VALUES (TRUE, FALSE, TRUE, 2)")
        .expect("(TRUE OR FALSE) AND TRUE is TRUE");
    assert_eq!(rows(&database, "SELECT v FROM grouped"), vec![vec![int(2)]]);
}

#[test]
fn binding_never_observes_uncommitted_ddl_and_prepared_slots_are_revalidated() {
    let dir = TempDir::new("schema-latch");
    let database = Database::open_with_config(
        dir.path(),
        Config {
            lock_timeout: Duration::from_millis(50),
            ..Config::default()
        },
    )
    .expect("open database");
    let mut writer = database.session().expect("writer");
    writer
        .execute_script("CREATE TABLE t (a BIGINT PRIMARY KEY); INSERT INTO t VALUES (42)")
        .expect("committed schema fixture");
    let mut reader = database.session().expect("reader");
    let mut prepared = reader.prepare("SELECT a FROM t").expect("prepare committed schema");

    writer.begin().expect("begin DDL transaction");
    writer
        .execute("DROP TABLE t")
        .and_then(|_| writer.execute("CREATE TABLE t (b TEXT PRIMARY KEY)"))
        .expect("uncommitted replacement schema");
    assert_eq!(reader.execute("SELECT a FROM t"), Err(DbError::LockTimeout));
    assert_eq!(reader.prepare("SELECT b FROM t").err(), Some(DbError::LockTimeout));

    writer.rollback().expect("rollback replacement");
    assert_eq!(
        prepared.execute(&mut reader).expect("old prepared statement").rows,
        vec![vec![int(42)]]
    );

    writer.begin().expect("commit replacement");
    writer
        .execute("DROP TABLE t")
        .and_then(|_| writer.execute("CREATE TABLE t (b TEXT PRIMARY KEY)"))
        .expect("replacement schema");
    writer
        .execute("INSERT INTO t VALUES ('new')")
        .expect("populate replacement");
    writer.commit().expect("commit replacement");
    assert_eq!(
        prepared.execute(&mut reader).unwrap_err(),
        DbError::UnknownColumn("a".into()),
        "a prepared statement must not reuse stale slots after DDL"
    );
    assert_eq!(
        reader.execute("SELECT b FROM t").unwrap().rows,
        vec![vec![text("new")]]
    );
}

#[test]
fn nonunique_text_index_distinguishes_escaped_nul_suffixes() {
    let dir = TempDir::new("text-index-prefix");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute("CREATE TABLE t (id BIGINT PRIMARY KEY, v TEXT)")
        .expect("create table");
    session
        .execute("INSERT INTO t VALUES (1, 'a'), (2, 'a'), (3, 'a\0b')")
        .expect("insert text with an escaped NUL");
    session
        .execute("CREATE INDEX t_v ON t(v)")
        .expect("create non-unique text index");
    assert_eq!(
        session
            .execute("SELECT id FROM t WHERE v = 'a' ORDER BY id")
            .expect("exact text lookup")
            .rows,
        vec![vec![int(1)], vec![int(2)]]
    );
    assert_eq!(
        session
            .execute("SELECT id FROM t WHERE v = 'a\0b'")
            .expect("embedded-NUL lookup")
            .rows,
        vec![vec![int(3)]]
    );
}

#[test]
fn parameter_type_errors_do_not_depend_on_rows_or_indexes() {
    let dir = TempDir::new("parameter-types");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute("CREATE TABLE t (id BIGINT PRIMARY KEY, v BIGINT)")
        .expect("create empty table");

    let mut query = session.prepare("SELECT id FROM t WHERE v = ?").unwrap();
    query.bind(&[text("wrong")]).unwrap();
    assert_eq!(
        query.execute(&mut session).unwrap_err(),
        DbError::TypeMismatch {
            expected: geekdb::DataType::BigInt,
            found: geekdb::DataType::Text,
        }
    );
    session.execute("CREATE INDEX t_v ON t(v)").unwrap();
    assert_eq!(
        query.execute(&mut session).unwrap_err(),
        DbError::TypeMismatch {
            expected: geekdb::DataType::BigInt,
            found: geekdb::DataType::Text,
        },
        "adding an index must not change parameter error behavior"
    );

    let mut update = session.prepare("UPDATE t SET v = ? WHERE FALSE").unwrap();
    update.bind(&[text("wrong")]).unwrap();
    assert_eq!(
        update.execute(&mut session).unwrap_err(),
        DbError::TypeMismatch {
            expected: geekdb::DataType::BigInt,
            found: geekdb::DataType::Text,
        }
    );
    assert!(!session.in_transaction());
}

#[test]
fn aggregates_and_non_correlated_subqueries_share_streaming_execution() {
    let dir = TempDir::new("expressions");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE dept (id BIGINT PRIMARY KEY, name TEXT); \
             CREATE TABLE emp (id BIGINT PRIMARY KEY, dept_id BIGINT, mgr_id BIGINT); \
             INSERT INTO dept VALUES (1, 'eng'), (2, 'ops'), (3, 'empty'); \
             INSERT INTO emp VALUES (10, 1, NULL), (11, 1, 10), (12, 2, 10), (13, NULL, NULL);",
        )
        .expect("aggregate fixture");

    let aggregate = session
        .execute(
            "SELECT d.name, COUNT(e.id), SUM(e.id), AVG(e.id), MIN(e.id), MAX(e.id) \
             FROM dept AS d LEFT JOIN emp AS e ON d.id = e.dept_id \
             GROUP BY d.name HAVING COUNT(e.id) >= 0 ORDER BY d.name",
        )
        .expect("LEFT JOIN and aggregate");
    assert_eq!(
        aggregate.rows,
        vec![
            vec![text("empty"), int(0), Value::Null, Value::Null, Value::Null, Value::Null],
            vec![text("eng"), int(2), int(21), int(10), int(10), int(11)],
            vec![text("ops"), int(1), int(12), int(12), int(12), int(12)],
        ]
    );

    let empty = session
        .execute("SELECT COUNT(*), SUM(id), AVG(id), MIN(id), MAX(id) FROM emp WHERE FALSE")
        .expect("global aggregate over an empty input");
    assert_eq!(
        empty.rows,
        vec![vec![int(0), Value::Null, Value::Null, Value::Null, Value::Null]]
    );
    assert_eq!(
        session
            .execute("SELECT COUNT(DISTINCT mgr_id) FROM emp")
            .unwrap()
            .rows,
        vec![vec![int(1)]]
    );

    let subquery = session
        .execute(
            "SELECT id, (SELECT MAX(id) FROM emp) FROM emp \
             WHERE id IN (SELECT mgr_id FROM emp WHERE mgr_id IS NOT NULL) ORDER BY id",
        )
        .expect("scalar and IN subqueries");
    assert_eq!(
        subquery.rows,
        vec![vec![int(10), int(13)]]
    );

    assert_eq!(
        session
            .execute("SELECT id FROM emp AS e WHERE EXISTS (SELECT id FROM dept AS d WHERE d.id = e.id)")
            .unwrap_err(),
        DbError::Unsupported("correlated subquery".into())
    );
}
