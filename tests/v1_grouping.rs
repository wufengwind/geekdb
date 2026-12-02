use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::{Config, Database};
use geekdb::{DataType, DbError, Row, Value};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-grouping-{}-{}-{label}",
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

fn query(database: &Database, sql: &str) -> Vec<Row> {
    database
        .session()
        .expect("query session")
        .execute(sql)
        .unwrap_or_else(|error| panic!("query failed: {sql}: {error}"))
        .rows
}

#[test]
fn aggregate_null_empty_set_and_result_types_follow_the_contract() {
    let dir = TempDir::new("aggregate-basics");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE numbers (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO numbers VALUES (1, 1), (2, 2), (3, NULL), (4, -3), (5, -2); \
             CREATE TABLE all_null (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO all_null VALUES (1, NULL), (2, NULL), (3, NULL); \
             CREATE TABLE empty_numbers (id BIGINT PRIMARY KEY, v BIGINT);",
        )
        .expect("aggregate fixtures");

    let outcome = session
        .execute(
            "SELECT COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v), \
             COUNT(DISTINCT v), SUM(DISTINCT v), AVG(DISTINCT v) FROM numbers",
        )
        .expect("five aggregates and aggregate DISTINCT");
    assert_eq!(
        outcome.rows,
        vec![vec![
            int(5),
            int(4),
            int(-2),
            int(0),
            int(-3),
            int(2),
            int(4),
            int(-2),
            int(0),
        ]]
    );
    assert!(
        outcome
            .columns
            .iter()
            .all(|column| column.data_type == Some(DataType::BigInt)),
        "COUNT/SUM/AVG are BIGINT and these MIN/MAX arguments are BIGINT"
    );

    assert_eq!(
        query(
            &database,
            "SELECT COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v) FROM all_null",
        ),
        vec![vec![
            int(3),
            int(0),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]]
    );
    assert_eq!(
        query(
            &database,
            "SELECT COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v) FROM empty_numbers",
        ),
        vec![vec![
            int(0),
            int(0),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]],
        "a global aggregate over an empty input still returns one row"
    );
    assert!(
        query(
            &database,
            "SELECT v, COUNT(*) FROM empty_numbers GROUP BY v",
        )
        .is_empty(),
        "GROUP BY over an empty input returns no groups"
    );

    session
        .execute("CREATE TABLE words (id BIGINT PRIMARY KEY, word TEXT)")
        .expect("create text fixture");
    session
        .execute("INSERT INTO words VALUES (1, 'b'), (2, NULL), (3, 'a')")
        .expect("insert text values");
    let min_max = session
        .execute("SELECT MIN(word), MAX(word) FROM words")
        .expect("MIN/MAX preserve the argument type");
    assert_eq!(min_max.rows, vec![vec![text("a"), text("b")]]);
    assert_eq!(
        min_max
            .columns
            .iter()
            .map(|column| column.data_type)
            .collect::<Vec<_>>(),
        vec![Some(DataType::Text), Some(DataType::Text)]
    );
}

#[test]
fn group_by_groups_nulls_and_having_accepts_only_true() {
    let dir = TempDir::new("group-having");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE measurements (\
             id BIGINT PRIMARY KEY, grp TEXT, v BIGINT); \
             INSERT INTO measurements VALUES \
             (1, NULL, NULL), (2, NULL, 4), (3, 'a', -3), (4, 'a', NULL), \
             (5, 'b', 2), (6, 'b', -2), (7, 'c', NULL);",
        )
        .expect("grouping fixture");

    assert_eq!(
        query(
            &database,
            "SELECT grp, COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v) \
             FROM measurements GROUP BY grp HAVING COUNT(*) >= 2 ORDER BY grp ASC",
        ),
        vec![
            vec![Value::Null, int(2), int(1), int(4), int(4), int(4), int(4)],
            vec![text("a"), int(2), int(1), int(-3), int(-3), int(-3), int(-3)],
            vec![text("b"), int(2), int(2), int(0), int(0), int(-2), int(2)],
        ],
        "both NULL keys form one group and HAVING evaluates per group"
    );
    assert_eq!(
        query(
            &database,
            "SELECT grp, SUM(v) FROM measurements GROUP BY grp \
             HAVING SUM(v) > 0 ORDER BY grp",
        ),
        vec![vec![Value::Null, int(4)]]
    );
    assert_eq!(
        query(
            &database,
            "SELECT grp FROM measurements GROUP BY grp HAVING SUM(v) IS NULL",
        ),
        vec![vec![text("c")]],
        "UNKNOWN HAVING results are filtered rather than treated as TRUE"
    );
}

#[test]
fn having_alone_still_rejects_ungrouped_bare_columns() {
    let dir = TempDir::new("having-validation");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script("CREATE TABLE t (v BIGINT); INSERT INTO t VALUES (1), (2)")
        .expect("fixture");

    assert_eq!(
        session.execute("SELECT v FROM t HAVING TRUE").unwrap_err(),
        DbError::GroupByViolation("v".into()),
        "HAVING creates a global group and cannot return an arbitrary representative row"
    );
    assert_eq!(
        session.execute("SELECT 1 FROM t HAVING TRUE").unwrap().rows,
        vec![vec![int(1)]]
    );
}

#[test]
fn distinct_uses_whole_rows_and_treats_nulls_as_equal() {
    let dir = TempDir::new("distinct");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE pairs (id BIGINT PRIMARY KEY, a BIGINT, b BIGINT); \
             INSERT INTO pairs VALUES \
             (1, NULL, NULL), (2, NULL, NULL), (3, 1, NULL), \
             (4, 1, NULL), (5, 1, 2), (6, 2, 2), (7, 2, 2);",
        )
        .expect("DISTINCT fixture");

    assert_eq!(
        query(
            &database,
            "SELECT DISTINCT a, b FROM pairs ORDER BY a ASC, b ASC",
        ),
        vec![
            vec![Value::Null, Value::Null],
            vec![int(1), Value::Null],
            vec![int(1), int(2)],
            vec![int(2), int(2)],
        ]
    );
    assert_eq!(
        query(
            &database,
            "SELECT COUNT(DISTINCT a), SUM(DISTINCT a), AVG(DISTINCT a), \
             MIN(DISTINCT a), MAX(DISTINCT a), COUNT(DISTINCT b) FROM pairs",
        ),
        vec![vec![int(2), int(3), int(1), int(1), int(2), int(1)]],
        "aggregate DISTINCT ignores NULL and removes duplicate non-NULL values"
    );
}

#[test]
fn order_by_is_multi_column_with_deterministic_null_and_boolean_positions() {
    let dir = TempDir::new("order-by");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE items (\
             id BIGINT PRIMARY KEY, rank BIGINT, flag BOOLEAN, label TEXT, nullable BIGINT); \
             INSERT INTO items VALUES \
             (1, 1, TRUE, 'z', NULL), (2, 2, FALSE, 'a', 5), \
             (3, 3, FALSE, 'b', NULL), (4, 1, TRUE, 'a', -1), \
             (5, 4, FALSE, 'c', 5);",
        )
        .expect("sorting fixture");

    assert_eq!(
        query(
            &database,
            "SELECT id FROM items ORDER BY flag ASC, nullable ASC, rank DESC, label ASC",
        )
        .into_iter()
        .map(|row| row[0].clone())
        .collect::<Vec<_>>(),
        vec![int(3), int(5), int(2), int(1), int(4)],
        "ASC is the default and NULL sorts first"
    );
    assert_eq!(
        query(
            &database,
            "SELECT id FROM items ORDER BY flag ASC, nullable DESC, rank DESC",
        )
        .into_iter()
        .map(|row| row[0].clone())
        .collect::<Vec<_>>(),
        vec![int(5), int(2), int(3), int(4), int(1)],
        "DESC reverses each key independently and puts NULL last"
    );
}

#[test]
fn limit_offset_support_parameters_and_reject_invalid_values() {
    let dir = TempDir::new("limit-offset");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE seq (id BIGINT PRIMARY KEY); \
             INSERT INTO seq VALUES (0), (1), (2), (3), (4), (5);",
        )
        .expect("LIMIT fixture");

    assert_eq!(
        query(&database, "SELECT id FROM seq ORDER BY id DESC LIMIT 2 OFFSET 1"),
        vec![vec![int(4)], vec![int(3)]]
    );
    assert!(
        query(&database, "SELECT id FROM seq ORDER BY id LIMIT 0 OFFSET 3").is_empty()
    );
    assert!(
        query(&database, "SELECT id FROM seq ORDER BY id LIMIT 2 OFFSET 99").is_empty()
    );

    let mut prepared = session
        .prepare("SELECT id FROM seq ORDER BY id LIMIT ? OFFSET ?")
        .expect("prepare LIMIT/OFFSET");
    prepared.bind(&[int(2), int(1)]).expect("first bind");
    assert_eq!(
        prepared.execute(&mut session).expect("first execution").rows,
        vec![vec![int(1)], vec![int(2)]]
    );
    prepared.bind(&[int(1), int(5)]).expect("second bind");
    assert_eq!(
        prepared.execute(&mut session).expect("second execution").rows,
        vec![vec![int(5)]]
    );
    prepared.bind(&[Value::Null, int(0)]).expect("NULL bind");
    assert!(matches!(
        prepared.execute(&mut session),
        Err(DbError::InvalidOperation(_))
    ));
    prepared.bind(&[text("1"), int(0)]).expect("TEXT bind");
    assert!(matches!(
        prepared.execute(&mut session),
        Err(DbError::InvalidOperation(_))
    ));
    prepared.bind(&[int(-1), int(0)]).expect("negative bind");
    assert!(matches!(
        prepared.execute(&mut session),
        Err(DbError::InvalidOperation(_))
    ));

    for sql in [
        "SELECT id FROM seq LIMIT -1",
        "SELECT id FROM seq LIMIT NULL",
        "SELECT id FROM seq LIMIT '1'",
        "SELECT id FROM seq LIMIT 1 OFFSET -1",
        "SELECT id FROM seq LIMIT 1 OFFSET NULL",
    ] {
        assert!(
            matches!(session.execute(sql), Err(DbError::InvalidOperation(_))),
            "expected InvalidOperation for {sql}"
        );
    }
    assert!(matches!(
        session.execute("SELECT id FROM seq LIMIT 9223372036854775807 + 1"),
        Err(DbError::NumericOverflow(_))
    ));
    assert_eq!(
        session.execute("SELECT id FROM seq LIMIT 1 / 0").unwrap_err(),
        DbError::DivisionByZero
    );
    assert!(matches!(
        session.execute("SELECT id FROM seq OFFSET 1"),
        Err(DbError::Syntax(_))
    ));
}

#[test]
fn sum_overflow_is_an_error_and_the_session_remains_usable() {
    let dir = TempDir::new("sum-overflow");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    session
        .execute_script(
            "CREATE TABLE totals (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO totals VALUES (1, 9223372036854775807), (2, 1);",
        )
        .expect("overflow fixture");

    for sql in ["SELECT SUM(v) FROM totals", "SELECT AVG(v) FROM totals"] {
        assert!(
            matches!(session.execute(sql), Err(DbError::NumericOverflow(_))),
            "expected NumericOverflow for {sql}"
        );
    }
    assert_eq!(
        session.execute("SELECT COUNT(*) FROM totals").unwrap().rows,
        vec![vec![int(2)]]
    );
    session
        .execute("INSERT INTO totals VALUES (3, -1)")
        .expect("an aggregate error does not poison later statements");
}

fn assert_workspace_limit(result: geekdb::Result<geekdb::v1::ExecOutcome>, sql: &str) {
    match result {
        Err(DbError::ResourceLimit(message)) => {
            assert!(
                message.contains("query workspace") && message.contains("1048576"),
                "error should identify the deterministic 1 MiB query budget: {message}"
            );
        }
        Err(other) => panic!("expected ResourceLimit for {sql}, got {other}"),
        Ok(_) => panic!("expected {sql} to exceed the query workspace"),
    }
}

#[test]
fn blocking_result_operators_have_a_bounded_recoverable_workspace() {
    let dir = TempDir::new("workspace-limit");
    let database = Database::open_with_config(
        dir.path(),
        Config {
            buffer_pool_bytes: 1024 * 1024,
            wal_checkpoint_threshold_bytes: 0,
            ..Config::default()
        },
    )
    .expect("open database with a 1 MiB query workspace");
    let mut session = database.session().expect("session");
    session
        .execute("CREATE TABLE work (id BIGINT PRIMARY KEY, grp BIGINT, payload TEXT)")
        .expect("create resource fixture");

    // Auto-committed batches keep the transaction working set below the page-pool
    // limit while producing more than 1 MiB of distinct query intermediate data.
    for start in (0..2500).step_by(50) {
        let values = (start..start + 50)
            .map(|id| {
                let payload = format!("{id:04}-{}", "x".repeat(700));
                format!("({id}, {id}, '{payload}')")
            })
            .collect::<Vec<_>>()
            .join(",");
        session
            .execute(&format!("INSERT INTO work VALUES {values}"))
            .expect("insert bounded batch");
    }

    for sql in [
        "SELECT payload FROM work ORDER BY payload",
        "SELECT DISTINCT payload FROM work",
        "SELECT grp, COUNT(*) FROM work GROUP BY grp",
        "SELECT COUNT(DISTINCT payload) FROM work",
    ] {
        assert_workspace_limit(session.execute(sql), sql);
        assert_eq!(
            session.execute("SELECT COUNT(*) FROM work").unwrap().rows,
            vec![vec![int(2500)]],
            "a read-side workspace error must leave the session usable"
        );
    }

    let limited = session
        .execute("SELECT id, payload FROM work ORDER BY payload LIMIT 2 OFFSET 1")
        .expect("ORDER BY + LIMIT/OFFSET retains only LIMIT + OFFSET rows");
    assert_eq!(
        limited.rows,
        vec![
            vec![int(1), text(&format!("0001-{}", "x".repeat(700)))],
            vec![int(2), text(&format!("0002-{}", "x".repeat(700)))],
        ]
    );
}
