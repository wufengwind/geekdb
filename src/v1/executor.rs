use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::marker::PhantomData;
use std::mem::size_of;
use std::ops::Bound;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::{DbError, Result};
use crate::v1::ast::{AggFunc, BinaryOp, JoinKind, UnaryOp};
use crate::v1::binder::{BoundExpr, BoundKind, BoundQuery, BoundStatement, OutputColumn};
use crate::v1::btree::{self, Cursor};
use crate::v1::catalog_v1::{self, TableDef};
use crate::v1::lock::SharedGuard;
use crate::v1::pager::Meta;
use crate::v1::planner::{self, IndexChoice, Plan};
use crate::v1::session::Shared;
use crate::v1::stats::ExecStats;
use crate::v1::undo::UndoLog;
use crate::wal::TxnId;
use crate::{Row, Value};
use crate::value::DataType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeKind {
    Select,
    Insert,
    Update,
    Delete,
    CreateTable,
    DropTable,
    CreateIndex,
    DropIndex,
    Begin,
    BeginRead,
    Commit,
    Rollback,
    Explain,
    Checkpoint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecOutcome {
    pub kind: OutcomeKind,
    pub columns: Vec<OutputColumn>,
    pub rows: Vec<Row>,
    pub affected: u64,
    pub stats: ExecStats,
    pub explain: Option<String>,
}

struct WriteContext {
    owner: TxnId,
    undo: UndoLog,
}

/// Resources needed by the frozen executor entry point. Sessions own transaction
/// latches; the executor only receives the shared page/catalog kernel and, for a
/// write, the current transaction's undo log.
pub struct ExecContext {
    shared: Arc<Shared>,
    params: Vec<Value>,
    write: Option<WriteContext>,
}

impl ExecContext {
    #[allow(dead_code)]
    pub(crate) fn read(shared: Arc<Shared>, params: Vec<Value>) -> ExecContext {
        ExecContext { shared, params, write: None }
    }

    #[allow(dead_code)]
    pub(crate) fn write(
        shared: Arc<Shared>,
        params: Vec<Value>,
        owner: TxnId,
        undo: UndoLog,
    ) -> ExecContext {
        ExecContext {
            shared,
            params,
            write: Some(WriteContext { owner, undo }),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn take_undo(&mut self) -> Option<UndoLog> {
        self.write.take().map(|write| write.undo)
    }
}

pub fn execute(
    bound: &BoundStatement,
    plan: &Plan,
    ctx: &mut ExecContext,
) -> Result<ExecOutcome> {
    match &bound.kind {
        BoundKind::Query(query) => {
            let columns = bound.output.clone();
            let mut rows = stream_query(
                query,
                plan.clone(),
                columns.clone(),
                ctx.shared.clone(),
                ctx.params.clone(),
                None,
            )?;
            let mut output = Vec::new();
            while let Some(row) = rows.next() {
                output.push(row?);
            }
            let stats = rows.stats();
            Ok(ExecOutcome {
                kind: OutcomeKind::Select,
                columns,
                rows: output,
                affected: 0,
                stats,
                explain: None,
            })
        }
        BoundKind::Explain(_) => Ok(ExecOutcome {
            kind: OutcomeKind::Explain,
            columns: Vec::new(),
            rows: Vec::new(),
            affected: 0,
            stats: ExecStats::default(),
            explain: Some(planner::explain(plan)),
        }),
        BoundKind::Insert { .. }
        | BoundKind::Update { .. }
        | BoundKind::Delete { .. }
        | BoundKind::CreateTable(_)
        | BoundKind::DropTable { .. }
        | BoundKind::CreateIndex { .. }
        | BoundKind::DropIndex { .. } => {
            let write = ctx.write.as_mut().ok_or_else(|| {
                DbError::InvalidOperation("a write statement requires an active write transaction".into())
            })?;
            execute_write(
                bound,
                ctx.shared.clone(),
                &ctx.params,
                write.owner,
                &mut write.undo,
            )
        }
        BoundKind::Begin
        | BoundKind::BeginRead
        | BoundKind::Commit
        | BoundKind::Rollback
        | BoundKind::Checkpoint => Err(DbError::InvalidOperation(
            "transaction control statements must be executed by Session".into(),
        )),
    }
}

pub struct Rows<'s> {
    operator: Option<Operator>,
    columns: Vec<OutputColumn>,
    stats: Arc<Mutex<ExecStats>>,
    guard: Option<SharedGuard>,
    finished: bool,
    _marker: PhantomData<&'s mut ()>,
}

impl Rows<'_> {
    fn finish(&mut self) {
        self.finished = true;
        self.operator.take();
        self.guard.take();
    }

    pub fn columns(&self) -> &[OutputColumn] {
        &self.columns
    }

    pub fn stats(&self) -> ExecStats {
        *lock_unpoisoned(&self.stats)
    }
}

impl Iterator for Rows<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        let result = self
            .operator
            .as_mut()
            .expect("active Rows has an operator")
            .next();
        match result {
            Ok(Some(row)) => {
                lock_unpoisoned(&self.stats).rows_returned += 1;
                Some(Ok(row.values))
            }
            Ok(None) => {
                self.finish();
                None
            }
            Err(error) => {
                self.finish();
                Some(Err(error))
            }
        }
    }
}

impl Drop for Rows<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

#[derive(Clone)]
struct EvalRow {
    /// Values emitted by the current relational operator.
    values: Vec<Value>,
    /// Original FROM/JOIN columns, retained for ORDER BY after projection.
    source: Arc<Vec<Value>>,
    group: Option<Arc<GroupResult>>,
}

impl EvalRow {
    fn new(row: Vec<Value>) -> EvalRow {
        EvalRow {
            values: row.clone(),
            source: Arc::new(row),
            group: None,
        }
    }

    fn nulls(value_width: usize, source_width: usize) -> EvalRow {
        EvalRow {
            values: vec![Value::Null; value_width],
            source: Arc::new(vec![Value::Null; source_width]),
            group: None,
        }
    }

    fn join(left: &EvalRow, right: &EvalRow) -> EvalRow {
        let mut values = Vec::with_capacity(left.values.len() + right.values.len());
        values.extend_from_slice(&left.values);
        values.extend_from_slice(&right.values);
        let mut source = Vec::with_capacity(left.source.len() + right.source.len());
        source.extend_from_slice(&left.source);
        source.extend_from_slice(&right.source);
        EvalRow {
            values,
            source: Arc::new(source),
            group: None,
        }
    }
}

struct GroupResult {
    aggregates: Vec<(BoundExpr, Value)>,
}

type SharedStats = Arc<Mutex<ExecStats>>;
type SharedWorkspace = Arc<QueryWorkspace>;

/// All blocking operators and materialized subqueries in one statement share a
/// deterministic workspace budget. The v1 executor deliberately does not spill:
/// exceeding `buffer_pool_bytes` is a recoverable ResourceLimit instead of an
/// unbounded allocation. Charges include retained values and container overhead;
/// they are conservative accounting units, not a claim about allocator layout.
struct QueryWorkspace {
    limit: usize,
    used: Mutex<usize>,
}

impl QueryWorkspace {
    fn new(limit: usize) -> QueryWorkspace {
        QueryWorkspace {
            limit,
            used: Mutex::new(0),
        }
    }

    fn charge(&self, amount: usize, purpose: &str) -> Result<()> {
        let mut used = lock_unpoisoned(&self.used);
        let next = used.checked_add(amount).ok_or_else(|| {
            DbError::ResourceLimit(format!(
                "query workspace byte accounting overflow while {purpose}"
            ))
        })?;
        if next > self.limit {
            return Err(DbError::ResourceLimit(format!(
                "query workspace limit of {} bytes exceeded while {purpose}; \
                 sorting, grouping and DISTINCT do not spill",
                self.limit
            )));
        }
        *used = next;
        Ok(())
    }

    fn allocation_error(&self, purpose: &str) -> DbError {
        DbError::ResourceLimit(format!(
            "query workspace allocation failed while {purpose} within the {} byte budget",
            self.limit
        ))
    }
}

struct SourceLayout {
    offset: usize,
    /// Original table column index -> compact position in this scan's output.
    column_slots: Vec<Option<usize>>,
}

struct QueryRuntime {
    shared: Arc<Shared>,
    params: Vec<Value>,
    /// Compact source layouts used by BoundExpr::Column(source, index). Write
    /// statements use their original full rows and leave this empty.
    sources: Vec<SourceLayout>,
    subqueries: Vec<Vec<Row>>,
    stats: SharedStats,
    workspace: SharedWorkspace,
}

impl QueryRuntime {
    fn new(
        shared: Arc<Shared>,
        params: Vec<Value>,
        query: &BoundQuery,
        plan: &Plan,
        stats: SharedStats,
        workspace: SharedWorkspace,
    ) -> Result<QueryRuntime> {
        let sources = source_layout(query, plan, &shared)?;
        let subqueries =
            materialize_subqueries(&query.subqueries, &shared, &params, &stats, &workspace)?;
        validate_query_scalar_cardinality(query, &subqueries)?;
        Ok(QueryRuntime {
            shared,
            params,
            sources,
            subqueries,
            stats,
            workspace,
        })
    }

    fn for_write(
        shared: Arc<Shared>,
        params: Vec<Value>,
        subqueries: &[BoundQuery],
        stats: SharedStats,
    ) -> Result<QueryRuntime> {
        let workspace = Arc::new(QueryWorkspace::new(shared.config.buffer_pool_bytes));
        let subqueries =
            materialize_subqueries(subqueries, &shared, &params, &stats, &workspace)?;
        Ok(QueryRuntime {
            shared,
            params,
            sources: Vec::new(),
            subqueries,
            stats,
            workspace,
        })
    }

    fn expression(&self, expr: &BoundExpr, row: &EvalRow) -> Result<Value> {
        eval_expr(expr, row, self)
    }

    fn local_expression(&self, expr: &BoundExpr, row: &EvalRow) -> Result<Value> {
        eval_expr_impl(expr, row, self, true)
    }
}

pub(crate) fn stream_query<'s>(
    query: &BoundQuery,
    plan: Plan,
    columns: Vec<OutputColumn>,
    shared: Arc<Shared>,
    params: Vec<Value>,
    guard: Option<SharedGuard>,
) -> Result<Rows<'s>> {
    let stats = Arc::new(Mutex::new(ExecStats::default()));
    let workspace = Arc::new(QueryWorkspace::new(shared.config.buffer_pool_bytes));
    let runtime = Arc::new(QueryRuntime::new(
        shared,
        params,
        query,
        &plan,
        stats.clone(),
        workspace,
    )?);
    let operator = Operator::new(plan, runtime)?;
    Ok(Rows {
        operator: Some(operator),
        columns,
        stats,
        guard,
        finished: false,
        _marker: PhantomData,
    })
}

pub(crate) fn make_plan(
    query: &BoundQuery,
    shared: &Shared,
    params: &[Value],
) -> Result<Plan> {
    let catalog = lock_unpoisoned(&shared.catalog);
    planner::plan_query(query, &catalog, params)
}

fn materialize_subqueries(
    queries: &[BoundQuery],
    shared: &Arc<Shared>,
    params: &[Value],
    stats: &SharedStats,
    workspace: &SharedWorkspace,
) -> Result<Vec<Vec<Row>>> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(queries.len())
        .map_err(|_| workspace.allocation_error("materializing subqueries"))?;
    for query in queries {
        let plan = make_plan(query, shared, params)?;
        let runtime = Arc::new(QueryRuntime::new(
            shared.clone(),
            params.to_vec(),
            query,
            &plan,
            stats.clone(),
            workspace.clone(),
        )?);
        let mut operator = Operator::new(plan, runtime)?;
        let mut rows = Vec::new();
        while let Some(row) = operator.next()? {
            workspace.charge(
                subquery_row_charge(&row.values),
                "materializing a subquery",
            )?;
            rows.try_reserve(1)
                .map_err(|_| workspace.allocation_error("materializing a subquery"))?;
            rows.push(row.values);
        }
        result.push(rows);
    }
    Ok(result)
}

// Scalar cardinality is a property of the materialized subquery, not of how
// many outer rows happen to reach its expression. Validate every scalar use as
// soon as materialization finishes so empty inputs and LIMIT 0 cannot hide an
// invalid multi-row scalar subquery.
fn validate_query_scalar_cardinality(
    query: &BoundQuery,
    subqueries: &[Vec<Row>],
) -> Result<()> {
    for source in &query.sources {
        if let Some((_, on)) = &source.join {
            validate_expr_scalar_cardinality(on, subqueries)?;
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
        validate_expr_scalar_cardinality(expr, subqueries)?;
    }
    Ok(())
}

fn validate_write_scalar_cardinality(
    bound: &BoundStatement,
    subqueries: &[Vec<Row>],
) -> Result<()> {
    match &bound.kind {
        BoundKind::Update {
            assignments,
            filter,
            ..
        } => {
            for (_, expr) in assignments {
                validate_expr_scalar_cardinality(expr, subqueries)?;
            }
            if let Some(filter) = filter {
                validate_expr_scalar_cardinality(filter, subqueries)?;
            }
        }
        BoundKind::Delete {
            filter: Some(filter),
            ..
        } => validate_expr_scalar_cardinality(filter, subqueries)?,
        _ => {}
    }
    Ok(())
}

fn validate_expr_scalar_cardinality(expr: &BoundExpr, subqueries: &[Vec<Row>]) -> Result<()> {
    match expr {
        BoundExpr::ScalarSubquery(index) => {
            let rows = subqueries.get(*index).ok_or_else(|| {
                DbError::Internal(format!("missing materialized subquery {index}"))
            })?;
            if rows.len() > 1 {
                return Err(DbError::InvalidOperation(
                    "scalar subquery returned more than one row".into(),
                ));
            }
        }
        BoundExpr::Binary { left, right, .. } => {
            validate_expr_scalar_cardinality(left, subqueries)?;
            validate_expr_scalar_cardinality(right, subqueries)?;
        }
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            validate_expr_scalar_cardinality(operand, subqueries)?;
        }
        BoundExpr::InList { operand, list, .. } => {
            validate_expr_scalar_cardinality(operand, subqueries)?;
            for item in list {
                validate_expr_scalar_cardinality(item, subqueries)?;
            }
        }
        BoundExpr::InSubquery { operand, .. } => {
            validate_expr_scalar_cardinality(operand, subqueries)?;
        }
        BoundExpr::Aggregate { arg: Some(arg), .. } => {
            validate_expr_scalar_cardinality(arg, subqueries)?;
        }
        BoundExpr::Literal(_)
        | BoundExpr::Param(_)
        | BoundExpr::Column { .. }
        | BoundExpr::Exists { .. }
        | BoundExpr::Aggregate { arg: None, .. } => {}
    }
    Ok(())
}

fn source_layout(
    query: &BoundQuery,
    plan: &Plan,
    shared: &Shared,
) -> Result<Vec<SourceLayout>> {
    let mut scans = Vec::new();
    collect_scan_columns(plan, &mut scans);
    if scans.len() != query.sources.len() {
        return Err(DbError::Internal(format!(
            "plan has {} scans but query has {} sources",
            scans.len(),
            query.sources.len()
        )));
    }

    let catalog = lock_unpoisoned(&shared.catalog);
    let mut layouts = Vec::with_capacity(scans.len());
    let mut width = 0usize;
    for (source, (table, columns)) in query.sources.iter().zip(scans) {
        if source.table != table {
            return Err(DbError::Internal(format!(
                "plan scan {table} does not match query source {}",
                source.table
            )));
        }
        let def = catalog
            .get(&source.table)
            .ok_or_else(|| DbError::UnknownTable(source.table.clone()))?;
        let mut column_slots = vec![None; def.columns.len()];
        for (position, column) in columns.iter().copied().enumerate() {
            let slot = column_slots.get_mut(column).ok_or_else(|| {
                DbError::Internal(format!(
                    "plan requests out-of-bounds column {column} from {}",
                    source.table
                ))
            })?;
            if slot.replace(position).is_some() {
                return Err(DbError::Internal(format!(
                    "plan requests column {column} from {} more than once",
                    source.table
                )));
            }
        }
        layouts.push(SourceLayout {
            offset: width,
            column_slots,
        });
        width = width
            .checked_add(columns.len())
            .ok_or_else(|| DbError::ResourceLimit("query source width overflow".into()))?;
    }
    Ok(layouts)
}

fn collect_scan_columns<'a>(plan: &'a Plan, scans: &mut Vec<(&'a str, &'a [usize])>) {
    match plan {
        Plan::Scan { table, columns, .. } | Plan::IndexScan { table, columns, .. } => {
            scans.push((table, columns));
        }
        Plan::Filter { input, .. }
        | Plan::Project { input, .. }
        | Plan::Sort { input, .. }
        | Plan::Aggregate { input, .. }
        | Plan::Distinct { input }
        | Plan::Limit { input, .. } => collect_scan_columns(input, scans),
        Plan::Join { left, right, .. } => {
            collect_scan_columns(left, scans);
            collect_scan_columns(right, scans);
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy)]
struct Width {
    values: usize,
    source: usize,
}

fn plan_width(plan: &Plan, shared: &Shared) -> Result<Width> {
    match plan {
        Plan::Scan { columns, .. } | Plan::IndexScan { columns, .. } => {
            let width = columns.len();
            Ok(Width { values: width, source: width })
        }
        Plan::Filter { input, .. }
        | Plan::Sort { input, .. }
        | Plan::Aggregate { input, .. }
        | Plan::Distinct { input }
        | Plan::Limit { input, .. } => plan_width(input, shared),
        Plan::Project { input, exprs } => Ok(Width {
            values: exprs.len(),
            source: plan_width(input, shared)?.source,
        }),
        Plan::Join { left, right, .. } => {
            let left = plan_width(left, shared)?;
            let right = plan_width(right, shared)?;
            Ok(Width {
                values: left.values + right.values,
                source: left.source + right.source,
            })
        }
    }
}

enum Operator {
    Scan(ScanOperator),
    IndexScan(IndexScanOperator),
    Filter {
        input: Box<Operator>,
        predicate: BoundExpr,
        local: bool,
        runtime: Arc<QueryRuntime>,
    },
    Project {
        input: Box<Operator>,
        exprs: Vec<BoundExpr>,
        runtime: Arc<QueryRuntime>,
    },
    Join(JoinOperator),
    Sort(SortOperator),
    Aggregate(AggregateOperator),
    Distinct {
        input: Box<Operator>,
        seen: HashSet<Vec<Value>>,
        runtime: Arc<QueryRuntime>,
    },
    Limit {
        input: Box<Operator>,
        limit: u64,
        offset: u64,
        skipped: u64,
        returned: u64,
    },
}

impl Operator {
    fn new(plan: Plan, runtime: Arc<QueryRuntime>) -> Result<Operator> {
        match plan {
            Plan::Scan { table, columns, .. } => {
                ScanOperator::new(table, columns, runtime).map(Operator::Scan)
            }
            Plan::IndexScan { table, index, range, columns } => {
                IndexScanOperator::new(table, index, range, columns, runtime)
                    .map(Operator::IndexScan)
            }
            Plan::Filter { input, predicate } => {
                let local = matches!(&*input, Plan::Scan { .. } | Plan::IndexScan { .. });
                Ok(Operator::Filter {
                    input: Box::new(Operator::new(*input, runtime.clone())?),
                    predicate,
                    local,
                    runtime,
                })
            }
            Plan::Project { input, exprs } => Ok(Operator::Project {
                input: Box::new(Operator::new(*input, runtime.clone())?),
                exprs,
                runtime,
            }),
            Plan::Join { kind, left, right, on } => {
                let right_width = plan_width(&right, &runtime.shared)?;
                Ok(Operator::Join(JoinOperator {
                    kind,
                    left: Box::new(Operator::new(*left, runtime.clone())?),
                    right_plan: *right,
                    right: None,
                    current_left: None,
                    matched: false,
                    on,
                    right_width,
                    runtime,
                }))
            }
            Plan::Sort { input, keys } => Ok(Operator::Sort(SortOperator::new(
                *input, keys, runtime, None,
            )?)),
            Plan::Aggregate { input, group_by, aggs, having } => {
                let input_width = plan_width(&input, &runtime.shared)?;
                Ok(Operator::Aggregate(AggregateOperator {
                    input: Some(Box::new(Operator::new(*input, runtime.clone())?)),
                    group_by,
                    aggs,
                    having,
                    input_width,
                    rows: None,
                    done: false,
                    runtime,
                }))
            }
            Plan::Distinct { input } => Ok(Operator::Distinct {
                input: Box::new(Operator::new(*input, runtime.clone())?),
                seen: HashSet::new(),
                runtime,
            }),
            Plan::Limit { input, limit, offset } => {
                let input = match *input {
                    Plan::Sort { input, keys } => {
                        let retain = limit.checked_add(offset).ok_or_else(|| {
                            DbError::NumericOverflow("LIMIT + OFFSET overflow".into())
                        })?;
                        Operator::Sort(SortOperator::new(
                            *input,
                            keys,
                            runtime.clone(),
                            Some(retain),
                        )?)
                    }
                    input => Operator::new(input, runtime.clone())?,
                };
                Ok(Operator::Limit {
                    input: Box::new(input),
                    limit,
                    offset,
                    skipped: 0,
                    returned: 0,
                })
            }
        }
    }

    fn next(&mut self) -> Result<Option<EvalRow>> {
        match self {
            Operator::Scan(scan) => scan.next(),
            Operator::IndexScan(scan) => scan.next(),
            Operator::Filter {
                input,
                predicate,
                local,
                runtime,
            } => {
                while let Some(row) = input.next()? {
                    let value = if *local {
                        runtime.local_expression(predicate, &row)?
                    } else {
                        runtime.expression(predicate, &row)?
                    };
                    if is_true(&value) {
                        return Ok(Some(row));
                    }
                }
                Ok(None)
            }
            Operator::Project { input, exprs, runtime } => {
                let Some(mut row) = input.next()? else {
                    return Ok(None);
                };
                let mut projected = Vec::with_capacity(exprs.len());
                for expr in exprs {
                    projected.push(runtime.expression(expr, &row)?);
                }
                row.values = projected;
                Ok(Some(row))
            }
            Operator::Join(join) => join.next(),
            Operator::Sort(sort) => sort.next(),
            Operator::Aggregate(aggregate) => aggregate.next(),
            Operator::Distinct {
                input,
                seen,
                runtime,
            } => {
                while let Some(row) = input.next()? {
                    if seen.contains(&row.values) {
                        continue;
                    }
                    runtime.workspace.charge(
                        distinct_row_charge(&row.values),
                        "evaluating SELECT DISTINCT",
                    )?;
                    seen.try_reserve(1).map_err(|_| {
                        runtime
                            .workspace
                            .allocation_error("evaluating SELECT DISTINCT")
                    })?;
                    seen.insert(row.values.clone());
                    return Ok(Some(row));
                }
                Ok(None)
            }
            Operator::Limit {
                input,
                limit,
                offset,
                skipped,
                returned,
            } => {
                if *returned >= *limit {
                    return Ok(None);
                }
                while *skipped < *offset {
                    if input.next()?.is_none() {
                        return Ok(None);
                    }
                    *skipped += 1;
                }
                let Some(row) = input.next()? else {
                    return Ok(None);
                };
                *returned += 1;
                Ok(Some(row))
            }
        }
    }
}

struct ScanOperator {
    def: TableDef,
    columns: Vec<usize>,
    cursor: Cursor,
    runtime: Arc<QueryRuntime>,
}

impl ScanOperator {
    fn new(
        table: String,
        columns: Vec<usize>,
        runtime: Arc<QueryRuntime>,
    ) -> Result<ScanOperator> {
        let def = lock_unpoisoned(&runtime.shared.catalog)
            .get(&table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
        let cursor = {
            let mut stats = lock_unpoisoned(&runtime.stats);
            btree::range(
                &runtime.shared.pool,
                def.row_root,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut stats,
            )?
        };
        Ok(ScanOperator {
            def,
            columns,
            cursor,
            runtime,
        })
    }

    fn next(&mut self) -> Result<Option<EvalRow>> {
        let next = {
            let mut stats = lock_unpoisoned(&self.runtime.stats);
            self.cursor.next(&mut stats)?
        };
        let Some((_, value)) = next else {
            return Ok(None);
        };
        lock_unpoisoned(&self.runtime.stats).rows_visited += 1;
        let row = catalog_v1::decode_row(&self.def, &value)?;
        Ok(Some(EvalRow::new(project_scan_row(
            &self.def,
            row,
            &self.columns,
        )?)))
    }
}

struct IndexScanOperator {
    def: TableDef,
    index: IndexChoice,
    prefix: Vec<u8>,
    columns: Vec<usize>,
    cursor: Cursor,
    runtime: Arc<QueryRuntime>,
}

impl IndexScanOperator {
    fn new(
        table: String,
        index: IndexChoice,
        range: planner::KeyRange,
        columns: Vec<usize>,
        runtime: Arc<QueryRuntime>,
    ) -> Result<IndexScanOperator> {
        let def = lock_unpoisoned(&runtime.shared.catalog)
            .get(&table)
            .cloned()
            .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
        let root = match &index {
            IndexChoice::PrimaryKey => def.row_root,
            IndexChoice::Secondary(name) => def
                .indexes
                .iter()
                .find(|candidate| candidate.name == *name)
                .ok_or_else(|| DbError::UnknownIndex(name.clone()))?
                .root,
        };
        let prefix = match (&index, &range.start) {
            (IndexChoice::Secondary(name), Bound::Included(prefix) | Bound::Excluded(prefix))
                if def.indexes.iter().any(|candidate| {
                    candidate.name == *name && !candidate.unique
                }) => prefix.clone(),
            _ => Vec::new(),
        };
        let cursor = {
            let mut stats = lock_unpoisoned(&runtime.stats);
            btree::range(
                &runtime.shared.pool,
                root,
                range.start,
                range.end,
                &mut stats,
            )?
        };
        Ok(IndexScanOperator {
            def,
            index,
            prefix,
            columns,
            cursor,
            runtime,
        })
    }

    fn next(&mut self) -> Result<Option<EvalRow>> {
        loop {
            let next = {
                let mut stats = lock_unpoisoned(&self.runtime.stats);
                self.cursor.next(&mut stats)?
            };
            let Some((index_key, value)) = next else {
                return Ok(None);
            };
            lock_unpoisoned(&self.runtime.stats).rows_visited += 1;

            let value = match &self.index {
                IndexChoice::PrimaryKey => value,
                IndexChoice::Secondary(name) => {
                    let unique = self
                        .def
                        .indexes
                        .iter()
                        .find(|candidate| candidate.name == *name)
                        .ok_or_else(|| DbError::UnknownIndex(name.clone()))?
                        .unique;
                    let row_key = if unique {
                        value
                    } else {
                        if self.prefix.is_empty()
                            || index_key.len() <= self.prefix.len()
                            || !index_key.starts_with(&self.prefix)
                        {
                            return Err(DbError::PageCorrupted(format!(
                                "index {name}: malformed non-unique key"
                            )));
                        }
                        let suffix = &index_key[self.prefix.len()..];
                        // TEXT escapes an embedded NUL as 00 FF. Consequently
                        // encode('a') is a byte prefix of encode('a\\0b').
                        // The latter also lies in the former's lexical range,
                        // but FF cannot begin a row key and marks a non-match.
                        if suffix.first() == Some(&0xFF) {
                            continue;
                        }
                        suffix.to_vec()
                    };
                    if row_key.is_empty() {
                        return Err(DbError::PageCorrupted(format!(
                            "index {name}: entry has an empty row key"
                        )));
                    }
                    let mut stats = lock_unpoisoned(&self.runtime.stats);
                    let mut pool = self.runtime.shared.pool_guard();
                    btree::search(&mut pool, self.def.row_root, &row_key, &mut stats)?
                        .ok_or_else(|| {
                            DbError::PageCorrupted(format!(
                                "index {name}: dangling row reference"
                            ))
                        })?
                }
            };
            let row = catalog_v1::decode_row(&self.def, &value)?;
            return Ok(Some(EvalRow::new(project_scan_row(
                &self.def,
                row,
                &self.columns,
            )?)));
        }
    }
}

fn project_scan_row(def: &TableDef, row: Row, columns: &[usize]) -> Result<Row> {
    columns
        .iter()
        .map(|column| {
            row.get(*column).cloned().ok_or_else(|| {
                DbError::Internal(format!(
                    "plan requests out-of-bounds column {column} from {}",
                    def.name
                ))
            })
        })
        .collect()
}

struct JoinOperator {
    kind: JoinKind,
    left: Box<Operator>,
    right_plan: Plan,
    right: Option<Box<Operator>>,
    current_left: Option<EvalRow>,
    matched: bool,
    on: BoundExpr,
    right_width: Width,
    runtime: Arc<QueryRuntime>,
}

impl JoinOperator {
    fn next(&mut self) -> Result<Option<EvalRow>> {
        loop {
            if self.current_left.is_none() {
                let Some(left) = self.left.next()? else {
                    return Ok(None);
                };
                self.current_left = Some(left);
                self.matched = false;
                self.right = Some(Box::new(Operator::new(
                    self.right_plan.clone(),
                    self.runtime.clone(),
                )?));
            }

            let right_result = self
                .right
                .as_mut()
                .expect("a current left row has a right input")
                .next()?;
            if let Some(right) = right_result {
                let left = self.current_left.as_ref().expect("left row present");
                let joined = EvalRow::join(left, &right);
                lock_unpoisoned(&self.runtime.stats).rows_visited += 1;
                if is_true(&self.runtime.expression(&self.on, &joined)?) {
                    self.matched = true;
                    return Ok(Some(joined));
                }
                continue;
            }

            let left = self.current_left.take().expect("left row present");
            self.right.take();
            if self.kind == JoinKind::Left && !self.matched {
                let null_right = EvalRow::nulls(self.right_width.values, self.right_width.source);
                return Ok(Some(EvalRow::join(&left, &null_right)));
            }
        }
    }
}

struct SortRow {
    row: EvalRow,
    keys: Vec<Value>,
    directions: Arc<Vec<bool>>,
}

impl Ord for SortRow {
    fn cmp(&self, other: &Self) -> Ordering {
        for (index, (left, right)) in self.keys.iter().zip(other.keys.iter()).enumerate() {
            let ordering = total_order(left, right);
            let ordering = if self.directions[index] {
                ordering.reverse()
            } else {
                ordering
            };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for SortRow {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for SortRow {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for SortRow {}

struct SortOperator {
    input: Option<Box<Operator>>,
    keys: Vec<(BoundExpr, bool)>,
    directions: Arc<Vec<bool>>,
    row_limit: Option<u64>,
    rows: Option<std::vec::IntoIter<SortRow>>,
    done: bool,
    runtime: Arc<QueryRuntime>,
}

impl SortOperator {
    fn new(
        input: Plan,
        keys: Vec<(BoundExpr, bool)>,
        runtime: Arc<QueryRuntime>,
        row_limit: Option<u64>,
    ) -> Result<SortOperator> {
        let mut directions = Vec::new();
        directions.try_reserve_exact(keys.len()).map_err(|_| {
            runtime.workspace.allocation_error("creating a sort")
        })?;
        directions.extend(keys.iter().map(|(_, descending)| *descending));
        Ok(SortOperator {
            input: Some(Box::new(Operator::new(input, runtime.clone())?)),
            keys,
            directions: Arc::new(directions),
            row_limit,
            rows: None,
            done: false,
            runtime,
        })
    }

    fn next(&mut self) -> Result<Option<EvalRow>> {
        if self.done {
            return Ok(None);
        }
        if self.rows.is_none() {
            let result = self.materialize();
            match result {
                Ok(rows) => self.rows = Some(rows),
                Err(error) => {
                    self.done = true;
                    self.input.take();
                    return Err(error);
                }
            }
        }
        let next = self
            .rows
            .as_mut()
            .and_then(Iterator::next)
            .map(|sorted| sorted.row);
        if next.is_none() {
            self.done = true;
        }
        Ok(next)
    }

    fn materialize(&mut self) -> Result<std::vec::IntoIter<SortRow>> {
        let mut input = self.input.take().expect("sort input is materialized once");
        let row_limit = self
            .row_limit
            .map(|limit| usize::try_from(limit).unwrap_or(usize::MAX));
        if row_limit == Some(0) {
            return Ok(Vec::new().into_iter());
        }

        // Without LIMIT the heap is only a fallibly allocated staging area. With
        // LIMIT its root is the worst retained row, so ORDER BY + LIMIT/OFFSET is
        // a bounded Top-K operator rather than a full-input materialization.
        let mut rows = BinaryHeap::new();
        while let Some(row) = input.next()? {
            let mut keys = Vec::new();
            keys.try_reserve_exact(self.keys.len()).map_err(|_| {
                self.runtime.workspace.allocation_error("sorting rows")
            })?;
            for (expr, _) in &self.keys {
                keys.push(self.runtime.expression(expr, &row)?);
            }
            let sorted = SortRow {
                row,
                keys,
                directions: self.directions.clone(),
            };
            match row_limit {
                None => {
                    let charge = sort_row_charge(&sorted.row, &sorted.keys);
                    self.runtime.workspace.charge(charge, "sorting rows")?;
                    rows.try_reserve(1).map_err(|_| {
                        self.runtime.workspace.allocation_error("sorting rows")
                    })?;
                    rows.push(sorted);
                }
                Some(limit) if rows.len() < limit => {
                    let charge = sort_row_charge(&sorted.row, &sorted.keys);
                    self.runtime.workspace.charge(charge, "sorting Top-K rows")?;
                    rows.try_reserve(1).map_err(|_| {
                        self.runtime.workspace.allocation_error("sorting Top-K rows")
                    })?;
                    rows.push(sorted);
                }
                Some(_) => {
                    let worst = rows.peek().expect("a full Top-K heap has a root");
                    if sorted.cmp(worst) != Ordering::Less {
                        continue;
                    }
                    let previous = sort_row_charge(&worst.row, &worst.keys);
                    let retained = sort_row_charge(&sorted.row, &sorted.keys);
                    if retained > previous {
                        self.runtime.workspace.charge(
                            retained - previous,
                            "replacing a Top-K row",
                        )?;
                    }
                    rows.pop();
                    rows.try_reserve(1).map_err(|_| {
                        self.runtime.workspace.allocation_error("replacing a Top-K row")
                    })?;
                    rows.push(sorted);
                }
            }
        }

        // The unstable sort is in-place; a stable sort would allocate an
        // unaccounted scratch buffer proportional to the number of rows.
        let mut rows = rows.into_vec();
        rows.sort_unstable_by(|left, right| left.cmp(right));
        Ok(rows.into_iter())
    }
}

struct AggregateOperator {
    input: Option<Box<Operator>>,
    group_by: Vec<BoundExpr>,
    aggs: Vec<planner::AggSpec>,
    having: Option<BoundExpr>,
    input_width: Width,
    rows: Option<std::vec::IntoIter<EvalRow>>,
    done: bool,
    runtime: Arc<QueryRuntime>,
}

struct GroupAccum {
    row: EvalRow,
    states: Vec<AggAccum>,
}

struct AggAccum {
    seen: HashSet<Value>,
    count: u64,
    sum: Option<i64>,
    extreme: Option<Value>,
}

impl AggAccum {
    fn new() -> AggAccum {
        AggAccum {
            seen: HashSet::new(),
            count: 0,
            sum: None,
            extreme: None,
        }
    }

    fn update(
        &mut self,
        spec: &planner::AggSpec,
        row: &EvalRow,
        runtime: &QueryRuntime,
    ) -> Result<()> {
        let value = match &spec.arg {
            Some(arg) => Some(runtime.expression(arg, row)?),
            None => None,
        };
        if spec.distinct {
            if let Some(value) = &value {
                if value.is_null() {
                    return Ok(());
                }
                if self.seen.contains(value) {
                    return Ok(());
                }
                runtime.workspace.charge(
                    distinct_value_charge(value),
                    "evaluating aggregate DISTINCT",
                )?;
                self.seen.try_reserve(1).map_err(|_| {
                    runtime
                        .workspace
                        .allocation_error("evaluating aggregate DISTINCT")
                })?;
                self.seen.insert(value.clone());
            }
        }
        match spec.func {
            AggFunc::Count => {
                if value.as_ref().is_none_or(|value| !value.is_null()) {
                    self.count = self.count.checked_add(1).ok_or_else(|| {
                        DbError::NumericOverflow("COUNT overflow".into())
                    })?;
                }
            }
            AggFunc::Sum | AggFunc::Avg => {
                let Some(value) = value else {
                    return Err(DbError::InvalidOperation(
                        "SUM/AVG requires an expression".into(),
                    ));
                };
                if value.is_null() {
                    return Ok(());
                }
                let Value::BigInt(value) = value else {
                    return Err(DbError::TypeMismatch {
                        expected: DataType::BigInt,
                        found: value.data_type().expect("non-NULL has a type"),
                    });
                };
                self.sum = Some(
                    self.sum
                        .unwrap_or(0)
                        .checked_add(value)
                        .ok_or_else(|| DbError::NumericOverflow("SUM overflow".into()))?,
                );
                self.count = self.count.checked_add(1).ok_or_else(|| {
                    DbError::NumericOverflow("AVG count overflow".into())
                })?;
            }
            AggFunc::Min | AggFunc::Max => {
                let Some(value) = value else {
                    return Err(DbError::InvalidOperation(
                        "MIN/MAX requires an expression".into(),
                    ));
                };
                if value.is_null() {
                    return Ok(());
                }
                let replace = match (&self.extreme, spec.func) {
                    (None, _) => true,
                    (Some(current), AggFunc::Min) => total_order(&value, current).is_lt(),
                    (Some(current), AggFunc::Max) => total_order(&value, current).is_gt(),
                    _ => false,
                };
                if replace {
                    let previous = self.extreme.as_ref().map_or(0, value_charge);
                    let retained = value_charge(&value);
                    if retained > previous {
                        runtime.workspace.charge(
                            retained - previous,
                            "updating MIN/MAX state",
                        )?;
                    }
                    self.extreme = Some(value);
                }
            }
        }
        Ok(())
    }

    fn finish(self, spec: &planner::AggSpec) -> Result<Value> {
        let value = match spec.func {
            AggFunc::Count => Value::BigInt(i64::try_from(self.count).map_err(|_| {
                DbError::NumericOverflow("COUNT result exceeds BIGINT".into())
            })?),
            AggFunc::Sum => self.sum.map_or(Value::Null, Value::BigInt),
            AggFunc::Avg => {
                if self.count == 0 {
                    Value::Null
                } else {
                    let count = i64::try_from(self.count).map_err(|_| {
                        DbError::NumericOverflow("AVG count exceeds BIGINT".into())
                    })?;
                    let sum = self.sum.unwrap_or(0);
                    Value::BigInt(sum.checked_div(count).ok_or_else(|| {
                        DbError::NumericOverflow("AVG overflow".into())
                    })?)
                }
            }
            AggFunc::Min | AggFunc::Max => self.extreme.unwrap_or(Value::Null),
        };
        Ok(value)
    }
}

impl AggregateOperator {
    fn next(&mut self) -> Result<Option<EvalRow>> {
        if self.done {
            return Ok(None);
        }
        if self.rows.is_none() {
            match self.materialize() {
                Ok(rows) => self.rows = Some(rows),
                Err(error) => {
                    self.done = true;
                    self.input.take();
                    return Err(error);
                }
            }
        }
        let next = self.rows.as_mut().and_then(Iterator::next);
        if next.is_none() {
            self.done = true;
        }
        Ok(next)
    }

    fn materialize(&mut self) -> Result<std::vec::IntoIter<EvalRow>> {
        let mut input = self
            .input
            .take()
            .expect("aggregate input is materialized once");
        let mut groups: Vec<GroupAccum> = Vec::new();
        let mut positions: HashMap<Vec<Value>, usize> = HashMap::new();
        while let Some(row) = input.next()? {
            let mut key = Vec::new();
            key.try_reserve_exact(self.group_by.len()).map_err(|_| {
                self.runtime.workspace.allocation_error("grouping rows")
            })?;
            for expr in &self.group_by {
                key.push(self.runtime.expression(expr, &row)?);
            }
            let position = match positions.get(&key) {
                Some(position) => *position,
                None => {
                    let position = groups.len();
                    self.runtime.workspace.charge(
                        new_group_charge(&row, &key, self.aggs.len()),
                        "grouping rows",
                    )?;
                    positions.try_reserve(1).map_err(|_| {
                        self.runtime.workspace.allocation_error("grouping rows")
                    })?;
                    groups.try_reserve(1).map_err(|_| {
                        self.runtime.workspace.allocation_error("grouping rows")
                    })?;
                    let states = new_agg_states(self.aggs.len(), &self.runtime.workspace)?;
                    positions.insert(key, position);
                    groups.push(GroupAccum {
                        row: row.clone(),
                        states,
                    });
                    position
                }
            };
            for (state, spec) in groups[position].states.iter_mut().zip(self.aggs.iter()) {
                state.update(spec, &row, &self.runtime)?;
            }
        }
        if groups.is_empty() && self.group_by.is_empty() {
            let row = EvalRow::nulls(self.input_width.values, self.input_width.source);
            self.runtime.workspace.charge(
                new_group_charge(&row, &[], self.aggs.len()),
                "creating an empty aggregate group",
            )?;
            groups.try_reserve(1).map_err(|_| {
                self.runtime
                    .workspace
                    .allocation_error("creating an empty aggregate group")
            })?;
            groups.push(GroupAccum {
                row,
                states: new_agg_states(self.aggs.len(), &self.runtime.workspace)?,
            });
        }

        let mut output = Vec::new();
        for group in groups {
            let mut values = Vec::new();
            values.try_reserve_exact(group.states.len()).map_err(|_| {
                self.runtime
                    .workspace
                    .allocation_error("finishing aggregate groups")
            })?;
            for (state, spec) in group.states.into_iter().zip(self.aggs.iter()) {
                let value = state.finish(spec)?;
                values.push((
                    BoundExpr::Aggregate {
                        func: spec.func,
                        arg: spec.arg.clone().map(Box::new),
                        distinct: spec.distinct,
                    },
                    value,
                ));
            }
            let mut row = group.row;
            row.group = Some(Arc::new(GroupResult { aggregates: values }));
            if let Some(having) = &self.having {
                if !is_true(&self.runtime.expression(having, &row)?) {
                    continue;
                }
            }
            self.runtime.workspace.charge(
                aggregate_result_charge(&row),
                "retaining aggregate output",
            )?;
            output.try_reserve(1).map_err(|_| {
                self.runtime
                    .workspace
                    .allocation_error("retaining aggregate output")
            })?;
            output.push(row);
        }
        Ok(output.into_iter())
    }
}

fn new_agg_states(count: usize, workspace: &QueryWorkspace) -> Result<Vec<AggAccum>> {
    let mut states = Vec::new();
    states
        .try_reserve_exact(count)
        .map_err(|_| workspace.allocation_error("creating aggregate state"))?;
    states.extend((0..count).map(|_| AggAccum::new()));
    Ok(states)
}

fn value_charge(value: &Value) -> usize {
    size_of::<Value>().saturating_add(match value {
        Value::Text(value) => value.len(),
        _ => 0,
    })
}

fn values_charge(values: &[Value]) -> usize {
    values.iter().fold(size_of::<Vec<Value>>(), |total, value| {
        total.saturating_add(value_charge(value))
    })
}

fn eval_row_charge(row: &EvalRow) -> usize {
    size_of::<EvalRow>()
        .saturating_add(values_charge(&row.values))
        .saturating_add(values_charge(&row.source))
        .saturating_add(
            row.group
                .as_ref()
                .map_or(0, |group| group_result_charge(group)),
        )
}

fn bound_expr_charge(expr: &BoundExpr) -> usize {
    let own = size_of::<BoundExpr>();
    match expr {
        BoundExpr::Literal(value) => own.saturating_add(value_charge(value)),
        BoundExpr::Param(_)
        | BoundExpr::Column { .. }
        | BoundExpr::Exists { .. }
        | BoundExpr::ScalarSubquery(_) => own,
        BoundExpr::Binary { left, right, .. } => own
            .saturating_add(bound_expr_charge(left))
            .saturating_add(bound_expr_charge(right)),
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            own.saturating_add(bound_expr_charge(operand))
        }
        BoundExpr::InList { operand, list, .. } => list.iter().fold(
            own.saturating_add(bound_expr_charge(operand)),
            |total, item| total.saturating_add(bound_expr_charge(item)),
        ),
        BoundExpr::InSubquery { operand, .. } => {
            own.saturating_add(bound_expr_charge(operand))
        }
        BoundExpr::Aggregate { arg, .. } => own.saturating_add(
            arg.as_deref().map_or(0, bound_expr_charge),
        ),
    }
}

fn group_result_charge(group: &GroupResult) -> usize {
    group.aggregates.iter().fold(
        size_of::<GroupResult>().saturating_add(size_of::<Vec<(BoundExpr, Value)>>()),
        |total, (expr, value)| {
            total
                .saturating_add(size_of::<(BoundExpr, Value)>())
                .saturating_add(bound_expr_charge(expr))
                .saturating_add(value_charge(value))
        },
    )
}

fn new_group_charge(row: &EvalRow, key: &[Value], agg_count: usize) -> usize {
    size_of::<GroupAccum>()
        .saturating_add(eval_row_charge(row))
        .saturating_add(size_of::<Vec<AggAccum>>())
        .saturating_add(size_of::<AggAccum>().saturating_mul(agg_count))
        .saturating_add(size_of::<(Vec<Value>, usize)>())
        .saturating_add(values_charge(key))
}

fn sort_row_charge(row: &EvalRow, keys: &[Value]) -> usize {
    size_of::<SortRow>()
        .saturating_add(eval_row_charge(row))
        .saturating_add(values_charge(keys))
}

fn distinct_row_charge(row: &[Value]) -> usize {
    values_charge(row).saturating_add(size_of::<usize>())
}

fn distinct_value_charge(value: &Value) -> usize {
    value_charge(value).saturating_add(size_of::<usize>())
}

fn subquery_row_charge(row: &[Value]) -> usize {
    size_of::<Row>().saturating_add(values_charge(row))
}

fn aggregate_result_charge(row: &EvalRow) -> usize {
    size_of::<EvalRow>().saturating_add(
        row.group
            .as_ref()
            .map_or(0, |group| group_result_charge(group)),
    )
}

pub(crate) fn execute_write(
    bound: &BoundStatement,
    shared: Arc<Shared>,
    params: &[Value],
    owner: TxnId,
    undo: &mut UndoLog,
) -> Result<ExecOutcome> {
    let stats = Arc::new(Mutex::new(ExecStats::default()));
    let (kind, affected) = match &bound.kind {
        BoundKind::Insert { table, columns, rows } => {
            let runtime = QueryRuntime::for_write(shared.clone(), params.to_vec(), &[], stats.clone())?;
            let empty = EvalRow::new(Vec::new());
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let mut affected = 0u64;
            for values in rows {
                let table_def = catalog
                    .get(table)
                    .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
                let mut row = vec![Value::Null; table_def.columns.len()];
                for (position, expr) in values.iter().enumerate() {
                    let column = *columns.get(position).ok_or_else(|| {
                        DbError::Internal("INSERT column/value arity mismatch".into())
                    })?;
                    let slot = row.get_mut(column).ok_or_else(|| {
                        DbError::UnknownColumn(format!("{table}.column#{column}"))
                    })?;
                    *slot = runtime.expression(expr, &empty)?;
                }
                let mut pool = shared.pool_guard();
                catalog.insert_row(&mut pool, table, row, owner, undo)?;
                affected += 1;
            }
            (OutcomeKind::Insert, affected)
        }
        BoundKind::Update { table, assignments, filter, subqueries } => {
            let runtime = QueryRuntime::for_write(
                shared.clone(),
                params.to_vec(),
                subqueries,
                stats.clone(),
            )?;
            validate_write_scalar_cardinality(bound, &runtime.subqueries)?;
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let def = catalog
                .get(table)
                .cloned()
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let mut cursor = {
                let mut statement_stats = lock_unpoisoned(&stats);
                btree::range(
                    &shared.pool,
                    def.row_root,
                    Bound::Unbounded,
                    Bound::Unbounded,
                    &mut statement_stats,
                )?
            };
            let mut changes = Vec::new();
            loop {
                let next = {
                    let mut statement_stats = lock_unpoisoned(&stats);
                    cursor.next(&mut statement_stats)?
                };
                let Some((key, value)) = next else {
                    break;
                };
                lock_unpoisoned(&stats).rows_visited += 1;
                let old_row = catalog_v1::decode_row(&def, &value)?;
                let eval_row = EvalRow::new(old_row.clone());
                if let Some(predicate) = filter {
                    if !is_true(&runtime.expression(predicate, &eval_row)?) {
                        continue;
                    }
                }
                let mut new_row = old_row;
                for (column, expr) in assignments {
                    let value = runtime.expression(expr, &eval_row)?;
                    let slot = new_row.get_mut(*column).ok_or_else(|| {
                        DbError::UnknownColumn(format!("{table}.column#{column}"))
                    })?;
                    *slot = value;
                }
                changes.push((key, new_row));
            }
            let affected = changes.len() as u64;
            for (key, row) in changes {
                let mut pool = shared.pool_guard();
                catalog.update_row(&mut pool, table, &key, row, owner, undo)?;
            }
            (OutcomeKind::Update, affected)
        }
        BoundKind::Delete { table, filter, subqueries } => {
            let runtime = QueryRuntime::for_write(
                shared.clone(),
                params.to_vec(),
                subqueries,
                stats.clone(),
            )?;
            validate_write_scalar_cardinality(bound, &runtime.subqueries)?;
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let def = catalog
                .get(table)
                .cloned()
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let mut cursor = {
                let mut statement_stats = lock_unpoisoned(&stats);
                btree::range(
                    &shared.pool,
                    def.row_root,
                    Bound::Unbounded,
                    Bound::Unbounded,
                    &mut statement_stats,
                )?
            };
            let mut keys = Vec::new();
            loop {
                let next = {
                    let mut statement_stats = lock_unpoisoned(&stats);
                    cursor.next(&mut statement_stats)?
                };
                let Some((key, value)) = next else {
                    break;
                };
                lock_unpoisoned(&stats).rows_visited += 1;
                let row = catalog_v1::decode_row(&def, &value)?;
                if let Some(predicate) = filter {
                    if !is_true(&runtime.expression(predicate, &EvalRow::new(row))?) {
                        continue;
                    }
                }
                keys.push(key);
            }
            let mut affected = 0u64;
            for key in keys {
                let mut pool = shared.pool_guard();
                if catalog.delete_row(&mut pool, table, &key, owner, undo)? {
                    affected += 1;
                }
            }
            (OutcomeKind::Delete, affected)
        }
        BoundKind::CreateTable(def) => {
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let mut pool = shared.pool_guard();
            let mut meta = Meta::new();
            catalog.create_table(&mut pool, &mut meta, def.clone(), owner, undo)?;
            (OutcomeKind::CreateTable, 0)
        }
        BoundKind::DropTable { table } => {
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let mut pool = shared.pool_guard();
            let mut meta = Meta::new();
            catalog.drop_table(&mut pool, &mut meta, table, owner, undo)?;
            (OutcomeKind::DropTable, 0)
        }
        BoundKind::CreateIndex { name, table, column, unique } => {
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let mut pool = shared.pool_guard();
            let mut meta = Meta::new();
            catalog.create_index(
                &mut pool,
                &mut meta,
                name,
                table,
                *column,
                *unique,
                owner,
                undo,
            )?;
            (OutcomeKind::CreateIndex, 0)
        }
        BoundKind::DropIndex { name } => {
            let mut catalog = lock_unpoisoned(&shared.catalog);
            let mut pool = shared.pool_guard();
            let mut meta = Meta::new();
            catalog.drop_index(&mut pool, &mut meta, name, owner, undo)?;
            (OutcomeKind::DropIndex, 0)
        }
        _ => {
            return Err(DbError::InvalidOperation(
                "statement is not a write operation".into(),
            ));
        }
    };
    Ok(ExecOutcome {
        kind,
        columns: Vec::new(),
        rows: Vec::new(),
        affected,
        stats: *lock_unpoisoned(&stats),
        explain: None,
    })
}

fn eval_expr(expr: &BoundExpr, row: &EvalRow, runtime: &QueryRuntime) -> Result<Value> {
    eval_expr_impl(expr, row, runtime, false)
}

/// `local` is used only by filters directly above a single-table access path.
/// Such rows contain just that table's compact projection, not the final JOIN
/// row, so their source offset is zero rather than the query-wide offset.
fn eval_expr_impl(
    expr: &BoundExpr,
    row: &EvalRow,
    runtime: &QueryRuntime,
    local: bool,
) -> Result<Value> {
    match expr {
        BoundExpr::Literal(value) => Ok(value.clone()),
        BoundExpr::Param(index) => {
            let position = index.checked_sub(1).ok_or_else(|| {
                DbError::InvalidOperation("parameter positions are one-based".into())
            })?;
            runtime.params.get(position).cloned().ok_or(DbError::ParameterCount {
                expected: *index,
                found: runtime.params.len(),
            })
        }
        BoundExpr::Column { source, index } => {
            if runtime.sources.is_empty() {
                // UPDATE/DELETE expressions still operate on complete stored rows.
                return row.source.get(*index).cloned().ok_or_else(|| {
                    DbError::Internal(format!(
                        "row has no value for source {source}, column {index}"
                    ))
                });
            }
            let layout = runtime.sources.get(*source).ok_or_else(|| {
                DbError::Internal(format!("unknown bound source {source}"))
            })?;
            let compact = layout
                .column_slots
                .get(*index)
                .and_then(|slot| *slot)
                .ok_or_else(|| {
                    DbError::Internal(format!(
                        "source {source}, column {index} was not included in the scan projection"
                    ))
                })?;
            let offset = if local { 0 } else { layout.offset };
            row.source
                .get(offset + compact)
                .cloned()
                .ok_or_else(|| {
                    DbError::Internal(format!(
                        "row has no value for source {source}, column {index}"
                    ))
                })
        }
        BoundExpr::Binary { op, left, right } => {
            if matches!(op, BinaryOp::And | BinaryOp::Or) {
                let left = logical_operand(eval_expr_impl(left, row, runtime, local)?)?;
                let right = logical_operand(eval_expr_impl(right, row, runtime, local)?)?;
                return match op {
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
                };
            }
            let left = eval_expr_impl(left, row, runtime, local)?;
            let right = eval_expr_impl(right, row, runtime, local)?;
            eval_binary(*op, left, right)
        }
        BoundExpr::Unary { op, operand } => {
            let value = eval_expr_impl(operand, row, runtime, local)?;
            match op {
                UnaryOp::Not => match logical_operand(value)? {
                    Some(value) => Ok(Value::Boolean(!value)),
                    None => Ok(Value::Null),
                },
                UnaryOp::Neg => match value {
                    Value::Null => Ok(Value::Null),
                    Value::BigInt(value) => value
                        .checked_neg()
                        .map(Value::BigInt)
                        .ok_or_else(|| DbError::NumericOverflow("negation overflow".into())),
                    other => Err(DbError::TypeMismatch {
                        expected: DataType::BigInt,
                        found: other.data_type().expect("non-NULL has a type"),
                    }),
                },
            }
        }
        BoundExpr::IsNull { operand, negated } => {
            let is_null = eval_expr_impl(operand, row, runtime, local)?.is_null();
            Ok(Value::Boolean(if *negated { !is_null } else { is_null }))
        }
        BoundExpr::InList { operand, list, negated } => {
            let operand = eval_expr_impl(operand, row, runtime, local)?;
            if list.is_empty() {
                return Ok(Value::Boolean(*negated));
            }
            if operand.is_null() {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for item in list {
                let item = eval_expr_impl(item, row, runtime, local)?;
                if item.is_null() {
                    saw_null = true;
                } else if eval_binary(BinaryOp::Eq, operand.clone(), item)?
                    == Value::Boolean(true)
                {
                    return Ok(Value::Boolean(!*negated));
                }
            }
            if saw_null {
                Ok(Value::Null)
            } else {
                Ok(Value::Boolean(*negated))
            }
        }
        BoundExpr::InSubquery { operand, query, negated } => {
            let rows = runtime.subqueries.get(*query).ok_or_else(|| {
                DbError::Internal(format!("missing materialized subquery {query}"))
            })?;
            let operand = eval_expr_impl(operand, row, runtime, local)?;
            if rows.is_empty() {
                return Ok(Value::Boolean(*negated));
            }
            if operand.is_null() {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for subrow in rows {
                let value = subrow.first().cloned().ok_or_else(|| {
                    DbError::InvalidOperation("IN subquery returned no columns".into())
                })?;
                if value.is_null() {
                    saw_null = true;
                } else if eval_binary(BinaryOp::Eq, operand.clone(), value)?
                    == Value::Boolean(true)
                {
                    return Ok(Value::Boolean(!*negated));
                }
            }
            if saw_null {
                Ok(Value::Null)
            } else {
                Ok(Value::Boolean(*negated))
            }
        }
        BoundExpr::Exists { query, negated } => {
            let exists = !runtime
                .subqueries
                .get(*query)
                .ok_or_else(|| {
                    DbError::Internal(format!("missing materialized subquery {query}"))
                })?
                .is_empty();
            Ok(Value::Boolean(if *negated { !exists } else { exists }))
        }
        BoundExpr::ScalarSubquery(query) => {
            let rows = runtime.subqueries.get(*query).ok_or_else(|| {
                DbError::Internal(format!("missing materialized subquery {query}"))
            })?;
            match rows.len() {
                0 => Ok(Value::Null),
                1 => rows[0].first().cloned().ok_or_else(|| {
                    DbError::InvalidOperation("scalar subquery returned no columns".into())
                }),
                _ => Err(DbError::InvalidOperation(
                    "scalar subquery returned more than one row".into(),
                )),
            }
        }
        BoundExpr::Aggregate { .. } => {
            let group = row.group.as_ref().ok_or_else(|| {
                DbError::InvalidOperation("aggregate expression outside aggregation".into())
            })?;
            group
                .aggregates
                .iter()
                .find(|(candidate, _)| candidate == expr)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| DbError::Internal("aggregate result was not planned".into()))
        }
    }
}

fn logical_operand(value: Value) -> Result<Option<bool>> {
    match value {
        Value::Boolean(value) => Ok(Some(value)),
        Value::Null => Ok(None),
        other => Err(DbError::TypeMismatch {
            expected: DataType::Boolean,
            found: other.data_type().expect("non-NULL has a type"),
        }),
    }
}

fn eval_binary(op: BinaryOp, left: Value, right: Value) -> Result<Value> {
    if matches!(
        op,
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod
    ) {
        if left.is_null() || right.is_null() {
            return Ok(Value::Null);
        }
        let (left, right) = match (left, right) {
            (Value::BigInt(left), Value::BigInt(right)) => (left, right),
            (left, right) => {
                let found = if !matches!(left, Value::BigInt(_)) {
                    left.data_type().expect("non-NULL has a type")
                } else {
                    right.data_type().expect("non-NULL has a type")
                };
                return Err(DbError::TypeMismatch {
                    expected: DataType::BigInt,
                    found,
                });
            }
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
            _ => unreachable!(),
        };
        return value
            .map(Value::BigInt)
            .ok_or_else(|| DbError::NumericOverflow("arithmetic overflow".into()));
    }

    if left.is_null() || right.is_null() {
        return Ok(Value::Null);
    }
    let expected = left.data_type().expect("non-NULL has a type");
    let found = right.data_type().expect("non-NULL has a type");
    if expected != found {
        return Err(DbError::TypeMismatch { expected, found });
    }
    match op {
        BinaryOp::Eq => Ok(Value::Boolean(left == right)),
        BinaryOp::Ne => Ok(Value::Boolean(left != right)),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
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
                BinaryOp::Lt => ordering.is_lt(),
                BinaryOp::Le => ordering.is_le(),
                BinaryOp::Gt => ordering.is_gt(),
                BinaryOp::Ge => ordering.is_ge(),
                _ => unreachable!(),
            }))
        }
        BinaryOp::And | BinaryOp::Or => Err(DbError::Internal(
            "logical operator passed to binary value evaluation".into(),
        )),
        BinaryOp::Add
        | BinaryOp::Sub
        | BinaryOp::Mul
        | BinaryOp::Div
        | BinaryOp::Mod => unreachable!("arithmetic handled above"),
    }
}

fn is_true(value: &Value) -> bool {
    matches!(value, Value::Boolean(true))
}

/// Frozen v1 total order: NULL < FALSE < TRUE < BIGINT < TEXT.
fn total_order(left: &Value, right: &Value) -> Ordering {
    fn rank(value: &Value) -> u8 {
        match value {
            Value::Null => 0,
            Value::Boolean(false) => 1,
            Value::Boolean(true) => 2,
            Value::BigInt(_) => 3,
            Value::Text(_) => 4,
        }
    }
    rank(left).cmp(&rank(right)).then_with(|| match (left, right) {
        (Value::BigInt(left), Value::BigInt(right)) => left.cmp(right),
        (Value::Text(left), Value::Text(right)) => left.cmp(right),
        _ => Ordering::Equal,
    })
}
