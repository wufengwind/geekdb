use crate::ast::Statement;
use crate::error::Result;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Word(String),
    Int(i64),
    Text(String),
    LParen,
    RParen,
    Comma,
    Semi,
    Star,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Eof,
}

pub fn tokenize(sql: &str) -> Result<Vec<Token>> {
    unimplemented!("TODO(SQL): tokenizer, see spec/interfaces.md section 4.1")
}

pub fn parse(sql: &str) -> Result<Statement> {
    unimplemented!("TODO(SQL): exactly one statement, see spec/interfaces.md section 4.1")
}

pub fn parse_script(sql: &str) -> Result<Vec<Statement>> {
    unimplemented!("TODO(SQL): statement sequence, see spec/interfaces.md section 4.1")
}