use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::v1::buffer_pool::{BufferPool, SharedPool};
use crate::v1::pager::{Meta, PageId};
use crate::v1::undo::UndoLog;
use crate::value::DataType;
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

pub struct CatalogCache {
    _private: (),
}

impl CatalogCache {
    pub fn load(_pool: &SharedPool, _catalog_root: PageId) -> Result<CatalogCache> {
        todo!("B1: 扫描 catalog 树反序列化 TableDef;索引名全库唯一")
    }

    pub fn get(&self, _name: &str) -> Option<&TableDef> {
        todo!("B1")
    }

    pub fn tables(&self) -> Vec<&TableDef> {
        todo!("B1: 按表名升序")
    }

    pub fn create_table(
        &mut self,
        _pool: &mut BufferPool,
        _meta: &mut Meta,
        _def: TableDef,
        _owner: TxnId,
        _undo: &mut UndoLog,
    ) -> Result<()> {
        todo!("B1: catalog 树插入 + meta 更新,经 undo;重名 TableAlreadyExists")
    }

    pub fn drop_table(
        &mut self,
        _pool: &mut BufferPool,
        _meta: &mut Meta,
        _name: &str,
        _owner: TxnId,
        _undo: &mut UndoLog,
    ) -> Result<()> {
        todo!("B1: free_tree 行/索引树 + 删条目;被 FK 引用拒绝")
    }

    pub fn create_index(
        &mut self,
        _pool: &mut BufferPool,
        _meta: &mut Meta,
        _name: &str,
        _table: &str,
        _column: usize,
        _unique: bool,
        _owner: TxnId,
        _undo: &mut UndoLog,
    ) -> Result<()> {
        todo!("B1: 扫描既有行建树;重复 UniqueViolation 且 DDL 原子回滚")
    }

    pub fn drop_index(
        &mut self,
        _pool: &mut BufferPool,
        _meta: &mut Meta,
        _name: &str,
        _owner: TxnId,
        _undo: &mut UndoLog,
    ) -> Result<()> {
        todo!("B1: 未知名字 UnknownIndex;释放索引树页")
    }

    pub fn persist_table(
        &mut self,
        _pool: &mut BufferPool,
        _meta: &mut Meta,
        _def: &TableDef,
        _owner: TxnId,
        _undo: &mut UndoLog,
    ) -> Result<()> {
        todo!("B1: 行根/next_rowid 变更写回 catalog 树")
    }
}