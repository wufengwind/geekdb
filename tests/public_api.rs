//! 公共接口契约审计（RELEASE 最终规定验证交付物）。
//!
//! 目的：证明 `spec/interfaces.md` §3/§4 冻结的**每一个公共签名**在
//! production `src/` 里都真实存在、可编译、且能按契约语义跑通一条最小路径,
//! 即“`src/` 中没有残留未实现接口（`todo!()` / `unimplemented!()` / 占位 panic）”。
//!
//! 用例只调用契约里写明的签名与字段,不依赖任何模块私有实现;若将来公共签名
//! 被改动,本文件会在编译期失败,从而充当接口冻结的回归闸门。
//! 预期一律取自 `spec/interfaces.md` §3–§7 与 `spec/semantics.md`。

use std::path::{Path, PathBuf};

use geekdb::ast::{Assignment, BinaryOp, ColumnDef, Expr, Projection, Statement, UnaryOp};
use geekdb::catalog::{Catalog, Column, Row, Schema, Table};
use geekdb::engine::{apply_mutation, eval, is_true, select, Engine, QueryResult, ResultKind};
use geekdb::error::DbError;
use geekdb::parser::{parse, parse_script, tokenize, Token};
use geekdb::storage::schema_from_defs;
use geekdb::value::{DataType, Value};
use geekdb::wal::{
    decode_payload, encode_frame, encode_payload, frame_checksum, recover, CommitSnapshot,
    RecoveryOutcome, TxnId, Wal, FRAME_CHECKSUM_LEN, FRAME_HEADER_LEN, FRAME_MAGIC, MIN_FRAME_LEN,
    WAL_VERSION,
};
use geekdb::Database;

/// 每个用例一个独立的数据目录（系统临时目录）,结束即删除;
/// 不在仓库工作区留下 `geekdb-data/` 或 `*.wal`。
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("geekdb_public_api_{tag}_{n}_{pid}", pid = std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn wal_path(&self) -> PathBuf {
        self.0.join("geekdb.wal")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn u32_le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn u64_le(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

fn column(name: &str, data_type: DataType, primary_key: bool) -> Column {
    Column { name: name.into(), data_type, nullable: !primary_key, primary_key }
}

fn users_schema() -> Schema {
    Schema {
        columns: vec![
            column("id", DataType::BigInt, true),
            column("name", DataType::Text, false),
        ],
    }
}

// ---------------------------------------------------------------------------
// §3 公共类型与常量
// ---------------------------------------------------------------------------

#[test]
fn wal_constants_match_the_frozen_frame_layout() {
    // interfaces.md §5:22 字节头 + payload + 4 字节校验和,frame_len = 26 + payload_len。
    assert_eq!(WAL_VERSION, 1u16);
    assert_eq!(FRAME_MAGIC, 0x4745_454Bu32);
    assert_eq!(FRAME_HEADER_LEN, 22usize);
    assert_eq!(FRAME_CHECKSUM_LEN, 4usize);
    assert_eq!(MIN_FRAME_LEN, FRAME_HEADER_LEN + FRAME_CHECKSUM_LEN);
    let _: TxnId = 1u64; // TxnId 固定为 u64
}

#[test]
fn value_and_catalog_helpers_are_implemented() {
    assert!(Value::Null.is_null());
    assert_eq!(Value::Null.data_type(), None);
    assert_eq!(Value::BigInt(i64::MIN).data_type(), Some(DataType::BigInt));
    assert_eq!(Value::Boolean(false).data_type(), Some(DataType::Boolean));
    assert_eq!(Value::Text("s".into()).data_type(), Some(DataType::Text));

    let schema = users_schema();
    assert_eq!(schema.column_index("id"), Some(0));
    assert_eq!(schema.column_index("nope"), None);
    assert_eq!(schema.pk_index(), Some(0));
    assert_eq!(schema.columns.len(), 2);

    let mut catalog = Catalog::new();
    assert!(catalog.get("users").is_none());
    assert!(catalog.get_mut("users").is_none());
    catalog.create_table("users", schema.clone()).expect("create_table");
    assert!(catalog.get("users").is_some());
    let table: &Table = catalog.get("users").unwrap();
    let rows: &Vec<Row> = &table.rows;
    assert!(rows.is_empty());
    assert_eq!(table.name, "users");
    assert_eq!(table.schema, schema);
}

#[test]
fn error_surface_is_complete_and_typed() {
    // interfaces.md §6:15 个变体,Display 非空,实现 std::error::Error,Io 可从 std::io::Error 转换。
    let all = [
        DbError::Syntax("x".into()),
        DbError::UnknownTable("x".into()),
        DbError::TableAlreadyExists("x".into()),
        DbError::UnknownColumn("x".into()),
        DbError::InvalidSchema("x".into()),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text },
        DbError::NotNullViolation { table: "t".into(), column: "c".into() },
        DbError::PrimaryKeyViolation { table: "t".into(), key: Value::BigInt(1) },
        DbError::InvalidOperation("x".into()),
        DbError::TransactionAlreadyActive,
        DbError::NoActiveTransaction,
        DbError::DatabaseFaulted,
        DbError::WalCorrupted("x".into()),
        DbError::Io("x".into()),
        DbError::Internal("x".into()),
    ];
    assert_eq!(all.len(), 15);
    for err in &all {
        assert!(!err.to_string().is_empty(), "{err:?} has an empty Display");
        let _: &dyn std::error::Error = err;
    }
    let converted: DbError = std::io::Error::other("boom").into();
    assert!(matches!(converted, DbError::Io(_)));
}

// ---------------------------------------------------------------------------
// §4.1 parser
// ---------------------------------------------------------------------------

#[test]
fn parser_surface_returns_frozen_token_and_statement_shapes() {
    let tokens = tokenize("SELECT id FROM users WHERE id <> -2;").expect("tokenize");
    assert_eq!(tokens.last(), Some(&Token::Eof));
    assert!(tokens.contains(&Token::Ne));
    assert!(tokens.contains(&Token::Int(-2)));
    for token in &tokens {
        match token {
            Token::Word(_)
            | Token::Int(_)
            | Token::Text(_)
            | Token::LParen
            | Token::RParen
            | Token::Comma
            | Token::Semi
            | Token::Star
            | Token::Eq
            | Token::Ne
            | Token::Lt
            | Token::Le
            | Token::Gt
            | Token::Ge
            | Token::Eof => {}
        }
    }

    let stmt = parse("SELECT * FROM users WHERE id = 1").expect("parse");
    assert!(matches!(
        stmt,
        Statement::Select {
            table, projection: Projection::All, filter: Some(_)
        } if table == "users"
    ));

    let script = parse_script("BEGIN; INSERT INTO users (id) VALUES (1); COMMIT;").expect("parse_script");
    assert_eq!(script.len(), 3);
    assert!(matches!(script[0], Statement::Begin));
    assert!(matches!(script[2], Statement::Commit));

    // 批式契约:任一语法错误 → 整个调用 Err,不产出部分语句列表。
    assert!(matches!(
        parse_script("BEGIN; THIS IS NOT SQL; COMMIT;"),
        Err(DbError::Syntax(_))
    ));

    // 契约要求的 AST 其余变体同样可构造/匹配。
    let update = Statement::Update {
        table: "users".into(),
        assignments: vec![Assignment { column: "name".into(), value: Value::Null }],
        filter: Some(Expr::IsNull { operand: Box::new(Expr::Column("name".into())), negated: true }),
    };
    assert!(matches!(
        update,
        Statement::Update { assignments, .. } if assignments.len() == 1
    ));
    let _ = Statement::Delete { table: "users".into(), filter: None };
    let _ = Statement::Rollback;
    let _ = Statement::CreateTable {
        table: "t".into(),
        columns: vec![ColumnDef {
            name: "id".into(),
            data_type: DataType::BigInt,
            primary_key: true,
            not_null: false,
        }],
    };
}

// ---------------------------------------------------------------------------
// §4.2 storage
// ---------------------------------------------------------------------------

#[test]
fn storage_primitives_enforce_constraints() {
    let schema = schema_from_defs(&[
        ColumnDef { name: "id".into(), data_type: DataType::BigInt, primary_key: true, not_null: false },
        ColumnDef { name: "name".into(), data_type: DataType::Text, primary_key: false, not_null: true },
    ])
    .expect("schema_from_defs");
    // 主键列隐式 NOT NULL(interfaces.md §3)。
    assert!(!schema.columns[0].nullable);
    assert_eq!(schema.validate().err(), None);

    let mut table = Table::new("users".into(), schema).expect("Table::new");
    let ok: Row = vec![Value::BigInt(1), Value::Text("alice".into())];
    assert_eq!(table.validate_row(&ok), Ok(()));
    assert!(matches!(table.validate_row(&vec![Value::Null, Value::Null]), Err(DbError::NotNullViolation { .. })));
    assert!(matches!(
        table.validate_row(&vec![Value::Text("x".into()), Value::Text("y".into())]),
        Err(DbError::TypeMismatch { .. })
    ));

    table.insert(ok.clone()).expect("insert");
    table.insert(vec![Value::BigInt(2), Value::Text("bob".into())]).expect("insert");
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.find_by_pk(&Value::BigInt(2)), Some(1));
    assert_eq!(table.find_by_pk(&Value::Null), None);
    assert!(matches!(
        table.insert(ok.clone()),
        Err(DbError::PrimaryKeyViolation { .. })
    ));

    let replacement: Row = vec![Value::BigInt(1), Value::Text("alice!".into())];
    table.update_row(0, replacement.clone()).expect("update_row excludes its own pk");
    assert_eq!(table.rows[0], replacement);
    table.delete_rows(&[0]).expect("delete_rows keeps relative order");
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0][1], Value::Text("bob".into()));
    assert!(matches!(table.delete_rows(&[9]), Err(DbError::Internal(_))));

    let mut catalog = Catalog::new();
    catalog.create_table("dup", users_schema()).expect("create_table");
    assert!(matches!(
        catalog.create_table("dup", users_schema()),
        Err(DbError::TableAlreadyExists(_))
    ));
}

// ---------------------------------------------------------------------------
// §4.3 wal
// ---------------------------------------------------------------------------

#[test]
fn wal_codec_roundtrip_and_frame_bytes() {
    // CRC-32(IEEE) 标准向量(semantics.md §8)。
    assert_eq!(frame_checksum(b"123456789"), 0xCBF4_3926);

    let mut catalog = Catalog::new();
    catalog.create_table("users", users_schema()).expect("schema");
    catalog.get_mut("users").unwrap().insert(vec![Value::BigInt(7), Value::Text("z".into())]).expect("insert");
    let snapshot = CommitSnapshot { txn_id: 3, catalog };

    let payload = encode_payload(&snapshot).expect("encode_payload");
    let decoded = decode_payload(&payload).expect("decode_payload");
    assert_eq!(decoded, snapshot);

    let frame = encode_frame(&snapshot).expect("encode_frame");
    assert_eq!(frame.len(), MIN_FRAME_LEN + payload.len());
    assert_eq!(u32_le(&frame[0..4]) as usize, frame.len());
    assert_eq!(u32_le(&frame[4..8]), FRAME_MAGIC);
    assert_eq!(u16::from_le_bytes([frame[8], frame[9]]), WAL_VERSION);
    assert_eq!(u64_le(&frame[10..18]), 3);
    assert_eq!(u32_le(&frame[18..22]) as usize, payload.len());
    assert_eq!(&frame[22..22 + payload.len()], &payload[..]);
    assert_eq!(
        u32_le(&frame[frame.len() - 4..]),
        frame_checksum(&frame[4..frame.len() - 4])
    );
}

#[test]
fn wal_recover_applies_last_frame_and_truncates_partial_tail() {
    let dir = TempDir::new("recover");
    let path = dir.wal_path();

    // 无文件 → 空状态,next_txn_id = 1(interfaces.md §4.3 / semantics.md §9)。
    let outcome: RecoveryOutcome = recover(&path).expect("recover missing file");
    assert!(outcome.catalog.get("users").is_none());
    assert_eq!(outcome.next_txn_id, 1);
    assert_eq!(outcome.truncated_bytes, 0);

    let mut wal = Wal::open(&path).expect("Wal::open");
    assert_eq!(wal.path(), path.as_path());

    let mut catalog = Catalog::new();
    catalog.create_table("users", users_schema()).expect("schema");
    wal.append_commit(&CommitSnapshot { txn_id: 1, catalog: catalog.clone() }).expect("append 1");
    catalog.get_mut("users").unwrap().insert(vec![Value::BigInt(1), Value::Text("a".into())]).unwrap();
    wal.append_commit(&CommitSnapshot { txn_id: 2, catalog: catalog.clone() }).expect("append 2");

    // 追加一段合法前缀(第 3 帧只写一半)→ 必须按物理截断处理并可继续追加。
    use std::io::Write;
    let full = encode_frame(&CommitSnapshot { txn_id: 3, catalog: catalog.clone() }).unwrap();
    let partial = full[..full.len() / 2].to_vec();
    let mut raw = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    raw.write_all(&partial).expect("append a half-written frame");
    drop(raw);
    let len_with_partial = std::fs::metadata(&path).unwrap().len();

    let recovered = recover(&path).expect("recover with partial tail");
    assert_eq!(recovered.next_txn_id, 3, "the dropped frame still reserves its txn id");
    assert_eq!(recovered.truncated_bytes, partial.len() as u64);
    let table = recovered.catalog.get("users").expect("table restored");
    assert_eq!(table.rows.len(), 1, "last complete frame (txn 2) must win");
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        len_with_partial - recovered.truncated_bytes,
        "recover must truncate the file back to the last complete frame boundary"
    );

    // 截断后可继续追加并再次干净恢复。
    let mut wal = Wal::open(&path).expect("reopen");
    catalog.get_mut("users").unwrap().insert(vec![Value::BigInt(2), Value::Text("b".into())]).unwrap();
    wal.append_commit(&CommitSnapshot { txn_id: 3, catalog: catalog.clone() }).expect("append after truncation");
    let final_ = recover(&path).expect("final recover");
    assert_eq!(final_.catalog.get("users").unwrap().rows.len(), 2);
    assert_eq!(final_.next_txn_id, 4);
    assert_eq!(final_.truncated_bytes, 0);
}

#[test]
fn wal_corruption_is_reported_and_file_untouched() {
    let dir = TempDir::new("corrupt");
    let path = dir.wal_path();
    let mut catalog = Catalog::new();
    catalog.create_table("users", users_schema()).expect("schema");
    let mut wal = Wal::open(&path).expect("open");
    wal.append_commit(&CommitSnapshot { txn_id: 1, catalog: catalog.clone() }).expect("append");
    wal.append_commit(&CommitSnapshot { txn_id: 2, catalog }).expect("append");

    let before = std::fs::read(&path).unwrap();
    // 完整帧负载比特翻转 → WalCorrupted,且不得改动文件(semantics.md §9)。
    let mut broken = before.clone();
    let flip_at = before.len() - 10;
    broken[flip_at] ^= 0xFF;
    std::fs::write(&path, &broken).unwrap();
    assert!(matches!(recover(&path), Err(DbError::WalCorrupted(_))));
    assert_eq!(std::fs::read(&path).unwrap(), broken, "recover must not rewrite a corrupted log");
}

// ---------------------------------------------------------------------------
// §4.4 engine + facade
// ---------------------------------------------------------------------------

#[test]
fn engine_public_functions_follow_semantics_contract() {
    let catalog = {
        let mut c = Catalog::new();
        c.create_table("users", users_schema()).unwrap();
        c.get_mut("users")
            .unwrap()
            .insert(vec![Value::BigInt(1), Value::Text("alice".into())])
            .unwrap();
        c.get_mut("users")
            .unwrap()
            .insert(vec![Value::BigInt(2), Value::Text("bob".into())])
            .unwrap();
        c
    };

    // eval:三值逻辑与比较规则(semantics.md §3)。
    let row: Row = vec![Value::BigInt(1), Value::Null];
    let schema = catalog.get("users").unwrap().schema.clone();
    let unknown = eval(
        &Expr::Binary {
            op: BinaryOp::Eq,
            left: Box::new(Expr::Column("name".into())),
            right: Box::new(Expr::Literal(Value::Text("x".into()))),
        },
        &row,
        &schema,
    )
    .expect("NULL comparison is unknown, not an error");
    assert_eq!(unknown, Value::Null);
    assert!(!is_true(&unknown));
    assert_eq!(
        eval(&Expr::IsNull { operand: Box::new(Expr::Column("name".into())), negated: false }, &row, &schema),
        Ok(Value::Boolean(true))
    );
    assert_eq!(
        eval(
            &Expr::Unary { op: UnaryOp::Not, operand: Box::new(Expr::Literal(Value::Boolean(true))) },
            &row,
            &schema
        ),
        Ok(Value::Boolean(false))
    );
    assert!(matches!(
        eval(&Expr::Column("nope".into()), &row, &schema),
        Err(DbError::UnknownColumn(_))
    ));

    // select:只保留求值为 TRUE 的行,列投影可重复(interfaces.md §4.4)。
    let filtered = select(
        "users",
        &Projection::Columns(vec!["id".into(), "id".into()]),
        Some(&Expr::Binary {
            op: BinaryOp::Lt,
            left: Box::new(Expr::Column("id".into())),
            right: Box::new(Expr::Literal(Value::BigInt(2))),
        }),
        &catalog,
    )
    .expect("select");
    assert_eq!(filtered.kind, ResultKind::Select);
    assert_eq!(filtered.columns, vec!["id".to_string(), "id".to_string()]);
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.affected, 0, "SELECT never reports affected rows");
    assert!(matches!(
        select("nope", &Projection::All, None, &catalog),
        Err(DbError::UnknownTable(_))
    ));

    // apply_mutation:纯内存,不做 IO,非变更语句报 Internal(interfaces.md §4.4)。
    let mut scratch = catalog.clone();
    let affected = apply_mutation(
        &Statement::Update {
            table: "users".into(),
            assignments: vec![Assignment { column: "name".into(), value: Value::Text("x".into()) }],
            filter: None,
        },
        &mut scratch,
    )
    .expect("apply_mutation");
    assert_eq!(affected, 2);
    assert_eq!(scratch.get("users").unwrap().rows[0][1], Value::Text("x".into()));
    assert!(matches!(
        apply_mutation(&Statement::Begin, &mut scratch),
        Err(DbError::Internal(_))
    ));
}

#[test]
fn engine_and_database_facade_run_the_frozen_flow() {
    let dir = TempDir::new("engine");
    let dir_path: &Path = &dir.0;

    let mut engine = Engine::open(dir_path).expect("Engine::open creates the data dir");
    assert!(!engine.in_transaction());
    assert!(!engine.is_faulted());
    let created = engine
        .execute(&Statement::CreateTable {
            table: "users".into(),
            columns: vec![
                ColumnDef { name: "id".into(), data_type: DataType::BigInt, primary_key: true, not_null: false },
                ColumnDef { name: "name".into(), data_type: DataType::Text, primary_key: false, not_null: false },
            ],
        })
        .expect("create table");
    assert_eq!(created.kind, ResultKind::CreateTable);
    assert_eq!(created.affected, 0);

    let insert = Statement::Insert {
        table: "users".into(),
        columns: Some(vec!["id".into(), "name".into()]),
        values: vec![Value::BigInt(1), Value::Text("alice".into())],
    };
    let inserted = engine.execute(&insert).expect("autocommit insert");
    assert_eq!(inserted.kind, ResultKind::Insert);
    assert_eq!(inserted.affected, 1);
    assert_eq!(inserted.columns.len(), 0, "mutations return no grid");

    // 先日志后可见:两条自动提交语句(CREATE=txn1, INSERT=txn2)已经落盘,
    // 新进程恢复后必须看到同样的状态。
    let wal_len = std::fs::metadata(dir.wal_path()).expect("wal exists").len();
    assert!(wal_len > MIN_FRAME_LEN as u64 * 2, "two commits, got {wal_len} bytes");
    let recovered = recover(dir.wal_path()).expect("recover");
    assert_eq!(recovered.next_txn_id, 3);
    assert_eq!(recovered.truncated_bytes, 0);
    assert_eq!(recovered.catalog.get("users").unwrap().rows.len(), 1);

    let mut db = Database::open(dir_path).expect("Database::open");
    assert!(db.execute("SELECT * FROM users").is_ok());
    let results = db
        .execute_script("BEGIN; INSERT INTO users (id, name) VALUES (2, 'bob'); COMMIT;")
        .expect("execute_script");
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].kind, ResultKind::Begin);
    assert_eq!(results[1].kind, ResultKind::Insert);
    assert_eq!(results[2].kind, ResultKind::Commit);
    assert!(!db.in_transaction());
    assert!(!db.is_faulted());
    assert_eq!(db.execute("SELECT * FROM users").unwrap().rows.len(), 2);

    // 未提交事务不进入 WAL:新进程看不到。
    let mut db = Database::open(dir_path).expect("reopen");
    db.execute("BEGIN").unwrap();
    db.execute("INSERT INTO users (id, name) VALUES (3, 'ghost')").unwrap();
    assert!(db.in_transaction());
    assert_eq!(db.execute("SELECT * FROM users").unwrap().rows.len(), 3, "read your own writes");
    drop(db);

    let mut reopened = Database::open(dir_path).expect("reopen after drop");
    assert_eq!(reopened.execute("SELECT * FROM users").unwrap().rows.len(), 2);
    assert!(!reopened.is_faulted());

    // QueryResult 的两个构造函数(契约 §4.4)。
    let empty = QueryResult::empty(ResultKind::Rollback);
    assert_eq!((empty.columns.len(), empty.rows.len(), empty.affected), (0, 0, 0));
    let grid = QueryResult::select(vec!["id".into()], vec![vec![Value::BigInt(1)]]);
    assert_eq!(grid.kind, ResultKind::Select);
}

#[test]
fn faulted_state_and_io_surface_are_reachable_through_public_api() {
    // 只验证公共面:恢复失败时 `Database::open` 报 WalCorrupted 且不改动文件。
    let dir = TempDir::new("faulstate");
    std::fs::write(dir.wal_path(), [0u8; 64]).expect("write junk frame header");
    let err = Database::open(&dir.0).err().expect("open must fail on a corrupted log");
    assert!(matches!(err, DbError::WalCorrupted(_)), "got {err:?}");
    assert_eq!(std::fs::read(dir.wal_path()).unwrap().len(), 64);
    assert!(matches!(Engine::open(&dir.0), Err(DbError::WalCorrupted(_))));
}
