use std::fmt;

use crate::value::{DataType, Value};

pub type Result<T> = std::result::Result<T, DbError>;

#[derive(Debug, Clone, PartialEq)]
pub enum DbError {
    Syntax(String),
    UnknownTable(String),
    TableAlreadyExists(String),
    UnknownColumn(String),
    InvalidSchema(String),
    TypeMismatch { expected: DataType, found: DataType },
    NotNullViolation { table: String, column: String },
    PrimaryKeyViolation { table: String, key: Value },
    InvalidOperation(String),
    TransactionAlreadyActive,
    NoActiveTransaction,
    DatabaseFaulted,
    WalCorrupted(String),
    Io(String),
    Internal(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Syntax(msg) => write!(f, "syntax error: {msg}"),
            DbError::UnknownTable(name) => write!(f, "unknown table: {name}"),
            DbError::TableAlreadyExists(name) => write!(f, "table already exists: {name}"),
            DbError::UnknownColumn(name) => write!(f, "unknown column: {name}"),
            DbError::InvalidSchema(msg) => write!(f, "invalid schema: {msg}"),
            DbError::TypeMismatch { expected, found } => {
                write!(f, "type mismatch: expected {expected}, found {found}")
            }
            DbError::NotNullViolation { table, column } => {
                write!(f, "NOT NULL violation: {table}.{column}")
            }
            DbError::PrimaryKeyViolation { table, key } => {
                write!(f, "primary key violation on {table}: duplicate key {key:?}")
            }
            DbError::InvalidOperation(msg) => write!(f, "invalid operation: {msg}"),
            DbError::TransactionAlreadyActive => write!(f, "transaction already active"),
            DbError::NoActiveTransaction => write!(f, "no active transaction"),
            DbError::DatabaseFaulted => {
                write!(f, "database faulted: writes rejected after WAL sync failure")
            }
            DbError::WalCorrupted(msg) => write!(f, "WAL corrupted: {msg}"),
            DbError::Io(msg) => write!(f, "I/O error: {msg}"),
            DbError::Internal(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<std::io::Error> for DbError {
    fn from(err: std::io::Error) -> Self {
        DbError::Io(err.to_string())
    }
}