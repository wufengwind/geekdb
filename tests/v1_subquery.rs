use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use geekdb::v1::{Database, Session};
use geekdb::{DataType, DbError, Row, Value};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-subquery-0a0a000a-{}-{}-{label}",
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

fn open(label: &str) -> (TempDir, Database, Session) {
    let dir = TempDir::new(label);
    let database = Database::open(dir.path()).expect("open database");
    let session = database.session().expect("create session");
    (dir, database, session)
}

fn rows(session: &mut Session, sql: &str) -> Vec<Row> {
    session
        .execute(sql)
        .unwrap_or_else(|error| panic!("query failed: {sql}: {error}"))
        .rows
}

#[test]
fn scalar_subqueries_return_one_value_or_null_and_are_usable_in_expressions() {
    let (_dir, _database, mut session) = open("scalar-values");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); \
             INSERT INTO one VALUES (1); \
             CREATE TABLE numbers (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO numbers VALUES (1, 10), (2, 20), (3, NULL);",
        )
        .expect("scalar fixture");

    assert_eq!(
        rows(
            &mut session,
            "SELECT (SELECT v FROM numbers WHERE id = 2) AS answer FROM one",
        ),
        vec![vec![int(20)]]
    );
    assert_eq!(
        rows(
            &mut session,
            "SELECT (SELECT v FROM numbers WHERE id = 3), \
             (SELECT v FROM numbers WHERE id = 99) FROM one",
        ),
        vec![vec![Value::Null, Value::Null]],
        "a selected NULL and an empty scalar subquery both evaluate to NULL"
    );
    assert_eq!(
        rows(
            &mut session,
            "SELECT id FROM numbers WHERE v = (SELECT MAX(v) FROM numbers)",
        ),
        vec![vec![int(2)]]
    );
    assert_eq!(
        rows(
            &mut session,
            "SELECT (SELECT (SELECT MAX(v) FROM numbers) + 1 FROM one) FROM one",
        ),
        vec![vec![int(21)]],
        "nested non-correlated scalar subqueries use their own materialized results"
    );
}

#[test]
fn scalar_subquery_cardinality_is_checked_even_without_outer_rows() {
    let (_dir, _database, mut session) = open("scalar-cardinality");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); \
             INSERT INTO one VALUES (1); \
             CREATE TABLE numbers (id BIGINT PRIMARY KEY); \
             INSERT INTO numbers VALUES (1), (2); \
             CREATE TABLE empty (id BIGINT PRIMARY KEY);",
        )
        .expect("cardinality fixture");

    for sql in [
        "SELECT (SELECT id FROM numbers) FROM one",
        "SELECT (SELECT id FROM numbers) FROM empty",
        "SELECT (SELECT id FROM numbers) FROM one LIMIT 0",
        "SELECT id FROM empty WHERE id = (SELECT id FROM numbers)",
        "UPDATE empty SET id = 3 WHERE id = (SELECT id FROM numbers)",
        "DELETE FROM empty WHERE id = (SELECT id FROM numbers)",
    ] {
        assert_eq!(
            session.execute(sql).unwrap_err(),
            DbError::InvalidOperation("scalar subquery returned more than one row".into()),
            "multi-row scalar subquery must fail for {sql}"
        );
    }
    assert!(rows(&mut session, "SELECT id FROM empty").is_empty());
    assert!(matches!(
        session.execute("SELECT (SELECT id, id + 1 FROM numbers) FROM one"),
        Err(DbError::InvalidOperation(_))
    ));
}

#[test]
fn in_and_not_in_subqueries_follow_three_valued_null_rules() {
    let (_dir, _database, mut session) = open("in-nulls");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); \
             INSERT INTO one VALUES (1); \
             CREATE TABLE with_null (v BIGINT); \
             INSERT INTO with_null VALUES (NULL), (1), (2); \
             CREATE TABLE without_null (v BIGINT); \
             INSERT INTO without_null VALUES (1), (2); \
             CREATE TABLE empty (v BIGINT);",
        )
        .expect("IN fixture");

    assert_eq!(
        rows(
            &mut session,
            "SELECT \
               1 IN (SELECT v FROM with_null), \
               1 NOT IN (SELECT v FROM with_null), \
               3 IN (SELECT v FROM with_null), \
               3 NOT IN (SELECT v FROM with_null), \
               NULL IN (SELECT v FROM with_null), \
               NULL NOT IN (SELECT v FROM with_null), \
               NULL IN (SELECT v FROM empty), \
               NULL NOT IN (SELECT v FROM empty), \
               3 IN (SELECT v FROM without_null), \
               3 NOT IN (SELECT v FROM without_null) \
             FROM one",
        ),
        vec![vec![
            boolean(true),
            boolean(false),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            boolean(false),
            boolean(true),
            boolean(false),
            boolean(true),
        ]],
        "a match wins over NULL; otherwise a present NULL makes IN unknown, while an empty set is decisive"
    );
    assert_eq!(
        rows(
            &mut session,
            "SELECT v FROM with_null WHERE v IN (SELECT v FROM without_null) ORDER BY v",
        ),
        vec![vec![int(1)], vec![int(2)]]
    );
    assert!(
        rows(
            &mut session,
            "SELECT v FROM with_null WHERE v NOT IN (SELECT v FROM without_null)",
        )
        .is_empty(),
        "WHERE retains only TRUE, not FALSE or UNKNOWN"
    );
    assert!(matches!(
        session.execute("SELECT 1 IN (SELECT v, v FROM with_null) FROM one"),
        Err(DbError::InvalidOperation(_))
    ));
    assert_eq!(
        session
            .execute("SELECT 'x' IN (SELECT v FROM with_null) FROM one")
            .unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::Text,
            found: DataType::BigInt,
        }
    );
}

#[test]
fn exists_and_not_exists_depend_only_on_whether_the_subquery_has_rows() {
    let (_dir, _database, mut session) = open("exists");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); \
             INSERT INTO one VALUES (1); \
             CREATE TABLE nonempty (a BIGINT, b TEXT); \
             INSERT INTO nonempty VALUES (1, 'x'), (2, 'y'); \
             CREATE TABLE empty (a BIGINT, b TEXT);",
        )
        .expect("EXISTS fixture");

    assert_eq!(
        rows(
            &mut session,
            "SELECT \
               EXISTS (SELECT * FROM empty), \
               NOT EXISTS (SELECT * FROM empty), \
               EXISTS (SELECT * FROM nonempty), \
               NOT EXISTS (SELECT * FROM nonempty), \
               EXISTS (SELECT a FROM nonempty WHERE FALSE) \
             FROM one",
        ),
        vec![vec![
            boolean(false),
            boolean(true),
            boolean(true),
            boolean(false),
            boolean(false),
        ]]
    );
}

#[test]
fn integer_arithmetic_has_precedence_truncates_toward_zero_and_propagates_null() {
    let (_dir, _database, mut session) = open("arithmetic");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); INSERT INTO one VALUES (1);",
        )
        .expect("arithmetic fixture");

    assert_eq!(
        rows(
            &mut session,
            "SELECT \
               2 + 3 * 4, (2 + 3) * 4, 7 / 3, -7 / 3, 7 / -3, -7 / -3, \
               7 % 3, -7 % 3, 7 % -3, -7 % -3, -(-5), \
               NULL + 1, 1 - NULL, NULL * 0, NULL / 0, NULL % 0 \
             FROM one",
        ),
        vec![vec![
            int(14),
            int(20),
            int(2),
            int(-2),
            int(-2),
            int(2),
            int(1),
            int(-1),
            int(1),
            int(-1),
            int(5),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]]
    );
}

#[test]
fn arithmetic_overflow_division_by_zero_and_type_errors_are_classified() {
    let (_dir, _database, mut session) = open("arithmetic-errors");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); INSERT INTO one VALUES (1);",
        )
        .expect("error fixture");

    for sql in [
        "SELECT 9223372036854775807 + 1 FROM one",
        "SELECT -9223372036854775807 - 2 FROM one",
        "SELECT 9223372036854775807 * 2 FROM one",
        "SELECT (-9223372036854775807 - 1) / -1 FROM one",
        "SELECT (-9223372036854775807 - 1) % -1 FROM one",
    ] {
        assert!(
            matches!(session.execute(sql), Err(DbError::NumericOverflow(_))),
            "expected NumericOverflow for {sql}"
        );
    }
    for sql in ["SELECT 1 / 0 FROM one", "SELECT 1 % 0 FROM one"] {
        assert_eq!(session.execute(sql).unwrap_err(), DbError::DivisionByZero);
    }
    for sql in [
        "SELECT 'x' + 1 FROM one",
        "SELECT TRUE * 2 FROM one",
        "SELECT -FALSE FROM one",
    ] {
        assert!(
            matches!(session.execute(sql), Err(DbError::TypeMismatch { .. })),
            "expected TypeMismatch for {sql}"
        );
    }

    let mut negate = session.prepare("SELECT -? FROM one").expect("prepare negation");
    negate.bind(&[int(i64::MIN)]).expect("bind MIN");
    assert!(matches!(
        negate.execute(&mut session),
        Err(DbError::NumericOverflow(_))
    ));
    assert_eq!(rows(&mut session, "SELECT 1 + 1 FROM one"), vec![vec![int(2)]]);
}

#[test]
fn comparisons_and_logical_operators_use_the_full_three_valued_truth_table() {
    let (_dir, _database, mut session) = open("three-valued");
    session
        .execute_script(
            "CREATE TABLE one (id BIGINT PRIMARY KEY); INSERT INTO one VALUES (1);",
        )
        .expect("logic fixture");

    assert_eq!(
        rows(
            &mut session,
            "SELECT \
               NULL = NULL, NULL != 1, NULL < 1, NULL IS NULL, NULL IS NOT NULL, \
               NOT NULL, NULL AND FALSE, NULL AND TRUE, FALSE AND NULL, TRUE AND NULL, \
               NULL OR TRUE, NULL OR FALSE, FALSE OR NULL, TRUE OR NULL \
             FROM one",
        ),
        vec![vec![
            Value::Null,
            Value::Null,
            Value::Null,
            boolean(true),
            boolean(false),
            Value::Null,
            boolean(false),
            Value::Null,
            boolean(false),
            Value::Null,
            boolean(true),
            Value::Null,
            Value::Null,
            boolean(true),
        ]]
    );
    for sql in ["SELECT TRUE < FALSE FROM one", "SELECT FALSE >= TRUE FROM one"] {
        assert!(matches!(
            session.execute(sql),
            Err(DbError::InvalidOperation(_))
        ));
    }
}

#[test]
fn prepared_parameters_work_in_expressions_subqueries_values_and_limits() {
    let (_dir, _database, mut session) = open("parameters");
    session
        .execute_script(
            "CREATE TABLE numbers (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO numbers VALUES (1, 10), (2, 20), (3, NULL), (4, 40); \
             CREATE TABLE inserted (id BIGINT PRIMARY KEY, v BIGINT, label TEXT);",
        )
        .expect("parameter fixture");

    let mut query = session
        .prepare(
            "SELECT id + ? AS adjusted FROM numbers \
             WHERE id IN (SELECT id FROM numbers WHERE v >= ?) \
             ORDER BY id LIMIT ? OFFSET ?",
        )
        .expect("prepare expression query");
    assert_eq!(query.param_count(), 4);
    assert_eq!(query.columns()[0].data_type, Some(DataType::BigInt));
    assert_eq!(
        query.execute(&mut session).unwrap_err(),
        DbError::ParameterCount {
            expected: 4,
            found: 0,
        }
    );
    assert_eq!(
        query.bind(&[int(1), int(2), int(3)]).unwrap_err(),
        DbError::ParameterCount {
            expected: 4,
            found: 3,
        }
    );

    query
        .bind(&[int(100), int(10), int(2), int(0)])
        .expect("first query bind");
    assert_eq!(
        query.execute(&mut session).expect("first query execute").rows,
        vec![vec![int(101)], vec![int(102)]]
    );
    query
        .bind(&[int(1000), int(20), int(1), int(1)])
        .expect("second query bind");
    {
        let mut stream = query.query(&mut session).expect("second query streams");
        assert_eq!(
            stream.next().transpose().expect("stream row"),
            Some(vec![int(1004)])
        );
        assert_eq!(stream.next().transpose().expect("stream end"), None);
    }
    query
        .bind(&[text("wrong"), int(10), int(2), int(0)])
        .expect("type checking occurs at execution");
    assert_eq!(
        query.execute(&mut session).unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::BigInt,
            found: DataType::Text,
        }
    );
    query
        .bind(&[int(0), Value::Null, int(10), int(0)])
        .expect("NULL query bind");
    assert!(query.execute(&mut session).expect("NULL comparison").rows.is_empty());

    let mut null_expression = session.prepare("SELECT id + ? FROM numbers WHERE id = 1").unwrap();
    null_expression.bind(&[Value::Null]).unwrap();
    assert_eq!(
        null_expression.execute(&mut session).unwrap().rows,
        vec![vec![Value::Null]]
    );

    let mut insert = session
        .prepare("INSERT INTO inserted VALUES (?, ? + ?, ?)")
        .expect("prepare parameterized VALUES");
    assert_eq!(insert.param_count(), 4);
    insert
        .bind(&[int(1), int(2), int(3), text("first")])
        .expect("first INSERT bind");
    assert_eq!(insert.execute(&mut session).unwrap().affected, 1);
    insert
        .bind(&[int(2), int(10), int(5), text("second")])
        .expect("second INSERT bind");
    assert_eq!(insert.execute(&mut session).unwrap().affected, 1);
    assert_eq!(
        rows(&mut session, "SELECT id, v, label FROM inserted ORDER BY id"),
        vec![
            vec![int(1), int(5), text("first")],
            vec![int(2), int(15), text("second")],
        ],
        "each execution must use the values from its latest bind"
    );
}

#[test]
fn correlated_and_values_subqueries_are_rejected_without_changing_data() {
    let (_dir, _database, mut session) = open("correlated");
    session
        .execute_script(
            "CREATE TABLE parents (id BIGINT PRIMARY KEY, v BIGINT); \
             INSERT INTO parents VALUES (1, 10), (2, 20); \
             CREATE TABLE children (id BIGINT PRIMARY KEY, parent_id BIGINT); \
             INSERT INTO children VALUES (100, 1);",
        )
        .expect("correlated fixture");
    let before = rows(&mut session, "SELECT id, v FROM parents ORDER BY id");

    for sql in [
        "SELECT (SELECT children.id FROM children WHERE children.parent_id = parents.id) FROM parents",
        "SELECT id FROM parents WHERE id IN \
         (SELECT parent_id FROM children WHERE children.id = parents.id)",
        "SELECT id FROM parents WHERE EXISTS \
         (SELECT id FROM children WHERE children.parent_id = parents.id)",
        "SELECT id FROM parents WHERE EXISTS \
         (SELECT id FROM children WHERE parent_id = v)",
        "UPDATE parents SET v = \
         (SELECT id FROM children WHERE children.parent_id = parents.id) WHERE id = 1",
    ] {
        assert_eq!(
            session.execute(sql).unwrap_err(),
            DbError::Unsupported("correlated subquery".into()),
            "correlated subquery must be rejected for {sql}"
        );
    }
    assert_eq!(
        session
            .execute("INSERT INTO parents VALUES (3, (SELECT id FROM children))")
            .unwrap_err(),
        DbError::Unsupported("subquery in VALUES".into())
    );
    assert_eq!(rows(&mut session, "SELECT id, v FROM parents ORDER BY id"), before);
}
