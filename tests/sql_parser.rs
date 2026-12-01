use geekdb::ast::{Assignment, BinaryOp, ColumnDef, Expr, Projection, Statement, UnaryOp};
use geekdb::parser::{parse, parse_script, tokenize, Token};
use geekdb::value::{DataType, Value};
use geekdb::{DbError, Result};

fn syntax_err<T: std::fmt::Debug>(r: Result<T>) {
    match r {
        Err(DbError::Syntax(_)) => {}
        Ok(v) => panic!("expected a Syntax error, but parsing succeeded with: {v:?}"),
        Err(other) => panic!("expected a Syntax error, got: {other:?}"),
    }
}

fn col(name: &str) -> Expr {
    Expr::Column(name.into())
}

fn lit(v: Value) -> Expr {
    Expr::Literal(v)
}

fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary { op, left: Box::new(left), right: Box::new(right) }
}

fn not(e: Expr) -> Expr {
    Expr::Unary { op: UnaryOp::Not, operand: Box::new(e) }
}

fn isnull(e: Expr, negated: bool) -> Expr {
    Expr::IsNull { operand: Box::new(e), negated }
}

fn tokens(sql: &str) -> Vec<Token> {
    tokenize(sql).expect("tokenize should succeed")
}

#[test]
fn tokenize_preserves_word_case_and_marks_eof() {
    assert_eq!(tokens("Select Foo"), vec![Token::Word("Select".into()), Token::Word("Foo".into()), Token::Eof]);
}

#[test]
fn tokenize_all_comparison_operators() {
    assert_eq!(tokens("= <> != < <= > >="), vec![
        Token::Eq,
        Token::Ne,
        Token::Ne,
        Token::Lt,
        Token::Le,
        Token::Gt,
        Token::Ge,
        Token::Eof,
    ]);
}

#[test]
fn tokenize_punctuation_and_star() {
    assert_eq!(tokens("(a, b); *"), vec![
        Token::LParen,
        Token::Word("a".into()),
        Token::Comma,
        Token::Word("b".into()),
        Token::RParen,
        Token::Semi,
        Token::Star,
        Token::Eof,
    ]);
}

#[test]
fn tokenize_string_doubled_quote_escape() {
    assert_eq!(tokens("'it''s'"), vec![Token::Text("it's".into()), Token::Eof]);
    assert_eq!(tokens("''"), vec![Token::Text(String::new()), Token::Eof]);
    assert_eq!(tokens("'a''b''c'"), vec![Token::Text("a'b'c".into()), Token::Eof]);
}

#[test]
fn tokenize_string_keeps_semicolon_and_backslash_literal() {
    assert_eq!(tokens("'a;b'"), vec![Token::Text("a;b".into()), Token::Eof]);
    assert_eq!(tokens("'a\\b'"), vec![Token::Text("a\\b".into()), Token::Eof]);
}

#[test]
fn tokenize_line_comments_are_skipped() {
    assert_eq!(tokens("1 -- trailing note\n2"), vec![Token::Int(1), Token::Int(2), Token::Eof]);
    assert_eq!(tokens("-- only a comment"), vec![Token::Eof]);
}

#[test]
fn tokenize_negative_integer_and_i64_boundaries() {
    assert_eq!(tokens("-5"), vec![Token::Int(-5), Token::Eof]);
    assert_eq!(tokens("9223372036854775807"), vec![Token::Int(i64::MAX), Token::Eof]);
    assert_eq!(tokens("-9223372036854775808"), vec![Token::Int(i64::MIN), Token::Eof]);
}

#[test]
fn tokenize_rejects_unterminated_string() {
    syntax_err(tokenize("'oops"));
    syntax_err(tokenize("'''"));
}

#[test]
fn tokenize_rejects_integer_overflow() {
    syntax_err(tokenize("9223372036854775808"));
    syntax_err(tokenize("-9223372036854775809"));
}

#[test]
fn tokenize_rejects_letters_following_a_number() {
    syntax_err(tokenize("12abc"));
    syntax_err(tokenize("-5x"));
}

#[test]
fn tokenize_rejects_illegal_characters() {
    syntax_err(tokenize("a @ b"));
    syntax_err(tokenize("a ! b"));
    syntax_err(tokenize("a $ b"));
    syntax_err(tokenize("a /* block */ b"));
    syntax_err(tokenize("a - b"));
}

#[test]
fn parse_create_table_normalizes_identifiers() {
    let stmt = parse("Create Table Users (Id BigInt Primary Key, Name Text Not Null, Active Boolean)")
        .expect("should parse");
    assert_eq!(
        stmt,
        Statement::CreateTable {
            table: "users".into(),
            columns: vec![
                ColumnDef { name: "id".into(), data_type: DataType::BigInt, primary_key: true, not_null: false },
                ColumnDef { name: "name".into(), data_type: DataType::Text, primary_key: false, not_null: true },
                ColumnDef { name: "active".into(), data_type: DataType::Boolean, primary_key: false, not_null: false },
            ],
        }
    );
}

#[test]
fn parse_create_table_allows_constraints_in_any_order() {
    let stmt = parse("create table t (a bigint not null primary key)")
        .expect("should parse");
    match stmt {
        Statement::CreateTable { columns, .. } => {
            assert_eq!(columns[0].primary_key, true);
            assert_eq!(columns[0].not_null, true);
        }
        other => panic!("expected CreateTable, got {other:?}"),
    }
}

#[test]
fn parse_create_table_accepts_no_primary_key_column() {
    let stmt = parse("CREATE TABLE t (note TEXT)").expect("should parse");
    match stmt {
        Statement::CreateTable { columns, .. } => {
            assert_eq!(columns.len(), 1);
            assert!(!columns[0].primary_key);
            assert!(!columns[0].not_null);
        }
        other => panic!("expected CreateTable, got {other:?}"),
    }
}

#[test]
fn parse_create_table_rejects_zero_columns() {
    syntax_err(parse("CREATE TABLE t ()"));
}

#[test]
fn parse_create_table_rejects_missing_paren() {
    syntax_err(parse("CREATE TABLE t"));
    syntax_err(parse("CREATE TABLE t (a BIGINT"));
}

#[test]
fn parse_create_table_rejects_reserved_word_as_identifier() {
    syntax_err(parse("CREATE TABLE t (key BIGINT)"));
    syntax_err(parse("CREATE TABLE select (a BIGINT)"));
    syntax_err(parse("CREATE TABLE t (from BIGINT)"));
}

#[test]
fn parse_create_table_rejects_unknown_type() {
    syntax_err(parse("CREATE TABLE t (a FOO)"));
    syntax_err(parse("CREATE TABLE t (a)"));
}

#[test]
fn parse_create_table_rejects_duplicate_constraint_on_column() {
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY KEY PRIMARY KEY)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT NOT NULL NOT NULL)"));
}

#[test]
fn parse_create_table_rejects_partial_constraint() {
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT NOT)"));
}

#[test]
fn parse_create_table_leaves_cross_column_checks_to_storage() {
    // Column-name uniqueness and "at most one primary key" are schema-level rules
    // (spec semantics section 4 / interfaces 4.2 -> InvalidSchema in storage).
    // The parser must not reject them as Syntax.
    let two_pks = parse("CREATE TABLE t (a BIGINT PRIMARY KEY, b BIGINT PRIMARY KEY)");
    assert!(two_pks.is_ok(), "cross-column PK count is deferred to storage");
    let dup_names = parse("CREATE TABLE t (a BIGINT, a TEXT)");
    assert!(dup_names.is_ok(), "column-name uniqueness is deferred to storage");
}

#[test]
fn parse_insert_with_column_list() {
    let stmt = parse("INSERT INTO users (id, name) VALUES (1, 'bob')").expect("should parse");
    assert_eq!(
        stmt,
        Statement::Insert {
            table: "users".into(),
            columns: Some(vec!["id".into(), "name".into()]),
            values: vec![Value::BigInt(1), Value::Text("bob".into())],
        }
    );
}

#[test]
fn parse_insert_without_column_list_allows_null_and_negative() {
    let stmt = parse("INSERT INTO users VALUES (-2, NULL, TRUE)").expect("should parse");
    assert_eq!(
        stmt,
        Statement::Insert {
            table: "users".into(),
            columns: None,
            values: vec![Value::BigInt(-2), Value::Null, Value::Boolean(true)],
        }
    );
}

#[test]
fn parse_insert_rejects_count_mismatch() {
    syntax_err(parse("INSERT INTO t (a, b) VALUES (1)"));
    syntax_err(parse("INSERT INTO t (a) VALUES (1, 2)"));
}

#[test]
fn parse_insert_rejects_duplicate_column_in_list() {
    syntax_err(parse("INSERT INTO t (a, a) VALUES (1, 2)"));
}

#[test]
fn parse_insert_rejects_empty_lists() {
    syntax_err(parse("INSERT INTO t () VALUES (1)"));
    syntax_err(parse("INSERT INTO t VALUES ()"));
}

#[test]
fn parse_insert_rejects_non_literal_value() {
    syntax_err(parse("INSERT INTO t (a) VALUES (b)"));
    syntax_err(parse("INSERT INTO t (a) VALUES ((1))"));
    syntax_err(parse("INSERT INTO t (a) VALUES (1 + 2)"));
}

#[test]
fn parse_select_star() {
    let stmt = parse("SELECT * FROM users").expect("should parse");
    assert_eq!(
        stmt,
        Statement::Select { table: "users".into(), projection: Projection::All, filter: None }
    );
}

#[test]
fn parse_select_projection_with_filter() {
    let stmt = parse("select ID, Name from Users where id = 1").expect("should parse");
    assert_eq!(
        stmt,
        Statement::Select {
            table: "users".into(),
            projection: Projection::Columns(vec!["id".into(), "name".into()]),
            filter: Some(bin(BinaryOp::Eq, col("id"), lit(Value::BigInt(1)))),
        }
    );
}

#[test]
fn parse_select_allows_duplicate_projection_columns() {
    // Projection duplicate names are allowed (semantics section 2); existence is an ENGINE concern.
    let stmt = parse("SELECT a, a FROM t").expect("should parse");
    match stmt {
        Statement::Select { projection, .. } => {
            assert_eq!(projection, Projection::Columns(vec!["a".into(), "a".into()]));
        }
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn parse_select_requires_from_and_table() {
    syntax_err(parse("SELECT * "));
    syntax_err(parse("SELECT * FROM"));
    syntax_err(parse("SELECT FROM t"));
}

#[test]
fn parse_update_with_assignments_and_filter() {
    let stmt = parse("UPDATE users SET name = 'x', active = FALSE WHERE id >= 5").expect("should parse");
    assert_eq!(
        stmt,
        Statement::Update {
            table: "users".into(),
            assignments: vec![
                Assignment { column: "name".into(), value: Value::Text("x".into()) },
                Assignment { column: "active".into(), value: Value::Boolean(false) },
            ],
            filter: Some(bin(BinaryOp::Ge, col("id"), lit(Value::BigInt(5)))),
        }
    );
}

#[test]
fn parse_update_without_filter() {
    let stmt = parse("UPDATE users SET name = NULL").expect("should parse");
    match stmt {
        Statement::Update { table, assignments, filter } => {
            assert_eq!(table, "users");
            assert_eq!(assignments, vec![Assignment { column: "name".into(), value: Value::Null }]);
            assert_eq!(filter, None);
        }
        other => panic!("expected Update, got {other:?}"),
    }
}

#[test]
fn parse_update_rejects_duplicate_assignment() {
    syntax_err(parse("UPDATE t SET a = 1, a = 2"));
}

#[test]
fn parse_update_rejects_expression_on_right_hand_side() {
    syntax_err(parse("UPDATE t SET a = b"));
    syntax_err(parse("UPDATE t SET a = 1 + 2"));
    syntax_err(parse("UPDATE t SET a"));
}

#[test]
fn parse_delete_with_and_without_filter() {
    let with_filter = parse("DELETE FROM users WHERE name IS NULL").expect("should parse");
    assert_eq!(
        with_filter,
        Statement::Delete { table: "users".into(), filter: Some(isnull(col("name"), false)) }
    );
    let bare = parse("delete from Users").expect("should parse");
    assert_eq!(bare, Statement::Delete { table: "users".into(), filter: None });
}

#[test]
fn parse_delete_requires_from() {
    syntax_err(parse("DELETE users WHERE a = 1"));
    syntax_err(parse("DELETE FROM"));
}

#[test]
fn parse_transaction_statements() {
    assert_eq!(parse("BEGIN").unwrap(), Statement::Begin);
    assert_eq!(parse("begin;").unwrap(), Statement::Begin);
    assert_eq!(parse("COMMIT").unwrap(), Statement::Commit);
    assert_eq!(parse("commit ;").unwrap(), Statement::Commit);
    assert_eq!(parse("ROLLBACK").unwrap(), Statement::Rollback);
}

#[test]
fn expression_not_binds_looser_than_comparison() {
    // "NOT a = b" parses as NOT (a = b).
    let stmt = parse("SELECT * FROM t WHERE NOT a = b").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => {
            assert_eq!(filter, Some(not(bin(BinaryOp::Eq, col("a"), col("b")))));
        }
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_double_not() {
    let stmt = parse("SELECT * FROM t WHERE NOT NOT a").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(filter, Some(not(not(col("a"))))),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_and_binds_tighter_than_or() {
    let stmt = parse("SELECT * FROM t WHERE a = 1 AND b = 2 OR c = 3").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(
            filter,
            Some(bin(
                BinaryOp::Or,
                bin(BinaryOp::And, bin(BinaryOp::Eq, col("a"), lit(Value::BigInt(1))),
                    bin(BinaryOp::Eq, col("b"), lit(Value::BigInt(2)))),
                bin(BinaryOp::Eq, col("c"), lit(Value::BigInt(3))),
            ))
        ),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_or_left_to_then_right_group() {
    let stmt = parse("SELECT * FROM t WHERE a OR b AND c").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(
            filter,
            Some(bin(BinaryOp::Or, col("a"), bin(BinaryOp::And, col("b"), col("c"))))
        ),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_parenthesized_group_changes_precedence() {
    let stmt = parse("SELECT * FROM t WHERE (a OR b) AND c").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(
            filter,
            Some(bin(BinaryOp::And, bin(BinaryOp::Or, col("a"), col("b")), col("c")))
        ),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_is_null_needs_parens_after_comparison() {
    let ok = parse("SELECT * FROM t WHERE (a = b) IS NULL").expect("should parse");
    match ok {
        Statement::Select { filter, .. } => assert_eq!(
            filter,
            Some(isnull(bin(BinaryOp::Eq, col("a"), col("b")), false))
        ),
        other => panic!("expected Select, got {other:?}"),
    }
    // Without parentheses the IS has nothing to attach to -> trailing garbage.
    syntax_err(parse("SELECT * FROM t WHERE a = b IS NULL"));
}

#[test]
fn expression_is_not_null() {
    let stmt = parse("SELECT * FROM t WHERE a IS NOT NULL").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(filter, Some(isnull(col("a"), true))),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_not_is_null() {
    // NOT applies to the whole IS NULL predicate.
    let stmt = parse("SELECT * FROM t WHERE NOT a IS NULL").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(filter, Some(not(isnull(col("a"), false)))),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_all_comparison_ops_map_to_binary() {
    let cases = [
        ("a = b", BinaryOp::Eq),
        ("a != b", BinaryOp::Ne),
        ("a <> b", BinaryOp::Ne),
        ("a < b", BinaryOp::Lt),
        ("a <= b", BinaryOp::Le),
        ("a > b", BinaryOp::Gt),
        ("a >= b", BinaryOp::Ge),
    ];
    for (sql, op) in cases {
        let stmt = parse(&format!("SELECT * FROM t WHERE {sql}")).expect("should parse");
        match stmt {
            Statement::Select { filter, .. } => {
                assert_eq!(filter, Some(bin(op, col("a"), col("b"))), "for {sql}")
            }
            other => panic!("expected Select, got {other:?}"),
        }
    }
}

#[test]
fn expression_null_literal_positions() {
    let eq_null = parse("SELECT * FROM t WHERE x = NULL").expect("should parse");
    match eq_null {
        Statement::Select { filter, .. } => {
            assert_eq!(filter, Some(bin(BinaryOp::Eq, col("x"), lit(Value::Null))))
        }
        other => panic!("expected Select, got {other:?}"),
    }
    let null_is_null = parse("SELECT * FROM t WHERE NULL IS NULL").expect("should parse");
    match null_is_null {
        Statement::Select { filter, .. } => {
            assert_eq!(filter, Some(isnull(lit(Value::Null), false)))
        }
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_boolean_literal_comparison() {
    let stmt = parse("SELECT * FROM t WHERE flag = TRUE").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => {
            assert_eq!(filter, Some(bin(BinaryOp::Eq, col("flag"), lit(Value::Boolean(true)))))
        }
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_unclosed_paren_is_error() {
    syntax_err(parse("SELECT * FROM t WHERE (a = b"));
    syntax_err(parse("SELECT * FROM t WHERE (a"));
}

#[test]
fn expression_reserved_keyword_cannot_be_column() {
    syntax_err(parse("SELECT * FROM t WHERE from = 1"));
    syntax_err(parse("SELECT * FROM t WHERE x = and"));
}

#[test]
fn parse_rejects_empty_input() {
    syntax_err(parse(""));
    syntax_err(parse("   "));
    syntax_err(parse("-- just a comment"));
    syntax_err(parse(";"));
}

#[test]
fn parse_rejects_trailing_input_after_one_statement() {
    syntax_err(parse("BEGIN COMMIT"));
    syntax_err(parse("SELECT * FROM t; SELECT * FROM t"));
    syntax_err(parse("SELECT * FROM t x"));
    syntax_err(parse("COMMIT ; ;"));
}

#[test]
fn parse_rejects_unknown_statement_keyword() {
    syntax_err(parse("TRUNCATE TABLE t"));
    syntax_err(parse("123"));
}

#[test]
fn parse_script_returns_empty_for_blank_input() {
    assert_eq!(parse_script("").unwrap(), vec![]);
    assert_eq!(parse_script("   \n\t").unwrap(), vec![]);
    assert_eq!(parse_script("-- nothing here").unwrap(), vec![]);
}

#[test]
fn parse_script_multi_statement_sequence() {
    let stmts = parse_script(
        "CREATE TABLE t (id BIGINT PRIMARY KEY);
         INSERT INTO t VALUES (1);
         SELECT * FROM t;
         BEGIN;
         COMMIT;",
    )
    .expect("should parse");
    assert_eq!(stmts.len(), 5);
    assert!(matches!(stmts[0], Statement::CreateTable { .. }));
    assert!(matches!(stmts[1], Statement::Insert { .. }));
    assert!(matches!(stmts[2], Statement::Select { .. }));
    assert_eq!(stmts[3], Statement::Begin);
    assert_eq!(stmts[4], Statement::Commit);
}

#[test]
fn parse_script_last_statement_may_omit_semicolon() {
    let stmts = parse_script("BEGIN; COMMIT").expect("should parse");
    assert_eq!(stmts, vec![Statement::Begin, Statement::Commit]);
}

#[test]
fn parse_script_does_not_split_on_semicolon_inside_string() {
    let stmts = parse_script("INSERT INTO t VALUES ('a;b'); SELECT * FROM t;").expect("should parse");
    assert_eq!(stmts.len(), 2);
    match &stmts[0] {
        Statement::Insert { values, .. } => assert_eq!(values, &vec![Value::Text("a;b".into())]),
        other => panic!("expected Insert, got {other:?}"),
    }
    let single = parse_script("DELETE FROM t WHERE name = 'x;y'").expect("should parse");
    assert_eq!(
        single,
        vec![Statement::Delete {
            table: "t".into(),
            filter: Some(bin(BinaryOp::Eq, col("name"), lit(Value::Text("x;y".into())))),
        }]
    );
}

#[test]
fn parse_script_requires_semicolon_between_statements() {
    syntax_err(parse_script("BEGIN COMMIT"));
    syntax_err(parse_script("SELECT * FROM t SELECT * FROM t"));
}

#[test]
fn parse_script_rejects_empty_statement() {
    syntax_err(parse_script(";"));
    syntax_err(parse_script("BEGIN;;"));
    syntax_err(parse_script("BEGIN;;COMMIT"));
}

#[test]
fn parse_script_is_all_or_nothing_on_error() {
    // A syntax error anywhere rejects the whole script; no partial list is produced.
    let bad = parse_script("BEGIN; THIS IS NOT SQL; COMMIT");
    syntax_err(bad);
    let bad_tail = parse_script("SELECT * FROM t; TRUNCATE u");
    syntax_err(bad_tail);
}

#[test]
fn parse_script_semicolon_in_line_comment_does_not_split() {
    // Section 1: a '--' comment runs to end of line, so its ';' is not a separator.
    let stmts = parse_script("BEGIN -- a;b\n; COMMIT").expect("should parse");
    assert_eq!(stmts, vec![Statement::Begin, Statement::Commit]);
    // A ';' after the comment on the next line separates statements normally.
    let stmts = parse_script("-- trailing note; BEGIN\nCOMMIT;").expect("should parse");
    assert_eq!(stmts, vec![Statement::Commit]);
}

#[test]
fn parse_script_splits_on_tab_and_newline_separated_statements() {
    let stmts = parse_script("BEGIN\t\n;COMMIT").expect("should parse");
    assert_eq!(stmts, vec![Statement::Begin, Statement::Commit]);
}

#[test]
fn tokenize_string_of_only_doubled_quotes_is_one_quote() {
    assert_eq!(tokens("''''"), vec![Token::Text("'".into()), Token::Eof]);
    assert_eq!(tokens("''''''"), vec![Token::Text("''".into()), Token::Eof]);
    let stmt = parse("INSERT INTO t VALUES ('''')").expect("should parse");
    match stmt {
        Statement::Insert { values, .. } => assert_eq!(values, vec![Value::Text("'".into())]),
        other => panic!("expected Insert, got {other:?}"),
    }
}

#[test]
fn tokenize_string_keeps_semicolon_in_unicode_content() {
    let stmts = parse_script("INSERT INTO t VALUES ('naïve—中文;x'); COMMIT").expect("should parse");
    assert_eq!(stmts.len(), 2);
    match &stmts[0] {
        Statement::Insert { values, .. } => {
            assert_eq!(values, &vec![Value::Text("naïve—中文;x".into())])
        }
        other => panic!("expected Insert, got {other:?}"),
    }
}

#[test]
fn tokenize_rejects_lone_sign_operators_at_end_of_input() {
    syntax_err(tokenize("-"));
    syntax_err(tokenize("!"));
    syntax_err(tokenize("BEGIN -"));
    // '--' alone is a line comment to end of input, not an error.
    assert_eq!(tokens("--x"), vec![Token::Eof]);
}

#[test]
fn parse_requires_sign_adjacent_to_digits() {
    // '-' is only the sign of an integer literal; "- 1" is malformed.
    syntax_err(parse("SELECT * FROM t WHERE a = - 1"));
    let stmt = parse("SELECT * FROM t WHERE a = -9223372036854775808").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => {
            assert_eq!(filter, Some(bin(BinaryOp::Eq, col("a"), lit(Value::BigInt(i64::MIN)))))
        }
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn expression_rejects_dangling_operators() {
    syntax_err(parse("SELECT * FROM t WHERE NOT"));
    syntax_err(parse("SELECT * FROM t WHERE a IS NOT"));
    syntax_err(parse("SELECT * FROM t WHERE a IS"));
    syntax_err(parse("DELETE FROM t WHERE a = 1 AND"));
    syntax_err(parse("SELECT * FROM t WHERE a = 1 OR AND b"));
}

#[test]
fn projection_rejects_parenthesized_expression_but_where_nests_them() {
    syntax_err(parse("SELECT (a) FROM t"));
    syntax_err(parse("SELECT *(a) FROM t"));
    let stmt = parse("SELECT * FROM t WHERE ((a))").expect("should parse");
    match stmt {
        Statement::Select { filter, .. } => assert_eq!(filter, Some(col("a"))),
        other => panic!("expected Select, got {other:?}"),
    }
}

#[test]
fn transaction_statements_reject_trailing_words() {
    syntax_err(parse("ROLLBACK x"));
    syntax_err(parse("BEGIN 1"));
    syntax_err(parse_script("ROLLBACK x"));
}

#[test]
fn create_table_rejects_primary_key_repeated_across_constraints() {
    syntax_err(parse("CREATE TABLE t (a BIGINT PRIMARY KEY NOT NULL PRIMARY KEY)"));
    syntax_err(parse("CREATE TABLE t (a BIGINT NOT NULL PRIMARY KEY NOT NULL)"));
}

#[test]
fn identifiers_must_be_words_not_numbers_or_strings() {
    syntax_err(parse("SELECT * FROM 7"));
    syntax_err(parse("SELECT * FROM 'x'"));
    syntax_err(parse("UPDATE 7 SET a = 1"));
    syntax_err(parse("INSERT INTO 7 VALUES (1)"));
}
