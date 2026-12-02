use crate::error::Result;
use crate::v1::ast::Statement;

pub fn parse(_sql: &str) -> Result<Statement> {
    todo!("B2: 恰好一条语句;元数检查报 Syntax")
}

pub fn parse_script(_sql: &str) -> Result<Vec<Statement>> {
    todo!("B2: 批式契约同 v0.1:任一语法错误整份拒绝、零执行")
}