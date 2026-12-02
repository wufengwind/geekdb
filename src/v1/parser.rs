use crate::error::{DbError, Result};
use crate::v1::ast::*;
use crate::value::{DataType, Value};

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Int(i64),
    Text(String),
    LParen,
    RParen,
    Comma,
    Semi,
    Star,
    Dot,
    Question,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Slash,
    Percent,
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
            | "DROP"
            | "INDEX"
            | "ON"
            | "UNIQUE"
            | "CHECK"
            | "REFERENCES"
            | "AS"
            | "INNER"
            | "LEFT"
            | "OUTER"
            | "JOIN"
            | "GROUP"
            | "BY"
            | "HAVING"
            | "ORDER"
            | "ASC"
            | "DESC"
            | "LIMIT"
            | "OFFSET"
            | "DISTINCT"
            | "COUNT"
            | "SUM"
            | "AVG"
            | "MIN"
            | "MAX"
            | "EXPLAIN"
            | "EXISTS"
            | "IN"
            | "READ"
            | "CHECKPOINT"
    )
}

fn tokenize(sql: &str) -> Result<Vec<Token>> {
    let chars: Vec<char> = sql.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut out: Vec<Token> = Vec::new();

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
            }
            out.push(Token::Minus);
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < n && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < n && (chars[i].is_ascii_alphabetic() || chars[i] == '_') {
                return syn("invalid numeric literal: a number cannot be followed by a letter or underscore");
            }
            let text: String = chars[start..i].iter().collect();
            match text.parse::<i64>() {
                Ok(v) => out.push(Token::Int(v)),
                Err(_) => return syn(format!("integer literal out of i64 range: {text}")),
            }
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
        let tok = match c {
            '(' => Token::LParen,
            ')' => Token::RParen,
            ',' => Token::Comma,
            ';' => Token::Semi,
            '*' => Token::Star,
            '.' => Token::Dot,
            '?' => Token::Question,
            '+' => Token::Plus,
            '/' => Token::Slash,
            '%' => Token::Percent,
            '=' => Token::Eq,
            '<' => {
                if i + 1 < n && chars[i + 1] == '>' {
                    out.push(Token::Ne);
                    i += 2;
                    continue;
                } else if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Le);
                    i += 2;
                    continue;
                } else {
                    Token::Lt
                }
            }
            '>' => {
                if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Ge);
                    i += 2;
                    continue;
                } else {
                    Token::Gt
                }
            }
            '!' => {
                if i + 1 < n && chars[i + 1] == '=' {
                    out.push(Token::Ne);
                    i += 2;
                    continue;
                } else {
                    return syn("unexpected character '!' (did you mean '!=')");
                }
            }
            other => return syn(format!("illegal character: {other:?}")),
        };
        out.push(tok);
        i += 1;
    }

    out.push(Token::Eof);
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    params: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0, params: 0 }
    }

    fn peek(&self) -> &Token {
        let idx = self.pos.min(self.tokens.len() - 1);
        &self.tokens[idx]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        let idx = (self.pos + offset).min(self.tokens.len() - 1);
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

    fn peek_word_at(&self, offset: usize, kw: &str) -> bool {
        matches!(self.peek_at(offset), Token::Word(w) if w.eq_ignore_ascii_case(kw))
    }

    fn eat_keyword(&mut self, kw: &str) -> bool {
        if self.peek_word_is(kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_keyword(&mut self, kw: &str) -> Result<()> {
        if self.eat_keyword(kw) {
            Ok(())
        } else {
            syn(format!("expected keyword {kw}"))
        }
    }

    fn eat(&mut self, tok: &Token) -> bool {
        if self.peek() == tok {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Token, what: &str) -> Result<()> {
        if self.eat(tok) {
            Ok(())
        } else {
            syn(format!("expected {what}"))
        }
    }

    fn identifier(&mut self) -> Result<String> {
        match self.peek().clone() {
            Token::Word(w) => {
                if is_reserved(&w) {
                    syn(format!("reserved keyword {w} cannot be used as an identifier"))
                } else {
                    self.advance();
                    Ok(w.to_lowercase())
                }
            }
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

    fn top_level_statement(&mut self) -> Result<Statement> {
        self.params = 0;
        self.statement()
    }

    fn statement(&mut self) -> Result<Statement> {
        match self.peek().clone() {
            Token::Word(w) => match w.to_ascii_uppercase().as_str() {
                "CREATE" => self.create(),
                "DROP" => self.drop(),
                "INSERT" => self.insert(),
                "SELECT" => Ok(Statement::Select(Box::new(self.select_stmt()?))),
                "UPDATE" => self.update(),
                "DELETE" => self.delete(),
                "BEGIN" => {
                    self.advance();
                    if self.eat_keyword("READ") {
                        Ok(Statement::BeginRead)
                    } else {
                        Ok(Statement::Begin)
                    }
                }
                "COMMIT" => {
                    self.advance();
                    Ok(Statement::Commit)
                }
                "ROLLBACK" => {
                    self.advance();
                    Ok(Statement::Rollback)
                }
                "EXPLAIN" => {
                    self.advance();
                    if self.peek_word_is("EXPLAIN") {
                        return syn("EXPLAIN cannot be nested");
                    }
                    Ok(Statement::Explain(Box::new(self.statement()?)))
                }
                "CHECKPOINT" => {
                    self.advance();
                    Ok(Statement::Checkpoint)
                }
                other => syn(format!("unexpected keyword {other} at start of statement")),
            },
            other => syn(format!("expected a statement, found {other:?}")),
        }
    }

    fn create(&mut self) -> Result<Statement> {
        self.expect_keyword("CREATE")?;
        if self.eat_keyword("TABLE") {
            let table = self.identifier()?;
            self.expect(&Token::LParen, "'('")?;
            let mut columns: Vec<ColumnDefV1> = Vec::new();
            loop {
                let def = self.column_def()?;
                if columns.iter().any(|c: &ColumnDefV1| c.name == def.name) {
                    return syn(format!("duplicate column {name} in CREATE TABLE", name = def.name));
                }
                if def.primary_key && columns.iter().any(|c: &ColumnDefV1| c.primary_key) {
                    return syn("more than one PRIMARY KEY column in CREATE TABLE");
                }
                columns.push(def);
                if self.eat(&Token::Comma) {
                    continue;
                }
                break;
            }
            self.expect(&Token::RParen, "')'")?;
            return Ok(Statement::CreateTable { table, columns });
        }
        let unique = self.eat_keyword("UNIQUE");
        self.expect_keyword("INDEX")?;
        let name = self.identifier()?;
        self.expect_keyword("ON")?;
        let table = self.identifier()?;
        self.expect(&Token::LParen, "'('")?;
        let column = self.identifier()?;
        self.expect(&Token::RParen, "')'")?;
        Ok(Statement::CreateIndex { name, table, column, unique })
    }

    fn column_def(&mut self) -> Result<ColumnDefV1> {
        let name = self.identifier()?;
        let data_type = self.type_name()?;
        let mut primary_key = false;
        let mut not_null = false;
        let mut unique = false;
        let mut check: Option<Expr> = None;
        let mut references: Option<ReferenceDef> = None;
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
            } else if self.peek_word_is("UNIQUE") {
                self.advance();
                if unique {
                    return syn(format!("duplicate UNIQUE constraint on column {name}"));
                }
                unique = true;
            } else if self.peek_word_is("CHECK") {
                self.advance();
                self.expect(&Token::LParen, "'('")?;
                let expr = self.expr()?;
                self.expect(&Token::RParen, "')'")?;
                if check.is_some() {
                    return syn(format!("duplicate CHECK constraint on column {name}"));
                }
                check = Some(expr);
            } else if self.peek_word_is("REFERENCES") {
                self.advance();
                let table = self.identifier()?;
                self.expect(&Token::LParen, "'('")?;
                let column = self.identifier()?;
                self.expect(&Token::RParen, "')'")?;
                if references.is_some() {
                    return syn(format!("duplicate REFERENCES constraint on column {name}"));
                }
                references = Some(ReferenceDef { table, column });
            } else {
                break;
            }
        }
        Ok(ColumnDefV1 { name, data_type, primary_key, not_null, unique, check, references })
    }

    fn drop(&mut self) -> Result<Statement> {
        self.expect_keyword("DROP")?;
        if self.eat_keyword("TABLE") {
            let table = self.identifier()?;
            return Ok(Statement::DropTable { table });
        }
        self.expect_keyword("INDEX")?;
        let name = self.identifier()?;
        Ok(Statement::DropIndex { name })
    }

    fn insert(&mut self) -> Result<Statement> {
        self.expect_keyword("INSERT")?;
        self.expect_keyword("INTO")?;
        let table = self.identifier()?;
        let columns = if self.peek() == &Token::LParen {
            self.advance();
            let mut cols: Vec<String> = Vec::new();
            loop {
                let col = self.identifier()?;
                if cols.contains(&col) {
                    return syn(format!("duplicate column {col} in INSERT column list"));
                }
                cols.push(col);
                if self.eat(&Token::Comma) {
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
        let mut rows: Vec<Vec<Expr>> = Vec::new();
        loop {
            self.expect(&Token::LParen, "'('")?;
            let mut values: Vec<Expr> = Vec::new();
            loop {
                values.push(self.expr()?);
                if self.eat(&Token::Comma) {
                    continue;
                }
                break;
            }
            self.expect(&Token::RParen, "')'")?;
            rows.push(values);
            if self.eat(&Token::Comma) {
                continue;
            }
            break;
        }
        if let Some(cols) = &columns {
            for (i, row) in rows.iter().enumerate() {
                if row.len() != cols.len() {
                    return syn(format!(
                        "INSERT row {} has {} values but the column list has {} columns",
                        i + 1,
                        row.len(),
                        cols.len()
                    ));
                }
            }
        } else {
            let width = rows.first().map_or(0, |r| r.len());
            for (i, row) in rows.iter().enumerate() {
                if row.len() != width {
                    return syn(format!(
                        "INSERT row {} has {} values but row 1 has {}",
                        i + 1,
                        row.len(),
                        width
                    ));
                }
            }
        }
        Ok(Statement::Insert { table, columns, rows })
    }

    fn update(&mut self) -> Result<Statement> {
        self.expect_keyword("UPDATE")?;
        let table = self.identifier()?;
        self.expect_keyword("SET")?;
        let mut assignments: Vec<AssignmentV1> = Vec::new();
        loop {
            let column = self.identifier()?;
            self.expect(&Token::Eq, "'='")?;
            let value = self.expr()?;
            if assignments.iter().any(|a: &AssignmentV1| a.column == column) {
                return syn(format!("duplicate assignment for column {column}"));
            }
            assignments.push(AssignmentV1 { column, value });
            if self.eat(&Token::Comma) {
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
        if self.eat_keyword("WHERE") {
            Ok(Some(self.expr()?))
        } else {
            Ok(None)
        }
    }

    fn select_stmt(&mut self) -> Result<SelectStmt> {
        self.expect_keyword("SELECT")?;
        let distinct = self.eat_keyword("DISTINCT");
        let mut projection: Vec<SelectItem> = Vec::new();
        loop {
            projection.push(self.select_item()?);
            if self.eat(&Token::Comma) {
                continue;
            }
            break;
        }
        self.expect_keyword("FROM")?;
        let from = self.table_ref()?;
        let mut joins: Vec<Join> = Vec::new();
        loop {
            if self.peek_word_is("INNER") || self.peek_word_is("LEFT") || self.peek_word_is("JOIN") {
                let kind = if self.eat_keyword("INNER") {
                    self.expect_keyword("JOIN")?;
                    JoinKind::Inner
                } else if self.eat_keyword("LEFT") {
                    self.eat_keyword("OUTER");
                    self.expect_keyword("JOIN")?;
                    JoinKind::Left
                } else {
                    self.expect_keyword("JOIN")?;
                    JoinKind::Inner
                };
                let table = self.table_ref()?;
                self.expect_keyword("ON")?;
                let on = self.expr()?;
                joins.push(Join { kind, table, on });
                continue;
            }
            break;
        }
        let filter = self.optional_where()?;
        let mut group_by: Vec<Expr> = Vec::new();
        if self.peek_word_is("GROUP") {
            self.advance();
            self.expect_keyword("BY")?;
            loop {
                group_by.push(self.expr()?);
                if self.eat(&Token::Comma) {
                    continue;
                }
                break;
            }
        }
        let having = if self.eat_keyword("HAVING") { Some(self.expr()?) } else { None };
        let mut order_by: Vec<OrderItem> = Vec::new();
        if self.peek_word_is("ORDER") {
            self.advance();
            self.expect_keyword("BY")?;
            loop {
                let expr = self.expr()?;
                let desc = if self.eat_keyword("DESC") {
                    true
                } else {
                    self.eat_keyword("ASC");
                    false
                };
                order_by.push(OrderItem { expr, desc });
                if self.eat(&Token::Comma) {
                    continue;
                }
                break;
            }
        }
        let mut limit = None;
        let mut offset = None;
        if self.eat_keyword("LIMIT") {
            limit = Some(self.expr()?);
            if self.eat_keyword("OFFSET") {
                offset = Some(self.expr()?);
            }
        } else if self.peek_word_is("OFFSET") {
            return syn("OFFSET requires LIMIT");
        }
        Ok(SelectStmt {
            distinct,
            projection,
            from,
            joins,
            filter,
            group_by,
            having,
            order_by,
            limit,
            offset,
        })
    }

    fn table_ref(&mut self) -> Result<TableRef> {
        let table = self.identifier()?;
        let alias = if self.eat_keyword("AS") { Some(self.identifier()?) } else { None };
        Ok(TableRef { table, alias })
    }

    fn select_item(&mut self) -> Result<SelectItem> {
        if self.eat(&Token::Star) {
            return Ok(SelectItem::Star);
        }
        if let Token::Word(w) = self.peek().clone() {
            if !is_reserved(&w) && self.peek_at(1) == &Token::Dot && self.peek_at(2) == &Token::Star {
                self.advance();
                self.advance();
                self.advance();
                return Ok(SelectItem::QualifiedStar(w.to_lowercase()));
            }
        }
        let expr = self.expr()?;
        let alias = if self.eat_keyword("AS") { Some(self.identifier()?) } else { None };
        Ok(SelectItem::Expr { expr, alias })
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
        if self.eat_keyword("NOT") {
            let operand = self.not_expr()?;
            Ok(Expr::Unary { op: UnaryOp::Not, operand: Box::new(operand) })
        } else {
            self.predicate()
        }
    }

    fn predicate(&mut self) -> Result<Expr> {
        let left = self.additive()?;
        if self.eat_keyword("IS") {
            let negated = self.eat_keyword("NOT");
            self.expect_keyword("NULL")?;
            return Ok(Expr::IsNull { operand: Box::new(left), negated });
        }
        let negated_in = if self.peek_word_is("NOT") && self.peek_word_at(1, "IN") {
            self.advance();
            true
        } else {
            false
        };
        if self.eat_keyword("IN") {
            self.expect(&Token::LParen, "'('")?;
            if self.peek_word_is("SELECT") {
                let query = self.select_stmt()?;
                self.expect(&Token::RParen, "')'")?;
                return Ok(Expr::InSubquery {
                    operand: Box::new(left),
                    query: Box::new(query),
                    negated: negated_in,
                });
            }
            let mut list: Vec<Expr> = Vec::new();
            loop {
                list.push(self.expr()?);
                if self.eat(&Token::Comma) {
                    continue;
                }
                break;
            }
            self.expect(&Token::RParen, "')'")?;
            return Ok(Expr::InList { operand: Box::new(left), list, negated: negated_in });
        }
        if let Some(op) = self.peek_cmp_op() {
            self.advance();
            let right = self.additive()?;
            return Ok(Expr::Binary { op, left: Box::new(left), right: Box::new(right) });
        }
        Ok(left)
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

    fn additive(&mut self) -> Result<Expr> {
        let mut left = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Token::Plus => BinaryOp::Add,
                Token::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.multiplicative()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                Token::Percent => BinaryOp::Mod,
                _ => break,
            };
            self.advance();
            let right = self.unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        match self.peek() {
            Token::Minus => {
                self.advance();
                let operand = self.unary()?;
                Ok(Expr::Unary { op: UnaryOp::Neg, operand: Box::new(operand) })
            }
            Token::Plus => {
                self.advance();
                self.unary()
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        match self.peek().clone() {
            Token::Int(v) => {
                self.advance();
                Ok(Expr::Literal(Value::BigInt(v)))
            }
            Token::Text(s) => {
                self.advance();
                Ok(Expr::Literal(Value::Text(s)))
            }
            Token::Question => {
                self.advance();
                self.params += 1;
                Ok(Expr::Param(self.params))
            }
            Token::LParen => {
                self.advance();
                if self.peek_word_is("SELECT") {
                    let query = self.select_stmt()?;
                    self.expect(&Token::RParen, "')'")?;
                    return Ok(Expr::ScalarSubquery(Box::new(query)));
                }
                let inner = self.expr()?;
                self.expect(&Token::RParen, "')'")?;
                Ok(inner)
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
                "EXISTS" => {
                    self.advance();
                    self.expect(&Token::LParen, "'('")?;
                    let query = self.select_stmt()?;
                    self.expect(&Token::RParen, "')'")?;
                    Ok(Expr::Exists { query: Box::new(query), negated: false })
                }
                "COUNT" => self.agg_call(AggFunc::Count),
                "SUM" => self.agg_call(AggFunc::Sum),
                "AVG" => self.agg_call(AggFunc::Avg),
                "MIN" => self.agg_call(AggFunc::Min),
                "MAX" => self.agg_call(AggFunc::Max),
                other => {
                    if is_reserved(other) {
                        syn(format!("unexpected keyword {other} in expression"))
                    } else {
                        self.column_ref()
                    }
                }
            },
            Token::Star => {
                syn("`*` is only valid as a whole-projected select item or an aggregate argument")
            }
            other => syn(format!("expected an expression, found {other:?}")),
        }
    }

    fn agg_call(&mut self, func: AggFunc) -> Result<Expr> {
        self.advance();
        if !self.eat(&Token::LParen) {
            return syn("aggregate function name must be followed by '('");
        }
        let distinct = self.eat_keyword("DISTINCT");
        let arg = if self.eat(&Token::Star) {
            None
        } else {
            Some(Box::new(self.expr()?))
        };
        self.expect(&Token::RParen, "')'")?;
        Ok(Expr::Aggregate { func, arg, distinct })
    }

    fn column_ref(&mut self) -> Result<Expr> {
        let first = self.identifier()?;
        if self.eat(&Token::Dot) {
            let name = self.identifier()?;
            Ok(Expr::Column { qualifier: Some(first), name })
        } else {
            Ok(Expr::Column { qualifier: None, name: first })
        }
    }
}

pub fn parse(sql: &str) -> Result<Statement> {
    let tokens = tokenize(sql)?;
    let mut parser = Parser::new(tokens);
    if parser.peek() == &Token::Eof {
        return syn("empty input: expected exactly one statement");
    }
    let stmt = parser.top_level_statement()?;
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
        let stmt = parser.top_level_statement()?;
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
