//! Task B3 — binder: name resolution / column disambiguation, parameter
//! counting & typing, aggregate legality, subquery return constraints and
//! three-valued-logic type rules.
//!
//! The binder works purely on the schema (CatalogCache carries column
//! definitions, never rows). Therefore every grammar / name / type error below
//! is decided from the schema alone — it is reported identically whether the
//! referenced table would be empty or hold a million rows. This is the V1
//! analogue of v0.1's `zero_rows_and_zero_matches_still_validate_column_names`.

use geekdb::error::DbError;
use geekdb::v1::binder::{bind, BoundExpr, BoundKind, BoundStatement};
use geekdb::v1::catalog_v1::{CatalogCache, ColumnSpec, IndexDef, TableDef};
use geekdb::v1::parser::parse;
use geekdb::value::DataType;

fn col(name: &str, data_type: DataType) -> ColumnSpec {
    ColumnSpec {
        name: name.to_string(),
        data_type,
        nullable: true,
        primary_key: false,
        unique: false,
        check_sql: None,
    }
}

fn table(name: &str, columns: Vec<ColumnSpec>, pk: Option<usize>) -> TableDef {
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

fn catalog_with(tables: Vec<TableDef>) -> CatalogCache {
    let mut catalog = CatalogCache::new();
    for def in tables {
        catalog.insert_table(def);
    }
    catalog
}

/// users(id BIGINT PK, name TEXT, active BOOLEAN)
fn users() -> TableDef {
    let mut id = col("id", DataType::BigInt);
    id.primary_key = true;
    id.nullable = false;
    table("users", vec![id, col("name", DataType::Text), col("active", DataType::Boolean)], Some(0))
}

/// orders(id BIGINT PK, user_id BIGINT, amount BIGINT)
fn orders() -> TableDef {
    let mut id = col("id", DataType::BigInt);
    id.primary_key = true;
    id.nullable = false;
    table(
        "orders",
        vec![id, col("user_id", DataType::BigInt), col("amount", DataType::BigInt)],
        Some(0),
    )
}

/// products(id BIGINT PK, name TEXT, price BIGINT, category TEXT)
fn products() -> TableDef {
    let mut id = col("id", DataType::BigInt);
    id.primary_key = true;
    id.nullable = false;
    table(
        "products",
        vec![
            id,
            col("name", DataType::Text),
            col("price", DataType::BigInt),
            col("category", DataType::Text),
        ],
        Some(0),
    )
}

fn default_catalog() -> CatalogCache {
    catalog_with(vec![users(), orders(), products()])
}

fn bind_sql(catalog: &CatalogCache, sql: &str) -> Result<BoundStatement, DbError> {
    let stmt = parse(sql).expect("test SQL must parse; grammar-level checks belong to B2");
    bind(&stmt, catalog)
}

fn err(catalog: &CatalogCache, sql: &str) -> DbError {
    match bind_sql(catalog, sql) {
        Ok(bound) => panic!("expected an error for {sql:?}, but binding succeeded: {bound:?}"),
        Err(e) => e,
    }
}

fn ok_bind(catalog: &CatalogCache, sql: &str) -> BoundStatement {
    match bind_sql(catalog, sql) {
        Ok(b) => b,
        Err(e) => panic!("expected binding to succeed for {sql:?}, got: {e:?}"),
    }
}

// --------------------------------------------------------------------------
// 1. Name resolution & column disambiguation (R08 / R10)
// --------------------------------------------------------------------------

#[test]
fn unknown_table_is_rejected() {
    assert_eq!(
        err(&default_catalog(), "SELECT * FROM nope"),
        DbError::UnknownTable("nope".into())
    );
    assert_eq!(
        err(&default_catalog(), "SELECT 1 FROM nope JOIN orders ON orders.id = 1"),
        DbError::UnknownTable("nope".into())
    );
}

#[test]
fn unknown_column_is_rejected() {
    assert_eq!(
        err(&default_catalog(), "SELECT missing FROM users"),
        DbError::UnknownColumn("missing".into())
    );
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE missing = 1"),
        DbError::UnknownColumn("missing".into())
    );
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users ORDER BY missing"),
        DbError::UnknownColumn("missing".into())
    );
}

#[test]
fn unqualified_column_present_in_two_sources_is_ambiguous() {
    // users.id and orders.id collide when unqualified.
    let sql = "SELECT id FROM users JOIN orders ON users.id = orders.user_id";
    assert_eq!(err(&default_catalog(), sql), DbError::AmbiguousColumn("id".into()));
}

#[test]
fn qualified_columns_disambiguate_repeated_names() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT users.id, orders.id FROM users JOIN orders ON users.id = orders.user_id",
    );
    assert_eq!(bound.output.len(), 2);
    assert_eq!(bound.output[0].label, "id");
    assert_eq!(bound.output[1].label, "id");
    if let BoundKind::Query(query) = &bound.kind {
        assert_eq!(query.projection[0], BoundExpr::Column { source: 0, index: 0 });
        assert_eq!(query.projection[1], BoundExpr::Column { source: 1, index: 0 });
    } else {
        panic!("expected a query");
    }
}

#[test]
fn star_expands_in_from_then_join_order() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT * FROM users JOIN orders ON users.id = orders.user_id",
    );
    let labels: Vec<&str> = bound.output.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["id", "name", "active", "id", "user_id", "amount"]);
    if let BoundKind::Query(query) = &bound.kind {
        assert_eq!(query.projection[3], BoundExpr::Column { source: 1, index: 0 });
        assert_eq!(query.projection[5], BoundExpr::Column { source: 1, index: 2 });
    } else {
        panic!("expected a query");
    }
}

#[test]
fn qualified_star_expands_only_that_relation() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT users.* FROM users JOIN orders ON users.id = orders.user_id",
    );
    let labels: Vec<&str> = bound.output.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["id", "name", "active"]);
}

#[test]
fn qualified_star_unknown_relation_is_unknown_table() {
    assert_eq!(
        err(&default_catalog(), "SELECT ghost.* FROM users"),
        DbError::UnknownTable("ghost".into())
    );
}

#[test]
fn aliases_drive_labels_and_qualifiers() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT u.name AS full_name FROM users AS u",
    );
    assert_eq!(bound.output[0].label, "full_name");
    assert_eq!(bound.output[0].data_type, Some(DataType::Text));
    // alias replaces the table name as the qualifier for further references
    let qualified = ok_bind(
        &default_catalog(),
        "SELECT u.id FROM users AS u WHERE u.active = TRUE",
    );
    if let BoundKind::Query(query) = &qualified.kind {
        assert_eq!(query.sources[0].alias.as_deref(), Some("u"));
        assert_eq!(query.projection[0], BoundExpr::Column { source: 0, index: 0 });
    } else {
        panic!("expected a query");
    }
    // original table name is no longer a valid qualifier once aliased
    assert_eq!(
        err(&default_catalog(), "SELECT users.id FROM users AS u"),
        DbError::UnknownColumn("users.id".into())
    );
}

// --------------------------------------------------------------------------
// 2. Parameters (R10 / R12)
// --------------------------------------------------------------------------

#[test]
fn parameters_are_numbered_and_counted() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT ? FROM users WHERE id = ? AND name = ? AND active = ?",
    );
    assert_eq!(bound.param_count, 4);
    if let BoundKind::Query(query) = &bound.kind {
        assert_eq!(query.projection[0], BoundExpr::Param(1));
        let filter = query.filter.as_ref().unwrap();
        assert!(contains_param(filter, 2));
        assert!(contains_param(filter, 3));
        assert!(contains_param(filter, 4));
    } else {
        panic!("expected a query");
    }
}

fn contains_param(expr: &BoundExpr, id: usize) -> bool {
    match expr {
        BoundExpr::Param(n) => *n == id,
        BoundExpr::Binary { left, right, .. } => {
            contains_param(left, id) || contains_param(right, id)
        }
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            contains_param(operand, id)
        }
        _ => false,
    }
}

#[test]
fn parameters_work_in_values_and_limit_offset() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT id FROM users LIMIT ? OFFSET ?",
    );
    assert_eq!(bound.param_count, 2);

    let insert = ok_bind(&default_catalog(), "INSERT INTO users VALUES (?, ?, ?)");
    assert_eq!(insert.param_count, 3);
    if let BoundKind::Insert { columns, rows, .. } = &insert.kind {
        assert_eq!(columns, &vec![0, 1, 2]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], vec![BoundExpr::Param(1), BoundExpr::Param(2), BoundExpr::Param(3)]);
    } else {
        panic!("expected insert");
    }
}

#[test]
fn parameter_in_ddl_is_syntax() {
    assert!(matches!(
        err(&default_catalog(), "CREATE TABLE t (a BIGINT CHECK (a = ?))"),
        DbError::Syntax(_)
    ));
}

// --------------------------------------------------------------------------
// 3. Type & three-valued-logic rules (R10 / semantics.md §3)
// --------------------------------------------------------------------------

#[test]
fn arithmetic_is_bigint_only() {
    assert_eq!(
        err(&default_catalog(), "SELECT id + name FROM users"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
    assert_eq!(
        err(&default_catalog(), "SELECT active * 2 FROM users"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Boolean }
    );
    // a valid bigint arithmetic expression binds and is typed BIGINT
    let bound = ok_bind(&default_catalog(), "SELECT amount + 1 AS delta FROM orders");
    assert_eq!(bound.output[0].data_type, Some(DataType::BigInt));
    assert_eq!(bound.output[0].label, "delta");
}

#[test]
fn unary_negation_requires_bigint() {
    assert_eq!(
        err(&default_catalog(), "SELECT -name FROM users"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
    assert!(bind_sql(&default_catalog(), "SELECT -amount FROM orders").is_ok());
}

#[test]
fn equality_requires_matching_types() {
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE id = name"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
    // boolean = boolean is fine; = is allowed for all types
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE active = FALSE").is_ok());
}

#[test]
fn ordering_is_bigint_and_text_only() {
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE id > 0").is_ok());
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE name < 'z'").is_ok());
    assert!(matches!(
        err(&default_catalog(), "SELECT id FROM users WHERE active < active"),
        DbError::InvalidOperation(_)
    ));
    // boolean vs bigint ordering hits the type-equality check first
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE active < 1"),
        DbError::TypeMismatch { expected: DataType::Boolean, found: DataType::BigInt }
    );
}

#[test]
fn null_operands_never_raise_type_errors() {
    // NULL is typeless: comparisons with NULL propagate NULL, not an error.
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE id = NULL").is_ok());
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE name < NULL").is_ok());
    assert!(bind_sql(&default_catalog(), "SELECT NULL + 1 FROM users").is_ok());
}

#[test]
fn logical_operators_require_boolean() {
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE active AND id"),
        DbError::TypeMismatch { expected: DataType::Boolean, found: DataType::BigInt }
    );
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE NOT name"),
        DbError::TypeMismatch { expected: DataType::Boolean, found: DataType::Text }
    );
    // boolean columns / predicates compose fine, NULL predicate never errors
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE active OR NOT active").is_ok());
    // a bare non-boolean predicate is left to the executor's is_true (v0.1 rule)
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE id").is_ok());
}

#[test]
fn is_null_never_type_checks_and_is_boolean() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT id FROM users WHERE name IS NULL AND active IS NOT NULL",
    );
    assert!(matches!(bound.kind, BoundKind::Query(_)));
    // IS NULL on any operand yields BOOLEAN, no error even for non-boolean
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE id IS NULL").is_ok());
}

#[test]
fn in_list_uses_equality_types() {
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE id IN (1, 2, 3)").is_ok());
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE id IN ('a', 'b')"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
    // NOT IN and a NULL element are allowed (three-valued)
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users WHERE name NOT IN ('a', NULL)").is_ok());
}

#[test]
fn boolean_can_be_sorted_but_not_compared() {
    // ORDER BY is not a comparison operator, so BOOLEAN is legal there.
    assert!(bind_sql(&default_catalog(), "SELECT id FROM users ORDER BY active").is_ok());
    // but boolean ordering as a predicate is rejected.
    assert!(matches!(
        err(&default_catalog(), "SELECT id FROM users WHERE active > active"),
        DbError::InvalidOperation(_)
    ));
}

// --------------------------------------------------------------------------
// 4. Aggregate legality & typing (R09)
// --------------------------------------------------------------------------

#[test]
fn aggregate_result_types() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT COUNT(*), SUM(id), AVG(id), MIN(name), MAX(id) FROM users",
    );
    let types: Vec<Option<DataType>> = bound.output.iter().map(|c| c.data_type).collect();
    assert_eq!(
        types,
        vec![
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::BigInt),
            Some(DataType::Text),
            Some(DataType::BigInt),
        ]
    );
    let labels: Vec<&str> = bound.output.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["count(*)", "sum(id)", "avg(id)", "min(name)", "max(id)"]);
}

#[test]
fn sum_avg_require_bigint_argument() {
    assert_eq!(
        err(&default_catalog(), "SELECT SUM(name) FROM users"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
    assert_eq!(
        err(&default_catalog(), "SELECT AVG(active) FROM users"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Boolean }
    );
    assert!(bind_sql(&default_catalog(), "SELECT SUM(id) FROM users").is_ok());
}

#[test]
fn star_argument_only_for_count() {
    assert!(bind_sql(&default_catalog(), "SELECT COUNT(*) FROM users").is_ok());
    assert!(bind_sql(&default_catalog(), "SELECT COUNT(DISTINCT name) FROM users").is_ok());
    assert!(matches!(
        err(&default_catalog(), "SELECT SUM(*) FROM users"),
        DbError::InvalidOperation(_)
    ));
    assert!(matches!(
        err(&default_catalog(), "SELECT MIN(*) FROM users"),
        DbError::InvalidOperation(_)
    ));
    assert!(matches!(
        err(&default_catalog(), "SELECT COUNT(DISTINCT *) FROM users"),
        DbError::InvalidOperation(_)
    ));
}

#[test]
fn aggregates_cannot_be_nested() {
    assert!(matches!(
        err(&default_catalog(), "SELECT SUM(COUNT(id)) FROM users"),
        DbError::InvalidOperation(_)
    ));
}

#[test]
fn aggregate_illegal_in_where_and_group_by() {
    assert!(matches!(
        err(&default_catalog(), "SELECT id FROM users WHERE COUNT(*) > 1"),
        DbError::GroupByViolation(_)
    ));
    assert!(matches!(
        err(&default_catalog(), "SELECT active FROM users GROUP BY COUNT(active) HAVING COUNT(*) > 1"),
        DbError::GroupByViolation(_)
    ));
}

#[test]
fn group_by_allows_only_grouped_or_aggregated_columns() {
    assert!(bind_sql(&default_catalog(), "SELECT active, COUNT(*) FROM users GROUP BY active").is_ok());
    assert_eq!(
        err(&default_catalog(), "SELECT id, COUNT(*) FROM users GROUP BY active"),
        DbError::GroupByViolation("id".into())
    );
    assert_eq!(
        err(&default_catalog(), "SELECT id, COUNT(*) FROM users"),
        DbError::GroupByViolation("id".into())
    );
    // no grouping and no aggregate -> bare columns are fine
    assert!(bind_sql(&default_catalog(), "SELECT id, name FROM users").is_ok());
}

#[test]
fn composite_expression_built_from_grouped_columns_is_valid() {
    assert!(
        bind_sql(&default_catalog(), "SELECT amount + 1 FROM orders GROUP BY amount, id").is_ok()
    );
    // whole-expression group key match
    assert!(
        bind_sql(&default_catalog(), "SELECT amount + 1, COUNT(*) FROM orders GROUP BY amount + 1")
            .is_ok()
    );
    // grouped on amount+1 does not license a bare amount
    assert_eq!(
        err(&default_catalog(), "SELECT amount, COUNT(*) FROM orders GROUP BY amount + 1"),
        DbError::GroupByViolation("amount".into())
    );
}

#[test]
fn having_must_reference_group_or_aggregate() {
    assert!(
        bind_sql(&default_catalog(), "SELECT active, COUNT(*) FROM users GROUP BY active HAVING COUNT(*) > 1")
            .is_ok()
    );
    assert_eq!(
        err(&default_catalog(), "SELECT active, COUNT(*) FROM users GROUP BY active HAVING id > 1"),
        DbError::GroupByViolation("id".into())
    );
}

// --------------------------------------------------------------------------
// 5. Subquery return constraints (R10)
// --------------------------------------------------------------------------

#[test]
fn scalar_subquery_requires_single_column() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT (SELECT MAX(price) FROM products) AS top FROM users",
    );
    assert_eq!(bound.output[0].data_type, Some(DataType::BigInt));
    if let BoundKind::Query(query) = &bound.kind {
        assert_eq!(query.subqueries.len(), 1);
        assert!(matches!(query.projection[0], BoundExpr::ScalarSubquery(0)));
    } else {
        panic!("expected a query");
    }
    assert!(matches!(
        err(&default_catalog(), "SELECT (SELECT id, user_id FROM orders) FROM users"),
        DbError::InvalidOperation(_)
    ));
}

#[test]
fn in_subquery_requires_single_column() {
    assert!(
        bind_sql(&default_catalog(), "SELECT id FROM users WHERE id IN (SELECT user_id FROM orders)")
            .is_ok()
    );
    assert!(matches!(
        err(&default_catalog(), "SELECT id FROM users WHERE id IN (SELECT id, user_id FROM orders)"),
        DbError::InvalidOperation(_)
    ));
}

#[test]
fn in_subquery_type_checks_operand_against_column() {
    assert_eq!(
        err(&default_catalog(), "SELECT id FROM users WHERE name IN (SELECT user_id FROM orders)"),
        DbError::TypeMismatch { expected: DataType::Text, found: DataType::BigInt }
    );
}

#[test]
fn exists_binds_boolean_without_column_count_rule() {
    let bound = ok_bind(
        &default_catalog(),
        "SELECT id FROM users WHERE EXISTS (SELECT * FROM orders)",
    );
    if let BoundKind::Query(query) = &bound.kind {
        assert!(matches!(query.filter, Some(BoundExpr::Exists { .. })));
        assert_eq!(query.subqueries.len(), 1);
    } else {
        panic!("expected a query");
    }
}

#[test]
fn correlated_subqueries_are_rejected_in_every_position() {
    // scalar
    assert_eq!(
        err(
            &default_catalog(),
            "SELECT (SELECT user_id FROM orders WHERE orders.amount = users.id) FROM users"
        ),
        DbError::Unsupported("correlated subquery".into())
    );
    // IN
    assert_eq!(
        err(
            &default_catalog(),
            "SELECT id FROM users WHERE id IN (SELECT user_id FROM orders WHERE orders.amount = users.id)"
        ),
        DbError::Unsupported("correlated subquery".into())
    );
    // EXISTS
    assert_eq!(
        err(
            &default_catalog(),
            "SELECT id FROM users WHERE EXISTS (SELECT * FROM orders WHERE orders.user_id = users.id)"
        ),
        DbError::Unsupported("correlated subquery".into())
    );
}

#[test]
fn subquery_in_values_is_unsupported() {
    assert_eq!(
        err(&default_catalog(), "INSERT INTO orders VALUES (1, 2, (SELECT amount FROM orders))"),
        DbError::Unsupported("subquery in VALUES".into())
    );
}

// --------------------------------------------------------------------------
// 6. Write statements: schema-driven checks (R07)
// --------------------------------------------------------------------------

#[test]
fn insert_literal_type_is_checked_against_column() {
    assert_eq!(
        err(&default_catalog(), "INSERT INTO users VALUES (1, 2, TRUE)"),
        DbError::TypeMismatch { expected: DataType::Text, found: DataType::BigInt }
    );
    assert_eq!(
        err(&default_catalog(), "INSERT INTO users VALUES (TRUE, 'a', TRUE)"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Boolean }
    );
    // NULL literal is accepted for a nullable column (NOT NULL is an exec check)
    assert!(bind_sql(&default_catalog(), "INSERT INTO users VALUES (1, NULL, NULL)").is_ok());
    // non-constant expressions defer their type check to execution
    assert!(bind_sql(&default_catalog(), "INSERT INTO users VALUES (1 + 2, 'a', TRUE)").is_ok());
}

#[test]
fn insert_without_column_list_is_checked_against_schema_width() {
    // Parser cannot know the column count; the binder rejects the width mismatch
    // purely from the schema (no rows are consulted).
    assert!(matches!(
        err(&default_catalog(), "INSERT INTO users VALUES (1, 'a')"),
        DbError::Syntax(_)
    ));
    assert!(matches!(
        err(&default_catalog(), "INSERT INTO orders VALUES (1, 2, 3, 4)"),
        DbError::Syntax(_)
    ));
    // correct width binds, mapping to schema order
    let bound = ok_bind(&default_catalog(), "INSERT INTO users VALUES (1, 'a', TRUE)");
    assert!(matches!(bound.kind, BoundKind::Insert { .. }));
}

#[test]
fn insert_column_list_resolves_and_rejects_unknown() {
    assert_eq!(
        err(&default_catalog(), "INSERT INTO users (missing) VALUES (1)"),
        DbError::UnknownColumn("missing".into())
    );
    let bound = ok_bind(&default_catalog(), "INSERT INTO users (name, id) VALUES ('a', 1)");
    if let BoundKind::Insert { columns, .. } = &bound.kind {
        assert_eq!(columns, &vec![1, 0]);
    } else {
        panic!("expected insert");
    }
}

#[test]
fn update_checks_target_and_literal_types() {
    assert_eq!(
        err(&default_catalog(), "UPDATE users SET missing = 1"),
        DbError::UnknownColumn("missing".into())
    );
    assert_eq!(
        err(&default_catalog(), "UPDATE users SET name = 5 WHERE id = 1"),
        DbError::TypeMismatch { expected: DataType::Text, found: DataType::BigInt }
    );
    // expressions over the row are allowed (evaluated pre-update at execution)
    assert!(bind_sql(&default_catalog(), "UPDATE users SET name = name WHERE id = id").is_ok());
}

#[test]
fn delete_binds_filter_and_reports_unknowns() {
    assert_eq!(
        err(&default_catalog(), "DELETE FROM nope WHERE id = 1"),
        DbError::UnknownTable("nope".into())
    );
    assert!(bind_sql(&default_catalog(), "DELETE FROM users WHERE active").is_ok());
}

// --------------------------------------------------------------------------
// 7. DDL / transaction / explain plumbing
// --------------------------------------------------------------------------

#[test]
fn create_table_binds_schema_and_check_expressions() {
    let bound = ok_bind(
        &default_catalog(),
        "CREATE TABLE t (id BIGINT PRIMARY KEY, name TEXT NOT NULL UNIQUE, v BOOLEAN CHECK (v))",
    );
    let BoundKind::CreateTable(def) = &bound.kind else {
        panic!("expected create table");
    };
    assert_eq!(def.pk_column, Some(0));
    assert!(!def.columns[0].nullable);
    assert!(def.columns[1].unique);
    assert!(!def.columns[1].nullable);
    assert!(def.columns[2].nullable);
    assert_eq!(def.columns[2].check_sql.as_deref(), Some("v"));
    // a CHECK that references an unknown column is rejected
    assert_eq!(
        err(&default_catalog(), "CREATE TABLE t (a BIGINT CHECK (b = 1))"),
        DbError::UnknownColumn("b".into())
    );
}

#[test]
fn create_index_resolves_table_and_column() {
    let bound = ok_bind(&default_catalog(), "CREATE INDEX idx_name ON users (name)");
    let BoundKind::CreateIndex { table, column, .. } = &bound.kind else {
        panic!("expected create index");
    };
    assert_eq!(table, "users");
    assert_eq!(*column, 1);
    assert_eq!(
        err(&default_catalog(), "CREATE INDEX idx ON nope (x)"),
        DbError::UnknownTable("nope".into())
    );
    assert_eq!(
        err(&default_catalog(), "CREATE INDEX idx ON users (missing)"),
        DbError::UnknownColumn("missing".into())
    );
}

#[test]
fn control_statements_bind_without_catalog_touch() {
    let empty = CatalogCache::new();
    for sql in ["BEGIN", "BEGIN READ", "COMMIT", "ROLLBACK", "CHECKPOINT"] {
        assert!(bind_sql(&empty, sql).is_ok(), "{sql} should bind");
    }
    assert!(matches!(bind_sql(&empty, "BEGIN").unwrap().kind, BoundKind::Begin));
    assert!(matches!(bind_sql(&empty, "BEGIN READ").unwrap().kind, BoundKind::BeginRead));
}

#[test]
fn explain_wraps_the_inner_bound_statement() {
    let bound = ok_bind(&default_catalog(), "EXPLAIN SELECT id FROM users WHERE active = ?");
    assert_eq!(bound.param_count, 1);
    assert!(bound.output.is_empty());
    let BoundKind::Explain(inner) = &bound.kind else {
        panic!("expected explain");
    };
    assert!(matches!(inner.kind, BoundKind::Query(_)));
    assert_eq!(inner.output.len(), 1);
    assert_eq!(inner.param_count, 1);
}

// --------------------------------------------------------------------------
// 8. Errors are decided by schema, never by the presence of data rows
// --------------------------------------------------------------------------

#[test]
fn errors_depend_on_schema_not_on_rows() {
    // A schema-only catalog carries no rows. The same invalid statement is
    // rejected, and a valid statement over the "empty" table still binds and
    // produces its full output schema — proving the binder never consults, and
    // never short-circuits on, table contents.
    let catalog = default_catalog();

    // Invalid: unknown / ambiguous columns, despite there being zero rows to scan.
    assert_eq!(
        err(&catalog, "SELECT missing FROM users WHERE id = id"),
        DbError::UnknownColumn("missing".into())
    );
    assert_eq!(
        err(
            &catalog,
            "SELECT users.id FROM users JOIN orders ON users.id = orders.user_id WHERE nonexistent IS NULL"
        ),
        DbError::UnknownColumn("nonexistent".into())
    );
    assert_eq!(
        err(
            &catalog,
            "SELECT id FROM users JOIN orders ON users.id = orders.user_id"
        ),
        DbError::AmbiguousColumn("id".into())
    );

    // Valid against the (row-less) schema: the full output is computed anyway.
    let bound = ok_bind(
        &catalog,
        "SELECT * FROM users JOIN orders ON users.id = orders.user_id",
    );
    assert_eq!(bound.output.len(), 6); // 3 users cols + 3 orders cols
    if let BoundKind::Query(query) = &bound.kind {
        assert_eq!(query.sources.len(), 2);
    } else {
        panic!("expected query");
    }
}

#[test]
fn aggregate_over_empty_schema_still_rejects_bad_types() {
    // Same as above: the type error on SUM(text) fires regardless of rows.
    assert_eq!(
        err(&default_catalog(), "SELECT SUM(name) FROM users WHERE id = 999"),
        DbError::TypeMismatch { expected: DataType::BigInt, found: DataType::Text }
    );
}

#[test]
fn index_registry_is_exposed_for_schema_only_binding() {
    // Guards the read surface the binder depends on; index name -> owner table.
    let mut users_tbl = users();
    users_tbl.indexes.push(IndexDef { name: "users_name".into(), column: 1, unique: false, root: 0 });
    let catalog = catalog_with(vec![users_tbl]);
    assert_eq!(catalog.index_owner("users_name"), Some("users"));
    assert_eq!(catalog.get("users").unwrap().columns[1].name, "name");
}
