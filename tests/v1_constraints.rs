//! tests/v1_constraints.rs — PK/UNIQUE/NOT NULL/CHECK/FK execution on the v1
//! storage layer (R07, `spec/v1/sql.md` §4.6).
//!
//! Every failing statement is rolled back through the undo statement image, so
//! the tests assert both the error variant and that no partial row/index change
//! survives.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::catalog_v1::{CatalogCache, ColumnSpec, TableDef};
use geekdb::v1::keycode::encode_key;
use geekdb::v1::pager::{page_checksum, Meta, Pager, PAGE_SIZE};
use geekdb::v1::undo::UndoLog;
use geekdb::{DataType, DbError, TxnId, Value};

const OWNER: TxnId = 1;
const CAPACITY_PAGES: usize = 256;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-constraints-{}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed),
            name
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn data_file(&self) -> PathBuf {
        self.path.join("data.gdb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn meta_from_pool(pool: &mut BufferPool) -> Meta {
    pool.fetch(0).unwrap();
    let result = (|| {
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(0).unwrap());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        Meta::decode(&image).unwrap()
    })();
    pool.unpin(0);
    result
}

struct Db {
    dir: TempDir,
    pool: BufferPool,
    catalog: CatalogCache,
    undo: UndoLog,
    meta: Meta,
    lsn: u64,
}

impl Db {
    fn new(name: &str) -> Db {
        let dir = TempDir::new(name);
        let pager = Pager::create(&dir.data_file()).unwrap();
        let pool = BufferPool::new(pager, CAPACITY_PAGES).unwrap();
        Db {
            dir,
            pool,
            catalog: CatalogCache::new(),
            undo: UndoLog::new(),
            meta: Meta::new(),
            lsn: 0,
        }
    }

    fn begin_statement(&mut self) {
        self.undo.begin_statement(&self.pool);
    }

    fn commit(&mut self) {
        self.lsn += 1;
        for id in self.pool.dirty_of(OWNER) {
            self.pool.release_owner(id, self.lsn).unwrap();
        }
        let meta = meta_from_pool(&mut self.pool);
        self.pool.pager().set_durable_pages(meta.total_pages);
        self.pool.flush_committed().unwrap();
        self.undo.commit_clear();
        self.meta = meta_from_pool(&mut self.pool);
    }

    fn rollback_statement(&mut self) {
        self.catalog
            .rollback_statement(&mut self.pool, &mut self.undo)
            .unwrap();
    }

    fn try_create_table(&mut self, def: TableDef) -> Result<(), DbError> {
        self.begin_statement();
        self.catalog
            .create_table(&mut self.pool, &mut self.meta, def, OWNER, &mut self.undo)
    }

    fn create_table(&mut self, def: TableDef) {
        self.try_create_table(def).unwrap();
    }

    fn try_insert(&mut self, table: &str, row: Vec<Value>) -> Result<Vec<u8>, DbError> {
        self.begin_statement();
        self.catalog
            .insert_row(&mut self.pool, table, row, OWNER, &mut self.undo)
    }

    fn insert(&mut self, table: &str, row: Vec<Value>) -> Vec<u8> {
        self.try_insert(table, row).unwrap()
    }

    fn try_update(
        &mut self,
        table: &str,
        key: &[u8],
        row: Vec<Value>,
    ) -> Result<Vec<u8>, DbError> {
        self.begin_statement();
        self.catalog
            .update_row(&mut self.pool, table, key, row, OWNER, &mut self.undo)
    }

    fn try_delete(&mut self, table: &str, key: &[u8]) -> Result<bool, DbError> {
        self.begin_statement();
        self.catalog
            .delete_row(&mut self.pool, table, key, OWNER, &mut self.undo)
    }

    fn rows(&mut self, table: &str) -> Vec<Vec<Value>> {
        let mut stats = geekdb::v1::stats::ExecStats::default();
        self.catalog
            .scan_rows(&mut self.pool, table, &mut stats)
            .unwrap()
            .into_iter()
            .map(|stored| stored.row)
            .collect()
    }

    fn lookup(&mut self, table: &str, key: &[u8]) -> Option<Vec<Value>> {
        let mut stats = geekdb::v1::stats::ExecStats::default();
        self.catalog
            .lookup_row(&mut self.pool, table, key, &mut stats)
            .unwrap()
    }

    fn reopen(&mut self) {
        let mut pager = Pager::open(&self.dir.data_file()).unwrap();
        let root = pager.read_meta().unwrap().catalog_root;
        let pool = BufferPool::new(pager, CAPACITY_PAGES).unwrap();
        let shared = Arc::new(Mutex::new(pool));
        let catalog = CatalogCache::load(&shared, root).unwrap();
        self.pool = Arc::try_unwrap(shared)
            .map_err(|_| "catalog load leaked a pool reference")
            .unwrap()
            .into_inner()
            .unwrap();
        self.catalog = catalog;
        self.undo = UndoLog::new();
        self.meta = meta_from_pool(&mut self.pool);
    }
}

fn column(
    name: &str,
    data_type: DataType,
    nullable: bool,
    primary_key: bool,
    unique: bool,
    check_sql: Option<&str>,
) -> ColumnSpec {
    ColumnSpec {
        name: name.to_string(),
        data_type,
        nullable,
        primary_key,
        unique,
        check_sql: check_sql.map(str::to_string),
    }
}

fn table_def(name: &str, columns: Vec<ColumnSpec>, pk: Option<usize>) -> TableDef {
    TableDef {
        name: name.to_string(),
        table_id: 0,
        columns,
        pk_column: pk,
        row_root: 0,
        next_rowid: 1,
        indexes: Vec::new(),
        foreign_keys: Vec::new(),
    }
}

fn pk(value: i64) -> Vec<u8> {
    encode_key(&[Value::BigInt(value)])
}

// ---------------------------------------------------------------------------
// NOT NULL
// ---------------------------------------------------------------------------

#[test]
fn not_null_rejects_insert_and_update_without_partial_changes() {
    let mut db = Db::new("not-null");
    db.create_table(table_def(
        "people",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("name", DataType::Text, false, false, false, None),
        ],
        Some(0),
    ));

    let err = db
        .try_insert("people", vec![Value::BigInt(1), Value::Null])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::NotNullViolation {
            table: "people".into(),
            column: "name".into(),
        }
    );
    db.rollback_statement();
    assert!(db.rows("people").is_empty());

    db.insert("people", vec![Value::BigInt(1), Value::Text("alice".into())]);
    db.commit();

    let err = db
        .try_update(
            "people",
            &pk(1),
            vec![Value::BigInt(1), Value::Null],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::NotNullViolation {
            table: "people".into(),
            column: "name".into(),
        }
    );
    db.rollback_statement();
    assert_eq!(
        db.lookup("people", &pk(1)).unwrap(),
        vec![Value::BigInt(1), Value::Text("alice".into())]
    );

    // PRIMARY KEY implies NOT NULL even if a caller constructs an inconsistent
    // ColumnSpec directly.
    let err = db
        .try_insert("people", vec![Value::Null, Value::Text("nobody".into())])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::NotNullViolation {
            table: "people".into(),
            column: "id".into(),
        }
    );
    db.rollback_statement();
    assert_eq!(db.rows("people").len(), 1);
}

// ---------------------------------------------------------------------------
// CHECK
// ---------------------------------------------------------------------------

#[test]
fn check_false_is_rejected_and_null_passes() {
    let mut db = Db::new("check-basic");
    db.create_table(table_def(
        "scores",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("score", DataType::BigInt, true, false, false, Some("score > 0")),
            column("label", DataType::Text, true, false, false, Some("label != 'bad'")),
        ],
        Some(0),
    ));

    db.insert(
        "scores",
        vec![Value::BigInt(1), Value::BigInt(5), Value::Null],
    );
    db.insert("scores", vec![Value::BigInt(2), Value::Null, Value::Null]);
    db.commit();

    let err = db
        .try_insert(
            "scores",
            vec![Value::BigInt(3), Value::BigInt(0), Value::Null],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::CheckViolation {
            table: "scores".into(),
            expr: "score > 0".into(),
        }
    );
    db.rollback_statement();
    assert!(db.lookup("scores", &pk(3)).is_none());

    let err = db
        .try_insert(
            "scores",
            vec![Value::BigInt(4), Value::BigInt(1), Value::Text("bad".into())],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::CheckViolation {
            table: "scores".into(),
            expr: "label != 'bad'".into(),
        }
    );
    db.rollback_statement();

    // CHECK is re-evaluated for the new row on UPDATE.
    let err = db
        .try_update(
            "scores",
            &pk(1),
            vec![Value::BigInt(1), Value::BigInt(-1), Value::Null],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::CheckViolation {
            table: "scores".into(),
            expr: "score > 0".into(),
        }
    );
    db.rollback_statement();
    assert_eq!(db.lookup("scores", &pk(1)).unwrap()[1], Value::BigInt(5));

    // The persisted schema keeps enforcing CHECK after reopen.
    db.commit();
    db.reopen();
    let err = db
        .try_insert(
            "scores",
            vec![Value::BigInt(5), Value::BigInt(0), Value::Null],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::CheckViolation { .. }));
    db.rollback_statement();
    assert_eq!(db.rows("scores").len(), 2);
}

#[test]
fn check_evaluates_three_valued_logic_in_and_arithmetic() {
    let mut db = Db::new("check-expressions");
    db.create_table(table_def(
        "ranges",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column(
                "v",
                DataType::BigInt,
                true,
                false,
                false,
                Some("v > 0 and v < 10"),
            ),
        ],
        Some(0),
    ));
    db.insert("ranges", vec![Value::BigInt(1), Value::BigInt(5)]);
    // NULL operand makes the whole AND NULL, which passes.
    db.insert("ranges", vec![Value::BigInt(2), Value::Null]);
    let err = db
        .try_insert("ranges", vec![Value::BigInt(3), Value::BigInt(10)])
        .unwrap_err();
    assert!(matches!(err, DbError::CheckViolation { .. }));
    db.rollback_statement();
    db.commit();

    let mut in_list = Db::new("check-in");
    in_list.create_table(table_def(
        "pick",
        vec![
            column("id", DataType::BigInt, false, true, false, Some("id in (1, 2, 3)")),
            column("note", DataType::Text, true, false, false, None),
        ],
        Some(0),
    ));
    in_list.insert("pick", vec![Value::BigInt(2), Value::Null]);
    let err = in_list
        .try_insert("pick", vec![Value::BigInt(4), Value::Null])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::CheckViolation {
            table: "pick".into(),
            expr: "id in (1, 2, 3)".into(),
        }
    );
    in_list.rollback_statement();
    in_list.commit();

    let mut arithmetic = Db::new("check-arithmetic");
    arithmetic.create_table(table_def(
        "math",
        vec![
            column("id", DataType::BigInt, false, true, false, Some("id + 1 > 0")),
            column("note", DataType::Text, true, false, false, None),
        ],
        Some(0),
    ));
    arithmetic.insert("math", vec![Value::BigInt(1), Value::Null]);
    let err = arithmetic
        .try_insert("math", vec![Value::BigInt(i64::MAX), Value::Null])
        .unwrap_err();
    assert!(
        matches!(err, DbError::NumericOverflow(_)),
        "CHECK arithmetic must use checked BIGINT arithmetic, got {err:?}"
    );
    arithmetic.rollback_statement();
    assert!(arithmetic.lookup("math", &pk(i64::MAX)).is_none());
    assert!(arithmetic.lookup("math", &pk(1)).is_some());
}

#[test]
fn check_ddl_rejects_unknown_columns_parameters_and_subqueries() {
    let mut db = Db::new("check-ddl");
    let unknown = table_def(
        "bad_column",
        vec![column(
            "id",
            DataType::BigInt,
            false,
            true,
            false,
            Some("missing > 0"),
        )],
        Some(0),
    );
    let err = db.try_create_table(unknown).unwrap_err();
    assert!(
        matches!(err, DbError::UnknownColumn(_)),
        "CHECK must reference declared columns, got {err:?}"
    );
    db.rollback_statement();
    assert!(db.catalog.get("bad_column").is_none());

    let parameter = table_def(
        "bad_param",
        vec![column(
            "id",
            DataType::BigInt,
            false,
            true,
            false,
            Some("id = ?"),
        )],
        Some(0),
    );
    let err = db.try_create_table(parameter).unwrap_err();
    assert!(matches!(err, DbError::Syntax(_)), "parameters are not allowed, got {err:?}");
    db.rollback_statement();

    let subquery = table_def(
        "bad_subquery",
        vec![column(
            "id",
            DataType::BigInt,
            false,
            true,
            false,
            Some("id in (select id from bad_subquery)"),
        )],
        Some(0),
    );
    let err = db.try_create_table(subquery).unwrap_err();
    assert!(
        matches!(err, DbError::Unsupported(_)),
        "subqueries are not allowed, got {err:?}"
    );
    db.rollback_statement();
    assert!(db.catalog.get("bad_param").is_none());
    assert!(db.catalog.get("bad_subquery").is_none());
}

// ---------------------------------------------------------------------------
// Statement atomicity across multiple row checks
// ---------------------------------------------------------------------------

#[test]
fn multi_row_statement_rolls_back_all_rows_on_a_later_constraint_failure() {
    let mut db = Db::new("multi-row");
    db.create_table(table_def(
        "users",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("email", DataType::Text, true, false, true, None),
        ],
        Some(0),
    ));
    db.begin_statement();
    db.catalog
        .insert_row(
            &mut db.pool,
            "users",
            vec![Value::BigInt(1), Value::Text("a@example.test".into())],
            OWNER,
            &mut db.undo,
        )
        .unwrap();
    let err = db
        .catalog
        .insert_row(
            &mut db.pool,
            "users",
            vec![Value::BigInt(1), Value::Text("b@example.test".into())],
            OWNER,
            &mut db.undo,
        )
        .unwrap_err();
    assert!(matches!(err, DbError::PrimaryKeyViolation { .. }));
    db.rollback_statement();
    db.commit();

    assert!(db.rows("users").is_empty(), "statement rollback must undo earlier rows");
    db.reopen();
    assert!(db.rows("users").is_empty());
}

#[test]
fn multi_row_statement_root_split_rolls_back_and_table_stays_usable() {
    let mut db = Db::new("multi-row-split");
    db.create_table(table_def(
        "numbers",
        vec![column("id", DataType::BigInt, false, true, false, None)],
        Some(0),
    ));
    db.commit();

    // Insert enough rows into one statement to force the primary-key B+Tree
    // root (and therefore the cached TableDef.row_root) to advance. A later
    // duplicate rollback used to leave the in-memory cache pointing at a
    // truncated page, making the table unusable for the rest of the session.
    db.begin_statement();
    for id in 1..=400 {
        db.catalog
            .insert_row(
                &mut db.pool,
                "numbers",
                vec![Value::BigInt(id)],
                OWNER,
                &mut db.undo,
            )
            .unwrap();
    }
    let err = db
        .catalog
        .insert_row(
            &mut db.pool,
            "numbers",
            vec![Value::BigInt(7)],
            OWNER,
            &mut db.undo,
        )
        .unwrap_err();
    assert!(matches!(err, DbError::PrimaryKeyViolation { .. }));
    db.rollback_statement();

    assert!(db.rows("numbers").is_empty(), "the whole statement must roll back");
    assert!(db.lookup("numbers", &pk(7)).is_none());

    // The same session can still read and write the rolled-back table.
    db.insert("numbers", vec![Value::BigInt(1)]);
    assert_eq!(
        db.lookup("numbers", &pk(1)).unwrap(),
        vec![Value::BigInt(1)]
    );

    db.commit();
    db.reopen();
    assert_eq!(db.rows("numbers").len(), 1);
}

// ---------------------------------------------------------------------------
// PK vs UNIQUE error precedence and FK NULL handling
// ---------------------------------------------------------------------------

#[test]
fn primary_key_and_unique_violations_are_distinct() {
    let mut db = Db::new("pk-unique");
    db.create_table(table_def(
        "users",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("email", DataType::Text, true, false, false, None),
            column("name", DataType::Text, true, false, false, None),
        ],
        Some(0),
    ));
    // Add an explicit secondary unique index, plus an implicit one may exist
    // only when column.unique is true; use CREATE INDEX through the API instead.
    db.begin_statement();
    db.catalog
        .create_index(
            &mut db.pool,
            &mut db.meta,
            "users_email_unique",
            "users",
            1,
            true,
            OWNER,
            &mut db.undo,
        )
        .unwrap();
    db.insert(
        "users",
        vec![
            Value::BigInt(1),
            Value::Text("a@example.test".into()),
            Value::Text("alice".into()),
        ],
    );
    db.commit();

    // A row violating PK and UNIQUE simultaneously reports PK.
    let err = db
        .try_insert(
            "users",
            vec![
                Value::BigInt(1),
                Value::Text("a@example.test".into()),
                Value::Text("other".into()),
            ],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::PrimaryKeyViolation { .. }), "got {err:?}");
    db.rollback_statement();

    let err = db
        .try_insert(
            "users",
            vec![
                Value::BigInt(2),
                Value::Text("a@example.test".into()),
                Value::Text("other".into()),
            ],
        )
        .unwrap_err();
    assert!(
        matches!(err, DbError::UniqueViolation { .. }),
        "a non-PK duplicate reports UniqueViolation, got {err:?}"
    );
    db.rollback_statement();
    assert_eq!(db.rows("users").len(), 1);
}

#[test]
fn foreign_key_rejects_missing_parent_and_accepts_null() {
    let mut db = Db::new("fk");
    db.create_table(table_def(
        "parents",
        vec![column("id", DataType::BigInt, false, true, false, None)],
        Some(0),
    ));
    let mut child = table_def(
        "children",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("parent_id", DataType::BigInt, true, false, false, None),
        ],
        Some(0),
    );
    child.foreign_keys.push(geekdb::v1::catalog_v1::ForeignKeyDef {
        column: 1,
        parent_table: "parents".into(),
        parent_column: "id".into(),
    });
    db.create_table(child);
    db.insert("parents", vec![Value::BigInt(1)]);
    db.insert("children", vec![Value::BigInt(10), Value::Null]);
    db.insert("children", vec![Value::BigInt(11), Value::BigInt(1)]);
    let err = db
        .try_insert("children", vec![Value::BigInt(12), Value::BigInt(2)])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "children".into(),
            column: "parent_id".into(),
            parent: "parents.id".into(),
        }
    );
    db.rollback_statement();
    db.commit();
    assert_eq!(db.rows("children").len(), 2);

    // RESTRICT on parent delete; statement rollback keeps the parent and child.
    let err = db.try_delete("parents", &pk(1)).unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();
    assert!(db.lookup("parents", &pk(1)).is_some());
    assert!(db.lookup("children", &pk(11)).is_some());
}

// ---------------------------------------------------------------------------
// Multi-row UNIQUE failure within a single statement (R07 atomic rollback)
// ---------------------------------------------------------------------------

#[test]
fn multi_row_unique_duplicate_in_one_statement_rolls_back_atomically() {
    // Two rows of the *same* INSERT collide with each other on a UNIQUE index
    // (not just against pre-existing data). The whole statement must roll back
    // including the first row that was already accepted.
    let mut db = Db::new("multi-row-unique");
    db.create_table(table_def(
        "users",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("email", DataType::Text, true, false, false, None),
        ],
        Some(0),
    ));
    db.begin_statement();
    db.catalog
        .create_index(
            &mut db.pool,
            &mut db.meta,
            "users_email_unique",
            "users",
            1,
            true,
            OWNER,
            &mut db.undo,
        )
        .unwrap();
    db.commit();

    db.begin_statement();
    db.catalog
        .insert_row(
            &mut db.pool,
            "users",
            vec![Value::BigInt(1), Value::Text("dup@example.test".into())],
            OWNER,
            &mut db.undo,
        )
        .unwrap();
    let err = db
        .catalog
        .insert_row(
            &mut db.pool,
            "users",
            vec![Value::BigInt(2), Value::Text("dup@example.test".into())],
            OWNER,
            &mut db.undo,
        )
        .unwrap_err();
    assert!(
        matches!(err, DbError::UniqueViolation { .. }),
        "intra-statement duplicate must report UniqueViolation, got {err:?}"
    );
    db.rollback_statement();
    db.commit();

    assert!(db.rows("users").is_empty(), "the first accepted row must also roll back");
    db.reopen();
    assert!(db.rows("users").is_empty(), "no partial state may survive reopen");
}

// ---------------------------------------------------------------------------
// RESTRICT on a cross-table parent PRIMARY KEY update (R07 FK execution)
// ---------------------------------------------------------------------------

#[test]
fn foreign_key_rejects_parent_primary_key_update_with_referencing_child() {
    // Existing coverage checks RESTRICT on parent DELETE and on self-referential
    // updates; this exercises a cross-table parent PK move that would orphan a
    // live child row, and asserts the failed statement leaves both tables intact.
    let mut db = Db::new("fk-parent-update");
    db.create_table(table_def(
        "parents",
        vec![column("id", DataType::BigInt, false, true, false, None)],
        Some(0),
    ));
    let mut child = table_def(
        "children",
        vec![
            column("id", DataType::BigInt, false, true, false, None),
            column("parent_id", DataType::BigInt, true, false, false, None),
        ],
        Some(0),
    );
    child.foreign_keys.push(geekdb::v1::catalog_v1::ForeignKeyDef {
        column: 1,
        parent_table: "parents".into(),
        parent_column: "id".into(),
    });
    db.create_table(child);
    db.insert("parents", vec![Value::BigInt(10)]);
    db.insert("children", vec![Value::BigInt(1), Value::BigInt(10)]);
    db.commit();

    let err = db
        .try_update("parents", &pk(10), vec![Value::BigInt(20)])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "children".into(),
            column: "parent_id".into(),
            parent: "parents.id".into(),
        },
        "moving a parent PK still referenced by a child must be RESTRICTed"
    );
    db.rollback_statement();
    db.commit();

    assert_eq!(db.lookup("parents", &pk(10)).unwrap(), vec![Value::BigInt(10)]);
    assert!(db.lookup("parents", &pk(20)).is_none());
    assert_eq!(
        db.lookup("children", &pk(1)).unwrap(),
        vec![Value::BigInt(1), Value::BigInt(10)]
    );

    // The constraint persists across reopen.
    db.reopen();
    let err = db
        .try_update("parents", &pk(10), vec![Value::BigInt(20)])
        .unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();
}