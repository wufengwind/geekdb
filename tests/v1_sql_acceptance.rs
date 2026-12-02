use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::{Database, OutcomeKind};
use geekdb::{DataType, DbError, Row, Value};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-sql-acceptance-{}-{}-{label}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp directory");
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
    database
        .session()
        .expect("query session")
        .execute(sql)
        .unwrap_or_else(|error| panic!("query failed: {sql}: {error}"))
        .rows
}

fn explain(database: &Database, sql: &str) -> String {
    let mut session = database.session().expect("EXPLAIN session");
    let outcome = session
        .execute(&format!("EXPLAIN {sql}"))
        .expect("EXPLAIN must succeed");
    assert_eq!(outcome.kind, OutcomeKind::Explain);
    assert!(outcome.rows.is_empty());
    outcome.explain.expect("EXPLAIN text")
}

fn script(session: &mut geekdb::v1::Session, sql: &str) {
    session
        .execute_script(sql)
        .unwrap_or_else(|error| panic!("script failed: {sql}: {error}"));
}

#[test]
fn r07_schema_constraints_and_atomic_rollback() {
    let dir = TempDir::new("r07");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    script(
        &mut session,
        "CREATE TABLE parents (id BIGINT PRIMARY KEY); \
         CREATE TABLE children (\
           id BIGINT PRIMARY KEY, \
           parent_id BIGINT REFERENCES parents(id), \
           code TEXT UNIQUE, \
           amount BIGINT NOT NULL CHECK (amount > 0), \
           active BOOLEAN, \
           note TEXT, \
           maybe BIGINT CHECK (maybe >= 0)); \
         CREATE INDEX children_amount ON children(amount); \
         INSERT INTO parents VALUES (1), (2); \
         INSERT INTO children VALUES \
           (10, 1, 'a', 5, TRUE, NULL, NULL), \
           (11, 2, 'b', 6, FALSE, 'x', 0), \
           (12, NULL, NULL, 7, NULL, 'y', NULL);",
    );

    assert_eq!(
        rows(&database, "SELECT id, amount, active FROM children ORDER BY id"),
        vec![
            vec![int(10), int(5), boolean(true)],
            vec![int(11), int(6), boolean(false)],
            vec![int(12), int(7), Value::Null],
        ]
    );

    assert!(matches!(
        session.execute("INSERT INTO children VALUES (10, 1, NULL, 5, TRUE, NULL, NULL)"),
        Err(DbError::PrimaryKeyViolation { .. })
    ));
    assert!(matches!(
        session.execute("INSERT INTO children VALUES (13, 1, 'a', 5, TRUE, NULL, NULL)"),
        Err(DbError::UniqueViolation { .. })
    ));
    assert!(matches!(
        session.execute("INSERT INTO children VALUES (14, 1, 'c', NULL, TRUE, NULL, NULL)"),
        Err(DbError::NotNullViolation { .. })
    ));
    assert!(matches!(
        session.execute("INSERT INTO children VALUES (15, 1, 'd', 0, TRUE, NULL, NULL)"),
        Err(DbError::CheckViolation { .. })
    ));
    assert!(matches!(
        session.execute("INSERT INTO children VALUES (16, 1, 'e', 5, TRUE, NULL, -1)"),
        Err(DbError::CheckViolation { .. })
    ));
    assert!(matches!(
        session.execute("INSERT INTO children VALUES (17, 99, 'f', 5, TRUE, NULL, NULL)"),
        Err(DbError::ForeignKeyViolation { .. })
    ));
    assert!(matches!(
        session.execute("DELETE FROM parents WHERE id = 1"),
        Err(DbError::ForeignKeyViolation { .. })
    ));
    assert!(matches!(
        session.execute("UPDATE parents SET id = 5 WHERE id = 1"),
        Err(DbError::ForeignKeyViolation { .. })
    ));

    let before = rows(
        &database,
        "SELECT id, parent_id, code, amount FROM children ORDER BY id",
    );
    assert!(matches!(
        session.execute(
            "INSERT INTO children VALUES \
             (20, 1, 'g', 1, TRUE, NULL, NULL), \
             (21, 1, 'h', 2, TRUE, NULL, NULL), \
             (22, 1, 'g', 3, TRUE, NULL, NULL)"
        ),
        Err(DbError::UniqueViolation { .. })
    ));
    assert_eq!(
        rows(
            &database,
            "SELECT id, parent_id, code, amount FROM children ORDER BY id"
        ),
        before,
        "a multi-row statement must roll back every row on a later constraint failure"
    );

    session
        .execute("CREATE UNIQUE INDEX children_note_u ON children(note)")
        .expect("unique index over nullable notes");
    session
        .execute("INSERT INTO children VALUES (23, 1, 'i', 5, TRUE, NULL, NULL)")
        .expect("multiple NULLs are allowed by UNIQUE");
    session
        .execute("DROP INDEX children_note_u")
        .expect("drop index");
    session
        .execute("CREATE TABLE scratch (id BIGINT PRIMARY KEY)")
        .expect("create table");
    session.execute("DROP TABLE scratch").expect("drop table");
    assert_eq!(
        session.execute("SELECT id FROM scratch").unwrap_err(),
        DbError::UnknownTable("scratch".into())
    );

    assert!(matches!(
        session.execute("DROP TABLE parents"),
        Err(DbError::ForeignKeyViolation { .. })
    ));
    session
        .execute("DROP TABLE children")
        .expect("drop child before parent");
    session
        .execute("DROP TABLE parents")
        .expect("drop parent after children are gone");
}

#[test]
fn r08_join_semantics_and_three_table_expected_rows() {
    let dir = TempDir::new("r08");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    script(
        &mut session,
        "CREATE TABLE departments (id BIGINT PRIMARY KEY, name TEXT); \
         CREATE TABLE employees (\
           id BIGINT PRIMARY KEY, name TEXT, department_id BIGINT, mentor_id BIGINT); \
         CREATE TABLE projects (\
           id BIGINT PRIMARY KEY, name TEXT, department_id BIGINT); \
         INSERT INTO departments VALUES (1, 'alpha'), (2, 'beta'), (3, 'gamma'); \
         INSERT INTO employees VALUES \
           (10, 'ann', 1, NULL), (11, 'bob', 1, 10), (12, 'cat', 2, 10), \
           (13, 'dan', NULL, NULL), (14, 'eve', 3, 11), (15, 'fay', 2, NULL); \
         INSERT INTO projects VALUES \
           (100, 'one', 1), (101, 'two', 1), (102, 'three', 2), (103, 'four', NULL);",
    );

    let joined = session
        .execute(
            "SELECT e.id AS employee_id, e.name AS employee_name, \
                    d.name AS department_name, p.name AS project_name \
             FROM employees AS e \
             INNER JOIN departments AS d ON e.department_id = d.id \
             LEFT JOIN projects AS p ON p.department_id = d.id \
             ORDER BY e.id, p.id",
        )
        .expect("three-table left-deep join");
    assert_eq!(
        joined
            .columns
            .iter()
            .map(|column| column.label.as_str())
            .collect::<Vec<_>>(),
        ["employee_id", "employee_name", "department_name", "project_name"]
    );
    assert_eq!(
        joined.rows,
        vec![
            vec![int(10), text("ann"), text("alpha"), text("one")],
            vec![int(10), text("ann"), text("alpha"), text("two")],
            vec![int(11), text("bob"), text("alpha"), text("one")],
            vec![int(11), text("bob"), text("alpha"), text("two")],
            vec![int(12), text("cat"), text("beta"), text("three")],
            vec![int(14), text("eve"), text("gamma"), Value::Null],
            vec![int(15), text("fay"), text("beta"), text("three")],
        ]
    );

    assert_eq!(
        rows(
            &database,
            "SELECT e.id AS employee_id, p.name AS project_name \
             FROM employees AS e \
             INNER JOIN departments AS d ON e.department_id = d.id \
             LEFT JOIN projects AS p ON p.department_id = d.id AND p.name = 'two' \
             ORDER BY e.id",
        ),
        vec![
            vec![int(10), text("two")],
            vec![int(11), text("two")],
            vec![int(12), Value::Null],
            vec![int(14), Value::Null],
            vec![int(15), Value::Null],
        ]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT e.id AS employee_id, p.name AS project_name \
             FROM employees AS e \
             INNER JOIN departments AS d ON e.department_id = d.id \
             LEFT JOIN projects AS p ON p.department_id = d.id \
             WHERE p.name = 'two' ORDER BY e.id",
        ),
        vec![vec![int(10), text("two")], vec![int(11), text("two")]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT e.id AS employee_id, e.name AS employee_name, d.name AS department_name \
             FROM employees AS e \
             INNER JOIN departments AS d ON e.department_id = d.id \
             WHERE e.id >= 12 AND d.name = 'beta' ORDER BY e.id",
        ),
        vec![
            vec![int(12), text("cat"), text("beta")],
            vec![int(15), text("fay"), text("beta")],
        ]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT e.id AS employee_id, d.name AS department_name \
             FROM employees AS e \
             LEFT JOIN departments AS d ON e.department_id = d.id \
             ORDER BY e.id",
        ),
        vec![
            vec![int(10), text("alpha")],
            vec![int(11), text("alpha")],
            vec![int(12), text("beta")],
            vec![int(13), Value::Null],
            vec![int(14), text("gamma")],
            vec![int(15), text("beta")],
        ]
    );
    assert_eq!(
        session
            .execute(
                "SELECT id FROM employees AS e \
                 INNER JOIN departments AS d ON e.department_id = d.id"
            )
            .unwrap_err(),
        DbError::AmbiguousColumn("id".into())
    );
    assert_eq!(
        rows(
            &database,
            "SELECT e.id AS employee_id, d.id AS department_id \
             FROM employees AS e \
             INNER JOIN departments AS d ON e.department_id = d.id \
             ORDER BY e.id",
        ),
        vec![
            vec![int(10), int(1)],
            vec![int(11), int(1)],
            vec![int(12), int(2)],
            vec![int(14), int(3)],
            vec![int(15), int(2)],
        ]
    );
}

#[test]
fn r09_grouping_aggregates_distinct_ordering_and_limits() {
    let dir = TempDir::new("r09");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    script(
        &mut session,
        "CREATE TABLE nums (id BIGINT PRIMARY KEY, grp TEXT, v BIGINT); \
         INSERT INTO nums VALUES \
           (1, 'a', 10), (2, 'a', NULL), (3, 'a', -3), (4, 'b', 5), \
           (5, 'b', 5), (6, NULL, 0), (7, NULL, 2); \
         CREATE TABLE empty (id BIGINT PRIMARY KEY, v BIGINT); \
         CREATE TABLE sorted (id BIGINT PRIMARY KEY, a BIGINT, b TEXT); \
         INSERT INTO sorted VALUES \
           (1, 2, 'b'), (2, 1, 'z'), (3, 2, 'a'), (4, NULL, 'm'), (5, 1, 'a'); \
         CREATE TABLE neg (id BIGINT PRIMARY KEY, v BIGINT); \
         INSERT INTO neg VALUES (1, -2), (2, -1); \
         CREATE TABLE overflow (id BIGINT PRIMARY KEY, v BIGINT); \
         INSERT INTO overflow VALUES (1, 9223372036854775807), (2, 1);",
    );

    let aggregate = session
        .execute(
            "SELECT COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v) FROM empty",
        )
        .expect("empty-set aggregate");
    assert_eq!(
        aggregate.rows,
        vec![vec![
            int(0),
            int(0),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]]
    );

    let global = session
        .execute(
            "SELECT COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v), \
                    MIN(grp), MAX(grp) FROM nums",
        )
        .expect("global aggregate");
    assert_eq!(
        global.rows,
        vec![vec![
            int(7),
            int(6),
            int(19),
            int(3),
            int(-3),
            int(10),
            text("a"),
            text("b"),
        ]]
    );
    assert_eq!(
        global
            .columns
            .iter()
            .map(|column| column.data_type)
            .collect::<Vec<_>>(),
        vec![
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::Text),
            Some(DataType::Text),
        ]
    );

    assert_eq!(
        rows(
            &database,
            "SELECT grp, COUNT(*), COUNT(v), SUM(v), AVG(v), MIN(v), MAX(v) \
             FROM nums GROUP BY grp ORDER BY grp ASC",
        ),
        vec![
            vec![
                Value::Null,
                int(2),
                int(2),
                int(2),
                int(1),
                int(0),
                int(2),
            ],
            vec![
                text("a"),
                int(3),
                int(2),
                int(7),
                int(3),
                int(-3),
                int(10),
            ],
            vec![
                text("b"),
                int(2),
                int(2),
                int(10),
                int(5),
                int(5),
                int(5),
            ],
        ]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT grp, SUM(v) FROM nums GROUP BY grp \
             HAVING SUM(v) > 0 ORDER BY grp DESC",
        ),
        vec![vec![text("b"), int(10)], vec![text("a"), int(7)], vec![Value::Null, int(2)]]
    );
    assert_eq!(
        rows(&database, "SELECT DISTINCT v FROM nums ORDER BY v ASC"),
        vec![
            vec![Value::Null],
            vec![int(-3)],
            vec![int(0)],
            vec![int(2)],
            vec![int(5)],
            vec![int(10)],
        ]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT DISTINCT v FROM nums ORDER BY v DESC",
        ),
        vec![
            vec![int(10)],
            vec![int(5)],
            vec![int(2)],
            vec![int(0)],
            vec![int(-3)],
            vec![Value::Null],
        ]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM sorted ORDER BY a ASC, b DESC",
        ),
        vec![vec![int(4)], vec![int(2)], vec![int(5)], vec![int(1)], vec![int(3)]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM sorted ORDER BY a DESC, b ASC",
        ),
        vec![vec![int(3)], vec![int(1)], vec![int(5)], vec![int(2)], vec![int(4)]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM sorted ORDER BY id ASC LIMIT 2 OFFSET 2",
        ),
        vec![vec![int(3)], vec![int(4)]]
    );
    assert_eq!(
        rows(&database, "SELECT AVG(v) FROM neg"),
        vec![vec![int(-1)]],
        "AVG truncates toward zero without a floating-point result"
    );

    assert!(matches!(
        session.execute("SELECT SUM(v) FROM overflow"),
        Err(DbError::NumericOverflow(_))
    ));
    assert_eq!(
        rows(&database, "SELECT COUNT(*) FROM overflow"),
        vec![vec![int(2)]],
        "a failed aggregate statement must not damage the session"
    );
}

#[test]
fn r10_subqueries_expressions_parameters_and_errors() {
    let dir = TempDir::new("r10");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    script(
        &mut session,
        "CREATE TABLE t (id BIGINT PRIMARY KEY, v BIGINT, name TEXT); \
         INSERT INTO t VALUES (1, 10, 'a'), (2, 20, 'b'), (3, NULL, 'c'); \
         CREATE TABLE one (id BIGINT PRIMARY KEY); \
         INSERT INTO one VALUES (1); \
         CREATE TABLE two (id BIGINT PRIMARY KEY); \
         INSERT INTO two VALUES (1), (2);",
    );

    assert_eq!(
        rows(
            &database,
            "SELECT (SELECT v FROM t WHERE id = 3) AS c0 FROM one",
        ),
        vec![vec![Value::Null]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT (SELECT v FROM t WHERE id = 99) AS c0 FROM one",
        ),
        vec![vec![Value::Null]]
    );
    assert!(matches!(
        session.execute("SELECT (SELECT id FROM two) AS c0 FROM one"),
        Err(DbError::InvalidOperation(_))
    ));
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM t WHERE id IN (SELECT id FROM one) ORDER BY id",
        ),
        vec![vec![int(1)]]
    );
    assert!(rows(
        &database,
        "SELECT id FROM t WHERE v IN (SELECT v FROM t WHERE id = 3)",
    )
    .is_empty());
    assert!(rows(
        &database,
        "SELECT id FROM t WHERE v NOT IN (SELECT v FROM t WHERE id = 3)",
    )
    .is_empty());
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM t WHERE EXISTS (SELECT id FROM one) ORDER BY id",
        ),
        vec![vec![int(1)], vec![int(2)], vec![int(3)]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM t WHERE NOT EXISTS (SELECT id FROM one WHERE FALSE) \
             ORDER BY id",
        ),
        vec![vec![int(1)], vec![int(2)], vec![int(3)]]
    );
    assert_eq!(
        rows(
            &database,
            "SELECT id FROM t WHERE NOT (v < 15) ORDER BY id",
        ),
        vec![vec![int(2)]]
    );

    assert!(matches!(
        session.execute("SELECT 9223372036854775807 + 1 FROM t"),
        Err(DbError::NumericOverflow(_))
    ));
    assert!(matches!(
        session.execute("SELECT -(-9223372036854775807 - 1) FROM t"),
        Err(DbError::NumericOverflow(_))
    ));
    assert_eq!(
        session.execute("SELECT 1 / 0 FROM t").unwrap_err(),
        DbError::DivisionByZero
    );
    assert!(matches!(
        session.execute("SELECT name + 1 FROM t"),
        Err(DbError::TypeMismatch { .. })
    ));

    let mut prepared = session
        .prepare("SELECT id, v + ? AS total FROM t WHERE id = ? ORDER BY id")
        .expect("prepare parameterized expression");
    assert_eq!(prepared.param_count(), 2);
    assert_eq!(
        prepared.bind(&[int(5)]).unwrap_err(),
        DbError::ParameterCount {
            expected: 2,
            found: 1,
        }
    );
    prepared.bind(&[int(5), int(1)]).expect("bind");
    assert_eq!(
        prepared.execute(&mut session).expect("execute").rows,
        vec![vec![int(1), int(15)]]
    );
    prepared.bind(&[int(-5), int(2)]).expect("rebind");
    {
        let mut stream = prepared.query(&mut session).expect("stream");
        assert_eq!(
            stream.next().transpose().expect("first row"),
            Some(vec![int(2), int(15)])
        );
        assert_eq!(stream.next().transpose().expect("end"), None);
        assert_eq!(stream.stats().rows_returned, 1);
    }

    assert!(matches!(
        session.execute(
            "SELECT id FROM t AS outer_t \
             WHERE EXISTS (SELECT id FROM t WHERE t.id = outer_t.id)"
        ),
        Err(DbError::Unsupported(_))
    ));
    assert!(matches!(
        session.execute("INSERT INTO t VALUES (4, (SELECT id FROM one), 'd')"),
        Err(DbError::Unsupported(_))
    ));
    assert_eq!(
        rows(&database, "SELECT COUNT(*) FROM t"),
        vec![vec![int(3)]]
    );
}

#[test]
fn r11_explain_access_paths_stats_and_pushdown() {
    let dir = TempDir::new("r11");
    let database = Database::open(dir.path()).expect("open database");
    let mut session = database.session().expect("session");
    script(
        &mut session,
        "CREATE TABLE dims (id BIGINT PRIMARY KEY, name TEXT); \
         CREATE TABLE metrics (\
           id BIGINT PRIMARY KEY, grp BIGINT, dim_id BIGINT, payload TEXT);",
    );
    let payload = "x".repeat(96);
    let dims = (1..=8)
        .map(|id| format!("({id}, 'dim-{id}')"))
        .collect::<Vec<_>>()
        .join(",");
    session
        .execute(&format!("INSERT INTO dims VALUES {dims}"))
        .expect("insert dims");
    let values = (1..=2048i64)
        .map(|id| {
            format!(
                "({id}, {id}, {}, 'payload-{id}-{payload}')",
                (id % 8) + 1
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    session
        .execute(&format!("INSERT INTO metrics VALUES {values}"))
        .expect("insert metrics");

    let sql = "SELECT id, grp FROM metrics WHERE grp = 377 ORDER BY id";
    let full_plan = explain(&database, sql);
    assert!(full_plan.contains("Scan table=metrics"), "{full_plan}");
    assert!(full_plan.contains("Filter"), "{full_plan}");
    assert!(full_plan.contains("Project"), "{full_plan}");
    assert!(full_plan.contains("Sort"), "{full_plan}");
    assert!(full_plan.contains("columns=[0, 1]"), "{full_plan}");
    assert!(!full_plan.contains("columns=[0, 1, 2, 3]"), "{full_plan}");

    let full = session.execute(sql).expect("full scan");
    assert_eq!(full.rows, vec![vec![int(377), int(377)]]);
    assert_eq!(full.stats.rows_visited, 2048);
    assert!(full.stats.pages_read > 0);

    session
        .execute("CREATE INDEX metrics_grp ON metrics(grp)")
        .expect("create secondary index");
    let indexed_plan = explain(&database, sql);
    assert!(
        indexed_plan.contains("IndexScan table=metrics index=metrics_grp"),
        "{indexed_plan}"
    );
    assert!(indexed_plan.contains("columns=[0, 1]"), "{indexed_plan}");
    let indexed = session.execute(sql).expect("indexed lookup");
    assert_eq!(indexed.rows, full.rows);
    assert_eq!(indexed.stats.rows_visited, 1);
    assert!(indexed.stats.pages_read > 0);
    assert!(
        indexed.stats.pages_read * 5 < full.stats.pages_read,
        "indexed pages={} must be under 20% of full-scan pages={}",
        indexed.stats.pages_read,
        full.stats.pages_read
    );

    let aggregate_plan = explain(
        &database,
        "SELECT grp, COUNT(*) AS c0 FROM metrics GROUP BY grp ORDER BY grp",
    );
    assert!(aggregate_plan.contains("Aggregate"), "{aggregate_plan}");
    assert!(aggregate_plan.contains("Scan table=metrics"), "{aggregate_plan}");

    let join_plan = explain(
        &database,
        "SELECT m.id AS c0, d.name AS c1 FROM metrics AS m \
         INNER JOIN dims AS d ON m.dim_id = d.id \
         WHERE m.grp = 100 ORDER BY m.id",
    );
    assert!(join_plan.contains("Join kind=INNER"), "{join_plan}");
    assert!(join_plan.contains("IndexScan table=metrics"), "{join_plan}");
    assert!(join_plan.contains("Scan table=dims alias=d"), "{join_plan}");
    assert!(join_plan.contains("Filter predicate=(s0.c1 = 100)"), "{join_plan}");
}

#[test]
fn r12_public_api_prepare_streaming_errors_and_restart() {
    let dir = TempDir::new("r12");
    {
        let database = Database::open(dir.path()).expect("open database");
        let mut session = database.session().expect("session");
        script(
            &mut session,
            "CREATE TABLE accounts (\
               id BIGINT PRIMARY KEY, \
               balance BIGINT NOT NULL CHECK (balance >= 0)); \
             CREATE TABLE ledger (\
               id BIGINT PRIMARY KEY, account_id BIGINT, delta BIGINT); \
             INSERT INTO accounts VALUES (1, 100), (2, 50);",
        );

        session.begin().expect("begin");
        session
            .execute("UPDATE accounts SET balance = balance - 30 WHERE id = 1")
            .expect("debit");
        session
            .execute("UPDATE accounts SET balance = balance + 30 WHERE id = 2")
            .expect("credit");
        session
            .execute("INSERT INTO ledger VALUES (1, 1, -30), (2, 2, 30)")
            .expect("ledger");
        session.commit().expect("commit");

        session.begin().expect("begin rollback");
        session
            .execute("UPDATE accounts SET balance = 0 WHERE id = 1")
            .expect("tentative update");
        session.rollback().expect("rollback");
        assert_eq!(
            rows(&database, "SELECT balance FROM accounts WHERE id = 1"),
            vec![vec![int(70)]]
        );

        let mut prepared = session
            .prepare("SELECT id, balance FROM accounts WHERE id = ?")
            .expect("prepare");
        assert_eq!(prepared.param_count(), 1);
        assert_eq!(
            prepared.bind(&[]).unwrap_err(),
            DbError::ParameterCount {
                expected: 1,
                found: 0,
            }
        );
        prepared.bind(&[int(2)]).expect("bind");
        assert_eq!(
            prepared.execute(&mut session).expect("execute").rows,
            vec![vec![int(2), int(80)]]
        );
        prepared.bind(&[int(1)]).expect("rebind");
        {
            let mut stream = prepared.query(&mut session).expect("stream");
            let mut seen = Vec::new();
            while let Some(row) = stream.next() {
                seen.push(row.expect("stream row"));
            }
            assert_eq!(seen, vec![vec![int(1), int(70)]]);
            assert_eq!(stream.stats().rows_returned, 1);
        }

        assert_eq!(
            session.execute("SELECT id FROM missing").unwrap_err(),
            DbError::UnknownTable("missing".into())
        );
        assert_eq!(
            session.execute("SELECT absent FROM accounts").unwrap_err(),
            DbError::UnknownColumn("absent".into())
        );
        assert!(matches!(
            session.execute("INSERT INTO accounts VALUES (1, 1)"),
            Err(DbError::PrimaryKeyViolation { .. })
        ));
        assert!(matches!(
            session.execute("UPDATE accounts SET balance = -1 WHERE id = 1"),
            Err(DbError::CheckViolation { .. })
        ));
        assert_eq!(
            rows(&database, "SELECT id, balance FROM accounts ORDER BY id"),
            vec![vec![int(1), int(70)], vec![int(2), int(80)]],
            "typed errors must not damage later statements"
        );

        let busy = match Database::open(dir.path()) {
            Ok(_) => panic!("a second independent open must be rejected"),
            Err(error) => error,
        };
        assert_eq!(busy, DbError::DatabaseBusy);
    }

    let database = Database::open(dir.path()).expect("reopen database");
    assert_eq!(
        rows(&database, "SELECT id, balance FROM accounts ORDER BY id"),
        vec![vec![int(1), int(70)], vec![int(2), int(80)]]
    );
    assert_eq!(
        rows(&database, "SELECT id, account_id, delta FROM ledger ORDER BY id"),
        vec![vec![int(1), int(1), int(-30)], vec![int(2), int(2), int(30)]]
    );
}

struct Case {
    index: usize,
    seed: u64,
    sql: String,
    rule: &'static str,
    ordered: bool,
    error: Option<&'static str>,
}

impl Case {
    fn query(index: usize, seed: u64, sql: String, rule: &'static str) -> Case {
        let ordered = sql.contains(" ORDER BY ");
        Case {
            index,
            seed,
            sql,
            rule,
            ordered,
            error: None,
        }
    }

    fn error(index: usize, seed: u64, sql: &str, category: &'static str) -> Case {
        Case {
            index,
            seed,
            sql: sql.to_string(),
            rule: "intersection",
            ordered: true,
            error: Some(category),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum DiffVal {
    Null,
    Int(i64),
    Bool(bool),
    Text(String),
    Float(f64),
}

impl DiffVal {
    fn from_geek(value: &Value) -> DiffVal {
        match value {
            Value::Null => DiffVal::Null,
            Value::BigInt(v) => DiffVal::Int(*v),
            Value::Boolean(v) => DiffVal::Bool(*v),
            Value::Text(v) => DiffVal::Text(v.clone()),
        }
    }

    fn from_json(value: &serde_json::Value) -> DiffVal {
        let kind = value["t"].as_str().expect("sqlite value kind");
        match kind {
            "n" => DiffVal::Null,
            "i" => DiffVal::Int(value["v"].as_i64().expect("sqlite integer")),
            "b" => DiffVal::Bool(value["v"].as_bool().expect("sqlite boolean")),
            "s" => DiffVal::Text(value["v"].as_str().expect("sqlite text").to_string()),
            "r" => DiffVal::Float(value["v"].as_f64().expect("sqlite real")),
            other => panic!("unknown sqlite value kind {other}"),
        }
    }

    fn canonical(&self) -> String {
        format!("{self:?}")
    }
}

fn canon_row(row: &[DiffVal]) -> String {
    row.iter()
        .map(DiffVal::canonical)
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

fn apply_dialect(value: DiffVal, rule: &str) -> DiffVal {
    match (rule, value) {
        ("D1", DiffVal::Float(value)) => DiffVal::Int(value as i64),
        (_, value) => value,
    }
}

fn normalize_rows(rows: Vec<Vec<DiffVal>>, rule: &str, ordered: bool) -> Vec<Vec<DiffVal>> {
    let mut rows = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|value| apply_dialect(value, rule))
                .collect::<Vec<DiffVal>>()
        })
        .collect::<Vec<Vec<DiffVal>>>();
    if !ordered {
        rows.sort_by_key(|row| canon_row(row));
    }
    rows
}

fn geek_category(error: &DbError) -> &'static str {
    match error {
        DbError::Syntax(_) => "syntax",
        DbError::TypeMismatch { .. } => "type",
        DbError::PrimaryKeyViolation { .. }
        | DbError::UniqueViolation { .. }
        | DbError::NotNullViolation { .. }
        | DbError::CheckViolation { .. }
        | DbError::ForeignKeyViolation { .. } => "constraint",
        _ => "other",
    }
}

fn sqlite_category(category: &str) -> &'static str {
    match category {
        "constraint" => "constraint",
        "operational" => "other",
        _ => "other",
    }
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng { state: seed | 1 }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.state ^ (self.state >> 33)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    fn range(&mut self, low: i64, high: i64) -> i64 {
        low + self.below((high - low + 1) as u64) as i64
    }
}

const MASTER_SEED: u64 = 0x5EED_1234_ABCD_0001;

const DIALECT_MANIFEST: [(&str, &str, &str); 10] = [
    ("D1", "AVG result type", "sqlite REAL is truncated toward zero before compare"),
    ("D2", "division by zero", "generator never divides by zero"),
    ("D3", "BOOLEAN order comparison", "generator never compares or orders BOOLEAN"),
    ("D4", "GROUP BY bare column", "generator projects only group keys and aggregates"),
    ("D5", "type affinity", "generator only builds type-correct expressions"),
    ("D6", "integer overflow", "generator keeps all operands in a small range"),
    ("D7", "identifier case", "labels are lowercased on both sides"),
    ("D8", "unordered result", "both sides are sorted when ORDER BY is absent"),
    ("D9", "LIKE and string operators", "generator never uses unsupported string syntax"),
    ("D10", "CHECK with NULL", "specified as equal; no normalization needed"),
];

const DIFF_FIXTURE: [&str; 7] = [
    "CREATE TABLE departments (id BIGINT PRIMARY KEY, name TEXT, budget BIGINT)",
    "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, dept_id BIGINT, score BIGINT, active BOOLEAN)",
    "CREATE TABLE projects (id BIGINT PRIMARY KEY, name TEXT, dept_id BIGINT, cost BIGINT)",
    "CREATE UNIQUE INDEX users_name_u ON users(name)",
    "INSERT INTO departments VALUES (1, 'eng', 1000), (2, 'ops', 500), (3, 'empty', NULL), (4, 'lab', 800)",
    "INSERT INTO users VALUES (1, 'ann', 1, 10, TRUE), (2, 'bob', 1, NULL, FALSE), (3, 'cat', 2, -3, TRUE), (4, 'dan', NULL, 7, TRUE), (5, 'eve', 3, 4, FALSE), (6, 'fay', 4, 0, NULL), (7, 'gil', 4, -2, TRUE), (8, 'hal', NULL, NULL, FALSE), (9, 'ivy', 1, 10, TRUE), (10, 'jon', 2, 5, TRUE), (11, 'kim', 3, NULL, FALSE), (12, 'lee', 2, -7, TRUE)",
    "INSERT INTO projects VALUES (100, 'alpha', 1, 300), (101, 'beta', 1, 450), (102, 'gamma', 2, 100), (103, 'delta', 2, NULL), (104, 'eps', 3, 250), (105, 'zeta', NULL, 50)",
];

const USER_PREDICATES: [&str; 14] = [
    "score < 5",
    "score >= -2",
    "score IS NULL",
    "score IS NOT NULL",
    "dept_id = 2",
    "dept_id IS NULL",
    "dept_id IN (1, 3)",
    "active = TRUE",
    "active = FALSE",
    "name = 'ann'",
    "name <> 'bob'",
    "NOT (score < 0)",
    "score + 1 >= 0",
    "dept_id <> 4",
];

fn generate_cases() -> Vec<Case> {
    let mut cases = Vec::with_capacity(1284);
    for offset in 0..1280usize {
        let index = cases.len();
        let seed = MASTER_SEED.wrapping_add((offset as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut rng = Rng::new(seed);
        let raw = match offset % 8 {
            0 => {
                let pred = rng.pick(&USER_PREDICATES);
                let order = rng.pick(&["id", "name", "score", "dept_id"]);
                let dir = rng.pick(&["ASC", "DESC"]);
                let limit = 1 + rng.below(6);
                let offset_rows = rng.below(4);
                format!(
                    "SELECT id AS c0, name AS c1, score AS c2, dept_id AS c3 \
                     FROM users WHERE {pred} ORDER BY {order} {dir}, id ASC \
                     LIMIT {limit} OFFSET {offset_rows}"
                )
            }
            1 => {
                let add = rng.range(-7, 7);
                let mul = rng.range(-5, 5);
                let div = rng.pick(&[2i64, 3, 5, 7]);
                let pred = rng.pick(&USER_PREDICATES);
                format!(
                    "SELECT id AS c0, score + ({add}) AS c1, score * ({mul}) AS c2, \
                            score / {div} AS c3, score % {div} AS c4 \
                     FROM users WHERE {pred} ORDER BY id"
                )
            }
            2 => {
                if rng.below(4) == 0 {
                    format!(
                        "SELECT COUNT(*) AS c0, COUNT(score) AS c1, SUM(score) AS c2, \
                                AVG(score) AS c3, MIN(score) AS c4, MAX(score) AS c5 \
                         FROM users"
                    )
                } else {
                    let having = rng.pick(&[
                        "COUNT(*) > 1",
                        "COUNT(score) >= 2",
                        "SUM(score) IS NOT NULL",
                        "SUM(score) > 0",
                        "MIN(score) < 0",
                        "MAX(score) >= 5",
                        "COUNT(DISTINCT dept_id) >= 1",
                    ]);
                    let dir = rng.pick(&["ASC", "DESC"]);
                    format!(
                        "SELECT dept_id AS c0, COUNT(*) AS c1, COUNT(score) AS c2, \
                                SUM(score) AS c3, AVG(score) AS c4, MIN(score) AS c5, \
                                MAX(score) AS c6 \
                         FROM users GROUP BY dept_id HAVING {having} \
                         ORDER BY dept_id {dir}"
                    )
                }
            }
            3 => {
                let pred = rng.pick(&USER_PREDICATES);
                let ordered = rng.below(4) != 0;
                if rng.below(2) == 0 {
                    let order = if ordered {
                        format!(" ORDER BY dept_id {}", rng.pick(&["ASC", "DESC"]))
                    } else {
                        String::new()
                    };
                    format!(
                        "SELECT DISTINCT dept_id AS c0 FROM users WHERE {pred}{order}"
                    )
                } else {
                    let order = if ordered {
                        let dir = rng.pick(&["ASC", "DESC"]);
                        format!(" ORDER BY score {dir}, dept_id ASC")
                    } else {
                        String::new()
                    };
                    format!(
                        "SELECT DISTINCT score AS c0, dept_id AS c1 \
                         FROM users WHERE {pred}{order}"
                    )
                }
            }
            4 => {
                let kind = rng.pick(&["INNER", "LEFT"]);
                let pred = rng.pick(&[
                    "u.score < 5",
                    "u.score IS NULL",
                    "d.name = 'eng'",
                    "d.name <> 'ops'",
                    "d.budget > 600",
                    "u.dept_id IS NULL",
                    "NOT (u.score < 0)",
                ]);
                let dir = rng.pick(&["ASC", "DESC"]);
                format!(
                    "SELECT u.id AS c0, u.name AS c1, d.name AS c2 \
                     FROM users AS u {kind} JOIN departments AS d ON u.dept_id = d.id \
                     WHERE {pred} ORDER BY u.id {dir}, d.id ASC"
                )
            }
            5 => {
                let pred = rng.pick(&[
                    "u.score >= 0",
                    "u.score IS NULL",
                    "u.dept_id = 1",
                    "d.name = 'eng'",
                    "p.name = 'alpha'",
                    "p.cost > 200",
                    "NOT (u.score < 0)",
                ]);
                format!(
                    "SELECT u.id AS c0, d.name AS c1, p.name AS c2 \
                     FROM users AS u \
                     INNER JOIN departments AS d ON u.dept_id = d.id \
                     LEFT JOIN projects AS p ON p.dept_id = d.id \
                     WHERE {pred} ORDER BY u.id ASC, p.id ASC"
                )
            }
            6 => match rng.below(4) {
                0 => {
                    let budget = rng.range(0, 1500);
                    format!(
                        "SELECT id AS c0 FROM users \
                         WHERE dept_id IN (\
                           SELECT id AS c0 FROM departments WHERE budget > {budget}\
                         ) ORDER BY id"
                    )
                }
                1 => {
                    let budget = rng.range(0, 1500);
                    format!(
                        "SELECT id AS c0 FROM users \
                         WHERE dept_id NOT IN (\
                           SELECT id AS c0 FROM departments WHERE budget > {budget}\
                         ) ORDER BY id"
                    )
                }
                2 => {
                    let low = rng.range(0, 4);
                    let high = rng.range(1, 12);
                    format!(
                        "SELECT id AS c0, \
                                (SELECT MAX(budget) FROM departments WHERE id >= {low}) AS c1 \
                         FROM users WHERE id <= {high} ORDER BY id"
                    )
                }
                _ => {
                    let dept = rng.range(0, 5);
                    let cost = rng.range(0, 500);
                    format!(
                        "SELECT id AS c0 FROM users \
                         WHERE EXISTS (\
                           SELECT id AS c0 FROM projects \
                           WHERE dept_id = {dept} AND cost > {cost}\
                         ) ORDER BY id"
                    )
                }
            },
            _ => {
                let pred = rng.pick(&[
                    "score IS NOT NULL AND score < 5",
                    "dept_id IN (1, 2) OR score > 3",
                    "score >= 0 AND dept_id IS NOT NULL",
                    "NOT (score = 0)",
                    "u.name = 'ann' OR u.name = 'fay'",
                ]);
                let dir = rng.pick(&["ASC", "DESC"]);
                let limit = 1 + rng.below(6);
                let offset_rows = rng.below(4);
                format!(
                    "SELECT u.id AS c0, u.score AS c1, d.name AS c2 \
                     FROM users AS u \
                     LEFT JOIN departments AS d ON u.dept_id = d.id \
                     WHERE {pred} ORDER BY u.id {dir} \
                     LIMIT {limit} OFFSET {offset_rows}"
                )
            }
        };
        let rule = if raw.contains("AVG(") { "D1" } else { "intersection" };
        cases.push(Case::query(index, seed, raw, rule));
    }

    for (sql, category) in [
        ("SELECT missing FROM users", "other"),
        ("SELECT id FROM missing", "other"),
        ("INSERT INTO users VALUES (1, 'duplicate', 1, 1, TRUE)", "constraint"),
        ("INSERT INTO users VALUES (13, 'ann', 1, 1, TRUE)", "constraint"),
    ] {
        let index = cases.len();
        let seed = MASTER_SEED.wrapping_add((index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        cases.push(Case::error(index, seed, sql, category));
    }

    cases
}

const PYTHON_DIFF: &str = r#"
import json
import sqlite3
import sys

fixture_path = sys.argv[1]
cases_path = sys.argv[2]
con = sqlite3.connect(":memory:")
with open(fixture_path, "r", encoding="utf-8") as handle:
    for line in handle:
        statement = line.strip()
        if statement:
            con.execute(statement)
con.commit()

def encode(value):
    if value is None:
        return {"t": "n"}
    if isinstance(value, bool):
        return {"t": "b", "v": value}
    if isinstance(value, int):
        return {"t": "i", "v": value}
    if isinstance(value, float):
        return {"t": "r", "v": value}
    return {"t": "s", "v": str(value)}

results = []
with open(cases_path, "r", encoding="utf-8") as handle:
    for line in handle:
        line = line.rstrip("\n")
        if not line:
            continue
        _, sql = line.split("\t", 1)
        try:
            cursor = con.execute(sql)
            labels = [column[0] for column in (cursor.description or [])]
            rows = [[encode(value) for value in row] for row in cursor.fetchall()]
            results.append({"ok": True, "labels": labels, "rows": rows})
        except sqlite3.IntegrityError as error:
            results.append({"ok": False, "category": "constraint", "message": str(error)})
        except sqlite3.OperationalError as error:
            results.append({"ok": False, "category": "operational", "message": str(error)})
        except sqlite3.Error as error:
            results.append({"ok": False, "category": "other", "message": str(error)})

sys.stdout.write(json.dumps(results))
"#;

#[test]
fn r13_fixed_seed_differential_against_python_sqlite3() {
    assert_eq!(DIALECT_MANIFEST.len(), 10);
    let cases = generate_cases();
    assert!(
        cases.len() >= 1000,
        "R13 requires at least 1000 fixed-seed statements, got {}",
        cases.len()
    );
    assert!(cases.iter().any(|case| case.rule == "D1"));
    assert!(cases.iter().any(|case| case.rule == "intersection"));
    assert!(cases.iter().any(|case| !case.ordered));

    let dir = TempDir::new("r13");
    let fixture_path = dir.path().join("fixture.sql");
    let cases_path = dir.path().join("cases.txt");
    fs::write(&fixture_path, format!("{}\n", DIFF_FIXTURE.join("\n")))
        .expect("write fixture");
    let mut case_text = String::new();
    for case in &cases {
        case_text.push_str(case.rule);
        case_text.push('\t');
        case_text.push_str(&case.sql);
        case_text.push('\n');
    }
    fs::write(&cases_path, case_text).expect("write cases");

    let output = Command::new("python3")
        .arg("-c")
        .arg(PYTHON_DIFF)
        .arg(&fixture_path)
        .arg(&cases_path)
        .output()
        .expect("python3 is required for R13");
    assert!(
        output.status.success(),
        "python sqlite3 harness failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("parse sqlite harness output");
    let sqlite_cases = parsed.as_array().expect("sqlite harness array");
    assert_eq!(sqlite_cases.len(), cases.len());

    let database = Database::open(dir.path().join("database")).expect("open database");
    script(&mut database.session().expect("fixture session"), &DIFF_FIXTURE.join(";\n"));
    let mut session = database.session().expect("differential session");

    for (position, case) in cases.iter().enumerate() {
        let sqlite = &sqlite_cases[position];
        let sqlite_ok = sqlite["ok"].as_bool().expect("sqlite ok flag");
        let geek = session.execute(&case.sql);
        let context = format!(
            "R13 seed={MASTER_SEED:#x} case={} case_seed={:#x} rule={} ordered={} sql={}",
            case.index, case.seed, case.rule, case.ordered, case.sql
        );

        match case.error {
            Some(expected) => {
                let geek_error = match geek {
                    Ok(outcome) => panic!(
                        "{context}: expected error category {expected}, got rows {:?}",
                        outcome.rows
                    ),
                    Err(error) => error,
                };
                assert!(
                    sqlite_ok == false,
                    "{context}: expected sqlite error, got rows {:?}",
                    sqlite["rows"]
                );
                let geek_kind = geek_category(&geek_error);
                let sqlite_kind =
                    sqlite_category(sqlite["category"].as_str().expect("sqlite category"));
                assert_eq!(
                    geek_kind, expected,
                    "{context}: GeekDB error {geek_error:?} maps to {geek_kind}"
                );
                assert_eq!(
                    geek_kind, sqlite_kind,
                    "{context}: GeekDB {geek_kind} vs sqlite {sqlite_kind} ({})",
                    sqlite["message"].as_str().unwrap_or("")
                );
            }
            None => {
                assert!(
                    sqlite_ok,
                    "{context}: sqlite error {} for a generated valid statement",
                    sqlite["message"].as_str().unwrap_or("")
                );
                let outcome = geek.unwrap_or_else(|error| {
                    panic!("{context}: expected Ok rows, GeekDB returned {error}")
                });
                let geek_labels = outcome
                    .columns
                    .iter()
                    .map(|column| column.label.to_ascii_lowercase())
                    .collect::<Vec<_>>();
                let sqlite_labels = sqlite["labels"]
                    .as_array()
                    .expect("sqlite labels")
                    .iter()
                    .map(|label| {
                        label
                            .as_str()
                            .expect("sqlite label text")
                            .to_ascii_lowercase()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    geek_labels, sqlite_labels,
                    "{context}: result labels differ"
                );

                let geek_rows = outcome
                    .rows
                    .iter()
                    .map(|row| row.iter().map(DiffVal::from_geek).collect())
                    .collect::<Vec<Vec<DiffVal>>>();
                let sqlite_rows = sqlite["rows"]
                    .as_array()
                    .expect("sqlite rows")
                    .iter()
                    .map(|row| {
                        row.as_array()
                            .expect("sqlite row")
                            .iter()
                            .map(DiffVal::from_json)
                            .collect()
                    })
                    .collect::<Vec<Vec<DiffVal>>>();
                let geek_rows = normalize_rows(geek_rows, case.rule, case.ordered);
                let sqlite_rows = normalize_rows(sqlite_rows, case.rule, case.ordered);
                assert_eq!(
                    geek_rows, sqlite_rows,
                    "{context}: GeekDB rows differ from python sqlite3 rows"
                );
            }
        }
    }
}