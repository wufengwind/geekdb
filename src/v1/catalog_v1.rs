use std::collections::BTreeMap;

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
    tables: BTreeMap<String, TableDef>,
    index_owners: BTreeMap<String, String>,
}

impl CatalogCache {
    /// Empty catalog. The on-disk read surface (`load`) and the DDL write
    /// primitives below remain owned by task B1; this constructor plus
    /// `insert_table` provide the schema-only read view that `binder::bind`
    /// needs to resolve names/types (B3). It carries no row data, so binding
    /// never depends on whether a table is populated.
    pub fn new() -> CatalogCache {
        CatalogCache { tables: BTreeMap::new(), index_owners: BTreeMap::new() }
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

    pub fn load(_pool: &SharedPool, _catalog_root: PageId) -> Result<CatalogCache> {
        todo!("B1: 扫描 catalog 树反序列化 TableDef;索引名全库唯一")
    }

    pub fn get(&self, name: &str) -> Option<&TableDef> {
        self.tables.get(name)
    }

    pub fn tables(&self) -> Vec<&TableDef> {
        self.tables.values().collect()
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