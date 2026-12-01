use crate::ast::ColumnDef;
use crate::catalog::{Catalog, Row, Schema, Table};
use crate::error::Result;
use crate::value::Value;

pub fn schema_from_defs(defs: &[ColumnDef]) -> Result<Schema> {
    unimplemented!("TODO(STORE): build and validate Schema, see spec/interfaces.md section 4.2")
}

impl Schema {
    pub fn validate(&self) -> Result<()> {
        unimplemented!("TODO(STORE): schema rules, see spec/semantics.md section 4")
    }
}

impl Table {
    pub fn new(name: String, schema: Schema) -> Result<Table> {
        unimplemented!("TODO(STORE): validate schema then build empty table")
    }

    pub fn validate_row(&self, row: &Row) -> Result<()> {
        unimplemented!("TODO(STORE): arity, types, NOT NULL; see spec/semantics.md section 4")
    }

    pub fn insert(&mut self, row: Row) -> Result<()> {
        unimplemented!("TODO(STORE): validate_row + PK uniqueness + append")
    }

    pub fn update_row(&mut self, index: usize, row: Row) -> Result<()> {
        unimplemented!("TODO(STORE): validate_row + PK uniqueness excluding self + replace")
    }

    pub fn delete_rows(&mut self, indices: &[usize]) -> Result<()> {
        unimplemented!("TODO(STORE): remove rows at indices, keep relative order")
    }

    pub fn find_by_pk(&self, key: &Value) -> Option<usize> {
        unimplemented!("TODO(STORE): row index of non-NULL primary key, or None")
    }
}

impl Catalog {
    pub fn create_table(&mut self, name: &str, schema: Schema) -> Result<()> {
        unimplemented!("TODO(STORE): reject duplicate name, validate schema, insert Table")
    }
}