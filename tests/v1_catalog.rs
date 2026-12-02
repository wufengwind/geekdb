//! tests/v1_catalog.rs — storage-layer catalog, row-format and index-consistency tests.
//!
//! Expectations come from `spec/v1/sql.md` §5, `spec/v1/storage-format.md`
//! (row blob = `serde_json(Row)`, row key = PK-encoding or rowid-encoding) and
//! R02/R07 of `spec/PRODUCT_REQUIREMENTS_V1.md`. The tests drive the v1 page
//! store directly (B1 scope): a table's schema, rows, primary-key tree and
//! secondary-index trees all live in `data.gdb`; there is no second engine.
//!
//! Commit is simulated with the frozen no-steal sequence (WAL / session
//! orchestration belongs to B4): release every dirty frame for the writer,
//! advance durable_pages, then flush committed pages. Reopening reads the same
//! catalog root from meta and reloads the schema.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use geekdb::v1::btree;
use geekdb::v1::buffer_pool::BufferPool;
use geekdb::v1::catalog_v1::{
    CatalogCache, ColumnSpec, ForeignKeyDef, IndexDef, TableDef,
};
use geekdb::v1::keycode::encode_key;
use geekdb::v1::pager::{page_checksum, Meta, Pager, PAGE_SIZE};
use geekdb::v1::stats::ExecStats;
use geekdb::v1::undo::UndoLog;
use geekdb::{DbError, TxnId, Value};

const OWNER: TxnId = 1;
const CAPACITY_PAGES: usize = 256;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "geekdb-v1-catalog-{}-{}-{}",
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

    fn try_create_index(
        &mut self,
        name: &str,
        table: &str,
        column: usize,
        unique: bool,
    ) -> Result<(), DbError> {
        self.begin_statement();
        self.catalog.create_index(
            &mut self.pool,
            &mut self.meta,
            name,
            table,
            column,
            unique,
            OWNER,
            &mut self.undo,
        )
    }

    fn try_drop_index(&mut self, name: &str) -> Result<(), DbError> {
        self.begin_statement();
        self.catalog
            .drop_index(&mut self.pool, &mut self.meta, name, OWNER, &mut self.undo)
    }

    fn try_drop_table(&mut self, name: &str) -> Result<(), DbError> {
        self.begin_statement();
        self.catalog
            .drop_table(&mut self.pool, &mut self.meta, name, OWNER, &mut self.undo)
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

    fn update(&mut self, table: &str, key: &[u8], row: Vec<Value>) -> Vec<u8> {
        self.try_update(table, key, row).unwrap()
    }

    fn try_delete(&mut self, table: &str, key: &[u8]) -> Result<bool, DbError> {
        self.begin_statement();
        self.catalog
            .delete_row(&mut self.pool, table, key, OWNER, &mut self.undo)
    }

    fn delete(&mut self, table: &str, key: &[u8]) -> bool {
        self.try_delete(table, key).unwrap()
    }

    fn rows(&mut self, table: &str) -> Vec<(Vec<u8>, Vec<Value>)> {
        let mut stats = ExecStats::default();
        self.catalog
            .scan_rows(&mut self.pool, table, &mut stats)
            .unwrap()
            .into_iter()
            .map(|stored| (stored.key, stored.row))
            .collect()
    }

    fn index_rows(&mut self, index: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut stats = ExecStats::default();
        self.catalog
            .scan_index(&mut self.pool, index, &mut stats)
            .unwrap()
    }

    fn lookup(&mut self, table: &str, key: &[u8]) -> Option<Vec<Value>> {
        let mut stats = ExecStats::default();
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

    fn data_format_version(&self) -> u16 {
        let mut pager = Pager::open(&self.dir.data_file()).unwrap();
        let mut page = [0u8; PAGE_SIZE];
        pager.read_page(0, &mut page).unwrap();
        u16::from_le_bytes(page[20..22].try_into().unwrap())
    }
}

fn column(
    name: &str,
    data_type: geekdb::DataType,
    nullable: bool,
    primary_key: bool,
    unique: bool,
) -> ColumnSpec {
    ColumnSpec {
        name: name.to_string(),
        data_type,
        nullable,
        primary_key,
        unique,
        check_sql: None,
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

fn users_table() -> TableDef {
    table_def(
        "users",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("email", geekdb::DataType::Text, true, false, true),
            column("name", geekdb::DataType::Text, true, false, false),
            column("active", geekdb::DataType::Boolean, true, false, false),
        ],
        Some(0),
    )
}

fn pk(value: i64) -> Vec<u8> {
    encode_key(&[Value::BigInt(value)])
}

fn text_key(value: &str) -> Vec<u8> {
    encode_key(&[Value::Text(value.to_string())])
}

// ---------------------------------------------------------------------------
// 1. Catalog metadata, row roots and schema version persist
// ---------------------------------------------------------------------------

#[test]
fn catalog_metadata_and_implicit_unique_index_survive_reopen() {
    let mut db = Db::new("metadata");
    let mut def = users_table();
    def.columns[1].check_sql = Some("email != 'x'".to_string());
    db.create_table(def);
    db.commit();

    let users = db.catalog.get("users").expect("table must be cached after DDL");
    assert_eq!(users.table_id, 1);
    assert_ne!(users.row_root, 0, "CREATE TABLE must allocate the row tree root");
    let unique_index = users
        .indexes
        .iter()
        .find(|index| index.column == 1)
        .expect("UNIQUE column constraint must create a unique index");
    assert!(unique_index.unique);
    assert_ne!(unique_index.root, 0);

    let meta = meta_from_pool(&mut db.pool);
    assert_ne!(meta.catalog_root, 0);
    assert_eq!(meta.next_table_id, 2);

    db.reopen();
    assert_eq!(db.data_format_version(), 2, "v1 data format_version is 2");
    let users = db.catalog.get("users").expect("catalog reload must restore the table");
    assert_eq!(users.table_id, 1);
    assert_eq!(users.columns.len(), 4);
    assert_eq!(users.columns[1].check_sql.as_deref(), Some("email != 'x'"));
    assert_eq!(users.pk_column, Some(0));
    assert!(users
        .indexes
        .iter()
        .any(|index| index.column == 1 && index.unique && index.root != 0));
    assert!(db.rows("users").is_empty());
}

#[test]
fn globally_duplicate_index_name_is_rejected() {
    let mut db = Db::new("index-names");
    let mut first = table_def(
        "first",
        vec![column("id", geekdb::DataType::BigInt, false, true, false)],
        Some(0),
    );
    first.indexes.push(IndexDef {
        name: "shared_idx".into(),
        column: 0,
        unique: false,
        root: 0,
    });
    db.create_table(first);

    let mut second = table_def(
        "second",
        vec![column("id", geekdb::DataType::BigInt, false, true, false)],
        Some(0),
    );
    second.indexes.push(IndexDef {
        name: "shared_idx".into(),
        column: 0,
        unique: false,
        root: 0,
    });
    let err = db.try_create_table(second).unwrap_err();
    assert_eq!(err, DbError::IndexAlreadyExists("shared_idx".into()));
    db.rollback_statement();
    assert!(db.catalog.get("second").is_none());
}

// ---------------------------------------------------------------------------
// 2. Row format and primary-key lookup
// ---------------------------------------------------------------------------

#[test]
fn rows_use_json_blob_format_and_primary_key_lookup() {
    let mut db = Db::new("row-format");
    db.create_table(users_table());
    db.insert(
        "users",
        vec![
            Value::BigInt(1),
            Value::Text("a@example.test".into()),
            Value::Text("alice".into()),
            Value::Boolean(true),
        ],
    );
    db.insert(
        "users",
        vec![Value::BigInt(2), Value::Null, Value::Text("bob".into()), Value::Null],
    );
    db.insert(
        "users",
        vec![
            Value::BigInt(3),
            Value::Text("c@example.test".into()),
            Value::Text("carol".into()),
            Value::Boolean(false),
        ],
    );
    db.commit();

    let root = db.catalog.get("users").unwrap().row_root;
    let expected = vec![
        Value::BigInt(1),
        Value::Text("a@example.test".into()),
        Value::Text("alice".into()),
        Value::Boolean(true),
    ];
    let mut stats = ExecStats::default();
    let raw = btree::search(&mut db.pool, root, &pk(1), &mut stats)
        .unwrap()
        .expect("primary key lookup must find the row");
    assert_eq!(
        raw,
        serde_json::to_vec(&expected).unwrap(),
        "row blobs are serde_json(Row)"
    );
    assert_eq!(db.lookup("users", &pk(1)).unwrap(), expected);

    let rows = db.rows("users");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, pk(1));
    assert_eq!(rows[1].0, pk(2));
    assert_eq!(rows[2].0, pk(3));
    assert_eq!(rows[1].1[1], Value::Null);

    db.reopen();
    assert_eq!(db.rows("users").len(), 3);
    assert_eq!(db.lookup("users", &pk(3)).unwrap()[2], Value::Text("carol".into()));
}

// ---------------------------------------------------------------------------
// 3. Primary-key uniqueness / statement atomicity
// ---------------------------------------------------------------------------

#[test]
fn duplicate_primary_key_is_atomic_and_keeps_indexes_consistent() {
    let mut db = Db::new("pk-duplicate");
    db.create_table(users_table());
    db.insert(
        "users",
        vec![
            Value::BigInt(1),
            Value::Text("a@example.test".into()),
            Value::Text("alice".into()),
            Value::Null,
        ],
    );
    db.commit();

    let before = db.rows("users");
    let unique_name = db.catalog.get("users").unwrap().indexes[0].name.clone();
    let index_before = db.index_rows(&unique_name);

    let err = db
        .try_insert(
            "users",
            vec![
                Value::BigInt(1),
                Value::Text("other@example.test".into()),
                Value::Text("other".into()),
                Value::Null,
            ],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: Value::BigInt(1),
        }
    );
    db.rollback_statement();
    db.commit();

    assert_eq!(db.rows("users"), before, "failed INSERT must not leave a partial row");
    assert_eq!(
        db.index_rows(&unique_name),
        index_before,
        "failed INSERT must not leave a secondary-index entry"
    );
    db.reopen();
    assert_eq!(db.rows("users"), before);
}

// ---------------------------------------------------------------------------
// 4. Secondary index maintenance on INSERT / UPDATE / DELETE
// ---------------------------------------------------------------------------

#[test]
fn secondary_index_tracks_insert_update_and_delete() {
    let mut db = Db::new("secondary-index");
    let mut def = table_def(
        "items",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("category", geekdb::DataType::Text, true, false, false),
            column("name", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    );
    def.indexes.push(IndexDef {
        name: "items_category".into(),
        column: 1,
        unique: false,
        root: 0,
    });
    db.create_table(def);

    db.insert("items", vec![Value::BigInt(1), Value::Text("x".into()), Value::Text("one".into())]);
    db.insert("items", vec![Value::BigInt(2), Value::Text("x".into()), Value::Text("two".into())]);
    db.insert("items", vec![Value::BigInt(3), Value::Text("y".into()), Value::Text("three".into())]);
    db.commit();

    let prefix_x = text_key("x");
    let prefix_y = text_key("y");
    let entries = db.index_rows("items_category");
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix_x))
            .count(),
        2
    );
    for (key, value) in &entries {
        assert!(value.is_empty(), "non-unique index payload is empty");
        if key.starts_with(&prefix_x) {
            let suffix = &key[prefix_x.len()..];
            assert!(suffix == pk(1) || suffix == pk(2), "index suffix is the row key");
        } else {
            assert!(key.starts_with(&prefix_y));
            assert_eq!(&key[prefix_y.len()..], pk(3), "index suffix is the row key");
        }
    }

    // UPDATE category x -> y: old entry removed, new entry inserted.
    let new_key = db.update(
        "items",
        &pk(2),
        vec![Value::BigInt(2), Value::Text("y".into()), Value::Text("two!".into())],
    );
    assert_eq!(new_key, pk(2));
    let entries = db.index_rows("items_category");
    assert_eq!(entries.len(), 3);
    assert!(!entries.iter().any(|(key, _)| {
        key.starts_with(&prefix_x) && key[prefix_x.len()..] == pk(2)
    }));
    assert!(entries
        .iter()
        .any(|(key, _)| key.starts_with(&prefix_y) && key[prefix_y.len()..] == pk(2)));
    assert_eq!(db.lookup("items", &pk(2)).unwrap()[2], Value::Text("two!".into()));

    // UPDATE primary key 1 -> 10 and category x -> y: row key and index suffix move.
    let moved = db.update(
        "items",
        &pk(1),
        vec![Value::BigInt(10), Value::Text("y".into()), Value::Text("one".into())],
    );
    assert_eq!(moved, pk(10));
    assert!(db.lookup("items", &pk(1)).is_none());
    assert_eq!(db.lookup("items", &pk(10)).unwrap()[0], Value::BigInt(10));
    let entries = db.index_rows("items_category");
    assert_eq!(entries.len(), 3);
    assert!(!entries.iter().any(|(key, _)| key.ends_with(&pk(1))));
    assert!(entries
        .iter()
        .any(|(key, _)| key.starts_with(&prefix_y) && key[prefix_y.len()..] == pk(10)));

    // DELETE removes the row and its index entry.
    assert!(db.delete("items", &pk(3)));
    assert_eq!(db.rows("items").len(), 2);
    let entries = db.index_rows("items_category");
    assert_eq!(entries.len(), 2);
    assert!(!entries.iter().any(|(key, _)| key.ends_with(&pk(3))));
    assert!(!db.delete("items", &pk(99)), "deleting a missing key is a no-op");

    db.commit();
    db.reopen();
    assert_eq!(db.rows("items").len(), 2);
    assert_eq!(db.index_rows("items_category").len(), 2);
    let users = db.catalog.get("items").unwrap();
    let index = users.indexes.iter().find(|index| index.name == "items_category").unwrap();
    assert_ne!(index.root, 0);
}

// ---------------------------------------------------------------------------
// 5. UNIQUE indexes: duplicate rejection, NULL handling, update re-checks
// ---------------------------------------------------------------------------

#[test]
fn unique_index_allows_multiple_nulls_and_rejects_duplicates() {
    let mut db = Db::new("unique-index");
    db.create_table(users_table());
    let unique_name = db.catalog.get("users").unwrap().indexes[0].name.clone();

    db.insert("users", vec![Value::BigInt(1), Value::Null, Value::Text("a".into()), Value::Null]);
    db.insert("users", vec![Value::BigInt(2), Value::Null, Value::Text("b".into()), Value::Null]);
    assert!(
        db.index_rows(&unique_name).is_empty(),
        "NULL never produces a unique-index entry"
    );

    db.insert(
        "users",
        vec![
            Value::BigInt(3),
            Value::Text("dup@example.test".into()),
            Value::Text("c".into()),
            Value::Null,
        ],
    );
    let entries = db.index_rows(&unique_name);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, text_key("dup@example.test"));
    assert_eq!(entries[0].1, pk(3), "unique payload stores the row key");

    let err = db
        .try_insert(
            "users",
            vec![
                Value::BigInt(4),
                Value::Text("dup@example.test".into()),
                Value::Text("d".into()),
                Value::Null,
            ],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::UniqueViolation {
            table: "users".into(),
            index: unique_name.clone(),
            key: Value::Text("dup@example.test".into()),
        }
    );
    db.rollback_statement();
    assert!(db.lookup("users", &pk(4)).is_none());

    let err = db
        .try_update(
            "users",
            &pk(1),
            vec![
                Value::BigInt(1),
                Value::Text("dup@example.test".into()),
                Value::Text("a".into()),
                Value::Null,
            ],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::UniqueViolation { .. }));
    db.rollback_statement();
    assert_eq!(db.lookup("users", &pk(1)).unwrap()[1], Value::Null);

    // Re-writing a row's own unique value is legal.
    db.update(
        "users",
        &pk(3),
        vec![
            Value::BigInt(3),
            Value::Text("dup@example.test".into()),
            Value::Text("c2".into()),
            Value::Null,
        ],
    );
    assert_eq!(db.rows("users").len(), 3);
    assert_eq!(db.index_rows(&unique_name).len(), 1);

    db.commit();
    db.reopen();
    assert_eq!(db.index_rows(&unique_name).len(), 1);
}

// ---------------------------------------------------------------------------
// 6. CREATE INDEX on existing rows is atomic and detects duplicates
// ---------------------------------------------------------------------------

#[test]
fn create_unique_index_on_existing_duplicates_rolls_back_atomically() {
    let mut db = Db::new("create-index-atomic");
    let mut def = table_def(
        "codes",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("code", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    );
    def.indexes.push(IndexDef {
        name: "codes_code".into(),
        column: 1,
        unique: false,
        root: 0,
    });
    db.create_table(def);
    db.insert("codes", vec![Value::BigInt(1), Value::Text("same".into())]);
    db.insert("codes", vec![Value::BigInt(2), Value::Text("same".into())]);
    db.insert("codes", vec![Value::BigInt(3), Value::Text("other".into())]);
    db.commit();
    let rows_before = db.rows("codes");
    let non_unique_before = db.index_rows("codes_code");

    let err = db.try_create_index("codes_code_unique", "codes", 1, true).unwrap_err();
    assert_eq!(
        err,
        DbError::UniqueViolation {
            table: "codes".into(),
            index: "codes_code_unique".into(),
            key: Value::Text("same".into()),
        }
    );
    db.rollback_statement();
    db.commit();

    assert!(db.catalog.get("codes").unwrap().indexes.iter().all(|index| {
        index.name != "codes_code_unique"
    }));
    assert_eq!(db.rows("codes"), rows_before);
    assert_eq!(
        db.index_rows("codes_code"),
        non_unique_before,
        "failed CREATE INDEX must not disturb existing indexes"
    );

    db.reopen();
    assert!(db.catalog.get("codes").unwrap().indexes.iter().all(|index| {
        index.name != "codes_code_unique"
    }));
    assert_eq!(db.rows("codes").len(), 3);
}

#[test]
fn create_non_unique_index_populates_existing_rows_and_persists() {
    let mut db = Db::new("create-index-populate");
    db.create_table(table_def(
        "codes",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("code", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    ));
    db.insert("codes", vec![Value::BigInt(1), Value::Text("a".into())]);
    db.insert("codes", vec![Value::BigInt(2), Value::Text("b".into())]);
    db.insert("codes", vec![Value::BigInt(3), Value::Text("a".into())]);
    db.commit();

    db.try_create_index("codes_code", "codes", 1, false).unwrap();
    let entries = db.index_rows("codes_code");
    assert_eq!(entries.len(), 3);
    let prefix_a = text_key("a");
    let a_entries: Vec<_> = entries
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix_a))
        .collect();
    assert_eq!(a_entries.len(), 2);
    let mut suffixes: Vec<Vec<u8>> = a_entries
        .iter()
        .map(|(key, value)| {
            assert!(value.is_empty());
            key[prefix_a.len()..].to_vec()
        })
        .collect();
    suffixes.sort();
    let mut expected = vec![pk(1), pk(3)];
    expected.sort();
    assert_eq!(suffixes, expected, "non-unique index suffixes are row keys");

    db.commit();
    db.reopen();
    assert_eq!(db.index_rows("codes_code").len(), 3);
    assert!(db.catalog.index_owner("codes_code") == Some("codes"));
}

// ---------------------------------------------------------------------------
// 7. Foreign keys: DDL validation, RESTRICT, NULL, self reference
// ---------------------------------------------------------------------------

fn customers_table() -> TableDef {
    table_def(
        "customers",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("name", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    )
}

fn orders_table() -> TableDef {
    let mut def = table_def(
        "orders",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("customer_id", geekdb::DataType::BigInt, true, false, false),
        ],
        Some(0),
    );
    def.foreign_keys.push(ForeignKeyDef {
        column: 1,
        parent_table: "customers".into(),
        parent_column: "id".into(),
    });
    def
}

#[test]
fn foreign_key_insert_update_delete_is_restricted_and_null_safe() {
    let mut db = Db::new("foreign-keys");
    db.create_table(customers_table());
    db.create_table(orders_table());
    db.insert("customers", vec![Value::BigInt(1), Value::Text("alice".into())]);
    db.commit();

    let err = db
        .try_insert("orders", vec![Value::BigInt(10), Value::BigInt(99)])
        .unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "orders".into(),
            column: "customer_id".into(),
            parent: "customers.id".into(),
        }
    );
    db.rollback_statement();
    assert!(db.lookup("orders", &pk(10)).is_none());

    db.insert("orders", vec![Value::BigInt(10), Value::Null]);
    db.insert("orders", vec![Value::BigInt(11), Value::BigInt(1)]);
    db.commit();

    let err = db.try_delete("customers", &pk(1)).unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "orders".into(),
            column: "customer_id".into(),
            parent: "customers.id".into(),
        }
    );
    db.rollback_statement();
    assert!(db.lookup("customers", &pk(1)).is_some());

    let err = db
        .try_update(
            "customers",
            &pk(1),
            vec![Value::BigInt(2), Value::Text("alice".into())],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();

    let err = db
        .try_update(
            "orders",
            &pk(11),
            vec![Value::BigInt(11), Value::BigInt(77)],
        )
        .unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();
    assert_eq!(db.lookup("orders", &pk(11)).unwrap()[1], Value::BigInt(1));

    assert!(db.delete("orders", &pk(11)));
    assert!(db.delete("orders", &pk(10)));
    assert!(db.delete("customers", &pk(1)));
    db.commit();
    assert!(db.rows("customers").is_empty());
    assert!(db.rows("orders").is_empty());
}

#[test]
fn foreign_key_ddl_rejects_missing_or_non_unique_parent() {
    let mut db = Db::new("fk-ddl");
    let err = db.try_create_table(orders_table()).unwrap_err();
    assert!(
        matches!(err, DbError::InvalidSchema(_)),
        "FK parent table must exist at DDL time, got {err:?}"
    );
    db.rollback_statement();

    db.create_table(customers_table());
    let mut bad = table_def(
        "bad",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("name_ref", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    );
    bad.foreign_keys.push(ForeignKeyDef {
        column: 1,
        parent_table: "customers".into(),
        parent_column: "name".into(),
    });
    let err = db.try_create_table(bad).unwrap_err();
    assert!(
        matches!(err, DbError::InvalidSchema(_)),
        "FK parent column must be PK or UNIQUE, got {err:?}"
    );
    db.rollback_statement();
    assert!(db.catalog.get("bad").is_none());
}

#[test]
fn self_referential_foreign_key_allows_own_row_and_restricts_children() {
    let mut db = Db::new("self-fk");
    let mut def = table_def(
        "nodes",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("parent_id", geekdb::DataType::BigInt, true, false, false),
        ],
        Some(0),
    );
    def.foreign_keys.push(ForeignKeyDef {
        column: 1,
        parent_table: "nodes".into(),
        parent_column: "id".into(),
    });
    db.create_table(def);

    db.insert("nodes", vec![Value::BigInt(1), Value::Null]);
    db.insert("nodes", vec![Value::BigInt(2), Value::BigInt(1)]);
    // A row may reference itself: after the write the row is its own parent.
    db.insert("nodes", vec![Value::BigInt(3), Value::BigInt(3)]);

    let err = db
        .try_insert("nodes", vec![Value::BigInt(4), Value::BigInt(99)])
        .unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();

    let err = db.try_delete("nodes", &pk(1)).unwrap_err();
    assert!(matches!(err, DbError::ForeignKeyViolation { .. }));
    db.rollback_statement();

    // The self-referencing row does not block its own deletion.
    assert!(db.delete("nodes", &pk(3)));
    assert!(db.delete("nodes", &pk(2)));
    assert!(db.delete("nodes", &pk(1)));
    db.commit();
    assert!(db.rows("nodes").is_empty());
}

#[test]
fn self_referential_update_moving_primary_key_does_not_leave_dangling_reference() {
    let mut db = Db::new("self-fk-update");
    let mut def = table_def(
        "nodes",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("parent_id", geekdb::DataType::BigInt, true, false, false),
        ],
        Some(0),
    );
    def.foreign_keys.push(ForeignKeyDef {
        column: 1,
        parent_table: "nodes".into(),
        parent_column: "id".into(),
    });
    db.create_table(def);
    db.insert("nodes", vec![Value::BigInt(1), Value::BigInt(1)]);
    db.commit();

    // Moving the primary key while the row still references its now-removed
    // old key is a RESTRICT violation: the updated row itself is a referencing
    // child that survives the statement.
    let err = db
        .try_update(
            "nodes",
            &pk(1),
            vec![Value::BigInt(2), Value::BigInt(1)],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "nodes".into(),
            column: "parent_id".into(),
            parent: "nodes.id".into(),
        }
    );
    db.rollback_statement();
    db.commit();

    assert_eq!(
        db.lookup("nodes", &pk(1)).unwrap(),
        vec![Value::BigInt(1), Value::BigInt(1)]
    );
    assert!(db.lookup("nodes", &pk(2)).is_none());
    db.reopen();
    assert_eq!(
        db.rows("nodes"),
        vec![(pk(1), vec![Value::BigInt(1), Value::BigInt(1)])]
    );
}

// ---------------------------------------------------------------------------
// 8. DROP INDEX / DROP TABLE metadata and page reclamation
// ---------------------------------------------------------------------------

#[test]
fn drop_index_and_drop_table_publish_metadata_and_free_pages() {
    let mut db = Db::new("drop");
    let mut def = users_table();
    def.indexes.push(IndexDef {
        name: "users_name".into(),
        column: 2,
        unique: false,
        root: 0,
    });
    db.create_table(def);
    for id in 1..=20 {
        db.insert(
            "users",
            vec![
                Value::BigInt(id),
                Value::Text(format!("u{id}@example.test")),
                Value::Text(format!("name{id}")),
                Value::Boolean(id % 2 == 0),
            ],
        );
    }
    db.commit();
    let pages_before = meta_from_pool(&mut db.pool).total_pages;
    assert!(db.index_rows("users_name").len() == 20);

    db.try_drop_index("users_name").unwrap();
    db.commit();
    assert!(db.catalog.index_owner("users_name").is_none());
    assert!(db.catalog.get("users").unwrap().indexes.iter().all(|i| i.name != "users_name"));
    db.reopen();
    assert!(db.catalog.index_owner("users_name").is_none());
    assert!(db.catalog.get("users").unwrap().indexes.iter().all(|i| i.name != "users_name"));

    db.try_drop_table("users").unwrap();
    db.commit();
    let meta = meta_from_pool(&mut db.pool);
    assert!(db.catalog.get("users").is_none());
    assert!(
        meta.total_pages >= pages_before,
        "dropping a table must not shrink the allocated page space"
    );
    assert!(
        meta.freelist_count > 0,
        "DROP TABLE must return row/index tree pages to the freelist"
    );
    db.reopen();
    assert!(db.catalog.get("users").is_none());
    assert!(db.catalog.tables().is_empty());
}

#[test]
fn drop_table_is_blocked_by_an_existing_foreign_key_and_succeeds_after_child_drop() {
    let mut db = Db::new("drop-fk");
    db.create_table(customers_table());
    db.create_table(orders_table());
    db.commit();

    let err = db.try_drop_table("customers").unwrap_err();
    assert_eq!(
        err,
        DbError::ForeignKeyViolation {
            table: "orders".into(),
            column: "customer_id".into(),
            parent: "customers.id".into(),
        }
    );
    db.rollback_statement();
    assert!(db.catalog.get("customers").is_some());

    db.try_drop_table("orders").unwrap();
    db.try_drop_table("customers").unwrap();
    db.commit();
    assert!(db.catalog.tables().is_empty());
    db.reopen();
    assert!(db.catalog.tables().is_empty());
}

#[test]
fn drop_index_is_blocked_when_a_foreign_key_depends_on_it() {
    let mut db = Db::new("drop-index-fk");
    let parent = table_def(
        "parents",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("code", geekdb::DataType::Text, true, false, true),
        ],
        Some(0),
    );
    db.create_table(parent);

    let mut child = table_def(
        "children",
        vec![
            column("id", geekdb::DataType::BigInt, false, true, false),
            column("parent_code", geekdb::DataType::Text, true, false, false),
        ],
        Some(0),
    );
    child.foreign_keys.push(ForeignKeyDef {
        column: 1,
        parent_table: "parents".into(),
        parent_column: "code".into(),
    });
    db.create_table(child);
    db.insert("parents", vec![Value::BigInt(1), Value::Text("p1".into())]);
    db.commit();

    let unique_index = db
        .catalog
        .get("parents")
        .unwrap()
        .indexes
        .iter()
        .find(|index| index.column == 1 && index.unique)
        .expect("UNIQUE column must have an implicit unique index")
        .name
        .clone();

    let err = db.try_drop_index(&unique_index).unwrap_err();
    assert!(
        matches!(err, DbError::ForeignKeyViolation { .. }),
        "dropping a unique index that backs an FK must be rejected, got {err:?}"
    );
    db.rollback_statement();
    db.commit();

    assert!(db.catalog.index_owner(&unique_index).is_some());
    db.insert("children", vec![Value::BigInt(10), Value::Text("p1".into())]);
    db.commit();
    db.reopen();
    assert!(db.catalog.index_owner(&unique_index).is_some());
    assert_eq!(db.rows("children").len(), 1);
}

#[test]
fn dropping_implicit_unique_index_is_rejected_so_the_constraint_survives() {
    let mut db = Db::new("drop-implicit-unique");
    db.create_table(users_table());
    db.insert(
        "users",
        vec![
            Value::BigInt(1),
            Value::Text("dup@example.test".into()),
            Value::Text("alice".into()),
            Value::Null,
        ],
    );
    db.commit();

    let unique_index = db
        .catalog
        .get("users")
        .unwrap()
        .indexes
        .iter()
        .find(|index| index.column == 1 && index.unique)
        .expect("UNIQUE column must have an implicit unique index")
        .name
        .clone();

    let err = db.try_drop_index(&unique_index).unwrap_err();
    assert!(
        matches!(err, DbError::InvalidOperation(_)),
        "dropping the only index backing a UNIQUE column must be rejected, got {err:?}"
    );
    db.rollback_statement();
    db.commit();

    assert!(db.catalog.index_owner(&unique_index).is_some());
    assert!(db.catalog.get("users").unwrap().columns[1].unique);
    let err = db
        .try_insert(
            "users",
            vec![
                Value::BigInt(2),
                Value::Text("dup@example.test".into()),
                Value::Text("bob".into()),
                Value::Null,
            ],
        )
        .unwrap_err();
    assert_eq!(
        err,
        DbError::UniqueViolation {
            table: "users".into(),
            index: unique_index.clone(),
            key: Value::Text("dup@example.test".into()),
        }
    );
    db.rollback_statement();
    db.commit();

    db.reopen();
    assert!(db.catalog.get("users").unwrap().columns[1].unique);
    assert!(db.catalog.index_owner(&unique_index).is_some());
}

// ---------------------------------------------------------------------------
// 9. Catalog corruption is reported, not silently accepted
// ---------------------------------------------------------------------------

#[test]
fn catalog_load_rejects_entry_whose_key_does_not_match_table_name() {
    let mut db = Db::new("catalog-key");
    db.create_table(users_table());
    db.commit();

    let root = meta_from_pool(&mut db.pool).catalog_root;
    assert_ne!(root, 0);
    let mut def = users_table();
    def.table_id = 99;
    let value = serde_json::to_vec(&def).unwrap();
    let mut stats = ExecStats::default();
    let mut tree_root = root;
    db.undo.begin_statement(&db.pool);
    btree::insert(
        &mut db.pool,
        &mut tree_root,
        &text_key("bogus"),
        &value,
        OWNER,
        &mut db.undo,
        &mut stats,
    )
    .unwrap();
    assert_eq!(tree_root, root, "a second catalog entry must not change the root here");
    db.commit();

    let mut pager = Pager::open(&db.dir.data_file()).unwrap();
    let root = pager.read_meta().unwrap().catalog_root;
    let pool = BufferPool::new(pager, CAPACITY_PAGES).unwrap();
    let shared = Arc::new(Mutex::new(pool));
    let err = match CatalogCache::load(&shared, root) {
        Ok(_) => panic!("mismatched catalog key must be rejected"),
        Err(err) => err,
    };
    assert!(
        matches!(err, DbError::PageCorrupted(_)),
        "mismatched catalog key must be reported as corruption, got {err:?}"
    );
}