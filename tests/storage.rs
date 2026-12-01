use geekdb::ast::ColumnDef;
use geekdb::catalog::{Catalog, Column, Row, Schema, Table};
use geekdb::storage::schema_from_defs;
use geekdb::value::{DataType, Value};
use geekdb::DbError;

fn def(name: &str, data_type: DataType, primary_key: bool, not_null: bool) -> ColumnDef {
    ColumnDef {
        name: name.into(),
        data_type,
        primary_key,
        not_null,
    }
}

fn users_schema() -> Schema {
    schema_from_defs(&[
        def("id", DataType::BigInt, true, false),
        def("name", DataType::Text, false, false),
        def("active", DataType::Boolean, false, true),
    ])
    .unwrap()
}

fn users_table() -> Table {
    Table::new("users".into(), users_schema()).unwrap()
}

fn user_row(id: i64, name: Option<&str>, active: bool) -> Row {
    vec![
        Value::BigInt(id),
        name.map_or(Value::Null, |name| Value::Text(name.into())),
        Value::Boolean(active),
    ]
}

#[test]
fn schema_from_defs_derives_nullability_and_primary_key() {
    let schema = users_schema();
    assert_eq!(
        schema.columns,
        vec![
            Column {
                name: "id".into(),
                data_type: DataType::BigInt,
                nullable: false,
                primary_key: true,
            },
            Column {
                name: "name".into(),
                data_type: DataType::Text,
                nullable: true,
                primary_key: false,
            },
            Column {
                name: "active".into(),
                data_type: DataType::Boolean,
                nullable: false,
                primary_key: false,
            },
        ]
    );
    assert_eq!(schema.pk_index(), Some(0));

    let explicit_not_null = schema_from_defs(&[
        def("id", DataType::BigInt, true, true),
        def("label", DataType::Text, false, true),
    ])
    .unwrap();
    assert!(!explicit_not_null.columns[0].nullable);
    assert!(!explicit_not_null.columns[1].nullable);
}

#[test]
fn schema_validation_rejects_empty_duplicate_and_multiple_primary_keys() {
    assert!(matches!(
        schema_from_defs(&[]),
        Err(DbError::InvalidSchema(_))
    ));

    let duplicate = schema_from_defs(&[
        def("id", DataType::BigInt, false, false),
        def("id", DataType::Text, false, false),
    ]);
    assert!(matches!(duplicate, Err(DbError::InvalidSchema(_))));

    let multiple_pk = schema_from_defs(&[
        def("id", DataType::BigInt, true, false),
        def("code", DataType::Text, true, false),
    ]);
    assert!(matches!(multiple_pk, Err(DbError::InvalidSchema(_))));

    let manually_built = Schema {
        columns: vec![],
    };
    assert!(matches!(
        manually_built.validate(),
        Err(DbError::InvalidSchema(_))
    ));
    assert!(matches!(
        Table::new("empty".into(), manually_built),
        Err(DbError::InvalidSchema(_))
    ));
}

#[test]
fn validate_row_enforces_arity_type_and_not_null() {
    let table = users_table();

    assert!(table.validate_row(&user_row(1, None, true)).is_ok());

    let wrong_type = table.validate_row(&vec![
        Value::BigInt(1),
        Value::BigInt(7),
        Value::Boolean(true),
    ]);
    assert_eq!(
        wrong_type,
        Err(DbError::TypeMismatch {
            expected: DataType::Text,
            found: DataType::BigInt,
        })
    );

    let null_required = table.validate_row(&vec![
        Value::BigInt(1),
        Value::Null,
        Value::Null,
    ]);
    assert_eq!(
        null_required,
        Err(DbError::NotNullViolation {
            table: "users".into(),
            column: "active".into(),
        })
    );

    let too_short = table.validate_row(&vec![Value::BigInt(1)]);
    assert!(matches!(too_short, Err(DbError::Internal(_))));
    let too_long = table.validate_row(&vec![
        Value::BigInt(1),
        Value::Null,
        Value::Boolean(true),
        Value::Null,
    ]);
    assert!(matches!(too_long, Err(DbError::Internal(_))));
}

#[test]
fn null_primary_key_is_rejected_even_if_schema_is_malformed() {
    let schema = Schema {
        columns: vec![Column {
            name: "id".into(),
            data_type: DataType::BigInt,
            nullable: true,
            primary_key: true,
        }],
    };
    let mut table = Table::new("odd".into(), schema).unwrap();
    assert_eq!(
        table.insert(vec![Value::Null]),
        Err(DbError::NotNullViolation {
            table: "odd".into(),
            column: "id".into(),
        })
    );
    assert!(table.rows.is_empty());
}

#[test]
fn insert_appends_and_find_by_pk_locates_rows() {
    let mut table = users_table();
    table.insert(user_row(1, Some("alice"), true)).unwrap();
    table.insert(user_row(2, None, false)).unwrap();

    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0], user_row(1, Some("alice"), true));
    assert_eq!(table.rows[1], user_row(2, None, false));

    assert_eq!(table.find_by_pk(&Value::BigInt(1)), Some(0));
    assert_eq!(table.find_by_pk(&Value::BigInt(2)), Some(1));
    assert_eq!(table.find_by_pk(&Value::BigInt(99)), None);
    assert_eq!(table.find_by_pk(&Value::Null), None);
    assert_eq!(table.find_by_pk(&Value::Text("1".into())), None);

    let no_pk_schema = schema_from_defs(&[def("name", DataType::Text, false, false)]).unwrap();
    let no_pk = Table::new("no_pk".into(), no_pk_schema).unwrap();
    assert_eq!(no_pk.find_by_pk(&Value::Text("alice".into())), None);
}

#[test]
fn failed_insert_leaves_table_unchanged() {
    let mut table = users_table();
    table.insert(user_row(1, Some("alice"), true)).unwrap();
    let before = table.clone();

    assert_eq!(
        table.insert(user_row(1, Some("duplicate"), true)),
        Err(DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: Value::BigInt(1),
        })
    );
    assert_eq!(table, before);

    let bad_type = table.insert(vec![
        Value::BigInt(2),
        Value::Text("bob".into()),
        Value::Text("not boolean".into()),
    ]);
    assert_eq!(
        bad_type,
        Err(DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: DataType::Text,
        })
    );
    assert_eq!(table, before);

    assert_eq!(
        table.insert(vec![Value::Null, Value::Null, Value::Boolean(true)]),
        Err(DbError::NotNullViolation {
            table: "users".into(),
            column: "id".into(),
        })
    );
    assert_eq!(table, before);
}

#[test]
fn update_replaces_in_place_and_excludes_current_row_from_pk_check() {
    let mut table = users_table();
    table.insert(user_row(1, Some("alice"), true)).unwrap();
    table.insert(user_row(2, Some("bob"), true)).unwrap();
    table.insert(user_row(3, Some("carol"), false)).unwrap();

    table.update_row(1, user_row(2, Some("bobby"), false)).unwrap();
    assert_eq!(table.rows.len(), 3);
    assert_eq!(table.rows[0], user_row(1, Some("alice"), true));
    assert_eq!(table.rows[1], user_row(2, Some("bobby"), false));
    assert_eq!(table.rows[2], user_row(3, Some("carol"), false));

    table.update_row(1, user_row(4, Some("robert"), true)).unwrap();
    assert_eq!(table.find_by_pk(&Value::BigInt(2)), None);
    assert_eq!(table.find_by_pk(&Value::BigInt(4)), Some(1));

    let before = table.clone();
    assert_eq!(
        table.update_row(0, user_row(4, Some("conflict"), true)),
        Err(DbError::PrimaryKeyViolation {
            table: "users".into(),
            key: Value::BigInt(4),
        })
    );
    assert_eq!(table, before);
}

#[test]
fn failed_update_leaves_row_unchanged() {
    let mut table = users_table();
    table.insert(user_row(1, Some("alice"), true)).unwrap();
    let before = table.clone();

    assert_eq!(
        table.update_row(0, vec![Value::BigInt(1), Value::Null, Value::Null]),
        Err(DbError::NotNullViolation {
            table: "users".into(),
            column: "active".into(),
        })
    );
    assert_eq!(table, before);

    assert_eq!(
        table.update_row(0, vec![Value::Null, Value::Null, Value::Boolean(true)]),
        Err(DbError::NotNullViolation {
            table: "users".into(),
            column: "id".into(),
        })
    );
    assert_eq!(table, before);

    let wrong_type = table.update_row(
        0,
        vec![
            Value::BigInt(1),
            Value::BigInt(2),
            Value::Boolean(true),
        ],
    );
    assert_eq!(
        wrong_type,
        Err(DbError::TypeMismatch {
            expected: DataType::Text,
            found: DataType::BigInt,
        })
    );
    assert_eq!(table, before);

    assert!(matches!(
        table.update_row(5, user_row(9, None, true)),
        Err(DbError::Internal(_))
    ));
    assert_eq!(table, before);
}

#[test]
fn delete_rows_preserves_relative_order() {
    let mut table = users_table();
    for id in 1..=5 {
        table
            .insert(user_row(id, Some(&format!("user{id}")), true))
            .unwrap();
    }

    table.delete_rows(&[3, 1]).unwrap();
    let remaining: Vec<_> = table
        .rows
        .iter()
        .map(|row| row[0].clone())
        .collect();
    assert_eq!(
        remaining,
        vec![
            Value::BigInt(1),
            Value::BigInt(3),
            Value::BigInt(5),
        ]
    );

    table.delete_rows(&[]).unwrap();
    assert_eq!(table.rows.len(), 3);

    table.delete_rows(&[0, 2]).unwrap();
    assert_eq!(table.rows, vec![user_row(3, Some("user3"), true)]);
}

#[test]
fn invalid_or_duplicate_delete_indices_leave_table_unchanged() {
    let mut table = users_table();
    for id in 1..=3 {
        table
            .insert(user_row(id, Some(&format!("user{id}")), true))
            .unwrap();
    }
    let before = table.clone();

    assert!(matches!(
        table.delete_rows(&[0, 0]),
        Err(DbError::Internal(_))
    ));
    assert_eq!(table, before);

    assert!(matches!(
        table.delete_rows(&[0, 3]),
        Err(DbError::Internal(_))
    ));
    assert_eq!(table, before);

    assert!(matches!(
        table.delete_rows(&[3]),
        Err(DbError::Internal(_))
    ));
    assert_eq!(table, before);
}

#[test]
fn create_table_rejects_duplicates_and_invalid_schema_atomically() {
    let mut catalog = Catalog::new();
    catalog.create_table("users", users_schema()).unwrap();
    assert!(catalog.get("users").is_some());
    let before = catalog.clone();

    assert_eq!(
        catalog.create_table("users", users_schema()),
        Err(DbError::TableAlreadyExists("users".into()))
    );
    assert_eq!(catalog, before);

    let invalid = Schema { columns: vec![] };
    assert!(matches!(
        catalog.create_table("empty", invalid),
        Err(DbError::InvalidSchema(_))
    ));
    assert!(catalog.get("empty").is_none());
    assert_eq!(catalog, before);
}
