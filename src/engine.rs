use std::collections::HashSet;
use std::path::Path;

use crate::ast::{BinaryOp, Expr, Projection, Statement, UnaryOp};
use crate::catalog::{Catalog, Row, Schema};
use crate::error::{DbError, Result};
use crate::storage::schema_from_defs;
use crate::value::{DataType, Value};
use crate::wal::{failpoints, CommitSnapshot, TxnId, Wal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    Select,
    CreateTable,
    Insert,
    Update,
    Delete,
    Begin,
    Commit,
    Rollback,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    pub kind: ResultKind,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    pub affected: u64,
}

impl QueryResult {
    pub fn empty(kind: ResultKind) -> Self {
        QueryResult { kind, columns: Vec::new(), rows: Vec::new(), affected: 0 }
    }

    pub fn select(columns: Vec<String>, rows: Vec<Row>) -> Self {
        QueryResult { kind: ResultKind::Select, columns, rows, affected: 0 }
    }
}

pub struct Engine {
    committed: Catalog,
    working: Catalog,
    active_txn: Option<TxnId>,
    wal: Wal,
    next_txn_id: TxnId,
    faulted: bool,
}

impl Engine {
    pub fn open(data_dir: &Path) -> Result<Engine> {
        std::fs::create_dir_all(data_dir)?;
        let wal_path = data_dir.join("geekdb.wal");
        let outcome = crate::wal::recover(&wal_path)?;
        let wal = Wal::open(&wal_path)?;
        Ok(Engine {
            committed: outcome.catalog.clone(),
            working: outcome.catalog,
            active_txn: None,
            wal,
            next_txn_id: outcome.next_txn_id,
            faulted: false,
        })
    }

    pub fn execute(&mut self, stmt: &Statement) -> Result<QueryResult> {
        if self.faulted && rejects_when_faulted(stmt) {
            return Err(DbError::DatabaseFaulted);
        }
        match stmt {
            Statement::Begin => self.begin(),
            Statement::Commit => self.commit(),
            Statement::Rollback => self.rollback(),
            Statement::Select { table, projection, filter } => {
                select(table, projection, filter.as_ref(), &self.working)
            }
            _ => self.execute_mutation(stmt),
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.active_txn.is_some()
    }

    pub fn is_faulted(&self) -> bool {
        self.faulted
    }

    fn begin(&mut self) -> Result<QueryResult> {
        if self.active_txn.is_some() {
            return Err(DbError::TransactionAlreadyActive);
        }
        let txn_id = self.next_txn_id;
        self.next_txn_id += 1;
        self.active_txn = Some(txn_id);
        self.working = self.committed.clone();
        Ok(QueryResult::empty(ResultKind::Begin))
    }

    fn commit(&mut self) -> Result<QueryResult> {
        let txn_id = self.active_txn.ok_or(DbError::NoActiveTransaction)?;
        match self.persist(txn_id) {
            Ok(()) => {
                self.active_txn = None;
                commit_response_failpoint();
                Ok(QueryResult::empty(ResultKind::Commit))
            }
            Err(e) => {
                // persist() already set `faulted` on I/O errors. Roll the
                // working state back to the last committed snapshot and drop
                // the transaction: a faulted database must never let SELECT see
                // unpersisted changes.
                self.working = self.committed.clone();
                self.active_txn = None;
                Err(e)
            }
        }
    }

    fn rollback(&mut self) -> Result<QueryResult> {
        self.active_txn.ok_or(DbError::NoActiveTransaction)?;
        self.working = self.committed.clone();
        self.active_txn = None;
        Ok(QueryResult::empty(ResultKind::Rollback))
    }

    fn execute_mutation(&mut self, stmt: &Statement) -> Result<QueryResult> {
        let before = self.working.clone();
        let affected = match apply_mutation(stmt, &mut self.working) {
            Ok(affected) => affected,
            Err(e) => {
                self.working = before;
                return Err(e);
            }
        };

        if self.active_txn.is_none() {
            let txn_id = self.next_txn_id;
            self.next_txn_id += 1;
            if let Err(e) = self.persist(txn_id) {
                self.working = before;
                return Err(e);
            }
            commit_response_failpoint();
        }

        Ok(QueryResult {
            kind: mutation_kind(stmt),
            columns: Vec::new(),
            rows: Vec::new(),
            affected,
        })
    }

    fn persist(&mut self, txn_id: TxnId) -> Result<()> {
        let snapshot = CommitSnapshot { txn_id, catalog: self.working.clone() };
        match self.wal.append_commit(&snapshot) {
            Ok(()) => {
                self.committed = self.working.clone();
                Ok(())
            }
            Err(e) => {
                if matches!(&e, DbError::Io(_)) {
                    self.faulted = true;
                }
                Err(e)
            }
        }
    }
}

fn rejects_when_faulted(stmt: &Statement) -> bool {
    matches!(
        stmt,
        Statement::CreateTable { .. }
            | Statement::Insert { .. }
            | Statement::Update { .. }
            | Statement::Delete { .. }
            | Statement::Begin
            | Statement::Commit
    )
}

fn mutation_kind(stmt: &Statement) -> ResultKind {
    match stmt {
        Statement::CreateTable { .. } => ResultKind::CreateTable,
        Statement::Insert { .. } => ResultKind::Insert,
        Statement::Update { .. } => ResultKind::Update,
        Statement::Delete { .. } => ResultKind::Delete,
        _ => unreachable!("mutation_kind called on a non-mutation statement"),
    }
}

fn commit_response_failpoint() {
    if failpoints::is_active("before_commit_response") {
        failpoints::crash("before_commit_response");
    }
}

pub fn apply_mutation(stmt: &Statement, catalog: &mut Catalog) -> Result<u64> {
    match stmt {
        Statement::CreateTable { table, columns } => {
            let schema = schema_from_defs(columns)?;
            catalog.create_table(table, schema)?;
            Ok(0)
        }
        Statement::Insert { table, columns, values } => {
            let table = catalog
                .get_mut(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let row = match columns {
                Some(columns) => {
                    if columns.len() != values.len() {
                        return Err(DbError::Syntax(
                            "INSERT column and value counts differ".into(),
                        ));
                    }
                    let indices = resolve_unique_columns(columns, &table.schema, "INSERT")?;
                    let mut row = vec![Value::Null; table.schema.columns.len()];
                    for (index, value) in indices.into_iter().zip(values) {
                        row[index] = value.clone();
                    }
                    row
                }
                None => {
                    if values.len() != table.schema.columns.len() {
                        return Err(DbError::Syntax(
                            "INSERT column and value counts differ".into(),
                        ));
                    }
                    values.clone()
                }
            };
            table.insert(row)?;
            Ok(1)
        }
        Statement::Update { table, assignments, filter } => {
            let table = catalog
                .get_mut(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let columns: Vec<String> = assignments
                .iter()
                .map(|assignment| assignment.column.clone())
                .collect();
            let indices = resolve_unique_columns(&columns, &table.schema, "UPDATE")?;
            if let Some(filter) = filter {
                validate_expr_columns(filter, &table.schema)?;
            }

            // Apply to a private table copy so a failure on any matching row
            // leaves the original table untouched.
            let mut updated = table.clone();
            let mut affected = 0;
            for (index, row) in table.rows.iter().enumerate() {
                if let Some(filter) = filter {
                    if !is_true(&eval(filter, row, &table.schema)?) {
                        continue;
                    }
                }

                let mut new_row = row.clone();
                for (&column_index, assignment) in indices.iter().zip(assignments) {
                    new_row[column_index] = assignment.value.clone();
                }
                updated.update_row(index, new_row)?;
                affected += 1;
            }
            *table = updated;
            Ok(affected)
        }
        Statement::Delete { table, filter } => {
            let table = catalog
                .get_mut(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            if let Some(filter) = filter {
                validate_expr_columns(filter, &table.schema)?;
            }

            let mut indices = Vec::new();
            for (index, row) in table.rows.iter().enumerate() {
                if let Some(filter) = filter {
                    if !is_true(&eval(filter, row, &table.schema)?) {
                        continue;
                    }
                }
                indices.push(index);
            }
            table.delete_rows(&indices)?;
            Ok(indices.len() as u64)
        }
        _ => Err(DbError::Internal(
            "apply_mutation requires a mutation statement".into(),
        )),
    }
}

pub fn select(
    table: &str,
    projection: &Projection,
    filter: Option<&Expr>,
    catalog: &Catalog,
) -> Result<QueryResult> {
    let table = catalog
        .get(table)
        .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
    let (columns, indices) = match projection {
        Projection::All => (
            table
                .schema
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect(),
            (0..table.schema.columns.len()).collect(),
        ),
        Projection::Columns(columns) => {
            let mut indices = Vec::with_capacity(columns.len());
            for column in columns {
                let index = table
                    .schema
                    .column_index(column)
                    .ok_or_else(|| DbError::UnknownColumn(column.clone()))?;
                indices.push(index);
            }
            (columns.clone(), indices)
        }
    };
    if let Some(filter) = filter {
        validate_expr_columns(filter, &table.schema)?;
    }

    let mut rows = Vec::new();
    for row in &table.rows {
        if let Some(filter) = filter {
            if !is_true(&eval(filter, row, &table.schema)?) {
                continue;
            }
        }
        let mut projected = Vec::with_capacity(indices.len());
        for &index in &indices {
            projected.push(row.get(index).cloned().ok_or_else(|| {
                DbError::Internal(format!(
                    "row has no value for column index {index} in table {}",
                    table.name
                ))
            })?);
        }
        rows.push(projected);
    }
    Ok(QueryResult::select(columns, rows))
}

pub fn eval(expr: &Expr, row: &Row, schema: &Schema) -> Result<Value> {
    match expr {
        Expr::Literal(value) => Ok(value.clone()),
        Expr::Column(name) => {
            let index = schema
                .column_index(name)
                .ok_or_else(|| DbError::UnknownColumn(name.clone()))?;
            row.get(index).cloned().ok_or_else(|| {
                DbError::Internal(format!("row has no value for column {name}"))
            })
        }
        Expr::Unary { op: UnaryOp::Not, operand } => {
            match logical_operand(eval(operand, row, schema)?)? {
                Some(value) => Ok(Value::Boolean(!value)),
                None => Ok(Value::Null),
            }
        }
        Expr::IsNull { operand, negated } => {
            let is_null = eval(operand, row, schema)?.is_null();
            Ok(Value::Boolean(if *negated { !is_null } else { is_null }))
        }
        Expr::Binary { op, left, right } => match op {
            BinaryOp::And | BinaryOp::Or => {
                let left = logical_operand(eval(left, row, schema)?)?;
                let right = logical_operand(eval(right, row, schema)?)?;
                match op {
                    BinaryOp::And => match (left, right) {
                        (Some(false), _) | (_, Some(false)) => Ok(Value::Boolean(false)),
                        (Some(true), Some(true)) => Ok(Value::Boolean(true)),
                        _ => Ok(Value::Null),
                    },
                    BinaryOp::Or => match (left, right) {
                        (Some(true), _) | (_, Some(true)) => Ok(Value::Boolean(true)),
                        (Some(false), Some(false)) => Ok(Value::Boolean(false)),
                        _ => Ok(Value::Null),
                    },
                    _ => unreachable!(),
                }
            }
            _ => {
                let left = eval(left, row, schema)?;
                let right = eval(right, row, schema)?;
                compare(*op, &left, &right)
            }
        },
    }
}

pub fn is_true(value: &Value) -> bool {
    matches!(value, Value::Boolean(true))
}

fn resolve_unique_columns(
    columns: &[String],
    schema: &Schema,
    operation: &str,
) -> Result<Vec<usize>> {
    let mut seen = HashSet::with_capacity(columns.len());
    let mut indices = Vec::with_capacity(columns.len());
    for column in columns {
        if !seen.insert(column.as_str()) {
            return Err(DbError::Syntax(format!(
                "duplicate column in {operation}: {column}"
            )));
        }
        let index = schema
            .column_index(column)
            .ok_or_else(|| DbError::UnknownColumn(column.clone()))?;
        indices.push(index);
    }
    Ok(indices)
}

fn validate_expr_columns(expr: &Expr, schema: &Schema) -> Result<()> {
    match expr {
        Expr::Literal(_) => Ok(()),
        Expr::Column(name) => schema
            .column_index(name)
            .map(|_| ())
            .ok_or_else(|| DbError::UnknownColumn(name.clone())),
        Expr::Binary { left, right, .. } => {
            validate_expr_columns(left, schema)?;
            validate_expr_columns(right, schema)
        }
        Expr::Unary { operand, .. } | Expr::IsNull { operand, .. } => {
            validate_expr_columns(operand, schema)
        }
    }
}

fn logical_operand(value: Value) -> Result<Option<bool>> {
    match value {
        Value::Boolean(value) => Ok(Some(value)),
        Value::Null => Ok(None),
        value => Err(DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: value.data_type().expect("non-NULL values have a type"),
        }),
    }
}

fn compare(op: BinaryOp, left: &Value, right: &Value) -> Result<Value> {
    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }

    let expected = left.data_type().expect("non-NULL values have a type");
    let found = right.data_type().expect("non-NULL values have a type");
    if expected != found {
        return Err(DbError::TypeMismatch { expected, found });
    }

    match op {
        BinaryOp::Eq => Ok(Value::Boolean(left == right)),
        BinaryOp::Ne => Ok(Value::Boolean(left != right)),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ordering = match (left, right) {
                (Value::BigInt(left), Value::BigInt(right)) => left.cmp(right),
                (Value::Text(left), Value::Text(right)) => left.cmp(right),
                (Value::Boolean(_), Value::Boolean(_)) => {
                    return Err(DbError::InvalidOperation(format!(
                        "{op:?} is not supported for BOOLEAN"
                    )));
                }
                _ => {
                    return Err(DbError::Internal(
                        "comparison operands have inconsistent types".into(),
                    ));
                }
            };
            Ok(Value::Boolean(match op {
                BinaryOp::Lt => ordering.is_lt(),
                BinaryOp::Le => ordering.is_le(),
                BinaryOp::Gt => ordering.is_gt(),
                BinaryOp::Ge => ordering.is_ge(),
                _ => unreachable!(),
            }))
        }
        BinaryOp::And | BinaryOp::Or => Err(DbError::Internal(
            "logical operator passed to comparison".into(),
        )),
    }
}

#[cfg(test)]
mod engine_sql {
    use super::*;
    use crate::ast::{Assignment, ColumnDef};

    fn column_def(
        name: &str,
        data_type: DataType,
        primary_key: bool,
        not_null: bool,
    ) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            data_type,
            primary_key,
            not_null,
        }
    }

    fn users_schema() -> Schema {
        schema_from_defs(&[
            column_def("id", DataType::BigInt, true, false),
            column_def("name", DataType::Text, false, false),
            column_def("active", DataType::Boolean, false, false),
        ])
        .unwrap()
    }

    fn user_row(id: i64, name: &str, active: Option<bool>) -> Row {
        vec![
            Value::BigInt(id),
            Value::Text(name.into()),
            active.map_or(Value::Null, Value::Boolean),
        ]
    }

    fn users_catalog() -> Catalog {
        let mut catalog = Catalog::new();
        catalog.create_table("users", users_schema()).unwrap();
        let table = catalog.get_mut("users").unwrap();
        table.insert(user_row(1, "alice", Some(true))).unwrap();
        table.insert(user_row(2, "bob", None)).unwrap();
        table.insert(user_row(3, "carol", Some(false))).unwrap();
        catalog
    }

    fn literal(value: Value) -> Expr {
        Expr::Literal(value)
    }

    fn column(name: &str) -> Expr {
        Expr::Column(name.into())
    }

    fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
        Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    fn eval_binary(op: BinaryOp, left: Value, right: Value) -> Result<Value> {
        eval(
            &binary(op, literal(left), literal(right)),
            &Vec::new(),
            &Schema { columns: Vec::new() },
        )
    }

    fn truth(value: Option<bool>) -> Value {
        value.map_or(Value::Null, Value::Boolean)
    }

    #[test]
    fn comparisons_follow_type_null_and_ordering_rules() {
        assert_eq!(
            eval_binary(BinaryOp::Eq, Value::BigInt(2), Value::BigInt(2)),
            Ok(Value::Boolean(true))
        );
        assert_eq!(
            eval_binary(
                BinaryOp::Ne,
                Value::Text("a".into()),
                Value::Text("b".into()),
            ),
            Ok(Value::Boolean(true))
        );
        assert_eq!(
            eval_binary(BinaryOp::Lt, Value::BigInt(-2), Value::BigInt(1)),
            Ok(Value::Boolean(true))
        );
        assert_eq!(
            eval_binary(
                BinaryOp::Gt,
                Value::Text("a".into()),
                Value::Text("Z".into()),
            ),
            Ok(Value::Boolean(true))
        );
        assert_eq!(
            eval_binary(
                BinaryOp::Eq,
                Value::Boolean(false),
                Value::Boolean(false),
            ),
            Ok(Value::Boolean(true))
        );

        for op in [
            BinaryOp::Eq,
            BinaryOp::Ne,
            BinaryOp::Lt,
            BinaryOp::Le,
            BinaryOp::Gt,
            BinaryOp::Ge,
        ] {
            assert_eq!(
                eval_binary(op, Value::Null, Value::Boolean(true)),
                Ok(Value::Null)
            );
            assert_eq!(
                eval_binary(op, Value::BigInt(1), Value::Null),
                Ok(Value::Null)
            );
        }

        assert_eq!(
            eval_binary(BinaryOp::Eq, Value::BigInt(1), Value::Text("1".into())),
            Err(DbError::TypeMismatch {
                expected: DataType::BigInt,
                found: DataType::Text,
            })
        );
        assert!(matches!(
            eval_binary(
                BinaryOp::Le,
                Value::Boolean(true),
                Value::Boolean(false),
            ),
            Err(DbError::InvalidOperation(_))
        ));
    }

    #[test]
    fn boolean_logic_uses_the_complete_three_valued_truth_tables() {
        let inputs = [Some(true), None, Some(false)];
        let and_expected = [
            [Some(true), None, Some(false)],
            [None, None, Some(false)],
            [Some(false), Some(false), Some(false)],
        ];
        let or_expected = [
            [Some(true), Some(true), Some(true)],
            [Some(true), None, None],
            [Some(true), None, Some(false)],
        ];

        for (left_index, left) in inputs.into_iter().enumerate() {
            for (right_index, right) in inputs.into_iter().enumerate() {
                assert_eq!(
                    eval_binary(BinaryOp::And, truth(left), truth(right)),
                    Ok(truth(and_expected[left_index][right_index]))
                );
                assert_eq!(
                    eval_binary(BinaryOp::Or, truth(left), truth(right)),
                    Ok(truth(or_expected[left_index][right_index]))
                );
            }
        }

        for (input, expected) in [
            (Some(true), Some(false)),
            (None, None),
            (Some(false), Some(true)),
        ] {
            let expr = Expr::Unary {
                op: UnaryOp::Not,
                operand: Box::new(literal(truth(input))),
            };
            assert_eq!(
                eval(&expr, &Vec::new(), &Schema { columns: Vec::new() }),
                Ok(truth(expected))
            );
        }

        assert_eq!(
            eval_binary(BinaryOp::And, Value::BigInt(1), Value::Boolean(true)),
            Err(DbError::TypeMismatch {
                expected: DataType::Boolean,
                found: DataType::BigInt,
            })
        );
        assert_eq!(
            eval_binary(BinaryOp::Or, Value::Boolean(false), Value::Text("x".into())),
            Err(DbError::TypeMismatch {
                expected: DataType::Boolean,
                found: DataType::Text,
            })
        );
        assert!(is_true(&Value::Boolean(true)));
        assert!(!is_true(&Value::Boolean(false)));
        assert!(!is_true(&Value::Null));
    }

    #[test]
    fn column_binding_and_null_predicates_use_the_schema() {
        let catalog = users_catalog();
        let table = catalog.get("users").unwrap();
        assert_eq!(
            eval(&column("name"), &table.rows[0], &table.schema),
            Ok(Value::Text("alice".into()))
        );
        assert_eq!(
            eval(&column("missing"), &table.rows[0], &table.schema),
            Err(DbError::UnknownColumn("missing".into()))
        );

        let is_null = Expr::IsNull {
            operand: Box::new(column("active")),
            negated: false,
        };
        let is_not_null = Expr::IsNull {
            operand: Box::new(column("active")),
            negated: true,
        };
        assert_eq!(
            eval(&is_null, &table.rows[1], &table.schema),
            Ok(Value::Boolean(true))
        );
        assert_eq!(
            eval(&is_not_null, &table.rows[1], &table.schema),
            Ok(Value::Boolean(false))
        );
        assert_eq!(
            eval(
                &Expr::IsNull {
                    operand: Box::new(literal(Value::BigInt(7))),
                    negated: false,
                },
                &table.rows[0],
                &table.schema,
            ),
            Ok(Value::Boolean(false))
        );
    }

    #[test]
    fn create_and_insert_apply_schema_order_defaults_and_constraints() {
        let mut catalog = Catalog::new();
        let create = Statement::CreateTable {
            table: "users".into(),
            columns: vec![
                column_def("id", DataType::BigInt, true, false),
                column_def("name", DataType::Text, false, false),
                column_def("active", DataType::Boolean, false, false),
            ],
        };
        assert_eq!(apply_mutation(&create, &mut catalog), Ok(0));
        assert_eq!(catalog.get("users").unwrap().schema, users_schema());
        assert_eq!(
            apply_mutation(&create, &mut catalog),
            Err(DbError::TableAlreadyExists("users".into()))
        );

        let insert = Statement::Insert {
            table: "users".into(),
            columns: Some(vec!["active".into(), "id".into()]),
            values: vec![Value::Boolean(true), Value::BigInt(1)],
        };
        assert_eq!(apply_mutation(&insert, &mut catalog), Ok(1));
        assert_eq!(
            catalog.get("users").unwrap().rows,
            vec![vec![Value::BigInt(1), Value::Null, Value::Boolean(true)]]
        );

        let insert_all = Statement::Insert {
            table: "users".into(),
            columns: None,
            values: vec![
                Value::BigInt(2),
                Value::Text("bob".into()),
                Value::Null,
            ],
        };
        assert_eq!(apply_mutation(&insert_all, &mut catalog), Ok(1));
        assert_eq!(catalog.get("users").unwrap().rows.len(), 2);
    }

    #[test]
    fn select_projects_duplicate_columns_and_filters_only_true_rows() {
        let catalog = users_catalog();
        let filter = binary(
            BinaryOp::Ge,
            column("id"),
            literal(Value::BigInt(2)),
        );
        let result = select(
            "users",
            &Projection::Columns(vec!["name".into(), "id".into(), "name".into()]),
            Some(&filter),
            &catalog,
        )
        .unwrap();
        assert_eq!(result.kind, ResultKind::Select);
        assert_eq!(result.columns, vec!["name", "id", "name"]);
        assert_eq!(
            result.rows,
            vec![
                vec![
                    Value::Text("bob".into()),
                    Value::BigInt(2),
                    Value::Text("bob".into()),
                ],
                vec![
                    Value::Text("carol".into()),
                    Value::BigInt(3),
                    Value::Text("carol".into()),
                ],
            ]
        );
        assert_eq!(result.affected, 0);

        let only_true = select("users", &Projection::All, Some(&column("active")), &catalog)
            .unwrap();
        assert_eq!(only_true.rows, vec![user_row(1, "alice", Some(true))]);
    }

    #[test]
    fn update_assigns_literals_counts_noops_and_preserves_row_order() {
        let mut catalog = users_catalog();
        let update = Statement::Update {
            table: "users".into(),
            assignments: vec![
                Assignment {
                    column: "name".into(),
                    value: Value::Text("updated".into()),
                },
                Assignment {
                    column: "active".into(),
                    value: Value::Boolean(true),
                },
            ],
            filter: Some(binary(
                BinaryOp::Ge,
                column("id"),
                literal(Value::BigInt(2)),
            )),
        };
        assert_eq!(apply_mutation(&update, &mut catalog), Ok(2));
        assert_eq!(
            catalog.get("users").unwrap().rows,
            vec![
                user_row(1, "alice", Some(true)),
                user_row(2, "updated", Some(true)),
                user_row(3, "updated", Some(true)),
            ]
        );

        let no_op = Statement::Update {
            table: "users".into(),
            assignments: vec![Assignment {
                column: "id".into(),
                value: Value::BigInt(2),
            }],
            filter: Some(binary(
                BinaryOp::Eq,
                column("id"),
                literal(Value::BigInt(2)),
            )),
        };
        assert_eq!(apply_mutation(&no_op, &mut catalog), Ok(1));
        assert_eq!(
            catalog.get("users").unwrap().rows[1][0],
            Value::BigInt(2)
        );
    }

    #[test]
    fn delete_removes_only_true_matches_and_preserves_remaining_order() {
        let mut catalog = users_catalog();
        let delete = Statement::Delete {
            table: "users".into(),
            filter: Some(column("active")),
        };
        assert_eq!(apply_mutation(&delete, &mut catalog), Ok(1));
        assert_eq!(
            catalog.get("users").unwrap().rows,
            vec![
                user_row(2, "bob", None),
                user_row(3, "carol", Some(false)),
            ]
        );

        let delete_none = Statement::Delete {
            table: "users".into(),
            filter: Some(binary(
                BinaryOp::Eq,
                column("id"),
                literal(Value::BigInt(99)),
            )),
        };
        assert_eq!(apply_mutation(&delete_none, &mut catalog), Ok(0));
        assert_eq!(catalog.get("users").unwrap().rows.len(), 2);
    }

    #[test]
    fn multi_row_update_primary_key_conflict_is_atomic() {
        let mut catalog = users_catalog();
        let before = catalog.clone();
        let update = Statement::Update {
            table: "users".into(),
            assignments: vec![Assignment {
                column: "id".into(),
                value: Value::BigInt(10),
            }],
            filter: Some(binary(
                BinaryOp::Le,
                column("id"),
                literal(Value::BigInt(2)),
            )),
        };
        assert_eq!(
            apply_mutation(&update, &mut catalog),
            Err(DbError::PrimaryKeyViolation {
                table: "users".into(),
                key: Value::BigInt(10),
            })
        );
        assert_eq!(catalog, before);

        let duplicate_insert = Statement::Insert {
            table: "users".into(),
            columns: None,
            values: user_row(1, "duplicate", Some(true)),
        };
        assert_eq!(
            apply_mutation(&duplicate_insert, &mut catalog),
            Err(DbError::PrimaryKeyViolation {
                table: "users".into(),
                key: Value::BigInt(1),
            })
        );
        assert_eq!(catalog, before);
    }

    #[test]
    fn zero_rows_and_zero_matches_still_validate_column_names() {
        let mut empty = Catalog::new();
        empty.create_table("users", users_schema()).unwrap();
        let missing_filter = binary(
            BinaryOp::Eq,
            column("missing"),
            literal(Value::BigInt(1)),
        );
        assert_eq!(
            select("users", &Projection::All, Some(&missing_filter), &empty),
            Err(DbError::UnknownColumn("missing".into()))
        );

        let bad_update_filter = Statement::Update {
            table: "users".into(),
            assignments: vec![Assignment {
                column: "name".into(),
                value: Value::Text("x".into()),
            }],
            filter: Some(missing_filter.clone()),
        };
        assert_eq!(
            apply_mutation(&bad_update_filter, &mut empty),
            Err(DbError::UnknownColumn("missing".into()))
        );
        let bad_delete_filter = Statement::Delete {
            table: "users".into(),
            filter: Some(missing_filter),
        };
        assert_eq!(
            apply_mutation(&bad_delete_filter, &mut empty),
            Err(DbError::UnknownColumn("missing".into()))
        );

        let mut catalog = users_catalog();
        let before = catalog.clone();
        let no_match = binary(
            BinaryOp::Eq,
            column("id"),
            literal(Value::BigInt(99)),
        );
        let bad_assignment = Statement::Update {
            table: "users".into(),
            assignments: vec![Assignment {
                column: "missing".into(),
                value: Value::Null,
            }],
            filter: Some(no_match),
        };
        assert_eq!(
            apply_mutation(&bad_assignment, &mut catalog),
            Err(DbError::UnknownColumn("missing".into()))
        );
        assert_eq!(catalog, before);

        assert_eq!(
            select(
                "users",
                &Projection::Columns(vec!["missing".into()]),
                None,
                &catalog,
            ),
            Err(DbError::UnknownColumn("missing".into()))
        );
    }

    #[test]
    fn insert_unknown_column_and_non_mutation_are_rejected() {
        let mut catalog = users_catalog();
        let before = catalog.clone();
        let insert = Statement::Insert {
            table: "users".into(),
            columns: Some(vec!["missing".into()]),
            values: vec![Value::Null],
        };
        assert_eq!(
            apply_mutation(&insert, &mut catalog),
            Err(DbError::UnknownColumn("missing".into()))
        );
        assert_eq!(catalog, before);

        let select_statement = Statement::Select {
            table: "users".into(),
            projection: Projection::All,
            filter: None,
        };
        assert!(matches!(
            apply_mutation(&select_statement, &mut catalog),
            Err(DbError::Internal(_))
        ));
        assert_eq!(catalog, before);
    }
}

#[cfg(test)]
mod engine_txn {
    use super::*;
    use crate::Database;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "geekdb_engine_txn_{}_{}_{}",
            tag,
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn open_db(dir: &Path) -> Database {
        Database::open(dir).unwrap()
    }

    fn create_users(db: &mut Database) {
        db.execute("CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT)")
            .unwrap();
    }

    fn insert_user(db: &mut Database, id: i64, name: &str) {
        let sql = format!("INSERT INTO users VALUES ({id}, '{name}')");
        db.execute(&sql).unwrap();
    }

    fn select_all(db: &mut Database) -> QueryResult {
        db.execute("SELECT * FROM users").unwrap()
    }

    fn row(id: i64, name: &str) -> Row {
        vec![Value::BigInt(id), Value::Text(name.into())]
    }

    #[test]
    fn engine_txn_begin_commit_rollback_and_read_your_writes() {
        let dir = temp_dir("cycle");
        let mut db = open_db(&dir);
        create_users(&mut db);

        let res = db.execute("INSERT INTO users VALUES (1, 'alice')").unwrap();
        assert_eq!(res.kind, ResultKind::Insert);
        assert_eq!(res.affected, 1);
        assert!(!db.in_transaction());

        db.execute("BEGIN").unwrap();
        assert!(db.in_transaction());
        insert_user(&mut db, 2, "bob");

        // Uncommitted changes are visible to the owning transaction.
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(2, "bob")]);

        db.execute("ROLLBACK").unwrap();
        assert!(!db.in_transaction());
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);

        db.execute("BEGIN").unwrap();
        insert_user(&mut db, 3, "carol");
        db.execute("COMMIT").unwrap();
        assert!(!db.in_transaction());
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(3, "carol")]);
    }

    #[test]
    fn engine_txn_statement_error_rolls_back_only_that_statement_and_keeps_transaction() {
        let dir = temp_dir("statement_atomicity");
        let mut db = open_db(&dir);
        create_users(&mut db);

        db.execute("BEGIN").unwrap();
        insert_user(&mut db, 1, "alice");
        assert_eq!(
            db.execute("INSERT INTO users VALUES (1, 'duplicate')").unwrap_err(),
            DbError::PrimaryKeyViolation { table: "users".into(), key: Value::BigInt(1) }
        );

        // Transaction is still active and the earlier statement is intact.
        assert!(db.in_transaction());
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);

        insert_user(&mut db, 2, "bob");
        db.execute("COMMIT").unwrap();
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(2, "bob")]);
    }

    #[test]
    fn engine_txn_transaction_control_errors_leave_state_unchanged() {
        let dir = temp_dir("control_errors");
        let mut db = open_db(&dir);

        assert_eq!(db.execute("COMMIT").unwrap_err(), DbError::NoActiveTransaction);
        assert_eq!(db.execute("ROLLBACK").unwrap_err(), DbError::NoActiveTransaction);

        db.execute("BEGIN").unwrap();
        assert!(db.in_transaction());
        assert_eq!(
            db.execute("BEGIN").unwrap_err(),
            DbError::TransactionAlreadyActive
        );
        assert!(db.in_transaction());

        db.execute("ROLLBACK").unwrap();
        assert!(!db.in_transaction());
    }

    #[test]
    fn engine_txn_autocommit_statement_failure_is_atomic() {
        let dir = temp_dir("autocommit_atomicity");
        let mut db = open_db(&dir);
        create_users(&mut db);
        insert_user(&mut db, 1, "alice");

        assert_eq!(
            db.execute("INSERT INTO users VALUES (1, 'duplicate')").unwrap_err(),
            DbError::PrimaryKeyViolation { table: "users".into(), key: Value::BigInt(1) }
        );
        assert!(!db.in_transaction());
        assert!(!db.is_faulted());
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);
    }

    #[test]
    fn engine_txn_commit_persists_and_recovery_applies_committed_state() {
        let dir = temp_dir("recovery");
        {
            let mut db = open_db(&dir);
            create_users(&mut db);
            insert_user(&mut db, 1, "alice");

            db.execute("BEGIN").unwrap();
            insert_user(&mut db, 2, "bob");
            db.execute("COMMIT").unwrap();
        }

        // Reopening recovers the last committed, fully synced snapshot.
        let mut db = open_db(&dir);
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(2, "bob")]);
        assert!(!db.in_transaction());
        assert!(!db.is_faulted());

        // Recovery also resumes txn allocation: writes continue without gaps.
        insert_user(&mut db, 3, "carol");
        drop(db);

        let mut db = open_db(&dir);
        assert_eq!(
            select_all(&mut db).rows,
            vec![row(1, "alice"), row(2, "bob"), row(3, "carol")]
        );
    }

    #[test]
    fn engine_txn_script_is_batch_parsed_and_stops_at_first_error() {
        let dir = temp_dir("script");
        let mut db = open_db(&dir);

        let err = db
            .execute_script(
                "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT); SELECT broken",
            )
            .unwrap_err();
        assert!(matches!(err, DbError::Syntax(_)));
        // Batch parsing means nothing at all executed.
        assert_eq!(
            db.execute("SELECT * FROM users").unwrap_err(),
            DbError::UnknownTable("users".into())
        );

        // A later runtime error stops the script; earlier statements stay applied.
        let err = db
            .execute_script(
                "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT); \
                 INSERT INTO users VALUES (1, 'alice'); \
                 INSERT INTO users VALUES (1, 'duplicate')",
            )
            .unwrap_err();
        assert_eq!(
            err,
            DbError::PrimaryKeyViolation { table: "users".into(), key: Value::BigInt(1) }
        );
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);
    }

    #[cfg(feature = "failpoints")]
    fn failpoint_child_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("GEEKDB_TEST_DATA_DIR").map(std::path::PathBuf::from)
    }

    #[cfg(feature = "failpoints")]
    fn spawn_failpoint(failpoint: &str, helper: &str, dir: &Path) -> std::process::Output {
        std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(helper)
            .arg("--nocapture")
            .env("GEEKDB_FAILPOINT", failpoint)
            .env("GEEKDB_TEST_DATA_DIR", dir)
            .output()
            .unwrap()
    }

    #[cfg(feature = "failpoints")]
    fn committed_users(dir: &Path) {
        let mut db = Database::open(dir).unwrap();
        create_users(&mut db);
        insert_user(&mut db, 1, "alice");
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_child_commit() {
        let Some(dir) = failpoint_child_dir() else {
            return;
        };
        let mut db = Database::open(&dir).unwrap();
        db.execute("BEGIN").unwrap();
        insert_user(&mut db, 2, "bob");
        db.execute("COMMIT").unwrap();
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_child_sync_error() {
        let Some(dir) = failpoint_child_dir() else {
            return;
        };
        let mut db = Database::open(&dir).unwrap();
        db.execute("BEGIN").unwrap();
        insert_user(&mut db, 2, "bob");

        assert!(matches!(db.execute("COMMIT"), Err(DbError::Io(_))));
        assert!(db.is_faulted());
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);
        assert_eq!(
            db.execute("INSERT INTO users VALUES (3, 'carol')").unwrap_err(),
            DbError::DatabaseFaulted
        );
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_wal_mid_write_recovers_previous_commit() {
        let dir = temp_dir("wal_mid_write");
        committed_users(&dir);

        let output = spawn_failpoint(
            "wal_mid_write",
            "engine::engine_txn::engine_txn_failpoint_child_commit",
            &dir,
        );
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("GEEKDB_FAILPOINT:wal_mid_write"), "{stderr}");

        let mut db = open_db(&dir);
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice")]);
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_after_wal_sync_recovers_committed_transaction() {
        let dir = temp_dir("after_wal_sync");
        committed_users(&dir);

        let output = spawn_failpoint(
            "after_wal_sync",
            "engine::engine_txn::engine_txn_failpoint_child_commit",
            &dir,
        );
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("GEEKDB_FAILPOINT:after_wal_sync"), "{stderr}");

        let mut db = open_db(&dir);
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(2, "bob")]);
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_before_commit_response_recovers_committed_transaction() {
        let dir = temp_dir("before_commit_response");
        committed_users(&dir);

        let output = spawn_failpoint(
            "before_commit_response",
            "engine::engine_txn::engine_txn_failpoint_child_commit",
            &dir,
        );
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("GEEKDB_FAILPOINT:before_commit_response"),
            "{stderr}"
        );

        let mut db = open_db(&dir);
        assert_eq!(select_all(&mut db).rows, vec![row(1, "alice"), row(2, "bob")]);
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn engine_txn_failpoint_wal_sync_error_enters_fault_state() {
        let dir = temp_dir("wal_sync_error");
        committed_users(&dir);

        let output = spawn_failpoint(
            "wal_sync_error",
            "engine::engine_txn::engine_txn_failpoint_child_sync_error",
            &dir,
        );
        assert!(
            output.status.success(),
            "child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("GEEKDB_FAILPOINT:wal_sync_error"),
            "{stderr}"
        );
    }
}
