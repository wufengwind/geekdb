use std::collections::HashSet;

use crate::ast::ColumnDef;
use crate::catalog::{Catalog, Column, Row, Schema, Table};
use crate::error::{DbError, Result};
use crate::value::Value;

pub fn schema_from_defs(defs: &[ColumnDef]) -> Result<Schema> {
    let schema = Schema {
        columns: defs
            .iter()
            .map(|def| Column {
                name: def.name.clone(),
                data_type: def.data_type,
                nullable: !def.not_null && !def.primary_key,
                primary_key: def.primary_key,
            })
            .collect(),
    };
    schema.validate()?;
    Ok(schema)
}

impl Schema {
    pub fn validate(&self) -> Result<()> {
        if self.columns.is_empty() {
            return Err(DbError::InvalidSchema(
                "schema must contain at least one column".into(),
            ));
        }

        let mut names = HashSet::with_capacity(self.columns.len());
        let mut primary_keys = 0;
        for column in &self.columns {
            if !names.insert(column.name.as_str()) {
                return Err(DbError::InvalidSchema(format!(
                    "duplicate column name: {}",
                    column.name
                )));
            }
            if column.primary_key {
                primary_keys += 1;
            }
        }
        if primary_keys > 1 {
            return Err(DbError::InvalidSchema(
                "schema may contain at most one primary key column".into(),
            ));
        }
        Ok(())
    }
}

impl Table {
    pub fn new(name: String, schema: Schema) -> Result<Table> {
        schema.validate()?;
        Ok(Table {
            name,
            schema,
            rows: Vec::new(),
        })
    }

    pub fn validate_row(&self, row: &Row) -> Result<()> {
        if row.len() != self.schema.columns.len() {
            return Err(DbError::Internal(format!(
                "table {} expects {} values per row, found {}",
                self.name,
                self.schema.columns.len(),
                row.len()
            )));
        }

        for (column, value) in self.schema.columns.iter().zip(row) {
            if value.is_null() {
                // A primary key is always non-null, even if a schema was built
                // without going through schema_from_defs.
                if !column.nullable || column.primary_key {
                    return Err(DbError::NotNullViolation {
                        table: self.name.clone(),
                        column: column.name.clone(),
                    });
                }
            } else {
                let found = value
                    .data_type()
                    .expect("non-NULL values always have a data type");
                if found != column.data_type {
                    return Err(DbError::TypeMismatch {
                        expected: column.data_type,
                        found,
                    });
                }
            }
        }
        Ok(())
    }

    pub fn insert(&mut self, row: Row) -> Result<()> {
        self.validate_row(&row)?;
        self.check_primary_key(&row, None)?;
        self.rows.push(row);
        Ok(())
    }

    pub fn update_row(&mut self, index: usize, row: Row) -> Result<()> {
        if index >= self.rows.len() {
            return Err(DbError::Internal(format!(
                "row index {} out of bounds for table {}",
                index, self.name
            )));
        }
        self.validate_row(&row)?;
        self.check_primary_key(&row, Some(index))?;
        self.rows[index] = row;
        Ok(())
    }

    pub fn delete_rows(&mut self, indices: &[usize]) -> Result<()> {
        let mut remove = vec![false; self.rows.len()];
        for &index in indices {
            if index >= self.rows.len() {
                return Err(DbError::Internal(format!(
                    "row index {} out of bounds for table {}",
                    index, self.name
                )));
            }
            if remove[index] {
                return Err(DbError::Internal(format!(
                    "duplicate row index {} for table {}",
                    index, self.name
                )));
            }
            remove[index] = true;
        }

        if indices.is_empty() {
            return Ok(());
        }

        let mut position = 0;
        self.rows.retain(|_| {
            let keep = !remove[position];
            position += 1;
            keep
        });
        Ok(())
    }

    pub fn find_by_pk(&self, key: &Value) -> Option<usize> {
        if key.is_null() {
            return None;
        }
        let pk_index = self.schema.pk_index()?;
        self.rows
            .iter()
            .position(|row| row.get(pk_index) == Some(key))
    }

    fn check_primary_key(&self, row: &Row, ignored_index: Option<usize>) -> Result<()> {
        let Some(pk_index) = self.schema.pk_index() else {
            return Ok(());
        };
        let key = &row[pk_index];
        if key.is_null() {
            return Err(DbError::NotNullViolation {
                table: self.name.clone(),
                column: self.schema.columns[pk_index].name.clone(),
            });
        }
        if self.rows.iter().enumerate().any(|(index, existing)| {
            Some(index) != ignored_index && existing.get(pk_index) == Some(key)
        }) {
            return Err(DbError::PrimaryKeyViolation {
                table: self.name.clone(),
                key: key.clone(),
            });
        }
        Ok(())
    }
}

impl Catalog {
    pub fn create_table(&mut self, name: &str, schema: Schema) -> Result<()> {
        if self.tables.contains_key(name) {
            return Err(DbError::TableAlreadyExists(name.to_string()));
        }
        let table = Table::new(name.to_string(), schema)?;
        self.tables.insert(name.to_string(), table);
        Ok(())
    }
}
