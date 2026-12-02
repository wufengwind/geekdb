use crate::error::{DbError, Result};
use crate::v1::ast::{
    AggFunc, BinaryOp, Expr, JoinKind, SelectItem, SelectStmt, Statement, UnaryOp,
};
use crate::v1::catalog_v1::{CatalogCache, ColumnSpec, ForeignKeyDef, TableDef};
use crate::value::{DataType, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct OutputColumn {
    pub label: String,
    pub data_type: Option<DataType>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundExpr {
    Literal(Value),
    Param(usize),
    Column { source: usize, index: usize },
    Binary { op: BinaryOp, left: Box<BoundExpr>, right: Box<BoundExpr> },
    Unary { op: UnaryOp, operand: Box<BoundExpr> },
    IsNull { operand: Box<BoundExpr>, negated: bool },
    InList { operand: Box<BoundExpr>, list: Vec<BoundExpr>, negated: bool },
    InSubquery { operand: Box<BoundExpr>, query: usize, negated: bool },
    Exists { query: usize, negated: bool },
    ScalarSubquery(usize),
    Aggregate { func: AggFunc, arg: Option<Box<BoundExpr>>, distinct: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundSource {
    pub table: String,
    pub alias: Option<String>,
    pub join: Option<(JoinKind, BoundExpr)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundQuery {
    pub distinct: bool,
    pub sources: Vec<BoundSource>,
    pub projection: Vec<BoundExpr>,
    pub filter: Option<BoundExpr>,
    pub group_by: Vec<BoundExpr>,
    pub having: Option<BoundExpr>,
    pub order_by: Vec<(BoundExpr, bool)>,
    pub limit: Option<BoundExpr>,
    pub offset: Option<BoundExpr>,
    pub subqueries: Vec<BoundQuery>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundKind {
    Query(BoundQuery),
    Insert { table: String, columns: Vec<usize>, rows: Vec<Vec<BoundExpr>> },
    Update {
        table: String,
        assignments: Vec<(usize, BoundExpr)>,
        filter: Option<BoundExpr>,
        subqueries: Vec<BoundQuery>,
    },
    Delete { table: String, filter: Option<BoundExpr>, subqueries: Vec<BoundQuery> },
    CreateTable(TableDef),
    DropTable { table: String },
    CreateIndex { name: String, table: String, column: usize, unique: bool },
    DropIndex { name: String },
    Begin,
    BeginRead,
    Commit,
    Rollback,
    Explain(Box<BoundStatement>),
    Checkpoint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundStatement {
    pub output: Vec<OutputColumn>,
    pub param_count: usize,
    pub kind: BoundKind,
}

/// A single column as seen through a relation source (schema only — never rows).
#[derive(Debug, Clone)]
struct Col {
    name: String,
    data_type: DataType,
}

/// One FROM/JOIN relation in the current binding scope.
#[derive(Debug, Clone)]
struct SourceCols {
    qualifier: String,
    columns: Vec<Col>,
}

/// A resolved column reference mapped to its (source slot, column index).
#[derive(Debug, Clone, Copy)]
struct ColRef {
    source: usize,
    index: usize,
    data_type: DataType,
}

/// Per-clause binding flags.
#[derive(Debug, Clone, Copy)]
struct Ctx {
    allow_agg: bool,
    in_agg: bool,
    ddl: bool,
    no_subquery: bool,
}

const SELECT_CTX: Ctx = Ctx { allow_agg: true, in_agg: false, ddl: false, no_subquery: false };
const FILTER_CTX: Ctx = Ctx { allow_agg: false, in_agg: false, ddl: false, no_subquery: false };
const GROUP_CTX: Ctx = Ctx { allow_agg: false, in_agg: false, ddl: false, no_subquery: false };
const DDL_CTX: Ctx = Ctx { allow_agg: false, in_agg: false, ddl: true, no_subquery: false };
const VALUES_CTX: Ctx = Ctx { allow_agg: false, in_agg: false, ddl: false, no_subquery: true };

struct Binder<'a> {
    catalog: &'a CatalogCache,
    param_count: usize,
}

pub fn bind(stmt: &Statement, catalog: &CatalogCache) -> Result<BoundStatement> {
    let mut binder = Binder { catalog, param_count: 0 };
    let (output, kind) = binder.bind_statement(stmt)?;
    Ok(BoundStatement { output, param_count: binder.param_count, kind })
}

/// Re-check bound expressions with the actual parameter values. Binding alone
/// deliberately gives `?` no type; doing this before opening a scan keeps type
/// errors deterministic for empty inputs and independent of index selection.
pub(crate) fn validate_parameters(
    bound: &BoundStatement,
    catalog: &CatalogCache,
    params: &[Value],
) -> Result<()> {
    match &bound.kind {
        BoundKind::Query(query) => validate_query_parameters(query, catalog, params),
        BoundKind::Insert { table, columns, rows } => {
            let def = catalog
                .get(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            for row in rows {
                for (position, expr) in row.iter().enumerate() {
                    let column = columns.get(position).ok_or_else(|| {
                        DbError::Internal("INSERT column/value arity mismatch".into())
                    })?;
                    let expected = def.columns.get(*column).ok_or_else(|| {
                        DbError::Internal("INSERT target column is out of bounds".into())
                    })?.data_type;
                    let found = expression_runtime_type(expr, &[], &[], params, catalog)?;
                    check_eq(Some(expected), found)?;
                }
            }
            Ok(())
        }
        BoundKind::Update { table, assignments, filter, subqueries } => {
            let def = catalog
                .get(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let sources = vec![def];
            for (column, expr) in assignments {
                let expected = def.columns.get(*column).ok_or_else(|| {
                    DbError::Internal("UPDATE target column is out of bounds".into())
                })?.data_type;
                let found = expression_runtime_type(expr, &sources, subqueries, params, catalog)?;
                check_eq(Some(expected), found)?;
            }
            if let Some(filter) = filter {
                expression_runtime_type(filter, &sources, subqueries, params, catalog)?;
            }
            for query in subqueries {
                validate_query_parameters(query, catalog, params)?;
            }
            Ok(())
        }
        BoundKind::Delete { table, filter, subqueries } => {
            let def = catalog
                .get(table)
                .ok_or_else(|| DbError::UnknownTable(table.clone()))?;
            let sources = vec![def];
            if let Some(filter) = filter {
                expression_runtime_type(filter, &sources, subqueries, params, catalog)?;
            }
            for query in subqueries {
                validate_query_parameters(query, catalog, params)?;
            }
            Ok(())
        }
        BoundKind::Explain(inner) => validate_parameters(inner, catalog, params),
        BoundKind::CreateTable(_)
        | BoundKind::DropTable { .. }
        | BoundKind::CreateIndex { .. }
        | BoundKind::DropIndex { .. }
        | BoundKind::Begin
        | BoundKind::BeginRead
        | BoundKind::Commit
        | BoundKind::Rollback
        | BoundKind::Checkpoint => Ok(()),
    }
}

fn validate_query_parameters(
    query: &BoundQuery,
    catalog: &CatalogCache,
    params: &[Value],
) -> Result<()> {
    let mut sources = Vec::with_capacity(query.sources.len());
    for source in &query.sources {
        sources.push(
            catalog
                .get(&source.table)
                .ok_or_else(|| DbError::UnknownTable(source.table.clone()))?,
        );
    }
    for source in &query.sources {
        if let Some((_, on)) = &source.join {
            expression_runtime_type(on, &sources, &query.subqueries, params, catalog)?;
        }
    }
    for expr in query
        .projection
        .iter()
        .chain(query.filter.iter())
        .chain(query.group_by.iter())
        .chain(query.having.iter())
        .chain(query.order_by.iter().map(|(expr, _)| expr))
    {
        expression_runtime_type(expr, &sources, &query.subqueries, params, catalog)?;
    }
    for subquery in &query.subqueries {
        validate_query_parameters(subquery, catalog, params)?;
    }
    Ok(())
}

fn expression_runtime_type(
    expr: &BoundExpr,
    sources: &[&TableDef],
    subqueries: &[BoundQuery],
    params: &[Value],
    catalog: &CatalogCache,
) -> Result<Option<DataType>> {
    match expr {
        BoundExpr::Literal(value) => Ok(value.data_type()),
        BoundExpr::Param(index) => {
            let position = index.checked_sub(1).ok_or_else(|| {
                DbError::InvalidOperation("parameter positions are one-based".into())
            })?;
            let value = params.get(position).ok_or(DbError::ParameterCount {
                expected: *index,
                found: params.len(),
            })?;
            Ok(value.data_type())
        }
        BoundExpr::Column { source, index } => {
            let column = sources
                .get(*source)
                .and_then(|source| source.columns.get(*index))
                .ok_or_else(|| {
                    DbError::Internal(format!(
                        "bound column source {source}, index {index} is out of bounds"
                    ))
                })?;
            Ok(Some(column.data_type))
        }
        BoundExpr::Binary { op, left, right } => {
            let left = expression_runtime_type(left, sources, subqueries, params, catalog)?;
            let right = expression_runtime_type(right, sources, subqueries, params, catalog)?;
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                    require_arith(left)?;
                    require_arith(right)?;
                    Ok(Some(DataType::BigInt))
                }
                BinaryOp::Eq | BinaryOp::Ne => {
                    check_eq(left, right)?;
                    Ok(Some(DataType::Boolean))
                }
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                    check_order(left, right)?;
                    Ok(Some(DataType::Boolean))
                }
                BinaryOp::And | BinaryOp::Or => {
                    require_logical(left)?;
                    require_logical(right)?;
                    Ok(Some(DataType::Boolean))
                }
            }
        }
        BoundExpr::Unary { op, operand } => {
            let operand = expression_runtime_type(operand, sources, subqueries, params, catalog)?;
            match op {
                UnaryOp::Not => {
                    require_logical(operand)?;
                    Ok(Some(DataType::Boolean))
                }
                UnaryOp::Neg => {
                    require_arith(operand)?;
                    Ok(Some(DataType::BigInt))
                }
            }
        }
        BoundExpr::IsNull { operand, .. } => {
            expression_runtime_type(operand, sources, subqueries, params, catalog)?;
            Ok(Some(DataType::Boolean))
        }
        BoundExpr::InList { operand, list, .. } => {
            let operand = expression_runtime_type(operand, sources, subqueries, params, catalog)?;
            for item in list {
                let item = expression_runtime_type(item, sources, subqueries, params, catalog)?;
                check_eq(operand, item)?;
            }
            Ok(Some(DataType::Boolean))
        }
        BoundExpr::InSubquery { operand, query, .. } => {
            let operand = expression_runtime_type(operand, sources, subqueries, params, catalog)?;
            let subquery = subquery_output_type(*query, subqueries, params, catalog)?;
            check_eq(operand, subquery)?;
            Ok(Some(DataType::Boolean))
        }
        BoundExpr::Exists { .. } => Ok(Some(DataType::Boolean)),
        BoundExpr::ScalarSubquery(query) => {
            subquery_output_type(*query, subqueries, params, catalog)
        }
        BoundExpr::Aggregate { func, arg, .. } => {
            let arg = arg
                .as_deref()
                .map(|arg| expression_runtime_type(arg, sources, subqueries, params, catalog))
                .transpose()?
                .flatten();
            match func {
                AggFunc::Sum | AggFunc::Avg => require_arith(arg)?,
                _ => {}
            }
            Ok(Some(match func {
                AggFunc::Count | AggFunc::Sum | AggFunc::Avg => DataType::BigInt,
                AggFunc::Min | AggFunc::Max => match arg {
                    Some(data_type) => data_type,
                    None => return Ok(None),
                },
            }))
        }
    }
}

fn subquery_output_type(
    index: usize,
    subqueries: &[BoundQuery],
    params: &[Value],
    catalog: &CatalogCache,
) -> Result<Option<DataType>> {
    let query = subqueries.get(index).ok_or_else(|| {
        DbError::Internal(format!("bound subquery {index} is missing"))
    })?;
    let mut sources = Vec::with_capacity(query.sources.len());
    for source in &query.sources {
        sources.push(
            catalog
                .get(&source.table)
                .ok_or_else(|| DbError::UnknownTable(source.table.clone()))?,
        );
    }
    let expression = query.projection.first().ok_or_else(|| {
        DbError::InvalidOperation("subquery returned no columns".into())
    })?;
    expression_runtime_type(expression, &sources, &query.subqueries, params, catalog)
}

impl<'a> Binder<'a> {
    fn bind_statement(&mut self, stmt: &Statement) -> Result<(Vec<OutputColumn>, BoundKind)> {
        match stmt {
            Statement::Select(select) => {
                let (query, output) = self.bind_select(select, &[])?;
                Ok((output, BoundKind::Query(query)))
            }
            Statement::Insert { table, columns, rows } => self.bind_insert(table, columns, rows),
            Statement::Update { table, assignments, filter } => {
                self.bind_update(table, assignments, filter.as_ref())
            }
            Statement::Delete { table, filter } => self.bind_delete(table, filter.as_ref()),
            Statement::CreateTable { table, columns } => self.bind_create_table(table, columns),
            Statement::DropTable { table } => {
                Ok((Vec::new(), BoundKind::DropTable { table: table.clone() }))
            }
            Statement::CreateIndex { name, table, column, unique } => {
                self.bind_create_index(name, table, column, *unique)
            }
            Statement::DropIndex { name } => {
                Ok((Vec::new(), BoundKind::DropIndex { name: name.clone() }))
            }
            Statement::Begin => Ok((Vec::new(), BoundKind::Begin)),
            Statement::BeginRead => Ok((Vec::new(), BoundKind::BeginRead)),
            Statement::Commit => Ok((Vec::new(), BoundKind::Commit)),
            Statement::Rollback => Ok((Vec::new(), BoundKind::Rollback)),
            Statement::Checkpoint => Ok((Vec::new(), BoundKind::Checkpoint)),
            Statement::Explain(inner) => {
                let (inner_output, inner_kind) = self.bind_statement(inner)?;
                let inner_bound = BoundStatement {
                    output: inner_output,
                    param_count: self.param_count,
                    kind: inner_kind,
                };
                Ok((Vec::new(), BoundKind::Explain(Box::new(inner_bound))))
            }
        }
    }

    fn bind_select(
        &mut self,
        select: &SelectStmt,
        outer: &[Vec<SourceCols>],
    ) -> Result<(BoundQuery, Vec<OutputColumn>)> {
        let mut scope: Vec<SourceCols> = Vec::new();
        let mut sources: Vec<BoundSource> = Vec::new();
        let mut subqueries: Vec<BoundQuery> = Vec::new();

        let from_cols = self.source_for(&select.from.table, &select.from.alias)?;
        scope.push(from_cols);
        sources.push(BoundSource {
            table: select.from.table.clone(),
            alias: select.from.alias.clone(),
            join: None,
        });

        for join in &select.joins {
            let join_cols = self.source_for(&join.table.table, &join.table.alias)?;
            scope.push(join_cols);
            let slot = sources.len();
            sources.push(BoundSource {
                table: join.table.table.clone(),
                alias: join.table.alias.clone(),
                join: None,
            });
            let (on, _) = self.bind_expr(&join.on, &scope, outer, FILTER_CTX, &mut subqueries)?;
            sources[slot].join = Some((join.kind, on));
        }

        let filter = match &select.filter {
            Some(expr) => {
                Some(self.bind_expr(expr, &scope, outer, FILTER_CTX, &mut subqueries)?.0)
            }
            None => None,
        };

        let mut group_by: Vec<BoundExpr> = Vec::new();
        for expr in &select.group_by {
            let (bound, _) = self.bind_expr(expr, &scope, outer, GROUP_CTX, &mut subqueries)?;
            group_by.push(bound);
        }

        let mut projection: Vec<BoundExpr> = Vec::new();
        let mut output: Vec<OutputColumn> = Vec::new();
        for item in &select.projection {
            match item {
                SelectItem::Star => self.expand_star(None, &scope, &mut projection, &mut output)?,
                SelectItem::QualifiedStar(qualifier) => {
                    self.expand_star(Some(qualifier), &scope, &mut projection, &mut output)?
                }
                SelectItem::Expr { expr, alias } => {
                    let (bound, data_type) =
                        self.bind_expr(expr, &scope, outer, SELECT_CTX, &mut subqueries)?;
                    let label = alias.clone().unwrap_or_else(|| render_expr(expr));
                    projection.push(bound);
                    output.push(OutputColumn { label, data_type });
                }
            }
        }

        let having = match &select.having {
            Some(expr) => {
                Some(self.bind_expr(expr, &scope, outer, SELECT_CTX, &mut subqueries)?.0)
            }
            None => None,
        };

        let mut order_by: Vec<(BoundExpr, bool)> = Vec::new();
        for item in &select.order_by {
            let (bound, _) = self.bind_expr(&item.expr, &scope, outer, SELECT_CTX, &mut subqueries)?;
            order_by.push((bound, item.desc));
        }

        let limit = match &select.limit {
            Some(expr) => {
                Some(self.bind_expr(expr, &scope, outer, FILTER_CTX, &mut subqueries)?.0)
            }
            None => None,
        };
        let offset = match &select.offset {
            Some(expr) => {
                Some(self.bind_expr(expr, &scope, outer, FILTER_CTX, &mut subqueries)?.0)
            }
            None => None,
        };

        let has_aggregate = projection.iter().any(contains_aggregate)
            || having.as_ref().is_some_and(contains_aggregate)
            || order_by.iter().any(|(expr, _)| contains_aggregate(expr));
        if !group_by.is_empty() || has_aggregate || having.is_some() {
            for expr in &projection {
                check_grouping(expr, &group_by, &scope)?;
            }
            if let Some(expr) = &having {
                check_grouping(expr, &group_by, &scope)?;
            }
            for (expr, _) in &order_by {
                check_grouping(expr, &group_by, &scope)?;
            }
        }

        let query = BoundQuery {
            distinct: select.distinct,
            sources,
            projection,
            filter,
            group_by,
            having,
            order_by,
            limit,
            offset,
            subqueries,
        };
        Ok((query, output))
    }

    fn expand_star(
        &mut self,
        qualifier: Option<&str>,
        scope: &[SourceCols],
        projection: &mut Vec<BoundExpr>,
        output: &mut Vec<OutputColumn>,
    ) -> Result<()> {
        match qualifier {
            None => {
                for (source, src) in scope.iter().enumerate() {
                    for (index, col) in src.columns.iter().enumerate() {
                        projection.push(BoundExpr::Column { source, index });
                        output.push(OutputColumn {
                            label: col.name.clone(),
                            data_type: Some(col.data_type),
                        });
                    }
                }
            }
            Some(qual) => {
                let (source, src) = scope
                    .iter()
                    .enumerate()
                    .find(|(_, s)| s.qualifier == qual)
                    .ok_or_else(|| DbError::UnknownTable(qual.to_string()))?;
                for (index, col) in src.columns.iter().enumerate() {
                    projection.push(BoundExpr::Column { source, index });
                    output.push(OutputColumn {
                        label: col.name.clone(),
                        data_type: Some(col.data_type),
                    });
                }
            }
        }
        Ok(())
    }

    fn source_for(&self, table: &str, alias: &Option<String>) -> Result<SourceCols> {
        let def = self
            .catalog
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let qualifier = alias.clone().unwrap_or_else(|| table.to_string());
        let columns = def
            .columns
            .iter()
            .map(|c| Col { name: c.name.clone(), data_type: c.data_type })
            .collect();
        Ok(SourceCols { qualifier, columns })
    }

    fn bind_insert(
        &mut self,
        table: &str,
        columns: &Option<Vec<String>>,
        rows: &[Vec<Expr>],
    ) -> Result<(Vec<OutputColumn>, BoundKind)> {
        let def = self
            .catalog
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let column_count = def.columns.len();
        let col_indices: Vec<usize> = match columns {
            None => (0..column_count).collect(),
            Some(cols) => {
                let mut indices = Vec::with_capacity(cols.len());
                for name in cols {
                    let index = def
                        .columns
                        .iter()
                        .position(|c| c.name == *name)
                        .ok_or_else(|| DbError::UnknownColumn(name.clone()))?;
                    indices.push(index);
                }
                indices
            }
        };
        let target_types: Vec<DataType> =
            col_indices.iter().map(|&index| def.columns[index].data_type).collect();

        if columns.is_none() {
            for (row_index, row) in rows.iter().enumerate() {
                if row.len() != column_count {
                    return Err(DbError::Syntax(format!(
                        "INSERT row {} has {} values but table {table} has {column_count} columns",
                        row_index + 1,
                        row.len()
                    )));
                }
            }
        }

        let empty_scope: Vec<SourceCols> = Vec::new();
        let empty_outer: Vec<Vec<SourceCols>> = Vec::new();
        let mut subqueries: Vec<BoundQuery> = Vec::new();
        let mut bound_rows: Vec<Vec<BoundExpr>> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut bound_row = Vec::with_capacity(row.len());
            for (position, value) in row.iter().enumerate() {
                let (bound, _) =
                    self.bind_expr(value, &empty_scope, &empty_outer, VALUES_CTX, &mut subqueries)?;
                if let BoundExpr::Literal(literal) = &bound {
                    if let Some(found) = literal.data_type() {
                        let expected = target_types[position];
                        if found != expected {
                            return Err(DbError::TypeMismatch { expected, found });
                        }
                    }
                }
                bound_row.push(bound);
            }
            bound_rows.push(bound_row);
        }
        Ok((Vec::new(), BoundKind::Insert {
            table: table.to_string(),
            columns: col_indices,
            rows: bound_rows,
        }))
    }

    fn bind_update(
        &mut self,
        table: &str,
        assignments: &[crate::v1::ast::AssignmentV1],
        filter: Option<&Expr>,
    ) -> Result<(Vec<OutputColumn>, BoundKind)> {
        let def = self
            .catalog
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let columns: Vec<Col> = def
            .columns
            .iter()
            .map(|c| Col { name: c.name.clone(), data_type: c.data_type })
            .collect();
        let scope = vec![SourceCols { qualifier: table.to_string(), columns }];

        let mut subqueries: Vec<BoundQuery> = Vec::new();
        let mut bound_assignments = Vec::with_capacity(assignments.len());
        for assignment in assignments {
            let index = scope[0]
                .columns
                .iter()
                .position(|c| c.name == assignment.column)
                .ok_or_else(|| DbError::UnknownColumn(assignment.column.clone()))?;
            let expected = scope[0].columns[index].data_type;
            let (bound, _) = self.bind_expr(&assignment.value, &scope, &[], FILTER_CTX, &mut subqueries)?;
            if let BoundExpr::Literal(literal) = &bound {
                if let Some(found) = literal.data_type() {
                    if found != expected {
                        return Err(DbError::TypeMismatch { expected, found });
                    }
                }
            }
            bound_assignments.push((index, bound));
        }
        let bound_filter = match filter {
            Some(expr) => Some(self.bind_expr(expr, &scope, &[], FILTER_CTX, &mut subqueries)?.0),
            None => None,
        };
        Ok((Vec::new(), BoundKind::Update {
            table: table.to_string(),
            assignments: bound_assignments,
            filter: bound_filter,
            subqueries,
        }))
    }

    fn bind_delete(
        &mut self,
        table: &str,
        filter: Option<&Expr>,
    ) -> Result<(Vec<OutputColumn>, BoundKind)> {
        let def = self
            .catalog
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let columns: Vec<Col> = def
            .columns
            .iter()
            .map(|c| Col { name: c.name.clone(), data_type: c.data_type })
            .collect();
        let scope = vec![SourceCols { qualifier: table.to_string(), columns }];
        let mut subqueries: Vec<BoundQuery> = Vec::new();
        let bound_filter = match filter {
            Some(expr) => Some(self.bind_expr(expr, &scope, &[], FILTER_CTX, &mut subqueries)?.0),
            None => None,
        };
        Ok((Vec::new(), BoundKind::Delete {
            table: table.to_string(),
            filter: bound_filter,
            subqueries,
        }))
    }

    fn bind_create_index(
        &self,
        name: &str,
        table: &str,
        column: &str,
        unique: bool,
    ) -> Result<(Vec<OutputColumn>, BoundKind)> {
        let def = self
            .catalog
            .get(table)
            .ok_or_else(|| DbError::UnknownTable(table.to_string()))?;
        let index = def
            .columns
            .iter()
            .position(|c| c.name == column)
            .ok_or_else(|| DbError::UnknownColumn(column.to_string()))?;
        Ok((Vec::new(), BoundKind::CreateIndex {
            name: name.to_string(),
            table: table.to_string(),
            column: index,
            unique,
        }))
    }

    fn bind_create_table(
        &mut self,
        table: &str,
        columns: &[crate::v1::ast::ColumnDefV1],
    ) -> Result<(Vec<OutputColumn>, BoundKind)> {
        let cols: Vec<Col> = columns
            .iter()
            .map(|c| Col { name: c.name.clone(), data_type: c.data_type })
            .collect();
        let scope = vec![SourceCols { qualifier: table.to_string(), columns: cols }];
        let mut subqueries: Vec<BoundQuery> = Vec::new();
        for column in columns {
            if let Some(check) = &column.check {
                self.bind_expr(check, &scope, &[], DDL_CTX, &mut subqueries)?;
            }
        }

        let specs: Vec<ColumnSpec> = columns
            .iter()
            .map(|c| ColumnSpec {
                name: c.name.clone(),
                data_type: c.data_type,
                nullable: !(c.primary_key || c.not_null),
                primary_key: c.primary_key,
                unique: c.unique,
                check_sql: c.check.as_ref().map(render_expr),
            })
            .collect();
        let pk_column = columns.iter().position(|c| c.primary_key);
        let foreign_keys: Vec<ForeignKeyDef> = columns
            .iter()
            .enumerate()
            .filter_map(|(index, c)| {
                c.references.as_ref().map(|r| ForeignKeyDef {
                    column: index,
                    parent_table: r.table.clone(),
                    parent_column: r.column.clone(),
                })
            })
            .collect();
        let def = TableDef {
            name: table.to_string(),
            table_id: 0,
            columns: specs,
            pk_column,
            row_root: 0,
            next_rowid: 1,
            indexes: Vec::new(),
            foreign_keys,
        };
        Ok((Vec::new(), BoundKind::CreateTable(def)))
    }

    fn bind_expr(
        &mut self,
        expr: &Expr,
        scope: &[SourceCols],
        outer: &[Vec<SourceCols>],
        ctx: Ctx,
        subqueries: &mut Vec<BoundQuery>,
    ) -> Result<(BoundExpr, Option<DataType>)> {
        match expr {
            Expr::Literal(value) => Ok((BoundExpr::Literal(value.clone()), value.data_type())),
            Expr::Param(index) => {
                if ctx.ddl {
                    return Err(DbError::Syntax(
                        "parameters are not allowed in DDL statements".into(),
                    ));
                }
                if *index > self.param_count {
                    self.param_count = *index;
                }
                Ok((BoundExpr::Param(*index), None))
            }
            Expr::Column { qualifier, name } => {
                let resolved = self.resolve_column(scope, outer, qualifier.as_deref(), name)?;
                Ok((
                    BoundExpr::Column { source: resolved.source, index: resolved.index },
                    Some(resolved.data_type),
                ))
            }
            Expr::Binary { op, left, right } => {
                let (l, lt) = self.bind_expr(left, scope, outer, ctx, subqueries)?;
                let (r, rt) = self.bind_expr(right, scope, outer, ctx, subqueries)?;
                let data_type = match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                        require_arith(lt)?;
                        require_arith(rt)?;
                        DataType::BigInt
                    }
                    BinaryOp::Eq | BinaryOp::Ne => {
                        check_eq(lt, rt)?;
                        DataType::Boolean
                    }
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                        check_order(lt, rt)?;
                        DataType::Boolean
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        require_logical(lt)?;
                        require_logical(rt)?;
                        DataType::Boolean
                    }
                };
                Ok((
                    BoundExpr::Binary {
                        op: *op,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                    Some(data_type),
                ))
            }
            Expr::Unary { op, operand } => {
                let (bound, t) = self.bind_expr(operand, scope, outer, ctx, subqueries)?;
                let data_type = match op {
                    UnaryOp::Not => {
                        require_logical(t)?;
                        DataType::Boolean
                    }
                    UnaryOp::Neg => {
                        require_arith(t)?;
                        DataType::BigInt
                    }
                };
                Ok((BoundExpr::Unary { op: *op, operand: Box::new(bound) }, Some(data_type)))
            }
            Expr::IsNull { operand, negated } => {
                let (bound, _) = self.bind_expr(operand, scope, outer, ctx, subqueries)?;
                Ok((BoundExpr::IsNull { operand: Box::new(bound), negated: *negated }, Some(DataType::Boolean)))
            }
            Expr::InList { operand, list, negated } => {
                let (op, ot) = self.bind_expr(operand, scope, outer, ctx, subqueries)?;
                let mut bound_list = Vec::with_capacity(list.len());
                for item in list {
                    let (bound, t) = self.bind_expr(item, scope, outer, ctx, subqueries)?;
                    check_eq(ot, t)?;
                    bound_list.push(bound);
                }
                Ok((
                    BoundExpr::InList { operand: Box::new(op), list: bound_list, negated: *negated },
                    Some(DataType::Boolean),
                ))
            }
            Expr::InSubquery { operand, query, negated } => {
                let (op, ot) = self.bind_expr(operand, scope, outer, ctx, subqueries)?;
                let (subquery, sub_output) =
                    self.bind_subquery(query, scope, outer, ctx)?;
                if sub_output.len() != 1 {
                    return Err(DbError::InvalidOperation(
                        "subquery in IN must return exactly one column".into(),
                    ));
                }
                check_eq(ot, sub_output[0].data_type)?;
                let index = subqueries.len();
                subqueries.push(subquery);
                Ok((
                    BoundExpr::InSubquery { operand: Box::new(op), query: index, negated: *negated },
                    Some(DataType::Boolean),
                ))
            }
            Expr::Exists { query, negated } => {
                let (subquery, _) = self.bind_subquery(query, scope, outer, ctx)?;
                let index = subqueries.len();
                subqueries.push(subquery);
                Ok((BoundExpr::Exists { query: index, negated: *negated }, Some(DataType::Boolean)))
            }
            Expr::ScalarSubquery(query) => {
                let (subquery, sub_output) = self.bind_subquery(query, scope, outer, ctx)?;
                if sub_output.len() != 1 {
                    return Err(DbError::InvalidOperation(
                        "scalar subquery must return exactly one column".into(),
                    ));
                }
                let index = subqueries.len();
                subqueries.push(subquery);
                Ok((BoundExpr::ScalarSubquery(index), sub_output[0].data_type))
            }
            Expr::Aggregate { func, arg, distinct } => self.bind_aggregate(func, arg, *distinct, scope, outer, ctx, subqueries),
        }
    }

    fn bind_subquery(
        &mut self,
        query: &SelectStmt,
        scope: &[SourceCols],
        outer: &[Vec<SourceCols>],
        ctx: Ctx,
    ) -> Result<(BoundQuery, Vec<OutputColumn>)> {
        if ctx.no_subquery {
            return Err(DbError::Unsupported("subquery in VALUES".into()));
        }
        let mut child_outer: Vec<Vec<SourceCols>> = outer.to_vec();
        child_outer.push(scope.to_vec());
        self.bind_select(query, &child_outer)
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_aggregate(
        &mut self,
        func: &AggFunc,
        arg: &Option<Box<Expr>>,
        distinct: bool,
        scope: &[SourceCols],
        outer: &[Vec<SourceCols>],
        ctx: Ctx,
        subqueries: &mut Vec<BoundQuery>,
    ) -> Result<(BoundExpr, Option<DataType>)> {
        if ctx.ddl {
            return Err(DbError::Syntax("aggregate functions are not allowed in DDL".into()));
        }
        if !ctx.allow_agg {
            return Err(DbError::GroupByViolation(format!(
                "aggregate function {} is not allowed in this clause",
                func_name(*func)
            )));
        }
        if ctx.in_agg {
            return Err(DbError::InvalidOperation(
                "aggregate function calls cannot be nested".into(),
            ));
        }
        let arg_ctx = Ctx { allow_agg: true, in_agg: true, ddl: false, no_subquery: ctx.no_subquery };
        let arg_bound = match arg {
            Some(inner) => Some(self.bind_expr(inner, scope, outer, arg_ctx, subqueries)?),
            None => None,
        };
        let arg_type = arg_bound.as_ref().and_then(|(_, t)| *t);

        match func {
            AggFunc::Count => {
                if arg_bound.is_none() && distinct {
                    return Err(DbError::InvalidOperation("COUNT(DISTINCT *) is not valid".into()));
                }
            }
            AggFunc::Sum | AggFunc::Avg => {
                if arg_bound.is_none() {
                    return Err(DbError::InvalidOperation(format!(
                        "{} requires an expression, not *",
                        func_name(*func)
                    )));
                }
                require_arith(arg_type)?;
            }
            AggFunc::Min | AggFunc::Max => {
                if arg_bound.is_none() {
                    return Err(DbError::InvalidOperation(format!(
                        "{} requires an expression, not *",
                        func_name(*func)
                    )));
                }
            }
        }

        let result_type = match func {
            AggFunc::Count | AggFunc::Sum | AggFunc::Avg => Some(DataType::BigInt),
            AggFunc::Min | AggFunc::Max => arg_type,
        };
        let arg_expr = arg_bound.map(|(bound, _)| Box::new(bound));
        Ok((
            BoundExpr::Aggregate { func: *func, arg: arg_expr, distinct },
            result_type,
        ))
    }

    fn resolve_column(
        &self,
        scope: &[SourceCols],
        outer: &[Vec<SourceCols>],
        qualifier: Option<&str>,
        name: &str,
    ) -> Result<ColRef> {
        let mut matches: Vec<ColRef> = Vec::new();
        for (source, src) in scope.iter().enumerate() {
            if let Some(q) = qualifier {
                if src.qualifier != q {
                    continue;
                }
            }
            for (index, col) in src.columns.iter().enumerate() {
                if col.name == name {
                    matches.push(ColRef { source, index, data_type: col.data_type });
                }
            }
        }
        match matches.len() {
            1 => Ok(matches.remove(0)),
            0 => {
                if in_outer(outer, qualifier, name) {
                    return Err(DbError::Unsupported("correlated subquery".into()));
                }
                let label = match qualifier {
                    Some(q) => format!("{q}.{name}"),
                    None => name.to_string(),
                };
                Err(DbError::UnknownColumn(label))
            }
            _ => Err(DbError::AmbiguousColumn(name.to_string())),
        }
    }
}

fn in_outer(outer: &[Vec<SourceCols>], qualifier: Option<&str>, name: &str) -> bool {
    outer.iter().any(|level| {
        level.iter().any(|src| {
            if let Some(q) = qualifier {
                if src.qualifier != q {
                    return false;
                }
            }
            src.columns.iter().any(|c| c.name == name)
        })
    })
}

fn require_arith(t: Option<DataType>) -> Result<()> {
    match t {
        None | Some(DataType::BigInt) => Ok(()),
        Some(found) => Err(DbError::TypeMismatch { expected: DataType::BigInt, found }),
    }
}

fn require_logical(t: Option<DataType>) -> Result<()> {
    match t {
        None | Some(DataType::Boolean) => Ok(()),
        Some(found) => Err(DbError::TypeMismatch { expected: DataType::Boolean, found }),
    }
}

fn check_eq(lt: Option<DataType>, rt: Option<DataType>) -> Result<()> {
    if let (Some(a), Some(b)) = (lt, rt) {
        if a != b {
            return Err(DbError::TypeMismatch { expected: a, found: b });
        }
    }
    Ok(())
}

fn check_order(lt: Option<DataType>, rt: Option<DataType>) -> Result<()> {
    if let (Some(a), Some(b)) = (lt, rt) {
        if a != b {
            return Err(DbError::TypeMismatch { expected: a, found: b });
        }
        if a == DataType::Boolean {
            return Err(DbError::InvalidOperation(
                "ordering comparison (<, <=, >, >=) is not supported for BOOLEAN".into(),
            ));
        }
    }
    Ok(())
}

fn func_name(func: AggFunc) -> &'static str {
    match func {
        AggFunc::Count => "COUNT",
        AggFunc::Sum => "SUM",
        AggFunc::Avg => "AVG",
        AggFunc::Min => "MIN",
        AggFunc::Max => "MAX",
    }
}

fn contains_aggregate(expr: &BoundExpr) -> bool {
    match expr {
        BoundExpr::Aggregate { .. } => true,
        BoundExpr::Binary { left, right, .. } => {
            contains_aggregate(left) || contains_aggregate(right)
        }
        BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
            contains_aggregate(operand)
        }
        BoundExpr::InList { operand, list, .. } => {
            contains_aggregate(operand) || list.iter().any(contains_aggregate)
        }
        BoundExpr::InSubquery { operand, .. } => contains_aggregate(operand),
        _ => false,
    }
}

fn check_grouping(expr: &BoundExpr, group_by: &[BoundExpr], scope: &[SourceCols]) -> Result<()> {
    match expr {
        BoundExpr::Aggregate { .. } | BoundExpr::Exists { .. } | BoundExpr::ScalarSubquery(_) => {
            Ok(())
        }
        _ => {
            // The whole expression is grouped if it structurally matches a
            // GROUP BY key; otherwise recurse so composite expressions built
            // from grouped columns are still valid.
            if group_by.iter().any(|g| g == expr) {
                return Ok(());
            }
            match expr {
                BoundExpr::Column { source, index } => {
                    Err(DbError::GroupByViolation(column_label(scope, *source, *index)))
                }
                BoundExpr::Binary { left, right, .. } => {
                    check_grouping(left, group_by, scope)?;
                    check_grouping(right, group_by, scope)
                }
                BoundExpr::Unary { operand, .. } | BoundExpr::IsNull { operand, .. } => {
                    check_grouping(operand, group_by, scope)
                }
                BoundExpr::InList { operand, list, .. } => {
                    check_grouping(operand, group_by, scope)?;
                    for item in list {
                        check_grouping(item, group_by, scope)?;
                    }
                    Ok(())
                }
                BoundExpr::InSubquery { operand, .. } => check_grouping(operand, group_by, scope),
                _ => Ok(()),
            }
        }
    }
}

fn column_label(scope: &[SourceCols], source: usize, index: usize) -> String {
    scope
        .get(source)
        .and_then(|s| s.columns.get(index))
        .map(|c| c.name.clone())
        .unwrap_or_else(|| format!("column #{source}#{index}"))
}

fn render_expr(expr: &Expr) -> String {
    match expr {
        Expr::Literal(value) => render_value(value),
        Expr::Param(_) => "?".to_string(),
        Expr::Column { name, .. } => name.clone(),
        Expr::Binary { op, left, right } => {
            let l = render_expr_child(left);
            let r = render_expr_child(right);
            match op {
                BinaryOp::And => format!("{l} and {r}"),
                BinaryOp::Or => format!("{l} or {r}"),
                other => format!("{l}{}{r}", op_text(*other)),
            }
        }
        Expr::Unary { op: UnaryOp::Not, operand } => {
            format!("not {}", render_expr_child(operand))
        }
        Expr::Unary { op: UnaryOp::Neg, operand } => {
            format!("-{}", render_expr_child(operand))
        }
        Expr::IsNull { operand, negated } => {
            if *negated {
                format!("{} is not null", render_expr_child(operand))
            } else {
                format!("{} is null", render_expr_child(operand))
            }
        }
        Expr::InList { operand, list, negated } => {
            let joined: Vec<String> = list.iter().map(render_expr).collect();
            let keyword = if *negated { "not in" } else { "in" };
            format!("{} {}({})", render_expr_child(operand), keyword, joined.join(", "))
        }
        Expr::InSubquery { operand, negated, .. } => {
            let keyword = if *negated { "not in" } else { "in" };
            format!("{} {}(select)", render_expr_child(operand), keyword)
        }
        Expr::Exists { negated, .. } => {
            if *negated { "not exists (select)".to_string() } else { "exists (select)".to_string() }
        }
        Expr::ScalarSubquery(_) => "(select)".to_string(),
        Expr::Aggregate { func, arg, distinct } => {
            let inner = match arg {
                Some(a) => {
                    if *distinct {
                        format!("distinct {}", render_expr(a))
                    } else {
                        render_expr(a)
                    }
                }
                None => "*".to_string(),
            };
            format!("{}({})", func_name(*func).to_lowercase(), inner)
        }
    }
}

fn render_expr_child(expr: &Expr) -> String {
    let rendered = render_expr(expr);
    if matches!(
        expr,
        Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::IsNull { .. }
            | Expr::InList { .. }
            | Expr::InSubquery { .. }
    ) {
        format!("({rendered})")
    } else {
        rendered
    }
}

fn render_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::BigInt(n) => n.to_string(),
        Value::Boolean(b) => if *b { "true".to_string() } else { "false".to_string() },
        Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
    }
}

fn op_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Eq => "=",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::And | BinaryOp::Or => unreachable!("handled separately"),
    }
}
