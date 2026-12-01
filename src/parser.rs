use crate::ast::{Assignment, BinaryOp, ColumnDef, Expr, Projection, Statement, UnaryOp};
use crate::error::{DbError, Result};
use crate::value::{DataType, Value};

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

fn syn<T>(msg: impl Into<String>) -> Result<T> {
    Err(DbError::Syntax(msg.into()))
}

fn is_reserved(word: &str) -> bool {
    matches!(
        word.to_ascii_uppercase().as_str(),
        "CREATE"
            | "TABLE"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "BEGIN"
            | "COMMIT"
            | "ROLLBACK"
            | "AND"
            | "OR"
            | "NOT"
            | "IS"
            | "NULL"
            | "TRUE"
            | "FALSE"
            | "PRIMARY"
            | "KEY"
            | "BIGINT"
            | "BOOLEAN"
            | "TEXT"
    )
}

pub fn tokenize(sql: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = sql.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut out: Vec<Token> = Vec::new();

    let read_integer = |i: &mut usize, neg: bool| -> Result<i64> {
        let start = *i;
        while *i < n && chars[*i].is_ascii_digit() {
            *i += 1;
        }
        if *i < n && (chars[*i].is_ascii_alphabetic() || chars[*i] == '_') {
            return syn("invalid numeric literal: a number cannot be followed by a letter or underscore");
        }
        let text: String = if neg {
            let mut s = String::from("-");
            s.extend(chars[start..*i].iter());
            s
        } else {
            chars[start..*i].iter().collect()
        };
        match text.parse::<i64>() {
            Ok(v) => Ok(v),
            Err(_) => syn(format!("integer literal out of i64 range: {text}")),
        }
    };

    while i < n {
        let c = chars[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == '-' {
            if i + 1 < n && chars[i + 1] == '-' {
                while i < n && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            } else if i + 1 < n && chars[i + 1].is_ascii_digit() {
                i += 1;
                let v = read_integer(&mut i, true)?;
                out.push(Token::Int(v));
                continue;
            } else {
                return syn("unexpected character '-' (a minus sign is only valid as the sign of an integer literal)");
            }
        }
        if c.is_ascii_digit() {
            let v = read_integer(&mut i, false)?;
            out.push(Token::Int(v));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Token::Word(chars[start..i].iter().collect()));
            continue;
        }
        if c == '\'' {
            i += 1;
            let mut buf = String::new();
            let mut closed = false;
            while i < n {
                if chars[i] == '\'' {
                    if i + 1 < n && chars[i + 1] == '\'' {
                        buf.push('\'');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    buf.push(chars[i]);
                    i += 1;
                }
            }
            if !closed {
                return syn("unterminated string literal");
            }
            out.push(Token::Text(buf));
            continue;
        }
        match c {
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            ';' => {
                out.push(Token::Semi);
                i += 1;
            }
            '*' => {
                out.push(Token::Star);
                i += 1;
            }
            '=' => {
                out.push(Token::Eq);
                i += 1;
            }
            '<' => {
                if i + 1 < n && chars[i + 1] == '>' {
                    out.push(Token::Ne);
                    i += 2;
                } else if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Le);
                    i += 2;
                } else {
                    out.push(Token::Lt);
                    i += 1;
                }
            }
            '>' => {
                if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Ge);
                    i += 2;
                } else {
                    out.push(Token::Gt);
                    i += 1;
                }
            }
            '!' => {
                if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Ne);
                    i += 2;
                } else {
                    return syn("unexpected character '!' (did you mean '!=')");
                }
            }
            other => return syn(format!("illegal character: {other:?}")),
        }
    }

    out.push(Token::Eof);
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        let idx = self.pos.min(self.tokens.len().saturating_sub(1));
        &self.tokens[idx]
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn peek_word_is(&self, kw: &str) -> bool {
        matches!(self.peek(), Token::Word(w) if w.eq_ignore_ascii_case(kw))
    }

    fn expect_keyword(&mut self, kw: &str) -> Result<()> {
        if self.peek_word_is(kw) {
            self.advance();
            Ok(())
        } else {
            syn(format!("expected keyword {kw}"))
        }
    }

    fn expect(&mut self, tok: &Token, what: &str) -> Result<()> {
        if self.peek() == tok {
            self.advance();
            Ok(())
        } else {
            syn(format!("expected {what}"))
        }
    }

    fn identifier(&mut self) -> Result<String> {
        match self.peek().clone() {
            Token::Word(w) if !is_reserved(&w) => {
                self.advance();
                Ok(w.to_lowercase())
            }
            Token::Word(w) => syn(format!("reserved keyword {w} cannot be used as an identifier")),
            _ => syn("expected an identifier"),
        }
    }

    fn type_name(&mut self) -> Result<DataType> {
        if self.peek_word_is("BIGINT") {
            self.advance();
            Ok(DataType::BigInt)
        } else if self.peek_word_is("BOOLEAN") {
            self.advance();
            Ok(DataType::Boolean)
        } else if self.peek_word_is("TEXT") {
            self.advance();
            Ok(DataType::Text)
        } else {
            syn("expected a type name: BIGINT, BOOLEAN, or TEXT")
        }
    }

    fn literal(&mut self) -> Result<Value> {
        match self.peek().clone() {
            Token::Int(v) => {
                self.advance();
                Ok(Value::BigInt(v))
            }
            Token::Text(s) => {
                self.advance();
                Ok(Value::Text(s))
            }
            Token::Word(w) => match w.to_ascii_uppercase().as_str() {
                "NULL" => {
                    self.advance();
                    Ok(Value::Null)
                }
                "TRUE" => {
                    self.advance();
                    Ok(Value::Boolean(true))
                }
                "FALSE" => {
                    self.advance();
                    Ok(Value::Boolean(false))
                }
                _ => syn(format!("expected a literal value, found {w}")),
            },
            _ => syn("expected a literal value"),
        }
    }

    fn expr(&mut self) -> Result<Expr> {
        self.or_expr()
    }

    fn or_expr(&mut self) -> Result<Expr> {
        let mut left = self.and_expr()?;
        while self.peek_word_is("OR") {
            self.advance();
            let right = self.and_expr()?;
            left = Expr::Binary { op: BinaryOp::Or, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Expr> {
        let mut left = self.not_expr()?;
        while self.peek_word_is("AND") {
            self.advance();
            let right = self.not_expr()?;
            left = Expr::Binary { op: BinaryOp::And, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> Result<Expr> {
        if self.peek_word_is("NOT") {
            self.advance();
            let operand = self.not_expr()?;
            Ok(Expr::Unary { op: UnaryOp::Not, operand: Box::new(operand) })
        } else {
            self.predicate()
        }
    }

    fn predicate(&mut self) -> Result<Expr> {
        let left = self.primary()?;
        if self.peek_word_is("IS") {
            self.advance();
            let negated = if self.peek_word_is("NOT") {
                self.advance();
                true
            } else {
                false
            };
            self.expect_keyword("NULL")?;
            Ok(Expr::IsNull { operand: Box::new(left), negated })
        } else if let Some(op) = self.peek_cmp_op() {
            self.advance();
            let right = self.primary()?;
            Ok(Expr::Binary { op, left: Box::new(left), right: Box::new(right) })
        } else {
            Ok(left)
        }
    }

    fn peek_cmp_op(&self) -> Option<BinaryOp> {
        match self.peek() {
            Token::Eq => Some(BinaryOp::Eq),
            Token::Ne => Some(BinaryOp::Ne),
            Token::Lt => Some(BinaryOp::Lt),
            Token::Le => Some(BinaryOp::Le),
            Token::Gt => Some(BinaryOp::Gt),
            Token::Ge => Some(BinaryOp::Ge),
            _ => None,
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        match self.peek().clone() {
            Token::LParen => {
                self.advance();
                let inner = self.expr()?;
                self.expect(&Token::RParen, "')'")?;
                Ok(inner)
            }
            Token::Int(v) => {
                self.advance();
                Ok(Expr::Literal(Value::BigInt(v)))
            }
            Token::Text(s) => {
                self.advance();
                Ok(Expr::Literal(Value::Text(s)))
            }
            Token::Word(w) => match w.to_ascii_uppercase().as_str() {
                "NULL" => {
                    self.advance();
                    Ok(Expr::Literal(Value::Null))
                }
                "TRUE" => {
                    self.advance();
                    Ok(Expr::Literal(Value::Boolean(true)))
                }
                "FALSE" => {
                    self.advance();
                    Ok(Expr::Literal(Value::Boolean(false)))
                }
                _ => {
                    if is_reserved(&w) {
                        syn(format!("unexpected keyword {w} in expression"))
                    } else {
                        self.advance();
                        Ok(Expr::Column(w.to_lowercase()))
                    }
                }
            },
            _ => syn("expected an expression"),
        }
    }

    fn statement(&mut self) -> Result<Statement> {
        match self.peek().clone() {
            Token::Word(w) => match w.to_ascii_uppercase().as_str() {
                "CREATE" => self.create_table(),
                "INSERT" => self.insert(),
                "SELECT" => self.select(),
                "UPDATE" => self.update(),
                "DELETE" => self.delete(),
                "BEGIN" => {
                    self.advance();
                    Ok(Statement::Begin)
                }
                "COMMIT" => {
                    self.advance();
                    Ok(Statement::Commit)
                }
                "ROLLBACK" => {
                    self.advance();
                    Ok(Statement::Rollback)
                }
                other => syn(format!("unexpected keyword {other} at start of statement")),
            },
            _ => syn("expected a statement (CREATE, INSERT, SELECT, UPDATE, DELETE, BEGIN, COMMIT, or ROLLBACK)"),
        }
    }

    fn create_table(&mut self) -> Result<Statement> {
        self.expect_keyword("CREATE")?;
        self.expect_keyword("TABLE")?;
        let table = self.identifier()?;
        self.expect(&Token::LParen, "'('")?;
        let mut columns = Vec::new();
        loop {
            columns.push(self.column_def()?);
            if self.peek() == &Token::Comma {
                self.advance();
                continue;
            }
            break;
        }
        self.expect(&Token::RParen, "')'")?;
        Ok(Statement::CreateTable { table, columns })
    }

    fn column_def(&mut self) -> Result<ColumnDef> {
        let name = self.identifier()?;
        let data_type = self.type_name()?;
        let mut primary_key = false;
        let mut not_null = false;
        loop {
            if self.peek_word_is("PRIMARY") {
                self.advance();
                self.expect_keyword("KEY")?;
                if primary_key {
                    return syn(format!("duplicate PRIMARY KEY constraint on column {name}"));
                }
                primary_key = true;
            } else if self.peek_word_is("NOT") {
                self.advance();
                self.expect_keyword("NULL")?;
                if not_null {
                    return syn(format!("duplicate NOT NULL constraint on column {name}"));
                }
                not_null = true;
            } else {
                break;
            }
        }
        Ok(ColumnDef { name, data_type, primary_key, not_null })
    }

    fn insert(&mut self) -> Result<Statement> {
        self.expect_keyword("INSERT")?;
        self.expect_keyword("INTO")?;
        let table = self.identifier()?;
        let columns = if self.peek() == &Token::LParen {
            self.advance();
            let mut cols = Vec::new();
            loop {
                let col = self.identifier()?;
                if cols.contains(&col) {
                    return syn(format!("duplicate column {col} in INSERT column list"));
                }
                cols.push(col);
                if self.peek() == &Token::Comma {
                    self.advance();
                    continue;
                }
                break;
            }
            self.expect(&Token::RParen, "')'")?;
            Some(cols)
        } else {
            None
        };
        self.expect_keyword("VALUES")?;
        self.expect(&Token::LParen, "'('")?;
        let mut values = Vec::new();
        loop {
            values.push(self.literal()?);
            if self.peek() == &Token::Comma {
                self.advance();
                continue;
            }
            break;
        }
        self.expect(&Token::RParen, "')'")?;
        if let Some(cols) = &columns {
            if cols.len() != values.len() {
                return syn(format!(
                    "INSERT column list has {} columns but VALUES has {} values",
                    cols.len(),
                    values.len()
                ));
            }
        }
        Ok(Statement::Insert { table, columns, values })
    }

    fn select(&mut self) -> Result<Statement> {
        self.expect_keyword("SELECT")?;
        let projection = if self.peek() == &Token::Star {
            self.advance();
            Projection::All
        } else {
            let mut cols = Vec::new();
            loop {
                cols.push(self.identifier()?);
                if self.peek() == &Token::Comma {
                    self.advance();
                    continue;
                }
                break;
            }
            Projection::Columns(cols)
        };
        self.expect_keyword("FROM")?;
        let table = self.identifier()?;
        let filter = self.optional_where()?;
        Ok(Statement::Select { table, projection, filter })
    }

    fn update(&mut self) -> Result<Statement> {
        self.expect_keyword("UPDATE")?;
        let table = self.identifier()?;
        self.expect_keyword("SET")?;
        let mut assignments = Vec::new();
        loop {
            let column = self.identifier()?;
            self.expect(&Token::Eq, "'='")?;
            let value = self.literal()?;
            if assignments.iter().any(|a: &Assignment| a.column == column) {
                return syn(format!("duplicate assignment for column {column}"));
            }
            assignments.push(Assignment { column, value });
            if self.peek() == &Token::Comma {
                self.advance();
                continue;
            }
            break;
        }
        let filter = self.optional_where()?;
        Ok(Statement::Update { table, assignments, filter })
    }

    fn delete(&mut self) -> Result<Statement> {
        self.expect_keyword("DELETE")?;
        self.expect_keyword("FROM")?;
        let table = self.identifier()?;
        let filter = self.optional_where()?;
        Ok(Statement::Delete { table, filter })
    }

    fn optional_where(&mut self) -> Result<Option<Expr>> {
        if self.peek_word_is("WHERE") {
            self.advance();
            Ok(Some(self.expr()?))
        } else {
            Ok(None)
        }
    }
}

pub fn parse(sql: &str) -> Result<Statement> {
    let tokens = tokenize(sql)?;
    let mut parser = Parser::new(tokens);
    if parser.peek() == &Token::Eof {
        return syn("empty input: expected exactly one statement");
    }
    let stmt = parser.statement()?;
    if parser.peek() == &Token::Semi {
        parser.advance();
    }
    if parser.peek() != &Token::Eof {
        return syn("expected exactly one statement: found trailing input or additional statements");
    }
    Ok(stmt)
}

pub fn parse_script(sql: &str) -> Result<Vec<Statement>> {
    let tokens = tokenize(sql)?;
    let mut parser = Parser::new(tokens);
    let mut statements = Vec::new();
    if parser.peek() == &Token::Eof {
        return Ok(statements);
    }
    loop {
        let stmt = parser.statement()?;
        statements.push(stmt);
        if parser.peek() == &Token::Semi {
            parser.advance();
            if parser.peek() == &Token::Eof {
                break;
            }
        } else if parser.peek() == &Token::Eof {
            break;
        } else {
            return syn("statements must be separated by ';'");
        }
    }
    Ok(statements)
}
