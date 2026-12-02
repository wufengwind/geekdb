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
    DatabaseBusy,
    LockTimeout,
    LegacyFormat(String),
    PageCorrupted(String),
    InvalidConfig(String),
    ResourceLimit(String),
    UniqueViolation { table: String, index: String, key: Value },
    CheckViolation { table: String, expr: String },
    ForeignKeyViolation { table: String, column: String, parent: String },
    NumericOverflow(String),
    DivisionByZero,
    AmbiguousColumn(String),
    GroupByViolation(String),
    Unsupported(String),
    ParameterCount { expected: usize, found: usize },
    IndexAlreadyExists(String),
    UnknownIndex(String),
    ReadOnlyTransaction,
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
            DbError::DatabaseBusy => {
                write!(f, "database busy: another process holds the exclusive lock")
            }
            DbError::LockTimeout => write!(f, "lock timeout: bounded wait exceeded"),
            DbError::LegacyFormat(msg) => write!(f, "legacy v0.1 format: {msg}"),
            DbError::PageCorrupted(msg) => write!(f, "page corrupted: {msg}"),
            DbError::InvalidConfig(msg) => write!(f, "invalid config: {msg}"),
            DbError::ResourceLimit(msg) => write!(f, "resource limit: {msg}"),
            DbError::UniqueViolation { table, index, key } => {
                write!(f, "unique violation on {table}.{index}: duplicate key {key:?}")
            }
            DbError::CheckViolation { table, expr } => {
                write!(f, "CHECK violation on {table}: {expr}")
            }
            DbError::ForeignKeyViolation { table, column, parent } => {
                write!(f, "foreign key violation: {table}.{column} references {parent}")
            }
            DbError::NumericOverflow(msg) => write!(f, "numeric overflow: {msg}"),
            DbError::DivisionByZero => write!(f, "division by zero"),
            DbError::AmbiguousColumn(name) => write!(f, "ambiguous column: {name}"),
            DbError::GroupByViolation(msg) => write!(f, "GROUP BY violation: {msg}"),
            DbError::Unsupported(msg) => write!(f, "unsupported: {msg}"),
            DbError::ParameterCount { expected, found } => {
                write!(f, "parameter count mismatch: expected {expected}, found {found}")
            }
            DbError::IndexAlreadyExists(name) => write!(f, "index already exists: {name}"),
            DbError::UnknownIndex(name) => write!(f, "unknown index: {name}"),
            DbError::ReadOnlyTransaction => {
                write!(f, "read-only transaction: writes are not allowed")
            }
        }
    }
}

impl std::error::Error for DbError {}

impl From<std::io::Error> for DbError {
    fn from(err: std::io::Error) -> Self {
        DbError::Io(err.to_string())
    }
}