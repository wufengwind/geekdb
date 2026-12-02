use crate::error::Result;
use crate::v1::binder::{BoundStatement, OutputColumn};
use crate::v1::planner::Plan;
use crate::v1::stats::ExecStats;
use crate::Row;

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

pub struct ExecContext {
    _private: (),
}

pub fn execute(
    _bound: &BoundStatement,
    _plan: &Plan,
    _ctx: &mut ExecContext,
) -> Result<ExecOutcome> {
    todo!("B5: 火山模型;写路径 约束→btree(undo)→索引维护;错误交 session 回滚")
}

pub struct Rows<'s> {
    _private: (),
    _marker: std::marker::PhantomData<&'s mut ()>,
}

impl Iterator for Rows<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Self::Item> {
        todo!("B5: 逐行拉取,不预先物化")
    }
}

impl Rows<'_> {
    pub fn columns(&self) -> &[OutputColumn] {
        todo!("B5")
    }

    pub fn stats(&self) -> ExecStats {
        todo!("B5: 耗尽或丢弃后为最终值")
    }
}