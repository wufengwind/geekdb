use std::collections::BTreeMap;
use std::ops::Bound;

use serde::{Deserialize, Serialize};

use crate::catalog::Row;
use crate::error::{DbError, Result};
use crate::v1::ast::{BinaryOp as AstBinaryOp, Expr as AstExpr, Statement as AstStatement, UnaryOp as AstUnaryOp};
use crate::v1::btree;
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::keycode::{encode_key, MAX_KEY_LEN};
use crate::v1::pager::{page_checksum, Meta, PageId, PAGE_SIZE};
use crate::v1::stats::ExecStats;
use crate::v1::undo::UndoLog;
use crate::value::{DataType, Value};
use crate::wal::TxnId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableDef {
    pub name: String,
    pub table_id: u64,
    pub columns: Vec<ColumnSpec>,
    pub pk_column: Option<usize>,
    pub row_root: PageId,
    pub next_rowid: i64,
    pub indexes: Vec<IndexDef>,
    pub foreign_keys: Vec<ForeignKeyDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnSpec {
    pub name: String,
    pub data_type: DataType,
    pub nullable: bool,
    pub primary_key: bool,
    pub unique: bool,
    pub check_sql: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexDef {
    pub name: String,
    pub column: usize,
    pub unique: bool,
    pub root: PageId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForeignKeyDef {
    pub column: usize,
    pub parent_table: String,
    pub parent_column: String,
}

/// A row together with the B+Tree key that stores it (primary key or rowid).
#[derive(Debug, Clone, PartialEq)]
pub struct StoredRow {
    pub key: Vec<u8>,
    pub row: Row,
}

pub struct CatalogCache {
    tables: BTreeMap<String, TableDef>,
    index_owners: BTreeMap<String, String>,
    catalog_root: PageId,
    /// Per-table CHECK expressions parsed once at DDL/load time.
    check_exprs: BTreeMap<String, Vec<(String, AstExpr)>>,
}

// ---------------------------------------------------------------------------
// Meta page helpers (pool-resident mirror)
// ---------------------------------------------------------------------------

fn read_meta_pool(pool: &mut BufferPool) -> Result<Meta> {
    pool.fetch(0)?;
    let result = (|| {
        let mut image = [0u8; PAGE_SIZE];
        image.copy_from_slice(pool.read(0)?);
        // release_owner only rewrites page_lsn; the stored checksum may lag
        // until the page is written back, so recompute before decoding.
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        Meta::decode(&image)
    })();
    pool.unpin(0);
    result
}

fn write_meta_pool(
    pool: &mut BufferPool,
    meta: &Meta,
    owner: TxnId,
    undo: &mut UndoLog,
) -> Result<()> {
    pool.fetch(0)?;
    let result = (|| {
        undo.capture(pool, 0, owner)?;
        let (_, prior_lsn) = pool.undo_state(0)?;
        let mut image = [0u8; PAGE_SIZE];
        meta.encode(&mut image);
        image[4..12].copy_from_slice(&prior_lsn.to_le_bytes());
        let checksum = page_checksum(&image);
        image[12..16].copy_from_slice(&checksum.to_le_bytes());
        pool.write(0)?.copy_from_slice(&image);
        Ok(())
    })();
    pool.unpin(0);
    result
}

/// Publish catalog-owned meta fields (root, table-id counter) without
/// discarding allocator fields (total_pages/freelist) that btree/undo may have
/// advanced inside the same transaction. The caller's `Meta` is refreshed.
fn publish_meta(pool: &mut BufferPool, meta: &mut Meta, owner: TxnId, undo: &mut UndoLog) -> Result<()> {
    let mut current = read_meta_pool(pool)?;
    current.catalog_root = meta.catalog_root;
    current.next_table_id = current.next_table_id.max(meta.next_table_id);
    current.last_checkpoint_lsn = current.last_checkpoint_lsn.max(meta.last_checkpoint_lsn);
    write_meta_pool(pool, &current, owner, undo)?;
    *meta = current;
    Ok(())
}

fn publish_catalog_root(
    pool: &mut BufferPool,
    root: PageId,
    owner: TxnId,
    undo: &mut UndoLog,
) -> Result<()> {
    if root == 0 {
        return Ok(());
    }
    let mut current = read_meta_pool(pool)?;
    if current.catalog_root != root {
        current.catalog_root = root;
        write_meta_pool(pool, &current, owner, undo)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Encoding helpers
// ---------------------------------------------------------------------------

fn catalog_key(name: &str) -> Vec<u8> {
    encode_key(&[Value::Text(name.to_string())])
}

fn encode_table_def(def: &TableDef) -> Result<Vec<u8>> {
    serde_json::to_vec(def)
        .map_err(|err| DbError::Internal(format!("cannot encode catalog table {}: {err}", def.name)))
}

fn decode_table_def(key: &[u8], value: &[u8]) -> Result<TableDef> {
    let def: TableDef = serde_json::from_slice(value).map_err(|err| {
        DbError::PageCorrupted(format!("catalog entry is not a valid TableDef: {err}"))
    })?;
    if catalog_key(&def.name) != key {
        return Err(DbError::PageCorrupted(
            "catalog key does not match the stored table name".into(),
        ));
    }
    Ok(def)
}

pub(crate) fn decode_row(def: &TableDef, bytes: &[u8]) -> Result<Row> {
    let row: Row = serde_json::from_slice(bytes).map_err(|err| {
        DbError::PageCorrupted(format!("table {}: invalid row blob: {err}", def.name))
    })?;
    if row.len() != def.columns.len() {
        return Err(DbError::PageCorrupted(format!(
            "table {}: row has {} values, schema has {} columns",
            def.name,
            row.len(),
            def.columns.len()
        )));
    }
    Ok(row)
}

fn encode_row(row: &Row) -> Result<Vec<u8>> {
    serde_json::to_vec(row)
        .map_err(|err| DbError::Internal(format!("cannot encode row: {err}")))
}

fn column_index(def: &TableDef, name: &str) -> Option<usize> {
    def.columns.iter().position(|column| column.name == name)
}

fn alloc_row_key(def: &mut TableDef, row: &Row) -> Result<Vec<u8>> {
    let key = match def.pk_column {
        Some(pk) => encode_key(&[row[pk].clone()]),
        None => {
            let rowid = def.next_rowid;
            def.next_rowid = rowid.checked_add(1).ok_or_else(|| {
                DbError::ResourceLimit(format!("table {}: rowid space exhausted", def.name))
            })?;
            encode_key(&[Value::BigInt(rowid)])
        }
    };
    if key.len() > MAX_KEY_LEN {
        return Err(DbError::ResourceLimit(format!(
            "table {}: encoded row key is {} bytes; maximum is {MAX_KEY_LEN}",
            def.name,
            key.len()
        )));
    }
    Ok(key)
}

/// Index entry per `spec/v1/sql.md` §5:
///   unique    : key = encode(value),                 value = row_key
///   non-unique: key = encode(value) ++ row_key,      value = empty
/// A NULL value never produces a unique-index entry.
fn index_entry(index: &IndexDef, row: &Row, row_key: &[u8]) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    let value = &row[index.column];
    if index.unique {
        if value.is_null() {
            return Ok(None);
        }
        let key = encode_key(&[value.clone()]);
        if key.len() > MAX_KEY_LEN {
            return Err(DbError::ResourceLimit(format!(
                "index {}: encoded key is {} bytes; maximum is {MAX_KEY_LEN}",
                index.name,
                key.len()
            )));
        }
        Ok(Some((key, row_key.to_vec())))
    } else {
        let mut key = encode_key(&[value.clone()]);
        key.extend_from_slice(row_key);
        if key.len() > MAX_KEY_LEN {
            return Err(DbError::ResourceLimit(format!(
                "index {}: encoded key is {} bytes; maximum is {MAX_KEY_LEN}",
                index.name,
                key.len()
            )));
        }
        Ok(Some((key, Vec::new())))
    }
}

fn validate_row(
    def: &TableDef,
    row: &Row,
    checks: &[(String, AstExpr)],
) -> Result<()> {
    if row.len() != def.columns.len() {
        return Err(DbError::InvalidOperation(format!(
            "table {} expects {} values, got {}",
            def.name,
            def.columns.len(),
            row.len()
        )));
    }
    for (spec, value) in def.columns.iter().zip(row.iter()) {
        if value.is_null() {
            if !spec.nullable || spec.primary_key {
                return Err(DbError::NotNullViolation {
                    table: def.name.clone(),
                    column: spec.name.clone(),
                });
            }
        } else if value.data_type() != Some(spec.data_type) {
            return Err(DbError::TypeMismatch {
                expected: spec.data_type,
                found: value.data_type().unwrap(),
            });
        }
    }
    validate_check_constraints(def, row, checks)
}

// ---------------------------------------------------------------------------
// CHECK constraints
//
// `ColumnSpec::check_sql` stores the rendered SQL text (frozen contract). It is
// parsed once when the table definition is created and re-parsed on the write
// path; the expression may only reference this table's columns and cannot
// contain parameters/subqueries/aggregates. A row violates the constraint only
// when the expression evaluates to Boolean(false); NULL passes.
// ---------------------------------------------------------------------------

fn parse_check_expr(check_sql: &str) -> Result<AstExpr> {
    let statement = crate::v1::parser::parse(&format!("SELECT 1 FROM __check WHERE {check_sql}"))?;
    match statement {
        AstStatement::Select(select) => select.filter.ok_or_else(|| {
            DbError::Internal(format!("CHECK expression lost its filter: {check_sql}"))
        }),
        _ => Err(DbError::Internal(format!(
            "CHECK expression did not parse as a predicate: {check_sql}"
        ))),
    }
}

fn validate_check_expr(def: &TableDef, expr: &AstExpr) -> Result<()> {
    match expr {
        AstExpr::Literal(_) => Ok(()),
        AstExpr::Column { qualifier, name } => {
            if let Some(qualifier) = qualifier {
                if qualifier != &def.name {
                    return Err(DbError::UnknownColumn(format!("{qualifier}.{name}")));
                }
            }
            if column_index(def, name).is_none() {
                return Err(DbError::UnknownColumn(name.clone()));
            }
            Ok(())
        }
        AstExpr::Param(_) => Err(DbError::Syntax(
            "parameters are not allowed in CHECK constraints".into(),
        )),
        AstExpr::Binary { left, right, .. } => {
            validate_check_expr(def, left)?;
            validate_check_expr(def, right)
        }
        AstExpr::Unary { operand, .. } | AstExpr::IsNull { operand, .. } => {
            validate_check_expr(def, operand)
        }
        AstExpr::InList { operand, list, .. } => {
            validate_check_expr(def, operand)?;
            for item in list {
                validate_check_expr(def, item)?;
            }
            Ok(())
        }
        AstExpr::InSubquery { .. }
        | AstExpr::Exists { .. }
        | AstExpr::ScalarSubquery(_) => Err(DbError::Unsupported(
            "subqueries are not allowed in CHECK constraints".into(),
        )),
        AstExpr::Aggregate { .. } => Err(DbError::Unsupported(
            "aggregates are not allowed in CHECK constraints".into(),
        )),
    }
}

fn validate_check_constraints(
    def: &TableDef,
    row: &Row,
    checks: &[(String, AstExpr)],
) -> Result<()> {
    for spec in &def.columns {
        let Some(check_sql) = &spec.check_sql else {
            continue;
        };
        if let Some((_, expr)) = checks.iter().find(|(text, _)| text == check_sql) {
            apply_check(def, row, check_sql, expr)?;
        } else {
            // Fallback for definitions inserted directly into the read-view
            // cache; the normal DDL/load paths populate `check_exprs`.
            let expr = parse_check_expr(check_sql)?;
            validate_check_expr(def, &expr)?;
            apply_check(def, row, check_sql, &expr)?;
        }
    }
    Ok(())
}

fn apply_check(def: &TableDef, row: &Row, check_sql: &str, expr: &AstExpr) -> Result<()> {
    match eval_check_expr(def, row, expr)? {
        Value::Boolean(false) => Err(DbError::CheckViolation {
            table: def.name.clone(),
            expr: check_sql.to_string(),
        }),
        Value::Boolean(true) | Value::Null => Ok(()),
        other => Err(DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: other
                .data_type()
                .expect("non-NULL CHECK result has a type"),
        }),
    }
}

fn compile_checks(def: &TableDef) -> Result<Vec<(String, AstExpr)>> {
    let mut compiled = Vec::new();
    for spec in &def.columns {
        if let Some(check_sql) = &spec.check_sql {
            let expr = parse_check_expr(check_sql)?;
            validate_check_expr(def, &expr)?;
            compiled.push((check_sql.clone(), expr));
        }
    }
    Ok(compiled)
}

fn eval_check_expr(def: &TableDef, row: &Row, expr: &AstExpr) -> Result<Value> {
    match expr {
        AstExpr::Literal(value) => Ok(value.clone()),
        AstExpr::Column { name, .. } => {
            let index = column_index(def, name)
                .ok_or_else(|| DbError::UnknownColumn(name.clone()))?;
            row.get(index)
                .cloned()
                .ok_or_else(|| DbError::Internal(format!("row has no value for column {name}")))
        }
        AstExpr::Unary {
            op: AstUnaryOp::Not,
            operand,
        } => match check_logical_operand(eval_check_expr(def, row, operand)?)? {
            Some(value) => Ok(Value::Boolean(!value)),
            None => Ok(Value::Null),
        },
        AstExpr::Unary {
            op: AstUnaryOp::Neg,
            operand,
        } => match eval_check_expr(def, row, operand)? {
            Value::Null => Ok(Value::Null),
            Value::BigInt(value) => value
                .checked_neg()
                .map(Value::BigInt)
                .ok_or_else(|| DbError::NumericOverflow("negation overflow".into())),
            other => Err(DbError::TypeMismatch {
                expected: DataType::BigInt,
                found: other.data_type().expect("non-NULL value has a type"),
            }),
        },
        AstExpr::IsNull { operand, negated } => {
            let is_null = eval_check_expr(def, row, operand)?.is_null();
            Ok(Value::Boolean(if *negated { !is_null } else { is_null }))
        }
        AstExpr::Binary { op, left, right } => {
            if matches!(op, AstBinaryOp::And | AstBinaryOp::Or) {
                let left = check_logical_operand(eval_check_expr(def, row, left)?)?;
                let right = check_logical_operand(eval_check_expr(def, row, right)?)?;
                return match op {
                    AstBinaryOp::And => match (left, right) {
                        (Some(false), _) | (_, Some(false)) => Ok(Value::Boolean(false)),
                        (Some(true), Some(true)) => Ok(Value::Boolean(true)),
                        _ => Ok(Value::Null),
                    },
                    AstBinaryOp::Or => match (left, right) {
                        (Some(true), _) | (_, Some(true)) => Ok(Value::Boolean(true)),
                        (Some(false), Some(false)) => Ok(Value::Boolean(false)),
                        _ => Ok(Value::Null),
                    },
                    _ => unreachable!(),
                };
            }
            let left = eval_check_expr(def, row, left)?;
            let right = eval_check_expr(def, row, right)?;
            check_binary(*op, left, right)
        }
        AstExpr::InList {
            operand,
            list,
            negated,
        } => {
            let operand = eval_check_expr(def, row, operand)?;
            if operand.is_null() {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for item in list {
                let item = eval_check_expr(def, row, item)?;
                if item.is_null() {
                    saw_null = true;
                    continue;
                }
                if check_binary(AstBinaryOp::Eq, operand.clone(), item)? == Value::Boolean(true) {
                    return Ok(Value::Boolean(!*negated));
                }
            }
            if saw_null {
                Ok(Value::Null)
            } else {
                Ok(Value::Boolean(*negated))
            }
        }
        AstExpr::Param(_)
        | AstExpr::InSubquery { .. }
        | AstExpr::Exists { .. }
        | AstExpr::ScalarSubquery(_)
        | AstExpr::Aggregate { .. } => Err(DbError::Internal(
            "unbound expression reached CHECK evaluation".into(),
        )),
    }
}

fn check_logical_operand(value: Value) -> Result<Option<bool>> {
    match value {
        Value::Boolean(value) => Ok(Some(value)),
        Value::Null => Ok(None),
        other => Err(DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: other.data_type().expect("non-NULL value has a type"),
        }),
    }
}

fn check_binary(op: AstBinaryOp, left: Value, right: Value) -> Result<Value> {
    if matches!(
        op,
        AstBinaryOp::Add | AstBinaryOp::Sub | AstBinaryOp::Mul | AstBinaryOp::Div | AstBinaryOp::Mod
    ) {
        if left.is_null() || right.is_null() {
            return Ok(Value::Null);
        }
        let (left, right) = match (left, right) {
            (Value::BigInt(left), Value::BigInt(right)) => (left, right),
            (left, right) => {
                let found = if !matches!(left, Value::BigInt(_)) {
                    left.data_type().expect("non-NULL value has a type")
                } else {
                    right.data_type().expect("non-NULL value has a type")
                };
                return Err(DbError::TypeMismatch {
                    expected: DataType::BigInt,
                    found,
                });
            }
        };
        let result = match op {
            AstBinaryOp::Add => left.checked_add(right),
            AstBinaryOp::Sub => left.checked_sub(right),
            AstBinaryOp::Mul => left.checked_mul(right),
            AstBinaryOp::Div => {
                if right == 0 {
                    return Err(DbError::DivisionByZero);
                }
                left.checked_div(right)
            }
            AstBinaryOp::Mod => {
                if right == 0 {
                    return Err(DbError::DivisionByZero);
                }
                left.checked_rem(right)
            }
            _ => unreachable!(),
        };
        return result
            .map(Value::BigInt)
            .ok_or_else(|| DbError::NumericOverflow("arithmetic overflow".into()));
    }
    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }
    let expected = left.data_type().expect("non-NULL value has a type");
    let found = right.data_type().expect("non-NULL value has a type");
    if expected != found {
        return Err(DbError::TypeMismatch { expected, found });
    }
    match op {
        AstBinaryOp::Eq => Ok(Value::Boolean(left == right)),
        AstBinaryOp::Ne => Ok(Value::Boolean(left != right)),
        AstBinaryOp::Lt | AstBinaryOp::Le | AstBinaryOp::Gt | AstBinaryOp::Ge => {
            let ordering = match (&left, &right) {
                (Value::BigInt(left), Value::BigInt(right)) => left.cmp(right),
                (Value::Text(left), Value::Text(right)) => left.cmp(right),
                (Value::Boolean(_), Value::Boolean(_)) => {
                    return Err(DbError::InvalidOperation(
                        "ordered comparison is not supported for BOOLEAN".into(),
                    ));
                }
                _ => {
                    return Err(DbError::Internal(
                        "comparison operands have inconsistent types".into(),
                    ));
                }
            };
            Ok(Value::Boolean(match op {
                AstBinaryOp::Lt => ordering.is_lt(),
                AstBinaryOp::Le => ordering.is_le(),
                AstBinaryOp::Gt => ordering.is_gt(),
                AstBinaryOp::Ge => ordering.is_ge(),
                _ => unreachable!(),
            }))
        }
        AstBinaryOp::Add
        | AstBinaryOp::Sub
        | AstBinaryOp::Mul
        | AstBinaryOp::Div
        | AstBinaryOp::Mod => unreachable!("arithmetic handled above"),
        AstBinaryOp::And | AstBinaryOp::Or => Err(DbError::Internal(
            "logical operator passed to arithmetic/comparison".into(),
        )),
    }
}

fn scan_table_rows(
    pool: &mut BufferPool,
    def: &TableDef,
    stats: &mut ExecStats,
) -> Result<Vec<StoredRow>> {
    let entries = btree::scan_range(
        pool,
        def.row_root,
        Bound::Unbounded,
        Bound::Unbounded,
        stats,
    )?;
    entries
        .into_iter()
        .map(|(key, value)| {
            let row = decode_row(def, &value)?;
            Ok(StoredRow { key, row })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Constraint helpers (UNIQUE / FK)
// ---------------------------------------------------------------------------

fn check_unique(
    pool: &mut BufferPool,
    def: &TableDef,
    row: &Row,
    row_key: &[u8],
    exclude_row_key: Option<&[u8]>,
    stats: &mut ExecStats,
) -> Result<()> {
    for index in &def.indexes {
        if !index.unique {
            continue;
        }
        let Some((key, _)) = index_entry(index, row, row_key)? else {
            continue;
        };
        if let Some(existing) = btree::search(pool, index.root, &key, stats)? {
            let owned_by_self = exclude_row_key.is_some_and(|old| existing == old);
            if !owned_by_self {
                return Err(DbError::UniqueViolation {
                    table: def.name.clone(),
                    index: index.name.clone(),
                    key: row[index.column].clone(),
                });
            }
        }
    }
    Ok(())
}

/// Check every outgoing FK of `row` against the current parent tables.
///
/// A self-referential FK whose value equals this row's own parent-column value
/// is accepted: after the write the row itself is the parent (contract allows
/// self references).
fn check_foreign_keys(
    pool: &mut BufferPool,
    tables: &BTreeMap<String, TableDef>,
    def: &TableDef,
    row: &Row,
    stats: &mut ExecStats,
) -> Result<()> {
    for fk in &def.foreign_keys {
        let value = &row[fk.column];
        if value.is_null() {
            continue;
        }
        let parent = if fk.parent_table == def.name {
            def
        } else {
            match tables.get(&fk.parent_table) {
                Some(parent) => parent,
                None => {
                    return Err(DbError::ForeignKeyViolation {
                        table: def.name.clone(),
                        column: def.columns[fk.column].name.clone(),
                        parent: format!("{}.{}", fk.parent_table, fk.parent_column),
                    });
                }
            }
        };
        let Some(parent_idx) = column_index(parent, &fk.parent_column) else {
            return Err(DbError::InvalidSchema(format!(
                "foreign key parent column {}.{} does not exist",
                fk.parent_table, fk.parent_column
            )));
        };

        let found = if parent.pk_column == Some(parent_idx) {
            btree::search(pool, parent.row_root, &encode_key(&[value.clone()]), stats)?.is_some()
        } else {
            let index = parent
                .indexes
                .iter()
                .find(|index| index.column == parent_idx && index.unique)
                .ok_or_else(|| {
                    DbError::InvalidSchema(format!(
                        "foreign key parent column {}.{} is not PRIMARY KEY or UNIQUE",
                        fk.parent_table, fk.parent_column
                    ))
                })?;
            btree::search(pool, index.root, &encode_key(&[value.clone()]), stats)?.is_some()
        };
        if found {
            continue;
        }
        let self_reference =
            fk.parent_table == def.name && row.get(parent_idx).is_some_and(|own| own == value);
        if self_reference {
            continue;
        }
        return Err(DbError::ForeignKeyViolation {
            table: def.name.clone(),
            column: def.columns[fk.column].name.clone(),
            parent: format!("{}.{}", fk.parent_table, fk.parent_column),
        });
    }
    Ok(())
}

/// RESTRICT check for delete (`new_row = None`) and for an update whose
/// parent-side values change. `old_key` identifies the row being modified so a
/// self-referential row does not block itself.
fn check_referencing_rows(
    pool: &mut BufferPool,
    tables: &BTreeMap<String, TableDef>,
    parent: &TableDef,
    old_row: &Row,
    new_row: Option<&Row>,
    old_key: &[u8],
    stats: &mut ExecStats,
) -> Result<()> {
    for child in tables.values() {
        for fk in &child.foreign_keys {
            if fk.parent_table != parent.name {
                continue;
            }
            let Some(parent_idx) = column_index(parent, &fk.parent_column) else {
                return Err(DbError::InvalidSchema(format!(
                    "foreign key parent column {}.{} does not exist",
                    fk.parent_table, fk.parent_column
                )));
            };
            let old_value = &old_row[parent_idx];
            if old_value.is_null() {
                continue;
            }
            let unchanged = new_row.is_some_and(|row| &row[parent_idx] == old_value);
            if unchanged {
                continue;
            }
            btree::visit_range(
                pool,
                child.row_root,
                Bound::Unbounded,
                Bound::Unbounded,
                stats,
                |_, _, key, value| {
                    let stored = StoredRow { key, row: decode_row(child, &value)? };
                    if child.name == parent.name && stored.key.as_slice() == old_key {
                        // The modified row's own reference is exempt only when the
                        // row disappears (DELETE) or its foreign-key value moves
                        // off `old_value`. If the row survives with this FK still
                        // equal to `old_value`, it is itself a referencing child
                        // of the key being removed and must block the write.
                        let leaves_old_value = match new_row {
                            None => true,
                            Some(row) => row.get(fk.column) != Some(old_value),
                        };
                        if leaves_old_value {
                            return Ok(());
                        }
                    }
                    if stored.row.get(fk.column) == Some(old_value) {
                        return Err(DbError::ForeignKeyViolation {
                            table: child.name.clone(),
                            column: child.columns[fk.column].name.clone(),
                            parent: format!("{}.{}", parent.name, fk.parent_column),
                        });
                    }
                    Ok(())
                },
            )?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// CatalogCache
// ---------------------------------------------------------------------------

impl CatalogCache {
    /// Empty catalog. The on-disk read surface (`load`) and the DDL write
    /// primitives below remain owned by task B1; this constructor plus
    /// `insert_table` provide the schema-only read view that `binder::bind`
    /// needs to resolve names/types (B3). It carries no row data, so binding
    /// never depends on whether a table is populated.
    pub fn new() -> CatalogCache {
        CatalogCache {
            tables: BTreeMap::new(),
            index_owners: BTreeMap::new(),
            catalog_root: 0,
            check_exprs: BTreeMap::new(),
        }
    }

    /// Register a table (and the names of its indexes) in the read view.
    pub fn insert_table(&mut self, def: TableDef) {
        for index in &def.indexes {
            self.index_owners.insert(index.name.clone(), def.name.clone());
        }
        self.tables.insert(def.name.clone(), def);
    }

    /// Index name -> owning table name (contract: index names are unique DB-wide).
    pub fn index_owner(&self, index_name: &str) -> Option<&str> {
        self.index_owners.get(index_name).map(|s| s.as_str())
    }

    pub fn catalog_root(&self) -> PageId {
        self.catalog_root
    }

    /// Scan the catalog B+Tree and rebuild the in-memory schema cache.
    ///
    /// The catalog lives in the same page store as user rows (keys are
    /// `encode_key([Text(table_name)])`, values are `serde_json(TableDef)`),
    /// so a table's rows, secondary indexes and schema share one engine and one
    /// WAL stream.
    pub fn load(pool: &SharedPool, catalog_root: PageId) -> Result<CatalogCache> {
        let mut cache = CatalogCache::new();
        cache.catalog_root = catalog_root;
        if catalog_root == 0 {
            return Ok(cache);
        }

        let mut stats = ExecStats::default();
        let entries = {
            let mut guard = pool
                .lock()
                .map_err(|_| DbError::Internal("buffer pool mutex is poisoned".into()))?;
            btree::scan_range(
                &mut guard,
                catalog_root,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut stats,
            )?
        };

        Self::populate_from_entries(&mut cache, entries)?;
        Ok(cache)
    }

    /// Rebuild the in-memory schema cache from the catalog tree currently
    /// resident in `pool`. Used on the statement-rollback path after
    /// [`UndoLog::rollback_statement`] has restored every captured page: the
    /// restored tree is the statement pre-image, so reloading it repairs any
    /// cached `row_root`/index-root/`next_rowid` values that were published
    /// mid-statement before a later row failed.
    pub fn reload(&mut self, pool: &mut BufferPool) -> Result<()> {
        let meta = read_meta_pool(pool)?;
        let catalog_root = meta.catalog_root;
        let mut rebuilt = CatalogCache::new();
        rebuilt.catalog_root = catalog_root;
        if catalog_root != 0 {
            let mut stats = ExecStats::default();
            let entries = btree::scan_range(
                pool,
                catalog_root,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut stats,
            )?;
            Self::populate_from_entries(&mut rebuilt, entries)?;
        }
        *self = rebuilt;
        Ok(())
    }

    pub fn rollback_statement(
        &mut self,
        pool: &mut BufferPool,
        undo: &mut UndoLog,
    ) -> Result<()> {
        undo.rollback_statement(pool)?;
        self.reload(pool)
    }

    fn populate_from_entries(
        cache: &mut CatalogCache,
        entries: Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<()> {
        let mut table_ids = BTreeMap::new();
        for (key, value) in entries {
            let def = decode_table_def(&key, &value)?;
            if cache.tables.contains_key(&def.name) {
                return Err(DbError::PageCorrupted(format!(
                    "duplicate catalog entry for table {}",
                    def.name
                )));
            }
            if let Some(previous) = table_ids.insert(def.table_id, def.name.clone()) {
                return Err(DbError::PageCorrupted(format!(
                    "tables {} and {} share table_id {}",
                    previous, def.name, def.table_id
                )));
            }
            let mut names = std::collections::BTreeSet::new();
            for index in &def.indexes {
                if !names.insert(index.name.clone()) {
                    return Err(DbError::PageCorrupted(format!(
                        "table {} has duplicate index name {} in catalog",
                        def.name, index.name
                    )));
                }
                if cache.index_owners.contains_key(&index.name) {
                    return Err(DbError::PageCorrupted(format!(
                        "duplicate index name {} in catalog",
                        index.name
                    )));
                }
            }
            let checks = compile_checks(&def)?;
            let table_name = def.name.clone();
            cache.insert_table(def);
            cache.check_exprs.insert(table_name, checks);
        }
        for def in cache.tables.values() {
            validate_table_def(&cache.tables, def)?;
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&TableDef> {
        self.tables.get(name)
    }

    pub fn tables(&self) -> Vec<&TableDef> {
        self.tables.values().collect()
    }

    fn cache_def(&mut self, def: TableDef) {
        let name = def.name.clone();
        self.index_owners.retain(|_, owner| owner != &name);
        for index in &def.indexes {
            self.index_owners.insert(index.name.clone(), name.clone());
        }
        self.tables.insert(name, def);
    }

    fn insert_catalog_entry(
        pool: &mut BufferPool,
        root: &mut PageId,
        def: &TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
        stats: &mut ExecStats,
    ) -> Result<()> {
        let key = catalog_key(&def.name);
        let value = encode_table_def(def)?;
        btree::insert(pool, root, &key, &value, owner, undo, stats)
    }

    fn persist_def(
        &mut self,
        pool: &mut BufferPool,
        def: TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
        stats: &mut ExecStats,
    ) -> Result<()> {
        let mut root = self.catalog_root;
        Self::insert_catalog_entry(pool, &mut root, &def, owner, undo, stats)?;
        self.catalog_root = root;
        publish_catalog_root(pool, root, owner, undo)?;
        self.cache_def(def);
        Ok(())
    }

    fn persist_def_with_meta(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        def: TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
        stats: &mut ExecStats,
    ) -> Result<()> {
        let mut root = self.catalog_root;
        Self::insert_catalog_entry(pool, &mut root, &def, owner, undo, stats)?;
        self.catalog_root = root;
        meta.catalog_root = root;
        publish_meta(pool, meta, owner, undo)?;
        self.cache_def(def);
        Ok(())
    }

    fn persist_def_if_changed(
        &mut self,
        pool: &mut BufferPool,
        old: &TableDef,
        def: TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
        stats: &mut ExecStats,
    ) -> Result<()> {
        if def == *old {
            return Ok(());
        }
        self.persist_def(pool, def, owner, undo, stats)
    }

    pub fn create_table(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        def: TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        if self.tables.contains_key(&def.name) {
            return Err(DbError::TableAlreadyExists(def.name));
        }

        *meta = read_meta_pool(pool)?;
        let mut def = def;
        def.table_id = meta.next_table_id;
        def.next_rowid = 1;

        validate_table_def(&self.tables, &def)?;
        self.validate_index_names(&def)?;
        let compiled_checks = compile_checks(&def)?;
        add_implicit_unique_indexes(&self.index_owners, &mut def)?;
        validate_table_def(&self.tables, &def)?;

        let mut stats = ExecStats::default();
        def.row_root = btree::create_root(pool, owner, undo, &mut stats)?;
        for index in &mut def.indexes {
            index.root = btree::create_root(pool, owner, undo, &mut stats)?;
        }

        meta.next_table_id = def
            .table_id
            .checked_add(1)
            .ok_or_else(|| DbError::ResourceLimit("table id space exhausted".into()))?;
        let table_name = def.name.clone();
        self.persist_def_with_meta(pool, meta, def, owner, undo, &mut stats)?;
        self.check_exprs.insert(table_name, compiled_checks);
        Ok(())
    }

    pub fn drop_table(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        name: &str,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        let def = self
            .tables
            .get(name)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(name.to_string()))?;

        // Any other table whose FK names this table as parent blocks the drop.
        for child in self.tables.values() {
            if child.name == def.name {
                continue;
            }
            for fk in &child.foreign_keys {
                if fk.parent_table == def.name {
                    return Err(DbError::ForeignKeyViolation {
                        table: child.name.clone(),
                        column: child.columns[fk.column].name.clone(),
                        parent: format!("{}.{}", def.name, fk.parent_column),
                    });
                }
            }
        }

        *meta = read_meta_pool(pool)?;
        let mut stats = ExecStats::default();
        btree::free_tree(pool, def.row_root, owner, undo, &mut stats)?;
        for index in &def.indexes {
            btree::free_tree(pool, index.root, owner, undo, &mut stats)?;
        }

        let mut root = self.catalog_root;
        btree::delete(
            pool,
            &mut root,
            &catalog_key(&def.name),
            owner,
            undo,
            &mut stats,
        )?;
        self.catalog_root = root;
        meta.catalog_root = root;
        publish_meta(pool, meta, owner, undo)?;

        self.tables.remove(&def.name);
        self.index_owners.retain(|_, owner| owner != &def.name);
        self.check_exprs.remove(&def.name);
        Ok(())
    }

    pub fn create_index(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        name: &str,
        table: &str,
        column: usize,
        unique: bool,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        let mut def = self
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        if self.index_owners.contains_key(name) || def.indexes.iter().any(|index| index.name == name)
        {
            return Err(DbError::IndexAlreadyExists(name.to_string()));
        }
        if column >= def.columns.len() {
            return Err(DbError::UnknownColumn(format!("{table}.{column}")));
        }

        *meta = read_meta_pool(pool)?;
        let mut stats = ExecStats::default();
        let mut index = IndexDef {
            name: name.to_string(),
            column,
            unique,
            root: btree::create_root(pool, owner, undo, &mut stats)?,
        };

        btree::visit_range(
            pool,
            def.row_root,
            Bound::Unbounded,
            Bound::Unbounded,
            &mut stats,
            |pool, stats, row_key, row_value| {
                let row = decode_row(&def, &row_value)?;
                let Some((key, value)) = index_entry(&index, &row, &row_key)? else {
                    return Ok(());
                };
                if unique && btree::search(pool, index.root, &key, stats)?.is_some() {
                    return Err(DbError::UniqueViolation {
                        table: def.name.clone(),
                        index: index.name.clone(),
                        key: row[column].clone(),
                    });
                }
                btree::insert(pool, &mut index.root, &key, &value, owner, undo, stats)
            },
        )?;

        def.indexes.push(index);
        self.persist_def_with_meta(pool, meta, def, owner, undo, &mut stats)
    }

    pub fn drop_index(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        name: &str,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        let table_name = self
            .index_owners
            .get(name)
            .cloned()
            .ok_or_else(|| DbError::UnknownIndex(name.to_string()))?;
        let mut def = self.tables.get(&table_name).cloned().ok_or_else(|| {
            DbError::Internal(format!("index {name} points at unknown table {table_name}"))
        })?;
        let position = def
            .indexes
            .iter()
            .position(|index| index.name == name)
            .ok_or_else(|| DbError::UnknownIndex(name.to_string()))?;

        // A unique index may be the only physical support for a foreign key
        // that references this column (the write path looks the index up, not
        // just ColumnSpec.unique). Dropping it would leave a catalog that
        // passes DDL validation but fails every future child row write, so the
        // drop is rejected symmetrically with DROP TABLE.
        let index = &def.indexes[position];
        if index.unique {
            let parent_column = def
                .columns
                .get(index.column)
                .ok_or_else(|| DbError::InvalidSchema(format!(
                    "index {} names column {} but table {} has {} columns",
                    index.name,
                    index.column,
                    def.name,
                    def.columns.len()
                )))?;
            let still_unique = def.pk_column == Some(index.column)
                || def.indexes.iter().enumerate().any(|(idx, other)| {
                    idx != position && other.column == index.column && other.unique
                });
            if !still_unique {
                for child in self.tables.values() {
                    for fk in &child.foreign_keys {
                        if fk.parent_table == table_name
                            && fk.parent_column.as_str() == parent_column.name.as_str()
                        {
                            return Err(DbError::ForeignKeyViolation {
                                table: child.name.clone(),
                                column: child.columns[fk.column].name.clone(),
                                parent: format!("{table_name}.{}", parent_column.name),
                            });
                        }
                    }
                }

                // A UNIQUE column constraint is physically enforced through
                // `check_unique`, which only walks `def.indexes`. Dropping the
                // last unique index on a column that declares UNIQUE would
                // silently disable the constraint while the persisted schema
                // still claims it, so reject the drop instead of leaving the
                // catalog inconsistent.
                if def.columns[index.column].unique {
                    return Err(DbError::InvalidOperation(format!(
                        "cannot drop index {name}: it backs the UNIQUE constraint on {table_name}.{}",
                        parent_column.name
                    )));
                }
            }
        }

        *meta = read_meta_pool(pool)?;
        let mut stats = ExecStats::default();
        let index = def.indexes.remove(position);
        btree::free_tree(pool, index.root, owner, undo, &mut stats)?;
        self.persist_def_with_meta(pool, meta, def, owner, undo, &mut stats)
    }

    pub fn persist_table(
        &mut self,
        pool: &mut BufferPool,
        meta: &mut Meta,
        def: &TableDef,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<()> {
        let checks = compile_checks(def)?;
        let name = def.name.clone();
        *meta = read_meta_pool(pool)?;
        let mut stats = ExecStats::default();
        self.persist_def_with_meta(pool, meta, def.clone(), owner, undo, &mut stats)?;
        self.check_exprs.insert(name, checks);
        Ok(())
    }

    // -- row storage -------------------------------------------------------

    /// Insert one row, maintaining the primary-key tree and every secondary
    /// index. Returns the row key actually used (rowid key for tables without a
    /// primary key).
    pub fn insert_row(
        &mut self,
        pool: &mut BufferPool,
        table: &str,
        row: Row,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<Vec<u8>> {
        let old = self
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let checks = self.check_exprs.get(table).map(Vec::as_slice).unwrap_or(&[]);
        validate_row(&old, &row, checks)?;
        let mut stats = ExecStats::default();
        let mut def = old.clone();
        let key = alloc_row_key(&mut def, &row)?;

        if old.pk_column.is_some()
            && btree::search(pool, old.row_root, &key, &mut stats)?.is_some()
        {
            return Err(DbError::PrimaryKeyViolation {
                table: old.name.clone(),
                key: row[old.pk_column.unwrap()].clone(),
            });
        }
        check_unique(pool, &old, &row, &key, None, &mut stats)?;
        check_foreign_keys(pool, &self.tables, &old, &row, &mut stats)?;

        let value = encode_row(&row)?;
        btree::insert(pool, &mut def.row_root, &key, &value, owner, undo, &mut stats)?;
        for index in &mut def.indexes {
            if let Some((index_key, index_value)) = index_entry(index, &row, &key)? {
                btree::insert(
                    pool,
                    &mut index.root,
                    &index_key,
                    &index_value,
                    owner,
                    undo,
                    &mut stats,
                )?;
            }
        }
        self.persist_def_if_changed(pool, &old, def, owner, undo, &mut stats)?;
        Ok(key)
    }

    /// Replace the row stored under `old_key`. A primary-key update changes the
    /// row key and rewrites every secondary index entry; a rowid table keeps the
    /// original key. Returns the (possibly new) row key.
    pub fn update_row(
        &mut self,
        pool: &mut BufferPool,
        table: &str,
        old_key: &[u8],
        row: Row,
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<Vec<u8>> {
        let old = self
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let checks = self.check_exprs.get(table).map(Vec::as_slice).unwrap_or(&[]);
        validate_row(&old, &row, checks)?;
        let mut stats = ExecStats::default();
        let old_value = btree::search(pool, old.row_root, old_key, &mut stats)?
            .ok_or_else(|| DbError::InvalidOperation(format!("table {table}: row not found")))?;
        let old_row = decode_row(&old, &old_value)?;

        let mut def = old.clone();
        let new_key = match old.pk_column {
            Some(pk) => encode_key(&[row[pk].clone()]),
            None => old_key.to_vec(),
        };
        if new_key.len() > MAX_KEY_LEN {
            return Err(DbError::ResourceLimit(format!(
                "table {table}: encoded row key is {} bytes; maximum is {MAX_KEY_LEN}",
                new_key.len()
            )));
        }
        if new_key != old_key
            && btree::search(pool, old.row_root, &new_key, &mut stats)?.is_some()
        {
            return Err(DbError::PrimaryKeyViolation {
                table: old.name.clone(),
                key: row[old.pk_column.unwrap()].clone(),
            });
        }
        check_unique(pool, &old, &row, &new_key, Some(old_key), &mut stats)?;
        check_referencing_rows(
            pool,
            &self.tables,
            &old,
            &old_row,
            Some(&row),
            old_key,
            &mut stats,
        )?;
        check_foreign_keys(pool, &self.tables, &old, &row, &mut stats)?;

        for index in &mut def.indexes {
            if let Some((index_key, _)) = index_entry(index, &old_row, old_key)? {
                btree::delete(pool, &mut index.root, &index_key, owner, undo, &mut stats)?;
            }
        }
        if new_key != old_key {
            btree::delete(pool, &mut def.row_root, old_key, owner, undo, &mut stats)?;
        }
        let value = encode_row(&row)?;
        btree::insert(
            pool,
            &mut def.row_root,
            &new_key,
            &value,
            owner,
            undo,
            &mut stats,
        )?;
        for index in &mut def.indexes {
            if let Some((index_key, index_value)) = index_entry(index, &row, &new_key)? {
                btree::insert(
                    pool,
                    &mut index.root,
                    &index_key,
                    &index_value,
                    owner,
                    undo,
                    &mut stats,
                )?;
            }
        }
        self.persist_def_if_changed(pool, &old, def, owner, undo, &mut stats)?;
        Ok(new_key)
    }

    /// Delete one row and every secondary-index entry pointing at it.
    pub fn delete_row(
        &mut self,
        pool: &mut BufferPool,
        table: &str,
        key: &[u8],
        owner: TxnId,
        undo: &mut UndoLog,
    ) -> Result<bool> {
        let old = self
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let mut stats = ExecStats::default();
        let Some(value) = btree::search(pool, old.row_root, key, &mut stats)? else {
            return Ok(false);
        };
        let row = decode_row(&old, &value)?;
        check_referencing_rows(pool, &self.tables, &old, &row, None, key, &mut stats)?;

        let mut def = old.clone();
        for index in &mut def.indexes {
            if let Some((index_key, _)) = index_entry(index, &row, key)? {
                btree::delete(pool, &mut index.root, &index_key, owner, undo, &mut stats)?;
            }
        }
        btree::delete(pool, &mut def.row_root, key, owner, undo, &mut stats)?;
        self.persist_def_if_changed(pool, &old, def, owner, undo, &mut stats)?;
        Ok(true)
    }

    pub fn lookup_row(
        &self,
        pool: &mut BufferPool,
        table: &str,
        key: &[u8],
        stats: &mut ExecStats,
    ) -> Result<Option<Row>> {
        let def = self
            .tables
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        match btree::search(pool, def.row_root, key, stats)? {
            Some(value) => Ok(Some(decode_row(def, &value)?)),
            None => Ok(None),
        }
    }

    pub fn scan_rows(
        &self,
        pool: &mut BufferPool,
        table: &str,
        stats: &mut ExecStats,
    ) -> Result<Vec<StoredRow>> {
        let def = self
            .tables
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        scan_table_rows(pool, def, stats)
    }

    /// Raw index entries in key order, for range/prefix scans and tests.
    pub fn scan_index(
        &self,
        pool: &mut BufferPool,
        index_name: &str,
        stats: &mut ExecStats,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let table_name = self
            .index_owners
            .get(index_name)
            .ok_or_else(|| DbError::UnknownIndex(index_name.to_string()))?;
        let def = self
            .tables
            .get(table_name)
            .ok_or_else(|| DbError::UnknownIndex(index_name.to_string()))?;
        let index = def
            .indexes
            .iter()
            .find(|index| index.name == index_name)
            .ok_or_else(|| DbError::UnknownIndex(index_name.to_string()))?;
        btree::scan_range(
            pool,
            index.root,
            Bound::Unbounded,
            Bound::Unbounded,
            stats,
        )
    }

    fn validate_index_names(&self, def: &TableDef) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for index in &def.indexes {
            if self.index_owners.contains_key(&index.name) || !seen.insert(index.name.clone()) {
                return Err(DbError::IndexAlreadyExists(index.name.clone()));
            }
        }
        Ok(())
    }
}

impl Default for CatalogCache {
    fn default() -> Self {
        CatalogCache::new()
    }
}

fn validate_table_def(tables: &BTreeMap<String, TableDef>, def: &TableDef) -> Result<()> {
    if def.columns.is_empty() {
        return Err(DbError::InvalidSchema(format!(
            "table {} must have at least one column",
            def.name
        )));
    }
    let mut names = std::collections::BTreeSet::new();
    let mut primary_keys = 0usize;
    for column in &def.columns {
        if !names.insert(column.name.clone()) {
            return Err(DbError::InvalidSchema(format!(
                "table {} has duplicate column {}",
                def.name, column.name
            )));
        }
        if column.primary_key {
            primary_keys += 1;
        }
    }
    if primary_keys > 1 {
        return Err(DbError::InvalidSchema(format!(
            "table {} has more than one primary key column",
            def.name
        )));
    }
    if let Some(pk) = def.pk_column {
        let column = def.columns.get(pk).ok_or_else(|| {
            DbError::InvalidSchema(format!("table {} primary key index {pk} is out of range", def.name))
        })?;
        if !column.primary_key {
            return Err(DbError::InvalidSchema(format!(
                "table {} pk_column does not name a PRIMARY KEY column",
                def.name
            )));
        }
    }

    for index in &def.indexes {
        if index.column >= def.columns.len() {
            return Err(DbError::InvalidSchema(format!(
                "index {} names column {} but table {} has {} columns",
                index.name,
                index.column,
                def.name,
                def.columns.len()
            )));
        }
    }

    for fk in &def.foreign_keys {
        let child = def.columns.get(fk.column).ok_or_else(|| {
            DbError::InvalidSchema(format!(
                "table {} foreign key column {} is out of range",
                def.name, fk.column
            ))
        })?;
        let parent = if fk.parent_table == def.name {
            def
        } else {
            tables.get(&fk.parent_table).ok_or_else(|| {
                DbError::InvalidSchema(format!(
                    "foreign key parent table {} does not exist",
                    fk.parent_table
                ))
            })?
        };
        let parent_idx = column_index(parent, &fk.parent_column).ok_or_else(|| {
            DbError::InvalidSchema(format!(
                "foreign key parent column {}.{} does not exist",
                fk.parent_table, fk.parent_column
            ))
        })?;
        let unique = parent.pk_column == Some(parent_idx)
            || parent.columns[parent_idx].unique
            || parent
                .indexes
                .iter()
                .any(|index| index.column == parent_idx && index.unique);
        if !unique {
            return Err(DbError::InvalidSchema(format!(
                "foreign key parent column {}.{} is not PRIMARY KEY or UNIQUE",
                fk.parent_table, fk.parent_column
            )));
        }
        if parent.columns[parent_idx].data_type != child.data_type {
            return Err(DbError::InvalidSchema(format!(
                "foreign key {}.{} has type {} but parent {}.{} has type {}",
                def.name,
                child.name,
                child.data_type,
                fk.parent_table,
                fk.parent_column,
                parent.columns[parent_idx].data_type
            )));
        }
    }
    Ok(())
}

fn add_implicit_unique_indexes(
    existing_owners: &BTreeMap<String, String>,
    def: &mut TableDef,
) -> Result<()> {
    let mut additions = Vec::new();
    for (column_idx, spec) in def.columns.iter().enumerate() {
        if !spec.unique || spec.primary_key {
            continue;
        }
        if def
            .indexes
            .iter()
            .any(|index| index.column == column_idx && index.unique)
        {
            continue;
        }
        let base = format!("{}_{}_unique", def.name, spec.name);
        let mut candidate = base.clone();
        let mut suffix = 1u32;
        while existing_owners.contains_key(&candidate)
            || def.indexes.iter().any(|index| index.name == candidate)
            || additions.iter().any(|index: &IndexDef| index.name == candidate)
        {
            candidate = format!("{base}_{suffix}");
            suffix = suffix.checked_add(1).ok_or_else(|| {
                DbError::ResourceLimit("cannot allocate an implicit unique index name".into())
            })?;
        }
        additions.push(IndexDef {
            name: candidate,
            column: column_idx,
            unique: true,
            root: 0,
        });
    }
    def.indexes.extend(additions);
    Ok(())
}