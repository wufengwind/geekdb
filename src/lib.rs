// TODO(ARCH): skeleton phase allows; remove as module implementations land.
#![allow(dead_code)]
#![allow(unused_variables)]

pub mod ast;
pub mod catalog;
pub mod engine;
pub mod error;
pub mod parser;
pub mod storage;
pub mod value;
pub mod wal;

use std::path::Path;

pub use ast::{Assignment, BinaryOp, ColumnDef, Expr, Projection, Statement, UnaryOp};
pub use catalog::{Catalog, Column, Row, Schema, Table};
pub use engine::{Engine, QueryResult, ResultKind};
pub use error::{DbError, Result};
pub use value::{DataType, Value};
pub use wal::{CommitSnapshot, RecoveryOutcome, TxnId, Wal, WAL_VERSION};

pub struct Database {
    engine: Engine,
}

impl Database {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Database> {
        Ok(Database { engine: Engine::open(data_dir.as_ref())? })
    }

    pub fn execute(&mut self, sql: &str) -> Result<QueryResult> {
        let stmt = parser::parse(sql)?;
        self.engine.execute(&stmt)
    }

    pub fn execute_script(&mut self, sql: &str) -> Result<Vec<QueryResult>> {
        let stmts = parser::parse_script(sql)?;
        let mut results = Vec::with_capacity(stmts.len());
        for stmt in &stmts {
            results.push(self.engine.execute(stmt)?);
        }
        Ok(results)
    }

    pub fn in_transaction(&self) -> bool {
        self.engine.in_transaction()
    }

    pub fn is_faulted(&self) -> bool {
        self.engine.is_faulted()
    }
}