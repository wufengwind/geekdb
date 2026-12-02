use geekdb::{DbError, Result};
use geekdb::v1::ast::*;
use geekdb::v1::parser::{parse, parse_script};
use geekdb::value::{DataType, Value};

fn syntax_err<T: std::fmt::Debug>(r: Result<T>) {
    match r {
        Err(DbError::Syntax(_)) => {}
        Ok(v) => panic!("expected a Syntax error, but parsing succeeded with: {v:?}"),
        Err(other) => panic!("expected a Syntax error, got: {other:?}"),
    }
}

fn ok(sql: &str) -> Statement {
    match parse(sql) {
        Ok(s) => s,
        Err(e) => panic!("parse({sql:?}) should succeed, got: {e:?}"),
    }
}

fn int(v: i64) -> Expr {
    Expr::Literal(Value::BigInt(v))
}

fn text(s: &str) -> Expr {
    Expr::Literal(Value::Text(s.to_string()))
}

fn boolean(b: bool) -> Expr {
    Expr::Literal(Value::Boolean(b))
}

fn null() -> Expr {
    Expr::Literal(Value::Null)
}

fn col(name: &str) -> Expr {
    Expr::Column { qualifier: None, name: name.to_string() }
}

fn qcol(qualifier: &str, name: &str) -> Expr {
    Expr::Column { qualifier: Some(qualifier.to_string()), name: name.to_string() }
}

fn param(n: usize) -> Expr {
    Expr::Param(n)
}

fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary { op, left: Box::new(left), right: Box::new(right) }
}

fn un(op: UnaryOp, operand: Expr) -> Expr {
    Expr::Unary { op, operand: Box::new(operand) }
}

fn and(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::And, left, right)
}

fn or(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Or, left, right)
}

fn not(e: Expr) -> Expr {
    un(UnaryOp::Not, e)
}

fn neg(e: Expr) -> Expr {
    un(UnaryOp::Neg, e)
}

fn add(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Add, left, right)
}

fn sub(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Sub, left, right)
}

fn mul(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Mul, left, right)
}

fn div(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Div, left, right)
}

fn rem(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Mod, left, right)
}

fn eq(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Eq, left, right)
}

fn ne(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Ne, left, right)
}

fn lt(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Lt, left, right)
}

fn le(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Le, left, right)
}

fn gt(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Gt, left, right)
}

fn ge(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Ge, left, right)
}

fn is_null(e: Expr, negated: bool) -> Expr {
    Expr::IsNull { operand: Box::new(e), negated }
}

fn in_list(e: Expr, list: Vec<Expr>, negated: bool) -> Expr {
    Expr::InList { operand: Box::new(e), list, negated }
}

fn in_subquery(e: Expr, q: SelectStmt, negated: bool) -> Expr {
    Expr::InSubquery { operand: Box::new(e), query: Box::new(q), negated }
}

fn exists(q: SelectStmt) -> Expr {
    Expr::Exists { query: Box::new(q), negated: false }
}

fn scalar(q: SelectStmt) -> Expr {
    Expr::ScalarSubquery(Box::new(q))
}

fn agg(func: AggFunc, arg: Option<Expr>, distinct: bool) -> Expr {
    Expr::Aggregate { func, arg: arg.map(Box::new), distinct }
}

fn tbl(table: &str) -> TableRef {
    TableRef { table: table.to_string(), alias: None }
}

fn tbl_as(table: &str, alias: &str) -> TableRef {
    TableRef { table: table.to_string(), alias: Some(alias.to_string()) }
}

fn base_select(projection: Vec<SelectItem>) -> SelectStmt {
    SelectStmt {
        distinct: false,
        projection,
        from: tbl("t"),
        joins: Vec::new(),
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}

fn select(projection: Vec<SelectItem>) -> Statement {
    Statement::Select(Box::new(base_select(projection)))
}

fn item(e: Expr) -> SelectItem {
    SelectItem::Expr { expr: e, alias: None }
}

fn item_as(e: Expr, alias: &str) -> SelectItem {
    SelectItem::Expr { expr: e, alias: Some(alias.to_string()) }
}

fn stmts(sql: &str) -> Vec<Statement> {
    parse_script(sql).unwrap_or_else(|e| panic!("parse_script({sql:?}) should succeed, got: {e:?}"))
}

// ---------------------------------------------------------------- DDL (R07)

#[test]
fn create_table_with_every_column_constraint() {
    let sql = "CREATE TABLE Users (Id BIGINT PRIMARY KEY NOT NULL, Name TEXT UNIQUE CHECK (Name <> ''), \
               Age BIGINT CHECK (Age > 0 AND Age < 130), Pid BIGINT REFERENCES Orders (Id))";
    let stmt = ok(sql);
    let expected = Statement::CreateTable {
        table: "users".into(),
        columns: vec![
            ColumnDefV1 {
                name: "id".into(),
                data_type: DataType::BigInt,
                primary_key: true,
                not_null: true,
                unique: false,
                check: None,
                references: None,
            },
            ColumnDefV1 {
                name: "name".into(),
                data_type: DataType::Text,
                primary_key: false,
                not_null: false,
                unique: true,
                check: Some(ne(col("name"), text(""))),
                references: None,
            },
            ColumnDefV1 {
                name: "age".into(),
                data_type: DataType::BigInt,
                primary_key: false,
                not_null: false,
                unique: false,
                check: Some(and(gt(col("age"), int(0)), lt(col("age"), int(130)))),
                references: None,
            },
            ColumnDefV1 {
                name: "pid".into(),
                data_type: DataType::BigInt,
                primary_key: false,
                not_null: false,
                unique: false,
                check: None,
                references: Some(ReferenceDef { table: "orders".into(), column: "id".into() }),
            },
        ],
    };
    assert_eq!(stmt, expected);
}

#[test]
fn create_table_constraints_and_types() {
    let stmt = ok("CREATE TABLE T (a BIGINT, b BOOLEAN NOT NULL, c TEXT UNIQUE)");
    assert_eq!(
        stmt,
        Statement::CreateTable {
            table: "t".into(),
            columns: vec![
                ColumnDefV1 {
                    name: "a".into(),
                    data_type: DataType::BigInt,
                    primary_key: false,
                    not_null: false,
                    unique: false,
                    check: None,
                    references: None,
                },
                ColumnDefV1 {
                    name: "b".into(),
                    data_type: DataType::Boolean,
                    primary_key: false,
                    not_null: true,
                    unique: false,
                    check: None,
                    references: None,
                },
                ColumnDefV1 {
                    name: "c".into(),
                    data_type: DataType::Text,
                    primary_key: false,
                    not_null: false,
                    unique: true,
                    check: None,
                    references: None,
                },
            ],
        }
    );
}

#[test]
fn create_table_check_holds_full_expression() {
    let stmt = ok("CREATE TABLE t (a BIGINT CHECK ((a + 1) * 2 IN (2, 4)))");
    let Statement::CreateTable { columns, .. } = stmt else { panic!("expected CREATE TABLE") };
    assert_eq!(
        columns[0].check,
        Some(in_list(
            mul(add(col("a"), int(1)), int(2)),
            vec![int(2), int(4)],
            false
        ))
    );
}

#[test]
fn create_table_rejects_duplicate_column_names() {
    syntax_err(parse("CREATE TABLE t (a BIGINT, a TEXT)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT, b BIGINT, A BIGINT)"));
}

#[test]
fn create_table_rejects_more_than_one_primary_key() {
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY KEY, b BIGINT PRIMARY KEY)"));
}

#[test]
fn create_table_rejects_unknown_type_and_bad_shape() {
    syntax_err(parse("CREATE TABLE t (a INT)"));
    syntax_err(parse("CREATE TABLE t ()"));
    syntax_err(parse("CREATE TABLE t"));
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT CHECK (a > 0)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT REFERENCES p)"));
    syntax_err(parse("CREATE t (a BIGINT)"));
}

#[test]
fn column_def_rejects_repeated_constraint() {
    syntax_err(parse("CREATE TABLE t (a BIGINT NOT NULL NOT NULL)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT UNIQUE UNIQUE)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY KEY PRIMARY KEY)"));
}

#[test]
fn drop_table_normalizes_name() {
    assert_eq!(ok("DROP TABLE Users"), Statement::DropTable { table: "users".into() });
    assert_eq!(ok("drop table users;"), Statement::DropTable { table: "users".into() });
    syntax_err(parse("DROP TABLE"));
    syntax_err(parse("DROP users"));
}

#[test]
fn create_and_drop_index() {
    assert_eq!(
        ok("CREATE INDEX idx ON T (Col)"),
        Statement::CreateIndex { name: "idx".into(), table: "t".into(), column: "col".into(), unique: false }
    );
    assert_eq!(
        ok("CREATE UNIQUE INDEX Idx ON t (col)"),
        Statement::CreateIndex { name: "idx".into(), table: "t".into(), column: "col".into(), unique: true }
    );
    assert_eq!(ok("DROP INDEX Idx"), Statement::DropIndex { name: "idx".into() });
    syntax_err(parse("CREATE INDEX idx t (col)"));
    syntax_err(parse("CREATE INDEX idx ON t col"));
    syntax_err(parse("DROP"));
}

// ---------------------------------------------------------------- INSERT (R07)

#[test]
fn insert_multi_row_with_column_list_and_expressions() {
    let stmt = ok("INSERT INTO Orders (Id, Qty, Note) VALUES (1, 2 + 3, 'a'), (?, NULL, 'b''c')");
    assert_eq!(
        stmt,
        Statement::Insert {
            table: "orders".into(),
            columns: Some(vec!["id".into(), "qty".into(), "note".into()]),
            rows: vec![
                vec![int(1), add(int(2), int(3)), text("a")],
                vec![param(1), null(), text("b'c")],
            ],
        }
    );
}

#[test]
fn insert_without_column_list() {
    assert_eq!(
        ok("INSERT INTO t VALUES (1, TRUE)"),
        Statement::Insert {
            table: "t".into(),
            columns: None,
            rows: vec![vec![int(1), boolean(true)]],
        }
    );
}

#[test]
fn insert_rejects_column_value_count_mismatch() {
    syntax_err(parse("INSERT INTO t (a, b) VALUES (1)"));
    syntax_err(parse("INSERT INTO t (a) VALUES (1, 2)"));
    syntax_err(parse("INSERT INTO t (a, b) VALUES (1, 2), (3)"));
    syntax_err(parse("INSERT INTO t VALUES (1, 2), (3)"));
}

#[test]
fn insert_rejects_duplicate_columns_and_bad_shape() {
    syntax_err(parse("INSERT INTO t (a, A) VALUES (1, 2)"));
    syntax_err(parse("INSERT INTO t VALUES 1"));
    syntax_err(parse("INSERT INTO t (a) (1)"));
    syntax_err(parse("INSERT t VALUES (1)"));
}

// ---------------------------------------------------------------- SELECT (R08/R09)

#[test]
fn select_star_and_qualified_star() {
    assert_eq!(ok("SELECT * FROM t"), select(vec![SelectItem::Star]));
    assert_eq!(
        ok("SELECT t.*, u.* FROM t INNER JOIN u ON t.a = u.a"),
        Statement::Select(Box::new(SelectStmt {
            projection: vec![SelectItem::QualifiedStar("t".into()), SelectItem::QualifiedStar("u".into())],
            from: tbl("t"),
            joins: vec![Join {
                kind: JoinKind::Inner,
                table: tbl("u"),
                on: eq(qcol("t", "a"), qcol("u", "a")),
            }],
            ..base_select(vec![])
        }))
    );
    syntax_err(parse("SELECT t.* AS x FROM t"));
}

#[test]
fn select_distinct_and_aliases() {
    assert_eq!(
        ok("SELECT DISTINCT a AS X, b FROM t"),
        Statement::Select(Box::new(SelectStmt {
            distinct: true,
            projection: vec![item_as(col("a"), "x"), item(col("b"))],
            ..base_select(vec![])
        }))
    );
    assert_eq!(
        ok("SELECT a FROM T AS Z"),
        Statement::Select(Box::new(SelectStmt { from: tbl_as("t", "z"), ..base_select(vec![item(col("a"))]) }))
    );
    syntax_err(parse("SELECT a b FROM t"));
    syntax_err(parse("SELECT a FROM t x"));
}

#[test]
fn join_spelling_variants() {
    for (sql, kind) in [
        ("SELECT a FROM t JOIN u ON t.a = u.a", JoinKind::Inner),
        ("SELECT a FROM t INNER JOIN u ON t.a = u.a", JoinKind::Inner),
        ("SELECT a FROM t LEFT JOIN u ON t.a = u.a", JoinKind::Left),
        ("SELECT a FROM t LEFT OUTER JOIN u ON t.a = u.a", JoinKind::Left),
        ("SELECT a FROM t left outer join U on t.a = u.a", JoinKind::Left),
    ] {
        assert_eq!(
            ok(sql),
            Statement::Select(Box::new(SelectStmt {
                projection: vec![item(col("a"))],
                from: tbl("t"),
                joins: vec![Join { kind, table: tbl("u"), on: eq(qcol("t", "a"), qcol("u", "a")) }],
                ..base_select(vec![])
            })),
            "sql: {sql}"
        );
    }
    syntax_err(parse("SELECT a FROM t LEFT u ON t.a = u.a"));
    syntax_err(parse("SELECT a FROM t JOIN u t.a = u.a"));
    syntax_err(parse("SELECT a FROM t JOIN u ON t.a = u.a AND"));
}

#[test]
fn three_table_left_deep_join_keeps_written_order() {
    let stmt = ok("SELECT x.id FROM x INNER JOIN y ON x.k = y.k LEFT JOIN z ON y.k = z.k");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(s.from, tbl("x"));
    assert_eq!(
        s.joins,
        vec![
            Join { kind: JoinKind::Inner, table: tbl("y"), on: eq(qcol("x", "k"), qcol("y", "k")) },
            Join { kind: JoinKind::Left, table: tbl("z"), on: eq(qcol("y", "k"), qcol("z", "k")) },
        ]
    );
}

#[test]
fn select_with_all_clauses() {
    let sql = "SELECT DISTINCT t.id AS ident, COUNT(DISTINCT u.qty), t.* \
               FROM Orders AS t \
               INNER JOIN Users AS u ON t.uid = u.id \
               LEFT OUTER JOIN Line AS l ON l.uid = u.id \
               WHERE t.flag = TRUE AND NOT u.name IS NULL \
               GROUP BY t.id \
               HAVING COUNT(*) > 1 \
               ORDER BY ident DESC, t.id ASC \
               LIMIT 10 OFFSET 5";
    let stmt = ok(sql);
    let expected = Statement::Select(Box::new(SelectStmt {
        distinct: true,
        projection: vec![
            item_as(qcol("t", "id"), "ident"),
            item(agg(AggFunc::Count, Some(qcol("u", "qty")), true)),
            SelectItem::QualifiedStar("t".into()),
        ],
        from: tbl_as("orders", "t"),
        joins: vec![
            Join { kind: JoinKind::Inner, table: tbl_as("users", "u"), on: eq(qcol("t", "uid"), qcol("u", "id")) },
            Join { kind: JoinKind::Left, table: tbl_as("line", "l"), on: eq(qcol("l", "uid"), qcol("u", "id")) },
        ],
        filter: Some(and(eq(qcol("t", "flag"), boolean(true)), not(is_null(qcol("u", "name"), false)))),
        group_by: vec![qcol("t", "id")],
        having: Some(gt(agg(AggFunc::Count, None, false), int(1))),
        order_by: vec![OrderItem { expr: col("ident"), desc: true }, OrderItem { expr: qcol("t", "id"), desc: false }],
        limit: Some(int(10)),
        offset: Some(int(5)),
    }));
    assert_eq!(stmt, expected);
}

#[test]
fn group_by_having_and_multiple_group_keys() {
    let stmt = ok("SELECT a, SUM(b) FROM t GROUP BY a, -b HAVING AVG(b) >= 2 AND a IS NOT NULL");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(s.group_by, vec![col("a"), neg(col("b"))]);
    assert_eq!(
        s.having,
        Some(and(
            ge(agg(AggFunc::Avg, Some(col("b")), false), int(2)),
            is_null(col("a"), true)
        ))
    );
    assert_eq!(s.projection, vec![item(col("a")), item(agg(AggFunc::Sum, Some(col("b")), false))]);
}

#[test]
fn order_by_multi_column_directions() {
    let stmt = ok("SELECT a FROM t ORDER BY a, b DESC, c + 1 ASC");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(
        s.order_by,
        vec![
            OrderItem { expr: col("a"), desc: false },
            OrderItem { expr: col("b"), desc: true },
            OrderItem { expr: add(col("c"), int(1)), desc: false },
        ]
    );
    syntax_err(parse("SELECT a FROM t ORDER BY"));
    syntax_err(parse("SELECT a FROM t ORDER BY a UP"));
    syntax_err(parse("SELECT a FROM t ORDER a BY"));
}

#[test]
fn limit_and_offset_accept_expressions() {
    let stmt = ok("SELECT a FROM t LIMIT 2 + 3 OFFSET ?");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(s.limit, Some(add(int(2), int(3))));
    assert_eq!(s.offset, Some(param(1)));
    let stmt = ok("SELECT a FROM t LIMIT ?");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(s.limit, Some(param(1)));
    assert_eq!(s.offset, None);
}

#[test]
fn offset_without_limit_is_rejected() {
    syntax_err(parse("SELECT a FROM t OFFSET 5"));
    syntax_err(parse("SELECT a FROM t ORDER BY a OFFSET 5"));
    assert!(matches!(parse("SELECT a FROM t ORDER BY a LIMIT 1 OFFSET 5"), Ok(Statement::Select(_))));
}

#[test]
fn select_requires_from_and_well_formed_items() {
    syntax_err(parse("SELECT 1"));
    syntax_err(parse("SELECT FROM t"));
    syntax_err(parse("SELECT a,"));
    syntax_err(parse("SELECT a FROM"));
    syntax_err(parse("SELECT WHERE a = 1"));
    syntax_err(parse("SELECT * FROM t WHERE * = 1"));
}

// ---------------------------------------------------------------- UPDATE / DELETE

#[test]
fn update_with_expressions_and_where() {
    let stmt = ok("UPDATE T SET a = 1 + 2, b = ? WHERE c > ?");
    assert_eq!(
        stmt,
        Statement::Update {
            table: "t".into(),
            assignments: vec![
                AssignmentV1 { column: "a".into(), value: add(int(1), int(2)) },
                AssignmentV1 { column: "b".into(), value: param(1) },
            ],
            filter: Some(gt(col("c"), param(2))),
        }
    );
    assert_eq!(
        ok("UPDATE t SET a = 'x'"),
        Statement::Update {
            table: "t".into(),
            assignments: vec![AssignmentV1 { column: "a".into(), value: text("x") }],
            filter: None,
        }
    );
    syntax_err(parse("UPDATE t SET a 1"));
    syntax_err(parse("UPDATE t a = 1"));
    syntax_err(parse("UPDATE t SET a = 1, A = 2"));
}

#[test]
fn delete_with_and_without_filter() {
    assert_eq!(
        ok("DELETE FROM t WHERE a IS NULL OR b NOT IN (1, 2)"),
        Statement::Delete {
            table: "t".into(),
            filter: Some(or(is_null(col("a"), false), in_list(col("b"), vec![int(1), int(2)], true))),
        }
    );
    assert_eq!(ok("DELETE FROM t"), Statement::Delete { table: "t".into(), filter: None });
    syntax_err(parse("DELETE t"));
    syntax_err(parse("DELETE FROM t WHERE"));
}

// ---------------------------------------------------------------- 事务 / EXPLAIN / CHECKPOINT

#[test]
fn transaction_statements() {
    assert_eq!(ok("BEGIN"), Statement::Begin);
    assert_eq!(ok("begin;"), Statement::Begin);
    assert_eq!(ok("BEGIN READ"), Statement::BeginRead);
    assert_eq!(ok("Begin Read;"), Statement::BeginRead);
    assert_eq!(ok("COMMIT"), Statement::Commit);
    assert_eq!(ok("ROLLBACK;"), Statement::Rollback);
    syntax_err(parse("BEGIN READ WRITE"));
    syntax_err(parse("COMMIT WORK"));
}

#[test]
fn explain_wraps_one_statement() {
    assert_eq!(
        ok("EXPLAIN SELECT a FROM t"),
        Statement::Explain(Box::new(select(vec![item(col("a"))])))
    );
    assert_eq!(
        ok("explain DELETE FROM t WHERE a = 1;"),
        Statement::Explain(Box::new(Statement::Delete {
            table: "t".into(),
            filter: Some(eq(col("a"), int(1))),
        }))
    );
    assert_eq!(
        ok("EXPLAIN UPDATE t SET a = 1"),
        Statement::Explain(Box::new(Statement::Update {
            table: "t".into(),
            assignments: vec![AssignmentV1 { column: "a".into(), value: int(1) }],
            filter: None,
        }))
    );
    assert_eq!(
        ok("EXPLAIN INSERT INTO t VALUES (1)"),
        Statement::Explain(Box::new(Statement::Insert {
            table: "t".into(),
            columns: None,
            rows: vec![vec![int(1)]],
        }))
    );
    assert_eq!(
        ok("EXPLAIN CREATE TABLE t (a BIGINT)"),
        Statement::Explain(Box::new(Statement::CreateTable {
            table: "t".into(),
            columns: vec![ColumnDefV1 {
                name: "a".into(),
                data_type: DataType::BigInt,
                primary_key: false,
                not_null: false,
                unique: false,
                check: None,
                references: None,
            }],
        }))
    );
}

#[test]
fn explain_rejects_nesting_and_dangling() {
    syntax_err(parse("EXPLAIN EXPLAIN SELECT a FROM t"));
    syntax_err(parse("EXPLAIN"));
    syntax_err(parse("EXPLAIN SELECT a FROM t EXPLAIN SELECT b FROM t"));
}

#[test]
fn checkpoint_statement() {
    assert_eq!(ok("CHECKPOINT"), Statement::Checkpoint);
    assert_eq!(ok("checkpoint;"), Statement::Checkpoint);
    syntax_err(parse("CHECKPOINT t"));
}

// ---------------------------------------------------------------- 表达式(R10)

#[test]
fn boolean_operator_precedence_or_and_not() {
    assert_eq!(
        ok("SELECT a FROM t WHERE a OR b AND NOT c = 1"),
        select_with_filter(or(col("a"), and(col("b"), not(eq(col("c"), int(1))))))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE NOT a = b"),
        select_with_filter(not(eq(col("a"), col("b"))))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE (a OR b) AND c"),
        select_with_filter(and(or(col("a"), col("b")), col("c")))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE NOT NOT a"),
        select_with_filter(not(not(col("a"))))
    );
}

fn select_with_filter(filter: Expr) -> Statement {
    Statement::Select(Box::new(SelectStmt { filter: Some(filter), ..base_select(vec![item(col("a"))]) }))
}

#[test]
fn comparison_operators_all_forms() {
    assert_eq!(ok("SELECT a FROM t WHERE a <> 1"), select_with_filter(ne(col("a"), int(1))));
    assert_eq!(ok("SELECT a FROM t WHERE a != 1"), select_with_filter(ne(col("a"), int(1))));
    assert_eq!(ok("SELECT a FROM t WHERE a = 'x'"), select_with_filter(eq(col("a"), text("x"))));
    assert_eq!(ok("SELECT a FROM t WHERE a < NULL"), select_with_filter(lt(col("a"), null())));
    assert_eq!(ok("SELECT a FROM t WHERE a <= b"), select_with_filter(le(col("a"), col("b"))));
    assert_eq!(ok("SELECT a FROM t WHERE a > b"), select_with_filter(gt(col("a"), col("b"))));
    assert_eq!(ok("SELECT a FROM t WHERE a >= b"), select_with_filter(ge(col("a"), col("b"))));
    syntax_err(parse("SELECT a FROM t WHERE a = 1 = 2"));
    syntax_err(parse("SELECT a FROM t WHERE a ! 1"));
}

#[test]
fn arithmetic_precedence_and_associativity() {
    assert_eq!(ok("SELECT a + b * c FROM t"), select(vec![item(add(col("a"), mul(col("b"), col("c"))))]));
    assert_eq!(
        ok("SELECT a - b - c FROM t"),
        select(vec![item(sub(sub(col("a"), col("b")), col("c")))])
    );
    assert_eq!(
        ok("SELECT a * b / c % d FROM t"),
        select(vec![item(rem(div(mul(col("a"), col("b")), col("c")), col("d")))])
    );
    assert_eq!(
        ok("SELECT a + b = c * d FROM t"),
        select(vec![item(eq(add(col("a"), col("b")), mul(col("c"), col("d"))))])
    );
    assert_eq!(
        ok("SELECT (a + b) * c FROM t"),
        select(vec![item(mul(add(col("a"), col("b")), col("c")))])
    );
}

#[test]
fn unary_minus_is_an_operation_not_a_folded_literal() {
    assert_eq!(ok("SELECT -5 FROM t"), select(vec![item(neg(int(5)))]));
    assert_eq!(ok("SELECT - -5 FROM t"), select(vec![item(neg(neg(int(5))))]));
    assert_eq!(ok("SELECT +5 FROM t"), select(vec![item(int(5))]));
    assert_eq!(ok("SELECT -a FROM t"), select(vec![item(neg(col("a")))]));
    assert_eq!(ok("SELECT -a * b FROM t"), select(vec![item(mul(neg(col("a")), col("b")))]));
    assert_eq!(
        ok("SELECT a - -b FROM t"),
        select(vec![item(sub(col("a"), neg(col("b"))))])
    );
    assert_eq!(
        ok("SELECT -(a + b) FROM t"),
        select(vec![item(neg(add(col("a"), col("b"))))])
    );
    syntax_err(parse("SELECT a - FROM t"));
}

#[test]
fn is_null_forms() {
    assert_eq!(ok("SELECT a FROM t WHERE a IS NULL"), select_with_filter(is_null(col("a"), false)));
    assert_eq!(ok("SELECT a FROM t WHERE a IS NOT NULL"), select_with_filter(is_null(col("a"), true)));
    assert_eq!(
        ok("SELECT a FROM t WHERE (a = b) IS NOT NULL"),
        select_with_filter(is_null(eq(col("a"), col("b")), true))
    );
    syntax_err(parse("SELECT a FROM t WHERE a IS 1"));
    syntax_err(parse("SELECT a FROM t WHERE a NOT NULL"));
}

#[test]
fn in_list_forms() {
    assert_eq!(
        ok("SELECT a FROM t WHERE a IN (1, 2 + 3, ?)"),
        select_with_filter(in_list(col("a"), vec![int(1), add(int(2), int(3)), param(1)], false))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE a NOT IN ('x')"),
        select_with_filter(in_list(col("a"), vec![text("x")], true))
    );
    syntax_err(parse("SELECT a FROM t WHERE a IN ()"));
    syntax_err(parse("SELECT a FROM t WHERE a IN 1"));
}

#[test]
fn in_subquery_and_exists_forms() {
    let inner = base_select(vec![item(col("c"))]);
    let inner = SelectStmt { from: tbl("u"), ..inner };
    assert_eq!(
        ok("SELECT a FROM t WHERE a IN (SELECT c FROM u)"),
        select_with_filter(in_subquery(col("a"), inner.clone(), false))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE a NOT IN (SELECT c FROM u)"),
        select_with_filter(in_subquery(col("a"), inner.clone(), true))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE EXISTS (SELECT c FROM u)"),
        select_with_filter(exists(inner.clone()))
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE NOT EXISTS (SELECT c FROM u)"),
        select_with_filter(not(exists(inner)))
    );
    syntax_err(parse("SELECT a FROM t WHERE a IN (SELECT c)"));
    syntax_err(parse("SELECT a FROM t WHERE EXISTS SELECT c FROM u"));
}

#[test]
fn scalar_subquery_in_expression_positions() {
    let inner = SelectStmt { from: tbl("u"), projection: vec![item(agg(AggFunc::Max, Some(col("b")), false))], ..base_select(vec![]) };
    assert_eq!(
        ok("SELECT (SELECT MAX(b) FROM u) FROM t"),
        select(vec![item(scalar(inner.clone()))])
    );
    assert_eq!(
        ok("SELECT a FROM t WHERE a > (SELECT MAX(b) FROM u)"),
        select_with_filter(gt(col("a"), scalar(inner)))
    );
    syntax_err(parse("SELECT (SELECT c FROM u, v) FROM t"));
}

#[test]
fn aggregate_calls() {
    assert_eq!(ok("SELECT COUNT(*) FROM t"), select(vec![item(agg(AggFunc::Count, None, false))]));
    assert_eq!(
        ok("SELECT count(DISTINCT a) FROM t"),
        select(vec![item(agg(AggFunc::Count, Some(col("a")), true))])
    );
    for (name, func) in [
        ("SUM", AggFunc::Sum),
        ("AVG", AggFunc::Avg),
        ("MIN", AggFunc::Min),
        ("MAX", AggFunc::Max),
    ] {
        let sql = format!("SELECT {name}(a * 2) FROM t");
        assert_eq!(
            ok(&sql),
            select(vec![item(agg(func, Some(mul(col("a"), int(2))), false))]),
            "sql: {sql}"
        );
    }
    assert_eq!(
        ok("SELECT SUM(DISTINCT a + b) FROM t"),
        select(vec![item(agg(AggFunc::Sum, Some(add(col("a"), col("b"))), true))])
    );
    syntax_err(parse("SELECT COUNT FROM t"));
    syntax_err(parse("SELECT COUNT(*, 1) FROM t"));
    syntax_err(parse("SELECT COUNT() FROM t"));
    syntax_err(parse("SELECT FOO(a) FROM t"));
}

#[test]
fn qualified_and_plain_column_refs() {
    assert_eq!(ok("SELECT t.a FROM t"), select(vec![item(qcol("t", "a"))]));
    assert_eq!(
        ok("SELECT _a1 FROM T2 AS x_y WHERE x_y.b_c = 1"),
        Statement::Select(Box::new(SelectStmt {
            projection: vec![item(col("_a1"))],
            from: tbl_as("t2", "x_y"),
            filter: Some(eq(qcol("x_y", "b_c"), int(1))),
            ..base_select(vec![])
        }))
    );
    syntax_err(parse("SELECT t. FROM t"));
    syntax_err(parse("SELECT .a FROM t"));
    syntax_err(parse("SELECT t.u.a FROM t"));
}

// ---------------------------------------------------------------- 词法(R10 / semantics §1)

#[test]
fn identifiers_are_lowercased_and_keywords_case_insensitive() {
    assert_eq!(
        ok("sElEcT MyCol AS Other FROM MyTable AS Alias WHERE MyCol = 'x'"),
        Statement::Select(Box::new(SelectStmt {
            projection: vec![item_as(col("mycol"), "other")],
            from: tbl_as("mytable", "alias"),
            filter: Some(eq(col("mycol"), text("x"))),
            ..base_select(vec![])
        }))
    );
}

#[test]
fn reserved_words_cannot_be_identifiers() {
    for sql in [
        "SELECT count FROM t",
        "SELECT group FROM t",
        "SELECT a FROM select",
        "CREATE TABLE from (a BIGINT)",
        "CREATE TABLE t (exists BIGINT)",
        "INSERT INTO values VALUES (1)",
        "SELECT t.in FROM t",
    ] {
        syntax_err(parse(sql));
    }
}

#[test]
fn string_literal_doubles_quote_to_escape() {
    assert_eq!(ok("SELECT 'it''s' FROM t"), select(vec![item(text("it's"))]));
    assert_eq!(ok("SELECT '' FROM t"), select(vec![item(text(""))]));
    syntax_err(parse("SELECT 'unterminated FROM t"));
}

#[test]
fn line_comments_are_ignored() {
    let sql = "-- leading comment\nSELECT a -- inline\nFROM t\nWHERE b = 1 -- trailing";
    assert_eq!(ok(sql), select_with_filter_on_b_eq_1());
    assert_eq!(stmts("BEGIN; -- open\nINSERT INTO t VALUES (1);\n"), vec![
        Statement::Begin,
        Statement::Insert { table: "t".into(), columns: None, rows: vec![vec![int(1)]] },
    ]);
}

fn select_with_filter_on_b_eq_1() -> Statement {
    Statement::Select(Box::new(SelectStmt {
        projection: vec![item(col("a"))],
        filter: Some(eq(col("b"), int(1))),
        ..base_select(vec![])
    }))
}

#[test]
fn integer_literals_and_overflow() {
    assert_eq!(ok("SELECT 0 FROM t"), select(vec![item(int(0))]));
    assert_eq!(
        ok("SELECT 9223372036854775807 FROM t"),
        select(vec![item(int(i64::MAX))])
    );
    syntax_err(parse("SELECT 9223372036854775808 FROM t"));
    syntax_err(parse("SELECT 99999999999999999999999 FROM t"));
    syntax_err(parse("SELECT 123abc FROM t"));
    syntax_err(parse("SELECT 1.5 FROM t"));
    syntax_err(parse("SELECT 0x10 FROM t"));
}

#[test]
fn parameter_placeholders_are_numbered_in_appearance_order() {
    let stmt = ok("SELECT ?, a + ? FROM t WHERE b = ? AND c IN (?, ?) ORDER BY ? LIMIT ? OFFSET ?");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    assert_eq!(s.projection, vec![item(param(1)), item(add(col("a"), param(2)))]);
    assert_eq!(
        s.filter,
        Some(and(eq(col("b"), param(3)), in_list(col("c"), vec![param(4), param(5)], false)))
    );
    assert_eq!(s.order_by, vec![OrderItem { expr: param(6), desc: false }]);
    assert_eq!(s.limit, Some(param(7)));
    assert_eq!(s.offset, Some(param(8)));
}

#[test]
fn parameters_numbered_across_nested_subqueries_in_text_order() {
    let stmt = ok("SELECT a FROM t WHERE b = ? AND EXISTS (SELECT c FROM u WHERE d = ?) AND e = ?");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    let inner = SelectStmt { from: tbl("u"), projection: vec![item(col("c"))], filter: Some(eq(col("d"), param(2))), ..base_select(vec![]) };
    assert_eq!(
        s.filter,
        Some(and(and(eq(col("b"), param(1)), exists(inner)), eq(col("e"), param(3))))
    );
}

#[test]
fn parameters_in_ddl_are_parsed_here_and_rejected_by_binder() {
    let stmt = ok("CREATE TABLE t (a BIGINT CHECK (a = ?))");
    let Statement::CreateTable { columns, .. } = stmt else { panic!("expected CREATE TABLE") };
    assert_eq!(columns[0].check, Some(eq(col("a"), param(1))));
}

// ---------------------------------------------------------------- parse / parse_script 契约

#[test]
fn parse_accepts_exactly_one_statement() {
    assert_eq!(ok("SELECT a FROM t"), select(vec![item(col("a"))]));
    assert_eq!(ok("SELECT a FROM t;"), select(vec![item(col("a"))]));
    syntax_err(parse(""));
    syntax_err(parse("   \n "));
    syntax_err(parse("-- nothing\n"));
    syntax_err(parse(";"));
    syntax_err(parse("SELECT a FROM t; SELECT b FROM t"));
    syntax_err(parse("SELECT a FROM t;;"));
    syntax_err(parse("SELECT a FROM t garbage"));
    syntax_err(parse("foo"));
}

#[test]
fn parse_script_returns_each_statement_in_order() {
    let sql = "CREATE TABLE t (a BIGINT PRIMARY KEY);\n\
               INSERT INTO t VALUES (1), (2);\n\
               SELECT a FROM t WHERE a > 1 ORDER BY a DESC LIMIT 1 OFFSET 1;\n\
               UPDATE t SET a = 3 WHERE a = 2;\n\
               DELETE FROM t;\n\
               CREATE INDEX i ON t (a);\n\
               DROP INDEX i;\n\
               DROP TABLE t";
    let got = stmts(sql);
    assert_eq!(got.len(), 8);
    assert!(matches!(got[0], Statement::CreateTable { .. }));
    assert!(matches!(got[1], Statement::Insert { .. }));
    assert!(matches!(got[2], Statement::Select(_)));
    assert!(matches!(got[3], Statement::Update { .. }));
    assert_eq!(got[4], Statement::Delete { table: "t".into(), filter: None });
    assert_eq!(
        got[5],
        Statement::CreateIndex { name: "i".into(), table: "t".into(), column: "a".into(), unique: false }
    );
    assert_eq!(got[6], Statement::DropIndex { name: "i".into() });
    assert_eq!(got[7], Statement::DropTable { table: "t".into() });
}

#[test]
fn parse_script_separators_are_required_but_trailing_is_optional() {
    assert_eq!(stmts("BEGIN; COMMIT"), vec![Statement::Begin, Statement::Commit]);
    assert_eq!(stmts("BEGIN;COMMIT;"), vec![Statement::Begin, Statement::Commit]);
    assert_eq!(stmts("ROLLBACK"), vec![Statement::Rollback]);
    syntax_err(parse_script("BEGIN COMMIT"));
    syntax_err(parse_script("BEGIN; ; COMMIT"));
}

#[test]
fn parse_script_empty_is_zero_statements_not_an_error() {
    assert_eq!(stmts(""), Vec::new());
    assert_eq!(stmts("  \n\t "), Vec::new());
    assert_eq!(stmts("-- just a comment\n"), Vec::new());
}

#[test]
fn parse_script_rejects_the_whole_batch_on_any_syntax_error() {
    let bad = "SELECT a FROM t; SELECT b FROM; COMMIT";
    syntax_err(parse_script(bad));
    syntax_err(parse_script("SELECT a FROM t; SELECT x FROM t OFFSET 1"));
    syntax_err(parse_script("INSERT INTO t (a, b) VALUES (1); COMMIT"));
}

#[test]
fn statements_after_an_explain_inner_statement_are_not_consumed() {
    assert_eq!(
        stmts("EXPLAIN SELECT a FROM t; COMMIT"),
        vec![Statement::Explain(Box::new(select(vec![item(col("a"))]))), Statement::Commit]
    );
}

#[test]
fn parameter_numbering_restarts_for_each_statement_in_a_batch() {
    let got = stmts("SELECT a FROM t WHERE b = ?; INSERT INTO u VALUES (?, ?); SELECT c FROM v WHERE d = ?");
    let Statement::Select(s1) = &got[0] else { panic!("expected SELECT") };
    assert_eq!(s1.filter, Some(eq(col("b"), param(1))));
    let Statement::Insert { rows, .. } = &got[1] else { panic!("expected INSERT") };
    assert_eq!(rows[0], vec![param(1), param(2)]);
    let Statement::Select(s3) = &got[2] else { panic!("expected SELECT") };
    assert_eq!(s3.filter, Some(eq(col("d"), param(1))));
}

#[test]
fn nested_select_in_subquery_keeps_full_clause_set() {
    let stmt = ok("SELECT a FROM t WHERE a IN (SELECT DISTINCT b FROM u JOIN v ON u.k = v.k GROUP BY b HAVING COUNT(b) > 1)");
    let Statement::Select(s) = stmt else { panic!("expected SELECT") };
    let Expr::InSubquery { operand, query, negated } = s.filter.clone().unwrap() else {
        panic!("expected IN subquery, got {:?}", s.filter);
    };
    assert_eq!(*operand, col("a"));
    assert!(!negated);
    assert_eq!(query.distinct, true);
    assert_eq!(query.from, tbl("u"));
    assert_eq!(query.joins, vec![Join { kind: JoinKind::Inner, table: tbl("v"), on: eq(qcol("u", "k"), qcol("v", "k")) }]);
    assert_eq!(query.group_by, vec![col("b")]);
    assert_eq!(query.having, Some(gt(agg(AggFunc::Count, Some(col("b")), false), int(1))));
}
