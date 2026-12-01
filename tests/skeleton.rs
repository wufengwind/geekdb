use geekdb::ast::{BinaryOp, Expr, Projection, Statement};
use geekdb::catalog::{Catalog, Column, Row, Schema, Table};
use geekdb::engine::{is_true, QueryResult, ResultKind};
use geekdb::value::{DataType, Value};
use geekdb::wal::{CommitSnapshot, FRAME_HEADER_LEN, MIN_FRAME_LEN, WAL_VERSION};
use geekdb::DbError;

fn sample_catalog() -> Catalog {
    let schema = Schema {
        columns: vec![
            Column { name: "id".into(), data_type: DataType::BigInt, nullable: false, primary_key: true },
            Column { name: "name".into(), data_type: DataType::Text, nullable: true, primary_key: false },
        ],
    };
    let rows: Vec<Row> = vec![
        vec![Value::BigInt(1), Value::Text("alice".into())],
        vec![Value::BigInt(2), Value::Null],
    ];
    let table = Table { name: "users".into(), schema, rows };
    let mut catalog = Catalog::new();
    catalog.tables.insert("users".into(), table);
    catalog
}

#[test]
fn value_type_and_null() {
    assert!(Value::Null.is_null());
    assert_eq!(Value::Null.data_type(), None);
    assert_eq!(Value::BigInt(1).data_type(), Some(DataType::BigInt));
    assert_eq!(Value::Boolean(true).data_type(), Some(DataType::Boolean));
    assert_eq!(Value::Text("x".into()).data_type(), Some(DataType::Text));
    assert_eq!(DataType::BigInt.name(), "BIGINT");
}

#[test]
fn schema_lookups() {
    let catalog = sample_catalog();
    let schema = &catalog.get("users").unwrap().schema;
    assert_eq!(schema.column_index("id"), Some(0));
    assert_eq!(schema.column_index("name"), Some(1));
    assert_eq!(schema.column_index("missing"), None);
    assert_eq!(schema.pk_index(), Some(0));
}

#[test]
fn catalog_accessors() {
    let mut catalog = sample_catalog();
    assert!(catalog.get("users").is_some());
    assert!(catalog.get("nope").is_none());
    catalog.get_mut("users").unwrap().rows.push(vec![Value::BigInt(3), Value::Null]);
    assert_eq!(catalog.get("users").unwrap().rows.len(), 3);
}

#[test]
fn query_result_shape() {
    let empty = QueryResult::empty(ResultKind::Commit);
    assert!(empty.columns.is_empty());
    assert!(empty.rows.is_empty());
    assert_eq!(empty.affected, 0);

    let rows = vec![vec![Value::BigInt(1)]];
    let sel = QueryResult::select(vec!["id".into()], rows);
    assert_eq!(sel.kind, ResultKind::Select);
    assert_eq!(sel.columns, vec!["id".to_string()]);
    assert_eq!(sel.rows.len(), 1);
    assert_eq!(sel.affected, 0);
}

#[test]
fn three_valued_where_keeps_only_true() {
    assert!(is_true(&Value::Boolean(true)));
    assert!(!is_true(&Value::Boolean(false)));
    assert!(!is_true(&Value::Null));
    assert!(!is_true(&Value::BigInt(1)));
}

#[test]
fn commit_snapshot_json_roundtrip() {
    let snap = CommitSnapshot { txn_id: 7, catalog: sample_catalog() };
    let json = serde_json::to_string(&snap).unwrap();
    let back: CommitSnapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(snap, back);
}

#[test]
fn wal_crc32_algorithm_is_pinned() {
    assert_eq!(crc32fast::hash(b"123456789"), 0xCBF4_3926);
    assert_eq!(WAL_VERSION, 1);
    assert_eq!(FRAME_HEADER_LEN, 22);
    assert_eq!(MIN_FRAME_LEN, 26);
}

#[test]
fn wal_format_primitives() {
    use geekdb::wal::{decode_payload, encode_payload, frame_checksum};
    let snap = CommitSnapshot { txn_id: 9, catalog: sample_catalog() };
    let payload = encode_payload(&snap).unwrap();
    assert_eq!(decode_payload(&payload).unwrap(), snap);
    assert_eq!(frame_checksum(b"123456789"), 0xCBF4_3926);
    assert!(decode_payload(b"{not json").is_err());
}

#[test]
fn ast_shapes_constructible() {
    let expr = Expr::Binary {
        op: BinaryOp::And,
        left: Box::new(Expr::IsNull { operand: Box::new(Expr::Column("name".into())), negated: false }),
        right: Box::new(Expr::Binary {
            op: BinaryOp::Eq,
            left: Box::new(Expr::Column("id".into())),
            right: Box::new(Expr::Literal(Value::BigInt(1))),
        }),
    };
    let stmt = Statement::Select { table: "users".into(), projection: Projection::All, filter: Some(expr) };
    match stmt {
        Statement::Select { table, .. } => assert_eq!(table, "users"),
        _ => panic!("expected select"),
    }
}

#[test]
fn error_display_non_empty() {
    let errs = [
        DbError::Syntax("bad".into()),
        DbError::UnknownTable("t".into()),
        DbError::PrimaryKeyViolation { table: "t".into(), key: Value::BigInt(1) },
        DbError::DatabaseFaulted,
    ];
    for e in errs {
        assert!(!e.to_string().is_empty());
    }
}