use std::ops::Bound;

use crate::error::Result;
use crate::v1::ast::{AggFunc, JoinKind};
use crate::v1::binder::{BoundExpr, BoundStatement};
use crate::v1::catalog_v1::CatalogCache;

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

pub fn plan(_bound: &BoundStatement, _catalog: &CatalogCache) -> Result<Plan> {
    todo!("B5: 谓词/投影下推;索引选择 PK>唯一二级>非唯一二级;左深连接不重排")
}

pub fn explain(_plan: &Plan) -> String {
    todo!("B5: 确定性多行文本,每算子一行,含访问路径与索引名;不执行")
}