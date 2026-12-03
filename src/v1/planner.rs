use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::Bound;

use crate::error::{DbError, Result};
use crate::v1::ast::{AggFunc, BinaryOp, JoinKind, UnaryOp};
use crate::v1::binder::{BoundExpr, BoundKind, BoundQuery, BoundSource, BoundStatement};
use crate::v1::catalog_v1::{CatalogCache, TableDef};
use crate::v1::keycode;
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum IndexChoice {
    PrimaryKey,
    Secondary(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyRange {
    pub start: Bound<Vec<u8>>,
    pub end: Bound<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AggSpec {
    pub func: AggFunc,
    pub arg: Option<BoundExpr>,
    pub distinct: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Scan { table: String, alias: Option<String>, columns: Vec<usize> },
    IndexScan { table: String, index: IndexChoice, range: KeyRange, columns: Vec<usize> },
    Filter { input: Box<Plan>, predicate: BoundExpr },
    Project { input: Box<Plan>, exprs: Vec<BoundExpr> },
    Join { kind: JoinKind, left: Box<Plan>, right: Box<Plan>, on: BoundExpr },
    Sort { input: Box<Plan>, keys: Vec<(BoundExpr, bool)> },
    Aggregate { input: Box<Plan>, group_by: Vec<BoundExpr>, aggs: Vec<AggSpec>, having: Option<BoundExpr> },
    Distinct { input: Box<Plan> },
    Limit { input: Box<Plan>, limit: u64, offset: u64 },
}

pub fn plan(bound: &BoundStatement, catalog: &CatalogCache) -> Result<Plan> {
    match &bound.kind {
        BoundKind::Query(query) => plan_query(query, catalog, &[]),
        _ => Err(DbError::Unsupported(
            "only SELECT queries can be planned".into(),
        )),
    }
}

pub(crate) fn plan_query(
    query: &BoundQuery,
    catalog: &CatalogCache,
    params: &[Value],
) -> Result<Plan> {
    let first_source = query.sources.first().ok_or_else(|| {
        DbError::InvalidOperation("SELECT requires at least one source".into())
    })?;
    let required_columns = required_columns(query);

    let mut conjuncts = Vec::new();
    if let Some(filter) = &query.filter {
        collect_conjuncts(filter, &mut conjuncts);
    }

    // A WHERE conjunct that references exactly one source can run at that
    // source, except when the source is the right input of a LEFT JOIN. In the
    // latter case filtering first would remove rows before they can be
    // NULL-extended. ON predicates deliberately remain on their Join nodes.
    let pushdown: Vec<Option<usize>> = conjuncts
        .iter()
        .map(|expr| {
            let mut referenced = BTreeSet::new();
            visit_expr_columns(expr, &mut |source, _| {
                referenced.insert(source);
            });
            if referenced.len() != 1 {
                return None;
            }
            let source = *referenced.first().expect("one referenced source");
            let right_of_left_join = query.sources.get(source).is_some_and(|source| {
                source
                    .join
                    .as_ref()
                    .is_some_and(|(kind, _)| *kind == JoinKind::Left)
            });
            (!right_of_left_join).then_some(source)
        })
        .collect();

    let local_conjuncts = |source: usize| -> Vec<&BoundExpr> {
        conjuncts
            .iter()
            .enumerate()
            .filter(|(position, _)| pushdown[*position] == Some(source))
            .map(|(_, expr)| *expr)
            .collect()
    };
    let source_columns = |source: usize| -> Vec<usize> {
        required_columns[source].iter().copied().collect()
    };

    let mut current = plan_source(
        first_source,
        0,
        &local_conjuncts(0),
        source_columns(0),
        catalog,
        params,
    )?;
    for (source_index, source) in query.sources.iter().enumerate().skip(1) {
        let (kind, on) = source.join.as_ref().ok_or_else(|| {
            DbError::Internal("joined source is missing its JOIN condition".into())
        })?;
        let right = plan_source(
            source,
            source_index,
            &local_conjuncts(source_index),
            source_columns(source_index),
            catalog,
            params,
        )?;
        current = Plan::Join {
            kind: *kind,
            left: Box::new(current),
            right: Box::new(right),
            on: on.clone(),
        };
    }

    let residual: Vec<&BoundExpr> = conjuncts
        .iter()
        .enumerate()
        .filter(|(position, _)| pushdown[*position].is_none())
        .map(|(_, expr)| *expr)
        .collect();
    if let Some(predicate) = conjunction(&residual) {
        current = Plan::Filter {
            input: Box::new(current),
            predicate,
        };
    }

    let mut aggs = Vec::new();
    for expr in &query.projection {
        collect_aggregates(expr, &mut aggs);
    }
    if let Some(having) = &query.having {
        collect_aggregates(having, &mut aggs);
    }
    for (expr, _) in &query.order_by {
        collect_aggregates(expr, &mut aggs);
    }

    if !query.group_by.is_empty() || !aggs.is_empty() || query.having.is_some() {
        current = Plan::Aggregate {
            input: Box::new(current),
            group_by: query.group_by.clone(),
            aggs,
            having: query.having.clone(),
        };
    }

    current = Plan::Project {
        input: Box::new(current),
        exprs: query.projection.clone(),
    };
    if query.distinct {
        current = Plan::Distinct {
            input: Box::new(current),
        };
    }
    if !query.order_by.is_empty() {
        current = Plan::Sort {
            input: Box::new(current),
            keys: query.order_by.clone(),
        };
    }

    if let Some(limit) = &query.limit {
        let limit = eval_limit_value(limit, params, "LIMIT")?;
        let offset = match &query.offset {
            Some(offset) => eval_limit_value(offset, params, "OFFSET")?,
            None => 0,
        };
        current = Plan::Limit {
            input: Box::new(current),
            limit,
            offset,
        };
    } else if query.offset.is_some() {
        return Err(DbError::InvalidOperation(
            "OFFSET requires LIMIT".into(),
        ));
    }

    Ok(current)
}

fn collect_conjuncts<'a>(expr: &'a BoundExpr, output: &mut Vec<&'a BoundExpr>) {
    match expr {
        BoundExpr::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            collect_conjuncts(left, output);
            collect_conjuncts(right, output);
        }
        _ => output.push(expr),
    }
}

fn required_columns(query: &BoundQuery) -> Vec<BTreeSet<usize>> {
    let mut required = vec![BTreeSet::new(); query.sources.len()];
    for source in &query.sources {
        if let Some((_, on)) = &source.join {
            visit_expr_columns(on, &mut |source, column| {
                if let Some(required) = required.get_mut(source) {
                    required.insert(column);
                }
            });
        }
    }
    for expr in query
        .projection
        .iter()
        .chain(query.filter.iter())
        .chain(query.group_by.iter())
        .chain(query.having.iter())
        .chain(query.order_by.iter().map(|(expr, _)| expr))
        .chain(query.limit.iter())
        .chain(query.offset.iter())
    {
        visit_expr_columns(expr, &mut |source, column| {
            if let Some(required) = required.get_mut(source) {
                required.insert(column);
            }
        });
    }
    required
}

fn visit_expr_columns(expr: &BoundExpr, visitor: &mut impl FnMut(usize, usize)) {
    match expr {
        BoundExpr::Column { source, index } => visitor(*source, *index),
        BoundExpr::Binary { left, right, .. } => {
            visit_expr_columns(left, visitor);
            visit_expr_columns(right, visitor);
        }
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            visit_expr_columns(operand, visitor);
        }
        BoundExpr::InList { operand, list, .. } => {
            visit_expr_columns(operand, visitor);
            for item in list {
                visit_expr_columns(item, visitor);
            }
        }
        BoundExpr::InSubquery { operand, .. } => visit_expr_columns(operand, visitor),
        BoundExpr::Aggregate { arg: Some(arg), .. } => visit_expr_columns(arg, visitor),
        BoundExpr::Literal(_)
        | BoundExpr::Param(_)
        | BoundExpr::Exists { .. }
        | BoundExpr::ScalarSubquery(_)
        | BoundExpr::Aggregate { arg: None, .. } => {}
    }
}

fn conjunction(conjuncts: &[&BoundExpr]) -> Option<BoundExpr> {
    let (first, rest) = conjuncts.split_first()?;
    let mut predicate = (**first).clone();
    for conjunct in rest {
        predicate = BoundExpr::Binary {
            op: BinaryOp::And,
            left: Box::new(predicate),
            right: Box::new((**conjunct).clone()),
        };
    }
    Some(predicate)
}

fn plan_source(
    source: &BoundSource,
    source_index: usize,
    conjuncts: &[&BoundExpr],
    columns: Vec<usize>,
    catalog: &CatalogCache,
    params: &[Value],
) -> Result<Plan> {
    let table = catalog
        .get(&source.table)
        .ok_or_else(|| DbError::UnknownTable(source.table.clone()))?;
    let access = if let Some((index, range)) =
        choose_index(table, source_index, conjuncts, params)?
    {
        Plan::IndexScan {
            table: source.table.clone(),
            index,
            range,
            columns,
        }
    } else {
        Plan::Scan {
            table: source.table.clone(),
            alias: source.alias.clone(),
            columns,
        }
    };

    // Keep local predicates above the access path as residual checks. Besides
    // covering non-indexed conjuncts, this preserves exact equality semantics
    // for encoded secondary-key prefix ranges.
    Ok(match conjunction(conjuncts) {
        Some(predicate) => Plan::Filter {
            input: Box::new(access),
            predicate,
        },
        None => access,
    })
}

#[derive(Clone, Copy)]
struct Comparison<'a> {
    column: usize,
    op: BinaryOp,
    key: &'a BoundExpr,
}

fn choose_index(
    table: &TableDef,
    source: usize,
    conjuncts: &[&BoundExpr],
    params: &[Value],
) -> Result<Option<(IndexChoice, KeyRange)>> {
    let comparisons: Vec<Comparison<'_>> = conjuncts
        .iter()
        .filter_map(|expr| comparison_for_source(expr, source))
        .collect();

    if let Some(pk) = table.pk_column {
        for comparison in comparisons
            .iter()
            .filter(|comparison| comparison.column == pk && comparison.op == BinaryOp::Eq)
        {
            if let Some(key) = encoded_comparison_key(table, comparison, params)? {
                return Ok(Some((IndexChoice::PrimaryKey, point_range(key))));
            }
        }

        let mut range = KeyRange {
            start: Bound::Unbounded,
            end: Bound::Unbounded,
        };
        let mut has_bound = false;
        for comparison in comparisons.iter().filter(|comparison| {
            comparison.column == pk
                && matches!(
                    comparison.op,
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
                )
        }) {
            if let Some(key) = encoded_comparison_key(table, comparison, params)? {
                apply_range_bound(&mut range, comparison.op, &key);
                has_bound = true;
            }
        }
        if has_bound {
            return Ok(Some((IndexChoice::PrimaryKey, range)));
        }
    }

    if let Some(access) = choose_secondary_index(table, &comparisons, params, true)? {
        return Ok(Some(access));
    }
    choose_secondary_index(table, &comparisons, params, false)
}

fn comparison_for_source(expr: &BoundExpr, source: usize) -> Option<Comparison<'_>> {
    let BoundExpr::Binary { op, left, right } = expr else {
        return None;
    };
    if !matches!(
        op,
        BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
    ) {
        return None;
    }

    if let BoundExpr::Column {
        source: column_source,
        index,
    } = left.as_ref()
    {
        if *column_source == source && is_key_expr(right) {
            return Some(Comparison {
                column: *index,
                op: *op,
                key: right,
            });
        }
    }

    if let BoundExpr::Column {
        source: column_source,
        index,
    } = right.as_ref()
    {
        if *column_source == source && is_key_expr(left) {
            return Some(Comparison {
                column: *index,
                op: reverse_comparison(*op),
                key: left,
            });
        }
    }
    None
}

fn is_key_expr(expr: &BoundExpr) -> bool {
    matches!(expr, BoundExpr::Literal(_) | BoundExpr::Param(_))
}

fn reverse_comparison(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Lt => BinaryOp::Gt,
        BinaryOp::Le => BinaryOp::Ge,
        BinaryOp::Gt => BinaryOp::Lt,
        BinaryOp::Ge => BinaryOp::Le,
        other => other,
    }
}

fn encoded_comparison_key(
    table: &TableDef,
    comparison: &Comparison<'_>,
    params: &[Value],
) -> Result<Option<Vec<u8>>> {
    let value = match comparison.key {
        BoundExpr::Literal(value) => value.clone(),
        BoundExpr::Param(index) => parameter_value(*index, params)?,
        _ => return Ok(None),
    };
    if value.is_null() {
        return Ok(None);
    }

    let expected = table
        .columns
        .get(comparison.column)
        .ok_or_else(|| {
            DbError::Internal(format!(
                "table {} has no column {}",
                table.name, comparison.column
            ))
        })?
        .data_type;
    let found = value.data_type().ok_or_else(|| {
        DbError::Internal("non-NULL value has no data type".into())
    })?;
    if found != expected {
        return Err(DbError::TypeMismatch { expected, found });
    }
    Ok(Some(keycode::encode_key(&[value])))
}

fn parameter_value(index: usize, params: &[Value]) -> Result<Value> {
    let position = index.checked_sub(1).ok_or_else(|| {
        DbError::InvalidOperation("parameter positions are one-based".into())
    })?;
    params
        .get(position)
        .cloned()
        .ok_or(DbError::ParameterCount {
            expected: index,
            found: params.len(),
        })
}

fn point_range(key: Vec<u8>) -> KeyRange {
    KeyRange {
        start: Bound::Included(key.clone()),
        end: Bound::Included(key),
    }
}

fn apply_range_bound(range: &mut KeyRange, op: BinaryOp, key: &[u8]) {
    match op {
        BinaryOp::Gt => tighten_lower_bound(&mut range.start, key, false),
        BinaryOp::Ge => tighten_lower_bound(&mut range.start, key, true),
        BinaryOp::Lt => tighten_upper_bound(&mut range.end, key, false),
        BinaryOp::Le => tighten_upper_bound(&mut range.end, key, true),
        _ => {}
    }
}

fn tighten_lower_bound(bound: &mut Bound<Vec<u8>>, key: &[u8], inclusive: bool) {
    let replace = match bound {
        Bound::Unbounded => true,
        Bound::Included(current) | Bound::Excluded(current) => {
            key > current.as_slice() || (key == current.as_slice() && !inclusive)
        }
    };
    if replace {
        *bound = if inclusive {
            Bound::Included(key.to_vec())
        } else {
            Bound::Excluded(key.to_vec())
        };
    }
}

fn tighten_upper_bound(bound: &mut Bound<Vec<u8>>, key: &[u8], inclusive: bool) {
    let replace = match bound {
        Bound::Unbounded => true,
        Bound::Included(current) | Bound::Excluded(current) => {
            key < current.as_slice() || (key == current.as_slice() && !inclusive)
        }
    };
    if replace {
        *bound = if inclusive {
            Bound::Included(key.to_vec())
        } else {
            Bound::Excluded(key.to_vec())
        };
    }
}

/// Row-tree scan bounds for UPDATE/DELETE.
///
/// UPDATE/DELETE mutate the primary row tree, so only the primary key can be
/// used to narrow the scan without changing the rows that are considered. If no
/// sound primary-key range can be derived (no predicate, secondary-index only,
/// untyped parameter, type mismatch, ...) this falls back to an unbounded scan;
/// the full predicate is still evaluated over the scanned rows as the residual
/// check, so the fallback preserves the exact existing behavior.
pub(crate) fn dml_row_scan_bounds(
    table: &TableDef,
    filter: &Option<BoundExpr>,
    params: &[Value],
) -> (Bound<Vec<u8>>, Bound<Vec<u8>>) {
    let Some(filter) = filter else {
        return (Bound::Unbounded, Bound::Unbounded);
    };
    let mut conjuncts = Vec::new();
    collect_conjuncts(filter, &mut conjuncts);
    match choose_index(table, 0, &conjuncts, params) {
        Ok(Some((IndexChoice::PrimaryKey, range))) => (range.start, range.end),
        _ => (Bound::Unbounded, Bound::Unbounded),
    }
}

fn choose_secondary_index(
    table: &TableDef,
    comparisons: &[Comparison<'_>],
    params: &[Value],
    unique: bool,
) -> Result<Option<(IndexChoice, KeyRange)>> {
    for comparison in comparisons
        .iter()
        .filter(|comparison| comparison.op == BinaryOp::Eq)
    {
        for index in table
            .indexes
            .iter()
            .filter(|index| index.column == comparison.column && index.unique == unique)
        {
            let Some(key) = encoded_comparison_key(table, comparison, params)? else {
                continue;
            };
            let range = if unique {
                point_range(key)
            } else {
                let end = match lexicographic_successor(&key) {
                    Some(successor) => Bound::Excluded(successor),
                    None => Bound::Unbounded,
                };
                KeyRange {
                    start: Bound::Included(key),
                    end,
                }
            };
            return Ok(Some((IndexChoice::Secondary(index.name.clone()), range)));
        }
    }
    Ok(None)
}

fn lexicographic_successor(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut successor = prefix.to_vec();
    while let Some(byte) = successor.pop() {
        if byte != u8::MAX {
            successor.push(byte + 1);
            return Some(successor);
        }
    }
    None
}

fn collect_aggregates(expr: &BoundExpr, aggs: &mut Vec<AggSpec>) {
    match expr {
        BoundExpr::Aggregate {
            func,
            arg,
            distinct,
        } => {
            let spec = AggSpec {
                func: *func,
                arg: arg.as_deref().cloned(),
                distinct: *distinct,
            };
            if !aggs.contains(&spec) {
                aggs.push(spec);
            }
            if let Some(arg) = arg {
                collect_aggregates(arg, aggs);
            }
        }
        BoundExpr::Binary { left, right, .. } => {
            collect_aggregates(left, aggs);
            collect_aggregates(right, aggs);
        }
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            collect_aggregates(operand, aggs);
        }
        BoundExpr::InList { operand, list, .. } => {
            collect_aggregates(operand, aggs);
            for item in list {
                collect_aggregates(item, aggs);
            }
        }
        BoundExpr::InSubquery { operand, .. } => collect_aggregates(operand, aggs),
        BoundExpr::Literal(_)
        | BoundExpr::Param(_)
        | BoundExpr::Column { .. }
        | BoundExpr::Exists { .. }
        | BoundExpr::ScalarSubquery(_) => {}
    }
}

fn eval_limit_value(expr: &BoundExpr, params: &[Value], clause: &str) -> Result<u64> {
    match eval_constant(expr, params, clause)? {
        Value::BigInt(value) if value >= 0 => Ok(value as u64),
        _ => Err(invalid_limit(clause)),
    }
}

fn eval_constant(expr: &BoundExpr, params: &[Value], clause: &str) -> Result<Value> {
    match expr {
        BoundExpr::Literal(value) => Ok(value.clone()),
        BoundExpr::Param(index) => parameter_value(*index, params),
        BoundExpr::Unary { op, operand } => {
            let value = eval_constant(operand, params, clause)?;
            match op {
                UnaryOp::Neg => match value {
                    Value::Null => Ok(Value::Null),
                    Value::BigInt(value) => value
                        .checked_neg()
                        .map(Value::BigInt)
                        .ok_or_else(|| {
                            DbError::NumericOverflow(format!("{clause} negation overflow"))
                        }),
                    _ => Err(invalid_limit(clause)),
                },
                UnaryOp::Not => match value {
                    Value::Null => Ok(Value::Null),
                    Value::Boolean(value) => Ok(Value::Boolean(!value)),
                    _ => Err(invalid_limit(clause)),
                },
            }
        }
        BoundExpr::Binary { op, left, right }
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
            ) =>
        {
            let left = eval_constant(left, params, clause)?;
            let right = eval_constant(right, params, clause)?;
            if left.is_null() || right.is_null() {
                return Ok(Value::Null);
            }
            let (Value::BigInt(left), Value::BigInt(right)) = (left, right) else {
                return Err(invalid_limit(clause));
            };
            let value = match op {
                BinaryOp::Add => left.checked_add(right),
                BinaryOp::Sub => left.checked_sub(right),
                BinaryOp::Mul => left.checked_mul(right),
                BinaryOp::Div => {
                    if right == 0 {
                        return Err(DbError::DivisionByZero);
                    }
                    left.checked_div(right)
                }
                BinaryOp::Mod => {
                    if right == 0 {
                        return Err(DbError::DivisionByZero);
                    }
                    left.checked_rem(right)
                }
                _ => return Err(invalid_limit(clause)),
            };
            value.map(Value::BigInt).ok_or_else(|| {
                DbError::NumericOverflow(format!("{clause} arithmetic overflow"))
            })
        }
        _ => Err(invalid_limit(clause)),
    }
}

fn invalid_limit(clause: &str) -> DbError {
    DbError::InvalidOperation(format!(
        "{clause} must be a constant expression evaluating to a non-negative BIGINT"
    ))
}

pub fn explain(plan: &Plan) -> String {
    let mut output = String::new();
    explain_into(plan, 0, &mut output);
    output
}

fn explain_into(plan: &Plan, depth: usize, output: &mut String) {
    match plan {
        Plan::Scan {
            table,
            alias,
            columns,
        } => {
            let alias = alias
                .as_ref()
                .map(|alias| format!(" alias={alias}"))
                .unwrap_or_default();
            push_explain_line(
                output,
                depth,
                &format!("Scan table={table}{alias} columns={columns:?}"),
            );
        }
        Plan::IndexScan {
            table,
            index,
            range,
            columns,
        } => {
            let index = match index {
                IndexChoice::PrimaryKey => "PRIMARY_KEY".to_string(),
                IndexChoice::Secondary(name) => name.clone(),
            };
            push_explain_line(
                output,
                depth,
                &format!(
                    "IndexScan table={table} index={index} start={} end={} columns={columns:?}",
                    explain_key_bound(&range.start),
                    explain_key_bound(&range.end)
                ),
            );
        }
        Plan::Filter { input, predicate } => {
            push_explain_line(
                output,
                depth,
                &format!("Filter predicate={}", render_expr(predicate)),
            );
            explain_into(input, depth + 1, output);
        }
        Plan::Project { input, exprs } => {
            push_explain_line(
                output,
                depth,
                &format!("Project exprs=[{}]", render_expr_list(exprs)),
            );
            explain_into(input, depth + 1, output);
        }
        Plan::Join {
            kind,
            left,
            right,
            on,
        } => {
            let kind = match kind {
                JoinKind::Inner => "INNER",
                JoinKind::Left => "LEFT",
            };
            push_explain_line(
                output,
                depth,
                &format!("Join kind={kind} on={}", render_expr(on)),
            );
            explain_into(left, depth + 1, output);
            explain_into(right, depth + 1, output);
        }
        Plan::Sort { input, keys } => {
            let keys = keys
                .iter()
                .map(|(expr, desc)| {
                    format!(
                        "{} {}",
                        render_expr(expr),
                        if *desc { "DESC" } else { "ASC" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            push_explain_line(output, depth, &format!("Sort keys=[{keys}]"));
            explain_into(input, depth + 1, output);
        }
        Plan::Aggregate {
            input,
            group_by,
            aggs,
            having,
        } => {
            let aggs = aggs
                .iter()
                .map(render_agg_spec)
                .collect::<Vec<_>>()
                .join(", ");
            let having = having
                .as_ref()
                .map(|having| format!(" having={}", render_expr(having)))
                .unwrap_or_default();
            push_explain_line(
                output,
                depth,
                &format!(
                    "Aggregate group_by=[{}] aggs=[{aggs}]{having}",
                    render_expr_list(group_by)
                ),
            );
            explain_into(input, depth + 1, output);
        }
        Plan::Distinct { input } => {
            push_explain_line(output, depth, "Distinct");
            explain_into(input, depth + 1, output);
        }
        Plan::Limit {
            input,
            limit,
            offset,
        } => {
            push_explain_line(
                output,
                depth,
                &format!("Limit limit={limit} offset={offset}"),
            );
            explain_into(input, depth + 1, output);
        }
    }
}

fn push_explain_line(output: &mut String, depth: usize, line: &str) {
    if !output.is_empty() {
        output.push('\n');
    }
    for _ in 0..depth {
        output.push_str("  ");
    }
    output.push_str(line);
}

fn explain_key_bound(bound: &Bound<Vec<u8>>) -> String {
    match bound {
        Bound::Unbounded => "Unbounded".to_string(),
        Bound::Included(key) => format!("Included({})", explain_key_bytes(key)),
        Bound::Excluded(key) => format!("Excluded({})", explain_key_bytes(key)),
    }
}

fn explain_key_bytes(key: &[u8]) -> String {
    let mut output = String::from("0x");
    for byte in key {
        write!(output, "{byte:02x}").expect("writing to a String cannot fail");
    }
    output
}

fn render_expr_list(exprs: &[BoundExpr]) -> String {
    exprs
        .iter()
        .map(render_expr)
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_agg_spec(spec: &AggSpec) -> String {
    render_aggregate(spec.func, spec.arg.as_ref(), spec.distinct)
}

fn render_expr(expr: &BoundExpr) -> String {
    match expr {
        BoundExpr::Literal(value) => render_value(value),
        BoundExpr::Param(index) => format!("?{index}"),
        BoundExpr::Column { source, index } => format!("s{source}.c{index}"),
        BoundExpr::Binary { op, left, right } => format!(
            "({} {} {})",
            render_expr(left),
            render_binary_op(*op),
            render_expr(right)
        ),
        BoundExpr::Unary { op, operand } => match op {
            UnaryOp::Not => format!("(NOT {})", render_expr(operand)),
            UnaryOp::Neg => format!("(-{})", render_expr(operand)),
        },
        BoundExpr::IsNull { operand, negated } => format!(
            "({} IS {}NULL)",
            render_expr(operand),
            if *negated { "NOT " } else { "" }
        ),
        BoundExpr::InList {
            operand,
            list,
            negated,
        } => format!(
            "({} {}IN ({}))",
            render_expr(operand),
            if *negated { "NOT " } else { "" },
            render_expr_list(list)
        ),
        BoundExpr::InSubquery {
            operand,
            query,
            negated,
        } => format!(
            "({} {}IN (subquery#{query}))",
            render_expr(operand),
            if *negated { "NOT " } else { "" }
        ),
        BoundExpr::Exists { query, negated } => format!(
            "({}EXISTS (subquery#{query}))",
            if *negated { "NOT " } else { "" }
        ),
        BoundExpr::ScalarSubquery(query) => format!("(subquery#{query})"),
        BoundExpr::Aggregate {
            func,
            arg,
            distinct,
        } => render_aggregate(*func, arg.as_deref(), *distinct),
    }
}

fn render_aggregate(func: AggFunc, arg: Option<&BoundExpr>, distinct: bool) -> String {
    let func = match func {
        AggFunc::Count => "COUNT",
        AggFunc::Sum => "SUM",
        AggFunc::Avg => "AVG",
        AggFunc::Min => "MIN",
        AggFunc::Max => "MAX",
    };
    let arg = match arg {
        Some(arg) if distinct => format!("DISTINCT {}", render_expr(arg)),
        Some(arg) => render_expr(arg),
        None => "*".to_string(),
    };
    format!("{func}({arg})")
}

fn render_binary_op(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Eq => "=",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "AND",
        BinaryOp::Or => "OR",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
    }
}

fn render_value(value: &Value) -> String {
    match value {
        Value::Null => "NULL".to_string(),
        Value::BigInt(value) => value.to_string(),
        Value::Boolean(value) => {
            if *value {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        Value::Text(value) => format!("'{}'", value.replace('\'', "''")),
    }
}