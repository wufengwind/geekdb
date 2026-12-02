use crate::error::Result;
use crate::v1::ast::{AggFunc, BinaryOp, JoinKind, Statement, UnaryOp};
use crate::v1::catalog_v1::{CatalogCache, TableDef};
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
    Update { table: String, assignments: Vec<(usize, BoundExpr)>, filter: Option<BoundExpr> },
    Delete { table: String, filter: Option<BoundExpr> },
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

pub fn bind(_stmt: &Statement, _catalog: &CatalogCache) -> Result<BoundStatement> {
    todo!("B3: 名字/类型/分组/子查询校验;相关子查询 Unsupported;歧义 AmbiguousColumn")
}