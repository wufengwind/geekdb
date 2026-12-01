use std::path::Path;

use crate::ast::{Expr, Projection, Statement};
use crate::catalog::{Catalog, Row, Schema};
use crate::error::Result;
use crate::value::Value;
use crate::wal::{TxnId, Wal};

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
        unimplemented!("TODO(ENGINE): create dir, wal::recover, Wal::open; see spec/interfaces.md section 4.4")
    }

    pub fn execute(&mut self, stmt: &Statement) -> Result<QueryResult> {
        unimplemented!("TODO(ENGINE): dispatch per spec/interfaces.md section 7")
    }

    pub fn in_transaction(&self) -> bool {
        self.active_txn.is_some()
    }

    pub fn is_faulted(&self) -> bool {
        self.faulted
    }

    fn begin(&mut self) -> Result<QueryResult> {
        unimplemented!("TODO(ENGINE): see spec/semantics.md section 7")
    }

    fn commit(&mut self) -> Result<QueryResult> {
        unimplemented!("TODO(ENGINE): WAL before visibility, see spec/semantics.md section 8")
    }

    fn rollback(&mut self) -> Result<QueryResult> {
        unimplemented!("TODO(ENGINE): working = committed, no WAL record")
    }

    fn execute_mutation(&mut self, stmt: &Statement) -> Result<QueryResult> {
        unimplemented!("TODO(ENGINE): snapshot/restore statement atomicity + autocommit persist")
    }

    fn persist(&mut self, txn_id: TxnId) -> Result<()> {
        unimplemented!("TODO(ENGINE): append_commit then committed = working; fault on Io error")
    }
}

pub fn apply_mutation(stmt: &Statement, catalog: &mut Catalog) -> Result<u64> {
    unimplemented!("TODO(ENGINE): apply CreateTable/Insert/Update/Delete to a catalog, return affected")
}

pub fn select(
    table: &str,
    projection: &Projection,
    filter: Option<&Expr>,
    catalog: &Catalog,
) -> Result<QueryResult> {
    unimplemented!("TODO(ENGINE): scan, eval filter, project; see spec/semantics.md section 5")
}

pub fn eval(expr: &Expr, row: &Row, schema: &Schema) -> Result<Value> {
    unimplemented!("TODO(ENGINE): three-valued logic, see spec/semantics.md section 3")
}

pub fn is_true(value: &Value) -> bool {
    matches!(value, Value::Boolean(true))
}