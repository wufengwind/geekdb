//! QA-SQL 独立验收：`cargo test --test acceptance_sql`。
//!
//! 预期结果由 `spec/semantics.md` 推导，不依赖 `src/` 内部实现细节。
//! 每个用例使用系统临时目录下的独立数据目录，结束时删除。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use geekdb::{DataType, Database, DbError, ResultKind, Value};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "geekdb-acceptance-sql-{tag}-{}-{unique}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create acceptance data dir");
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn open(dir: &TempDir) -> Database {
    Database::open(dir.path()).expect("open database")
}

fn select(db: &mut Database, sql: &str) -> Vec<Vec<Value>> {
    let result = db.execute(sql).expect("select should succeed");
    assert_eq!(result.kind, ResultKind::Select, "expected a SELECT result");
    assert_eq!(result.affected, 0, "SELECT must not report affected rows");
    result.rows
}

fn ids(db: &mut Database, sql: &str) -> Vec<i64> {
    select(db, sql)
        .into_iter()
        .map(|row| match &row[0] {
            Value::BigInt(id) => *id,
            other => panic!("expected BIGINT id, found {other:?}"),
        })
        .collect()
}

fn big(value: i64) -> Value {
    Value::BigInt(value)
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

#[test]
fn types_and_null_constraints_follow_the_schema() {
    let dir = TempDir::new("types");
    let mut db = open(&dir);

    db.execute(
        "CREATE TABLE items (id BIGINT PRIMARY KEY, qty BIGINT, ok BOOLEAN, label TEXT)",
    )
    .expect("create table");

    let inserted = db
        .execute("INSERT INTO items VALUES (1, -5, TRUE, 'it''s')")
        .expect("insert mixed types");
    assert_eq!(inserted.kind, ResultKind::Insert);
    assert_eq!(inserted.affected, 1);
    assert!(inserted.columns.is_empty());
    assert!(inserted.rows.is_empty());

    assert_eq!(
        select(&mut db, "SELECT * FROM items"),
        vec![vec![big(1), big(-5), Value::Boolean(true), text("it's")]]
    );

    db.execute("INSERT INTO items (id, label) VALUES (2, 'two')")
        .expect("insert with column list");
    assert_eq!(
        select(&mut db, "SELECT * FROM items")[1],
        vec![big(2), Value::Null, Value::Null, text("two")]
    );

    assert_eq!(
        db.execute("INSERT INTO items (label) VALUES ('missing id')")
            .unwrap_err(),
        DbError::NotNullViolation {
            table: "items".into(),
            column: "id".into(),
        }
    );
    assert_eq!(
        db.execute("INSERT INTO items VALUES (NULL, 1, TRUE, 'x')")
            .unwrap_err(),
        DbError::NotNullViolation {
            table: "items".into(),
            column: "id".into(),
        }
    );
    assert_eq!(
        db.execute("INSERT INTO items VALUES (3, 'three', TRUE, 'x')")
            .unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::BigInt,
            found: DataType::Text,
        }
    );
    assert_eq!(
        db.execute("INSERT INTO items VALUES (3, 3, 1, 'x')")
            .unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: DataType::BigInt,
        }
    );

    assert_eq!(
        db.execute("SELECT * FROM items WHERE label = 1")
            .unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::Text,
            found: DataType::BigInt,
        }
    );
    assert!(matches!(
        db.execute("SELECT * FROM items WHERE ok > FALSE")
            .unwrap_err(),
        DbError::InvalidOperation(_)
    ));

    assert_eq!(select(&mut db, "SELECT * FROM items").len(), 2);
    assert!(!db.in_transaction());
    assert!(!db.is_faulted());
}

#[test]
fn identifiers_are_case_insensitive_and_projection_may_repeat() {
    let dir = TempDir::new("identifiers");
    let mut db = open(&dir);

    db.execute("CREATE TABLE Users (ID BIGINT PRIMARY KEY, Name TEXT)")
        .expect("create table");
    db.execute("INSERT INTO USERS VALUES (1, 'alice')").unwrap();

    let result = db
        .execute("SELECT NaMe, id, name FROM USERS WHERE ID = 1")
        .unwrap();
    assert_eq!(result.kind, ResultKind::Select);
    assert_eq!(result.columns, vec!["name", "id", "name"]);
    assert_eq!(
        result.rows,
        vec![vec![text("alice"), big(1), text("alice")]]
    );
}

#[test]
fn where_uses_three_valued_logic() {
    let dir = TempDir::new("null_logic");
    let mut db = open(&dir);

    db.execute("CREATE TABLE flags (id BIGINT PRIMARY KEY, flag BOOLEAN)")
        .expect("create table");
    db.execute("INSERT INTO flags VALUES (1, TRUE)").unwrap();
    db.execute("INSERT INTO flags VALUES (2, FALSE)").unwrap();
    db.execute("INSERT INTO flags VALUES (3, NULL)").unwrap();

    assert_eq!(ids(&mut db, "SELECT id FROM flags WHERE flag"), vec![1]);
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE NOT flag"),
        vec![2]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag = TRUE"),
        vec![1]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag != TRUE"),
        vec![2]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag = NULL"),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag IS NULL"),
        vec![3]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag IS NOT NULL"),
        vec![1, 2]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag OR TRUE"),
        vec![1, 2, 3]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag AND FALSE"),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag OR FALSE"),
        vec![1]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE flag AND TRUE"),
        vec![1]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE NULL"),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE NOT NULL"),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM flags WHERE (flag = TRUE) IS NULL"),
        vec![3]
    );
}

#[test]
fn expression_precedence_matches_the_contract() {
    let dir = TempDir::new("precedence");
    let mut db = open(&dir);

    db.execute("CREATE TABLE p (id BIGINT PRIMARY KEY, a BIGINT, b BIGINT)")
        .expect("create table");
    for (id, a, b) in [(1, 1, 1), (2, 1, 2), (3, 2, 1), (4, 2, 2), (5, 3, 1)] {
        db.execute(&format!("INSERT INTO p VALUES ({id}, {a}, {b})"))
            .unwrap();
    }

    assert_eq!(
        ids(&mut db, "SELECT id FROM p WHERE a = 1 OR a = 2 AND b = 2"),
        vec![1, 2, 4]
    );
    assert_eq!(
        ids(
            &mut db,
            "SELECT id FROM p WHERE (a = 1 OR a = 2) AND b = 2"
        ),
        vec![2, 4]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM p WHERE NOT a = 1 AND b = 1"),
        vec![3, 5]
    );
    assert_eq!(
        ids(
            &mut db,
            "SELECT id FROM p WHERE NOT (a = 1 AND b = 1)"
        ),
        vec![2, 3, 4, 5]
    );
    assert_eq!(
        ids(
            &mut db,
            "SELECT id FROM p WHERE a = 1 OR a = 2 AND b = 1 OR a = 3"
        ),
        vec![1, 2, 3, 5]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM p WHERE NOT a = 1 OR b = 2"),
        vec![2, 3, 4, 5]
    );
    assert_eq!(
        ids(&mut db, "SELECT id FROM p WHERE a > -1"),
        vec![1, 2, 3, 4, 5]
    );
}

#[test]
fn primary_key_is_non_null_and_unique_across_insert_and_update() {
    let dir = TempDir::new("primary_key");
    let mut db = open(&dir);

    db.execute("CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT)")
        .expect("create table");
    db.execute("INSERT INTO users VALUES (1, 'alice')").unwrap();

    assert_eq!(
        db.execute("INSERT INTO users VALUES (1, 'duplicate')")
            .unwrap_err(),
        DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: big(1),
        }
    );
    assert_eq!(
        db.execute("INSERT INTO users VALUES (NULL, 'no id')")
            .unwrap_err(),
        DbError::NotNullViolation {
            table: "users".into(),
            column: "id".into(),
        }
    );
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice")]]
    );

    db.execute("INSERT INTO users VALUES (2, 'bob')").unwrap();
    assert_eq!(
        db.execute("UPDATE users SET id = 1 WHERE id = 2")
            .unwrap_err(),
        DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: big(1),
        }
    );
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice")], vec![big(2), text("bob")]]
    );

    let moved = db.execute("UPDATE users SET id = 3 WHERE id = 2").unwrap();
    assert_eq!(moved.kind, ResultKind::Update);
    assert_eq!(moved.affected, 1);
    let same = db.execute("UPDATE users SET id = 3 WHERE id = 3").unwrap();
    assert_eq!(same.affected, 1);
    db.execute("INSERT INTO users VALUES (2, 'carol')").unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("alice")],
            vec![big(3), text("bob")],
            vec![big(2), text("carol")],
        ]
    );
}

#[test]
fn update_changes_only_the_named_columns() {
    let dir = TempDir::new("update_columns");
    let mut db = open(&dir);

    db.execute(
        "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN, note TEXT)",
    )
    .expect("create table");
    db.execute("INSERT INTO users VALUES (1, 'alice', TRUE, 'first')")
        .unwrap();
    db.execute("INSERT INTO users VALUES (2, 'bob', FALSE, 'second')")
        .unwrap();

    let updated = db
        .execute("UPDATE users SET name = 'ALICE' WHERE id = 1")
        .unwrap();
    assert_eq!(updated.kind, ResultKind::Update);
    assert_eq!(updated.affected, 1);
    assert!(updated.columns.is_empty());
    assert!(updated.rows.is_empty());
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("ALICE"), Value::Boolean(true), text("first")],
            vec![big(2), text("bob"), Value::Boolean(false), text("second")],
        ]
    );

    let updated = db
        .execute("UPDATE users SET active = TRUE, note = NULL WHERE id = 2")
        .unwrap();
    assert_eq!(updated.affected, 1);
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("ALICE"), Value::Boolean(true), text("first")],
            vec![big(2), text("bob"), Value::Boolean(true), Value::Null],
        ]
    );

    let none = db
        .execute("UPDATE users SET name = 'nobody' WHERE id = 99")
        .unwrap();
    assert_eq!(none.kind, ResultKind::Update);
    assert_eq!(none.affected, 0);
    assert!(none.columns.is_empty());
    assert!(none.rows.is_empty());

    let no_op = db.execute("UPDATE users SET active = TRUE").unwrap();
    assert_eq!(no_op.affected, 2);
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("ALICE"), Value::Boolean(true), text("first")],
            vec![big(2), text("bob"), Value::Boolean(true), Value::Null],
        ]
    );
}

#[test]
fn multi_row_mutation_failure_is_statement_atomic() {
    let dir = TempDir::new("statement_atomicity");
    let mut db = open(&dir);

    db.execute("CREATE TABLE t (id BIGINT PRIMARY KEY, n BIGINT)")
        .expect("create table");
    db.execute("INSERT INTO t VALUES (1, 10)").unwrap();
    db.execute("INSERT INTO t VALUES (2, 20)").unwrap();
    db.execute("INSERT INTO t VALUES (3, 30)").unwrap();
    let before = vec![
        vec![big(1), big(10)],
        vec![big(2), big(20)],
        vec![big(3), big(30)],
    ];

    assert_eq!(
        db.execute("UPDATE t SET id = 10 WHERE id <= 2")
            .unwrap_err(),
        DbError::PrimaryKeyViolation {
            table: "t".into(),
            key: big(10),
        }
    );
    assert_eq!(select(&mut db, "SELECT * FROM t"), before);
    assert!(!db.in_transaction());
    assert!(!db.is_faulted());

    assert_eq!(
        db.execute("UPDATE t SET n = 'wrong' WHERE id >= 2")
            .unwrap_err(),
        DbError::TypeMismatch {
            expected: DataType::BigInt,
            found: DataType::Text,
        }
    );
    assert_eq!(select(&mut db, "SELECT * FROM t"), before);

    db.execute("BEGIN").unwrap();
    db.execute("INSERT INTO t VALUES (4, 40)").unwrap();
    assert_eq!(
        db.execute("UPDATE t SET id = 20 WHERE id >= 3")
            .unwrap_err(),
        DbError::PrimaryKeyViolation {
            table: "t".into(),
            key: big(20),
        }
    );
    assert!(db.in_transaction());
    assert_eq!(
        select(&mut db, "SELECT * FROM t"),
        vec![
            vec![big(1), big(10)],
            vec![big(2), big(20)],
            vec![big(3), big(30)],
            vec![big(4), big(40)],
        ]
    );
    db.execute("ROLLBACK").unwrap();
    assert_eq!(select(&mut db, "SELECT * FROM t"), before);
}

#[test]
fn explicit_transaction_remains_usable_after_statement_and_control_errors() {
    let dir = TempDir::new("txn_errors");
    let mut db = open(&dir);

    db.execute("CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT)")
        .expect("create table");

    assert_eq!(
        db.execute("COMMIT").unwrap_err(),
        DbError::NoActiveTransaction
    );
    assert_eq!(
        db.execute("ROLLBACK").unwrap_err(),
        DbError::NoActiveTransaction
    );

    db.execute("BEGIN").unwrap();
    assert!(db.in_transaction());
    assert_eq!(
        db.execute("BEGIN").unwrap_err(),
        DbError::TransactionAlreadyActive
    );
    assert!(db.in_transaction());

    db.execute("INSERT INTO users VALUES (1, 'alice')").unwrap();
    assert_eq!(
        db.execute("INSERT INTO users VALUES (1, 'duplicate')")
            .unwrap_err(),
        DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: big(1),
        }
    );
    assert!(db.in_transaction());
    assert_eq!(
        db.execute("UPDATE users SET missing = 1 WHERE id = 1")
            .unwrap_err(),
        DbError::UnknownColumn("missing".into())
    );
    assert!(db.in_transaction());
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice")]]
    );

    db.execute("INSERT INTO users VALUES (2, 'bob')").unwrap();
    db.execute("COMMIT").unwrap();
    assert!(!db.in_transaction());
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice")], vec![big(2), text("bob")]]
    );
}

#[test]
fn autocommit_commit_rollback_and_read_your_writes() {
    let dir = TempDir::new("transactions");
    let mut db = open(&dir);

    db.execute("CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT, active BOOLEAN)")
        .expect("create table");

    db.execute("INSERT INTO users VALUES (1, 'alice', TRUE)")
        .unwrap();
    assert!(!db.in_transaction());
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice"), Value::Boolean(true)]]
    );

    db.execute("BEGIN").unwrap();
    db.execute("INSERT INTO users VALUES (2, 'bob', FALSE)")
        .unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("alice"), Value::Boolean(true)],
            vec![big(2), text("bob"), Value::Boolean(false)],
        ]
    );
    db.execute("UPDATE users SET name = 'bobby' WHERE id = 2")
        .unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users")[1],
        vec![big(2), text("bobby"), Value::Boolean(false)]
    );
    db.execute("DELETE FROM users WHERE id = 1").unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(2), text("bobby"), Value::Boolean(false)]]
    );
    db.execute("ROLLBACK").unwrap();
    assert!(!db.in_transaction());
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice"), Value::Boolean(true)]]
    );

    db.execute("BEGIN").unwrap();
    db.execute("INSERT INTO users VALUES (3, 'carol', TRUE)")
        .unwrap();
    db.execute("COMMIT").unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("alice"), Value::Boolean(true)],
            vec![big(3), text("carol"), Value::Boolean(true)],
        ]
    );

    db.execute("UPDATE users SET name = 'alice2' WHERE id = 1")
        .unwrap();
    db.execute("DELETE FROM users WHERE id = 3").unwrap();
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![vec![big(1), text("alice2"), Value::Boolean(true)]]
    );
}

#[test]
fn only_committed_state_is_visible_after_restart() {
    let dir = TempDir::new("restart");

    {
        let mut db = open(&dir);
        db.execute("CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT)")
            .expect("create table");
        db.execute("INSERT INTO users VALUES (1, 'alice')").unwrap();
        db.execute("BEGIN").unwrap();
        db.execute("INSERT INTO users VALUES (2, 'bob')").unwrap();
        db.execute("COMMIT").unwrap();
        db.execute("BEGIN").unwrap();
        db.execute("INSERT INTO users VALUES (3, 'uncommitted')")
            .unwrap();
    }

    {
        let mut db = open(&dir);
        assert!(!db.in_transaction());
        assert!(!db.is_faulted());
        assert_eq!(
            select(&mut db, "SELECT * FROM users"),
            vec![vec![big(1), text("alice")], vec![big(2), text("bob")]]
        );

        db.execute("UPDATE users SET name = 'ALICE' WHERE id = 1")
            .unwrap();
        db.execute("DELETE FROM users WHERE id = 2").unwrap();
        db.execute("INSERT INTO users VALUES (4, 'dave')").unwrap();
        db.execute("BEGIN").unwrap();
        db.execute("INSERT INTO users VALUES (5, 'rolled back')")
            .unwrap();
        db.execute("ROLLBACK").unwrap();
    }

    {
        let mut db = open(&dir);
        assert_eq!(
            select(&mut db, "SELECT * FROM users"),
            vec![vec![big(1), text("ALICE")], vec![big(4), text("dave")]]
        );
        db.execute("INSERT INTO users VALUES (6, 'frank')").unwrap();
    }

    let mut db = open(&dir);
    assert_eq!(
        select(&mut db, "SELECT * FROM users"),
        vec![
            vec![big(1), text("ALICE")],
            vec![big(4), text("dave")],
            vec![big(6), text("frank")],
        ]
    );
}
#[test]
fn deleting_all_rows_keeps_the_table_across_restart() {
    let dir = TempDir::new("delete_all");
    {
        let mut db = open(&dir);
        db.execute("CREATE TABLE t (id BIGINT PRIMARY KEY)")
            .expect("create table");
        db.execute("INSERT INTO t VALUES (1)").unwrap();
        db.execute("INSERT INTO t VALUES (2)").unwrap();
        let deleted = db.execute("DELETE FROM t").unwrap();
        assert_eq!(deleted.kind, ResultKind::Delete);
        assert_eq!(deleted.affected, 2);
        assert!(deleted.columns.is_empty());
        assert!(deleted.rows.is_empty());
        assert_eq!(select(&mut db, "SELECT * FROM t"), Vec::<Vec<Value>>::new());
    }

    {
        let mut db = open(&dir);
        assert_eq!(select(&mut db, "SELECT * FROM t"), Vec::<Vec<Value>>::new());
        db.execute("INSERT INTO t VALUES (3)").unwrap();
    }

    let mut db = open(&dir);
    assert_eq!(select(&mut db, "SELECT * FROM t"), vec![vec![big(3)]]);
}
