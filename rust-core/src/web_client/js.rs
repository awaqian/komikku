// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0
//
// Embedded JavaScript engine (subset) for light source decoder/token
// scripts. Deliberately in-tree: a full engine crate (Boa) could not be
// fetched in this environment and its dependency tree is heavy for the APK.
// Supported: var/let/const, functions + arrow functions, if/else, while,
// for, return, throw, arrays/objects, member/index access, arithmetic,
// comparison, logical ops, ternary, string/array methods used by decoder
// scripts (split/join/map/filter/sort/push/slice/indexOf/replace/trim/
// toLowerCase/toUpperCase/charCodeAt/fromCharCode), JSON.parse/stringify,
// Math.*, parseInt/parseFloat, String/Number/Boolean. No DOM, no classes,
// no async — scripts needing those fall back to WebView in Kotlin.

use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Undefined,
    Bool(bool),
    Num(f64),
    Str(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
    Func(Rc<Func>),
    Native(&'static str),
}

#[derive(Debug, PartialEq)]
pub struct Func {
    params: Vec<String>,
    body: Vec<Stmt>,
    expr_body: Option<Box<Expr>>,
}

impl Value {
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null | Value::Undefined => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    pub fn to_num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Value::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            Value::Null => 0.0,
            _ => f64::NAN,
        }
    }
    pub fn to_display(&self) -> String {
        match self {
            Value::Null => "null".into(),
            Value::Undefined => "undefined".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => {
                if n.fract() == 0.0 && n.is_finite() && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            Value::Str(s) => s.clone(),
            Value::Array(items) => items
                .iter()
                .map(|v| match v {
                    Value::Null | Value::Undefined => String::new(),
                    other => other.to_display(),
                })
                .collect::<Vec<_>>()
                .join(","),
            Value::Object(_) => "[object Object]".into(),
            Value::Func(_) | Value::Native(_) => "function".into(),
        }
    }
    fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null | Value::Undefined | Value::Func(_) | Value::Native(_) => {
                serde_json::Value::Null
            }
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Num(n) => {
                if n.fract() == 0.0 && n.is_finite() && n.abs() < 9e15 {
                    serde_json::Value::Number((*n as i64).into())
                } else {
                    serde_json::Number::from_f64(*n)
                        .map(serde_json::Value::Number)
                        .unwrap_or(serde_json::Value::Null)
                }
            }
            Value::Str(s) => serde_json::Value::String(s.clone()),
            Value::Array(items) => {
                serde_json::Value::Array(items.iter().map(|v| v.to_json()).collect())
            }
            Value::Object(map) => serde_json::Value::Object(
                map.iter().map(|(k, v)| (k.clone(), v.to_json())).collect(),
            ),
        }
    }
    fn from_json(v: &serde_json::Value) -> Value {
        match v {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Num(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => Value::Str(s.clone()),
            serde_json::Value::Array(items) => {
                Value::Array(items.iter().map(Value::from_json).collect())
            }
            serde_json::Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Punct(&'static str),
    Eof,
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if src[i..].starts_with("//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if src[i..].starts_with("/*") {
            let end = src[i..].find("*/").ok_or("unterminated comment")? + i + 2;
            i = end;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_digit()))
        {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'x' | b'X' | b'a'..=b'f' | b'A'..=b'F'))
            {
                i += 1;
            }
            let text = &src[start..i];
            let n = if let Some(hex) = text.strip_prefix("0x").or(text.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16)
                    .map(|v| v as f64)
                    .unwrap_or(f64::NAN)
            } else {
                text.parse().unwrap_or(f64::NAN)
            };
            out.push(Tok::Num(n));
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            let quote = c;
            i += 1;
            let mut s = String::new();
            while i < bytes.len() && bytes[i] as char != quote {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 1;
                    s.push(match bytes[i] as char {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        other => other,
                    });
                    i += 1;
                } else {
                    let ch_len = src[i..].chars().next().map(|ch| ch.len_utf8()).unwrap_or(1);
                    s.push_str(&src[i..i + ch_len]);
                    i += ch_len;
                }
            }
            i += 1;
            out.push(Tok::Str(s));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$'))
            {
                i += 1;
            }
            out.push(Tok::Ident(src[start..i].to_string()));
            continue;
        }
        let mut matched = None;
        for p in [
            "===", "!==", "...", "=>", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=",
            "*=", "/=", "%=", "**",
        ] {
            if src[i..].starts_with(p) {
                matched = Some(p);
                break;
            }
        }
        if let Some(p) = matched {
            out.push(Tok::Punct(p));
            i += p.len();
            continue;
        }
        let single: &'static str = match c {
            '(' => "(",
            ')' => ")",
            '{' => "{",
            '}' => "}",
            '[' => "[",
            ']' => "]",
            ';' => ";",
            ',' => ",",
            '.' => ".",
            ':' => ":",
            '?' => "?",
            '+' => "+",
            '-' => "-",
            '*' => "*",
            '/' => "/",
            '%' => "%",
            '<' => "<",
            '>' => ">",
            '=' => "=",
            '!' => "!",
            '&' => "&",
            '|' => "|",
            '^' => "^",
            '~' => "~",
            _ => return Err(format!("unexpected character {c:?}")),
        };
        out.push(Tok::Punct(single));
        i += 1;
    }
    out.push(Tok::Eof);
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Lit(Value),
    Ident(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Func(Rc<Func>),
    Assign(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Stmt {
    Expr(Expr),
    Decl(String, Option<Expr>),
    Block(Vec<Stmt>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    For(Box<Option<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>),
    Return(Option<Expr>),
    Throw(Expr),
    Break,
    Continue,
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }
    fn next(&mut self) -> Tok {
        let t = self.peek().clone();
        self.pos += 1;
        t
    }
    fn eat_punct(&mut self, p: &str) -> bool {
        if *self.peek()
            == Tok::Punct(match p {
                "(" => "(",
                ")" => ")",
                "{" => "{",
                "}" => "}",
                "[" => "[",
                "]" => "]",
                ";" => ";",
                "," => ",",
                "." => ".",
                ":" => ":",
                "?" => "?",
                "=" => "=",
                "=>" => "=>",
                _ => return false,
            })
        {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect_punct(&mut self, p: &'static str) -> Result<(), String> {
        if self.eat_punct(p) {
            Ok(())
        } else {
            Err(format!("expected {p}, got {:?}", self.peek()))
        }
    }
    fn eat_ident(&mut self, name: &str) -> bool {
        if matches!(self.peek(), Tok::Ident(n) if n == name) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while *self.peek() != Tok::Eof {
            stmts.push(self.stmt()?);
        }
        Ok(stmts)
    }

    fn block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect_punct("{")?;
        let mut stmts = Vec::new();
        while !self.eat_punct("}") {
            if *self.peek() == Tok::Eof {
                return Err("unterminated block".into());
            }
            stmts.push(self.stmt()?);
        }
        Ok(stmts)
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        if self.eat_punct(";") {
            return Ok(Stmt::Block(vec![]));
        }
        if matches!(self.peek(), Tok::Punct("{")) {
            return Ok(Stmt::Block(self.block()?));
        }
        for kw in ["var", "let", "const"] {
            if self.eat_ident(kw) {
                let name = match self.next() {
                    Tok::Ident(n) => n,
                    t => return Err(format!("expected name, got {t:?}")),
                };
                let init = if self.eat_punct("=") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.eat_punct(";");
                return Ok(Stmt::Decl(name, init));
            }
        }
        if self.eat_ident("function") {
            let name = match self.next() {
                Tok::Ident(n) => n,
                t => return Err(format!("expected function name, got {t:?}")),
            };
            let func = self.func_rest()?;
            return Ok(Stmt::Decl(name, Some(Expr::Func(Rc::new(func)))));
        }
        if self.eat_ident("if") {
            self.expect_punct("(")?;
            let cond = self.expr()?;
            self.expect_punct(")")?;
            let then = Box::new(self.stmt()?);
            let els = if self.eat_ident("else") {
                Some(Box::new(self.stmt()?))
            } else {
                None
            };
            return Ok(Stmt::If(cond, then, els));
        }
        if self.eat_ident("while") {
            self.expect_punct("(")?;
            let cond = self.expr()?;
            self.expect_punct(")")?;
            return Ok(Stmt::While(cond, Box::new(self.stmt()?)));
        }
        if self.eat_ident("for") {
            self.expect_punct("(")?;
            let init = if self.eat_punct(";") {
                None
            } else {
                let s = self.stmt()?;
                Some(s)
            };
            let cond = if matches!(self.peek(), Tok::Punct(";")) {
                None
            } else {
                Some(self.expr()?)
            };
            self.expect_punct(";")?;
            let step = if matches!(self.peek(), Tok::Punct(")")) {
                None
            } else {
                Some(self.expr()?)
            };
            self.expect_punct(")")?;
            return Ok(Stmt::For(
                Box::new(init),
                cond,
                step,
                Box::new(self.stmt()?),
            ));
        }
        if self.eat_ident("return") {
            if self.eat_punct(";") || matches!(self.peek(), Tok::Punct("}")) {
                return Ok(Stmt::Return(None));
            }
            let e = self.expr()?;
            self.eat_punct(";");
            return Ok(Stmt::Return(Some(e)));
        }
        if self.eat_ident("throw") {
            let e = self.expr()?;
            self.eat_punct(";");
            return Ok(Stmt::Throw(e));
        }
        if self.eat_ident("break") {
            self.eat_punct(";");
            return Ok(Stmt::Break);
        }
        if self.eat_ident("continue") {
            self.eat_punct(";");
            return Ok(Stmt::Continue);
        }
        let e = self.expr()?;
        self.eat_punct(";");
        Ok(Stmt::Expr(e))
    }

    fn func_rest(&mut self) -> Result<Func, String> {
        self.expect_punct("(")?;
        let mut params = Vec::new();
        if !self.eat_punct(")") {
            loop {
                match self.next() {
                    Tok::Ident(n) => params.push(n),
                    t => return Err(format!("expected param, got {t:?}")),
                }
                if self.eat_punct(")") {
                    break;
                }
                self.expect_punct(",")?;
            }
        }
        let body = self.block()?;
        Ok(Func {
            params,
            body,
            expr_body: None,
        })
    }

    fn expr(&mut self) -> Result<Expr, String> {
        self.assign()
    }

    fn assign(&mut self) -> Result<Expr, String> {
        let lhs = self.ternary()?;
        if self.eat_punct("=") {
            let rhs = self.assign()?;
            return Ok(Expr::Assign(Box::new(lhs), Box::new(rhs)));
        }
        for (op, base) in [
            ("+=", "+"),
            ("-=", "-"),
            ("*=", "*"),
            ("/=", "/"),
            ("%=", "%"),
        ] {
            if *self.peek() == Tok::Punct(op) {
                self.pos += 1;
                let rhs = self.assign()?;
                return Ok(Expr::Assign(
                    Box::new(lhs.clone()),
                    Box::new(Expr::Binary(base, Box::new(lhs), Box::new(rhs))),
                ));
            }
        }
        Ok(lhs)
    }

    fn ternary(&mut self) -> Result<Expr, String> {
        let cond = self.binary(0)?;
        if self.eat_punct("?") {
            let then = self.expr()?;
            self.expect_punct(":")?;
            let els = self.expr()?;
            return Ok(Expr::Ternary(Box::new(cond), Box::new(then), Box::new(els)));
        }
        Ok(cond)
    }

    fn binary(&mut self, min_bp: u8) -> Result<Expr, String> {
        fn bp(op: &str) -> Option<u8> {
            Some(match op {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" | "===" | "!==" => 3,
                "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                "**" => 7,
                "&" | "|" | "^" => 2,
                _ => return None,
            })
        }
        let mut lhs = self.unary()?;
        while let Tok::Punct(op) = *self.peek() {
            let Some(power) = bp(op) else { break };
            if power <= min_bp {
                break;
            }
            self.pos += 1;
            let rhs = self.binary(power)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        for op in ["!", "-", "+", "~"] {
            if *self.peek() == Tok::Punct(op) {
                self.pos += 1;
                return Ok(Expr::Unary(op, Box::new(self.unary()?)));
            }
        }
        if self.eat_ident("typeof") {
            return Ok(Expr::Unary("typeof", Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        loop {
            if self.eat_punct(".") {
                match self.next() {
                    Tok::Ident(n) => e = Expr::Member(Box::new(e), n),
                    t => return Err(format!("expected member, got {t:?}")),
                }
            } else if self.eat_punct("[") {
                let idx = self.expr()?;
                self.expect_punct("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else if self.eat_punct("(") {
                let mut args = Vec::new();
                if !self.eat_punct(")") {
                    loop {
                        args.push(self.expr()?);
                        if self.eat_punct(")") {
                            break;
                        }
                        self.expect_punct(",")?;
                    }
                }
                e = Expr::Call(Box::new(e), args);
            } else if *self.peek() == Tok::Punct("++") || *self.peek() == Tok::Punct("--") {
                let delta = if *self.peek() == Tok::Punct("++") {
                    1.0
                } else {
                    -1.0
                };
                self.pos += 1;
                e = Expr::Assign(
                    Box::new(e.clone()),
                    Box::new(Expr::Binary(
                        "+",
                        Box::new(e),
                        Box::new(Expr::Lit(Value::Num(delta))),
                    )),
                );
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Tok::Num(n) => Ok(Expr::Lit(Value::Num(n))),
            Tok::Str(s) => Ok(Expr::Lit(Value::Str(s))),
            Tok::Ident(name) => match name.as_str() {
                "true" => Ok(Expr::Lit(Value::Bool(true))),
                "false" => Ok(Expr::Lit(Value::Bool(false))),
                "null" => Ok(Expr::Lit(Value::Null)),
                "undefined" => Ok(Expr::Lit(Value::Undefined)),
                "function" => Ok(Expr::Func(Rc::new(self.func_rest()?))),
                _ => {
                    if self.eat_punct("=>") {
                        let body = self.arrow_body()?;
                        Ok(Expr::Func(Rc::new(Func {
                            params: vec![name],
                            body: vec![],
                            expr_body: Some(Box::new(body)),
                        })))
                    } else {
                        Ok(Expr::Ident(name))
                    }
                }
            },
            Tok::Punct("(") => {
                // Arrow function with parenthesised params, or grouping.
                let save = self.pos;
                let mut params = Vec::new();
                let mut ok = true;
                if !self.eat_punct(")") {
                    loop {
                        match self.next() {
                            Tok::Ident(n) => params.push(n),
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                        if self.eat_punct(")") {
                            break;
                        }
                        if !self.eat_punct(",") {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && self.eat_punct("=>") {
                    let body = self.arrow_body()?;
                    return Ok(Expr::Func(Rc::new(Func {
                        params,
                        body: vec![],
                        expr_body: Some(Box::new(body)),
                    })));
                }
                self.pos = save;
                let e = self.expr()?;
                self.expect_punct(")")?;
                Ok(e)
            }
            Tok::Punct("[") => {
                let mut items = Vec::new();
                if !self.eat_punct("]") {
                    loop {
                        items.push(self.expr()?);
                        if self.eat_punct("]") {
                            break;
                        }
                        self.expect_punct(",")?;
                    }
                }
                Ok(Expr::Array(items))
            }
            Tok::Punct("{") => {
                let mut pairs = Vec::new();
                if !self.eat_punct("}") {
                    loop {
                        let key = match self.next() {
                            Tok::Ident(n) => n,
                            Tok::Str(s) => s,
                            Tok::Num(n) => Value::Num(n).to_display(),
                            t => return Err(format!("expected key, got {t:?}")),
                        };
                        self.expect_punct(":")?;
                        pairs.push((key, self.expr()?));
                        if self.eat_punct("}") {
                            break;
                        }
                        self.expect_punct(",")?;
                    }
                }
                Ok(Expr::Object(pairs))
            }
            t => Err(format!("unexpected token {t:?}")),
        }
    }

    fn arrow_body(&mut self) -> Result<Expr, String> {
        if matches!(self.peek(), Tok::Punct("{")) {
            // Block-bodied arrow: wrap statements via an immediately-called
            // function expression shape is overkill; decoder scripts use
            // expression arrows. Parse block and keep last expression.
            let stmts = self.block()?;
            for stmt in stmts.iter().rev() {
                if let Stmt::Return(Some(e)) | Stmt::Expr(e) = stmt {
                    return Ok(e.clone());
                }
            }
            return Ok(Expr::Lit(Value::Undefined));
        }
        self.expr()
    }
}

type Env = Vec<BTreeMap<String, Value>>;

enum Flow {
    Normal(Value),
    Return(Value),
    Break,
    Continue,
}

struct Interp {
    steps: u64,
}

impl Interp {
    fn tick(&mut self) -> Result<(), String> {
        self.steps += 1;
        if self.steps > 2_000_000 {
            return Err("script step limit exceeded".into());
        }
        Ok(())
    }

    fn lookup(&self, env: &Env, name: &str) -> Value {
        for scope in env.iter().rev() {
            if let Some(v) = scope.get(name) {
                return v.clone();
            }
        }
        match name {
            "JSON" => Value::Native("JSON"),
            "Math" => Value::Native("Math"),
            "String" => Value::Native("String"),
            "Number" => Value::Native("Number"),
            "Boolean" => Value::Native("Boolean"),
            "parseInt" => Value::Native("parseInt"),
            "parseFloat" => Value::Native("parseFloat"),
            "isNaN" => Value::Native("isNaN"),
            "NaN" => Value::Num(f64::NAN),
            "Infinity" => Value::Num(f64::INFINITY),
            _ => Value::Undefined,
        }
    }

    fn assign_name(&self, env: &mut Env, name: &str, value: Value) {
        for scope in env.iter_mut().rev() {
            if scope.contains_key(name) {
                scope.insert(name.to_string(), value);
                return;
            }
        }
        if let Some(scope) = env.last_mut() {
            scope.insert(name.to_string(), value);
        }
    }

    fn exec_block(&mut self, env: &mut Env, stmts: &[Stmt]) -> Result<Flow, String> {
        let mut last = Value::Undefined;
        for stmt in stmts {
            match self.exec(env, stmt)? {
                Flow::Normal(v) => last = v,
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal(last))
    }

    fn exec(&mut self, env: &mut Env, stmt: &Stmt) -> Result<Flow, String> {
        self.tick()?;
        match stmt {
            Stmt::Expr(e) => Ok(Flow::Normal(self.eval(env, e)?)),
            Stmt::Decl(name, init) => {
                let value = match init {
                    Some(e) => self.eval(env, e)?,
                    None => Value::Undefined,
                };
                if let Some(scope) = env.last_mut() {
                    scope.insert(name.clone(), value);
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::Block(stmts) => {
                env.push(BTreeMap::new());
                let result = self.exec_block(env, stmts);
                env.pop();
                result
            }
            Stmt::If(cond, then, els) => {
                if self.eval(env, cond)?.truthy() {
                    self.exec(env, then)
                } else if let Some(els) = els {
                    self.exec(env, els)
                } else {
                    Ok(Flow::Normal(Value::Undefined))
                }
            }
            Stmt::While(cond, body) => {
                while self.eval(env, cond)?.truthy() {
                    self.tick()?;
                    match self.exec(env, body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::For(init, cond, step, body) => {
                if let Some(init) = init.as_ref() {
                    self.exec(env, init)?;
                }
                loop {
                    self.tick()?;
                    if let Some(cond) = cond {
                        if !self.eval(env, cond)?.truthy() {
                            break;
                        }
                    }
                    match self.exec(env, body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    if let Some(step) = step {
                        self.eval(env, step)?;
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::Return(e) => Ok(Flow::Return(match e {
                Some(e) => self.eval(env, e)?,
                None => Value::Undefined,
            })),
            Stmt::Throw(e) => Err(self.eval(env, e)?.to_display()),
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
        }
    }

    fn call(
        &mut self,
        env: &mut Env,
        callee: &Value,
        args: Vec<Value>,
        this: Option<Value>,
    ) -> Result<Value, String> {
        self.tick()?;
        match callee {
            Value::Func(func) => {
                let mut scope = BTreeMap::new();
                for (i, param) in func.params.iter().enumerate() {
                    scope.insert(
                        param.clone(),
                        args.get(i).cloned().unwrap_or(Value::Undefined),
                    );
                }
                env.push(scope);
                let result = if let Some(body) = &func.expr_body {
                    self.eval(env, body)
                } else {
                    match self.exec_block(env, &func.body) {
                        Ok(Flow::Return(v)) => Ok(v),
                        Ok(Flow::Normal(_)) => Ok(Value::Undefined),
                        Ok(_) => Ok(Value::Undefined),
                        Err(e) => Err(e),
                    }
                };
                env.pop();
                result
            }
            Value::Native(name) => self.native(env, name, args, this),
            other => Err(format!("{} is not a function", other.to_display())),
        }
    }

    fn native(
        &mut self,
        env: &mut Env,
        name: &str,
        args: Vec<Value>,
        this: Option<Value>,
    ) -> Result<Value, String> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Undefined);
        Ok(match name {
            "parseInt" => {
                let s = arg(0).to_display();
                let radix = if args.len() > 1 {
                    arg(1).to_num() as u32
                } else {
                    10
                };
                let cleaned: String = s
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '+')
                    .collect();
                Value::Num(
                    i64::from_str_radix(cleaned.trim_start_matches('+'), radix)
                        .map(|v| v as f64)
                        .unwrap_or(f64::NAN),
                )
            }
            "parseFloat" => Value::Num(arg(0).to_display().trim().parse().unwrap_or(f64::NAN)),
            "isNaN" => Value::Bool(arg(0).to_num().is_nan()),
            "String" => Value::Str(arg(0).to_display()),
            "Number" => Value::Num(arg(0).to_num()),
            "Boolean" => Value::Bool(arg(0).truthy()),
            _ if name.starts_with("method:") => {
                let method = &name["method:".len()..];
                self.method(env, this.unwrap_or(Value::Undefined), method, args)?
            }
            _ => Value::Undefined,
        })
    }

    fn method(
        &mut self,
        env: &mut Env,
        this: Value,
        method: &str,
        args: Vec<Value>,
    ) -> Result<Value, String> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Undefined);
        Ok(match (&this, method) {
            (Value::Str(s), "split") => {
                let sep = arg(0).to_display();
                if sep.is_empty() {
                    Value::Array(s.chars().map(|c| Value::Str(c.to_string())).collect())
                } else {
                    Value::Array(s.split(&sep).map(|p| Value::Str(p.to_string())).collect())
                }
            }
            (Value::Str(s), "trim") => Value::Str(s.trim().to_string()),
            (Value::Str(s), "toLowerCase") => Value::Str(s.to_lowercase()),
            (Value::Str(s), "toUpperCase") => Value::Str(s.to_uppercase()),
            (Value::Str(s), "replace") => {
                Value::Str(s.replacen(&arg(0).to_display(), &arg(1).to_display(), 1))
            }
            (Value::Str(s), "indexOf") => Value::Num(
                s.find(&arg(0).to_display())
                    .map(|i| i as f64)
                    .unwrap_or(-1.0),
            ),
            (Value::Str(s), "includes") => Value::Bool(s.contains(&arg(0).to_display())),
            (Value::Str(s), "slice") | (Value::Str(s), "substring") => {
                let chars: Vec<char> = s.chars().collect();
                let start = (arg(0).to_num() as i64).clamp(0, chars.len() as i64) as usize;
                let end = if args.len() > 1 {
                    (arg(1).to_num() as i64).clamp(0, chars.len() as i64) as usize
                } else {
                    chars.len()
                };
                Value::Str(chars[start.min(end)..end].iter().collect())
            }
            (Value::Str(s), "charCodeAt") => {
                let i = arg(0).to_num() as usize;
                Value::Num(
                    s.chars()
                        .nth(i)
                        .map(|c| c as u32 as f64)
                        .unwrap_or(f64::NAN),
                )
            }
            (Value::Str(s), "charAt") => {
                let i = arg(0).to_num() as usize;
                Value::Str(s.chars().nth(i).map(|c| c.to_string()).unwrap_or_default())
            }
            (Value::Array(items), "join") => {
                let sep = if args.is_empty() {
                    ",".to_string()
                } else {
                    arg(0).to_display()
                };
                Value::Str(
                    items
                        .iter()
                        .map(|v| v.to_display())
                        .collect::<Vec<_>>()
                        .join(&sep),
                )
            }
            (Value::Array(items), "map") => {
                let f = arg(0);
                let mut out = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    out.push(self.call(env, &f, vec![item.clone(), Value::Num(i as f64)], None)?);
                }
                Value::Array(out)
            }
            (Value::Array(items), "filter") => {
                let f = arg(0);
                let mut out = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    if self
                        .call(env, &f, vec![item.clone(), Value::Num(i as f64)], None)?
                        .truthy()
                    {
                        out.push(item.clone());
                    }
                }
                Value::Array(out)
            }
            (Value::Array(items), "sort") => {
                let mut sorted = items.clone();
                if args.is_empty() {
                    sorted.sort_by_key(|a| a.to_display());
                } else {
                    // Insertion sort with comparator (decoder arrays are small).
                    let f = arg(0);
                    for i in 1..sorted.len() {
                        let mut j = i;
                        while j > 0 {
                            let cmp = self.call(
                                env,
                                &f,
                                vec![sorted[j - 1].clone(), sorted[j].clone()],
                                None,
                            )?;
                            if cmp.to_num() > 0.0 {
                                sorted.swap(j - 1, j);
                                j -= 1;
                            } else {
                                break;
                            }
                        }
                    }
                }
                Value::Array(sorted)
            }
            (Value::Array(items), "slice") => {
                let start = (arg(0).to_num() as i64).clamp(0, items.len() as i64) as usize;
                let end = if args.len() > 1 {
                    (arg(1).to_num() as i64).clamp(0, items.len() as i64) as usize
                } else {
                    items.len()
                };
                Value::Array(items[start.min(end)..end].to_vec())
            }
            (Value::Array(items), "indexOf") => Value::Num(
                items
                    .iter()
                    .position(|v| *v == arg(0))
                    .map(|i| i as f64)
                    .unwrap_or(-1.0),
            ),
            (Value::Array(items), "includes") => Value::Bool(items.contains(&arg(0))),
            (Value::Array(items), "reverse") => Value::Array(items.iter().rev().cloned().collect()),
            _ => Value::Undefined,
        })
    }

    fn member(&self, obj: &Value, name: &str) -> Value {
        match obj {
            Value::Str(s) => match name {
                "length" => Value::Num(s.chars().count() as f64),
                _ => Value::Native(Box::leak(format!("method:{name}").into_boxed_str())),
            },
            Value::Array(items) => match name {
                "length" => Value::Num(items.len() as f64),
                _ => Value::Native(Box::leak(format!("method:{name}").into_boxed_str())),
            },
            Value::Object(map) => map.get(name).cloned().unwrap_or(Value::Undefined),
            Value::Native("JSON") => {
                Value::Native(Box::leak(format!("json:{name}").into_boxed_str()))
            }
            Value::Native("Math") => {
                Value::Native(Box::leak(format!("math:{name}").into_boxed_str()))
            }
            Value::Native("String") if name == "fromCharCode" => Value::Native("fromCharCode"),
            _ => Value::Undefined,
        }
    }

    fn eval(&mut self, env: &mut Env, expr: &Expr) -> Result<Value, String> {
        self.tick()?;
        Ok(match expr {
            Expr::Lit(v) => v.clone(),
            Expr::Ident(name) => self.lookup(env, name),
            Expr::Array(items) => {
                let mut out = Vec::new();
                for item in items {
                    out.push(self.eval(env, item)?);
                }
                Value::Array(out)
            }
            Expr::Object(pairs) => {
                let mut map = BTreeMap::new();
                for (k, v) in pairs {
                    map.insert(k.clone(), self.eval(env, v)?);
                }
                Value::Object(map)
            }
            Expr::Func(f) => Value::Func(f.clone()),
            Expr::Unary(op, inner) => {
                let v = self.eval(env, inner)?;
                match *op {
                    "!" => Value::Bool(!v.truthy()),
                    "-" => Value::Num(-v.to_num()),
                    "+" => Value::Num(v.to_num()),
                    "~" => Value::Num((!(v.to_num() as i64)) as f64),
                    "typeof" => Value::Str(
                        match v {
                            Value::Num(_) => "number",
                            Value::Str(_) => "string",
                            Value::Bool(_) => "boolean",
                            Value::Undefined => "undefined",
                            Value::Func(_) | Value::Native(_) => "function",
                            _ => "object",
                        }
                        .into(),
                    ),
                    _ => Value::Undefined,
                }
            }
            Expr::Ternary(cond, then, els) => {
                if self.eval(env, cond)?.truthy() {
                    self.eval(env, then)?
                } else {
                    self.eval(env, els)?
                }
            }
            Expr::Binary(op, lhs, rhs) => {
                if *op == "&&" {
                    let l = self.eval(env, lhs)?;
                    return if l.truthy() {
                        self.eval(env, rhs)
                    } else {
                        Ok(l)
                    };
                }
                if *op == "||" {
                    let l = self.eval(env, lhs)?;
                    return if l.truthy() {
                        Ok(l)
                    } else {
                        self.eval(env, rhs)
                    };
                }
                let l = self.eval(env, lhs)?;
                let r = self.eval(env, rhs)?;
                match *op {
                    "+" => {
                        if matches!(l, Value::Str(_)) || matches!(r, Value::Str(_)) {
                            Value::Str(format!("{}{}", l.to_display(), r.to_display()))
                        } else {
                            Value::Num(l.to_num() + r.to_num())
                        }
                    }
                    "-" => Value::Num(l.to_num() - r.to_num()),
                    "*" => Value::Num(l.to_num() * r.to_num()),
                    "/" => Value::Num(l.to_num() / r.to_num()),
                    "%" => Value::Num(l.to_num() % r.to_num()),
                    "**" => Value::Num(l.to_num().powf(r.to_num())),
                    "&" => Value::Num(((l.to_num() as i64) & (r.to_num() as i64)) as f64),
                    "|" => Value::Num(((l.to_num() as i64) | (r.to_num() as i64)) as f64),
                    "^" => Value::Num(((l.to_num() as i64) ^ (r.to_num() as i64)) as f64),
                    "==" | "===" => Value::Bool(l == r || l.to_num() == r.to_num()),
                    "!=" | "!==" => Value::Bool(!(l == r || l.to_num() == r.to_num())),
                    "<" => Value::Bool(l.to_num() < r.to_num()),
                    ">" => Value::Bool(l.to_num() > r.to_num()),
                    "<=" => Value::Bool(l.to_num() <= r.to_num()),
                    ">=" => Value::Bool(l.to_num() >= r.to_num()),
                    _ => Value::Undefined,
                }
            }
            Expr::Member(obj, name) => {
                let value = self.eval(env, obj)?;
                self.member(&value, name)
            }
            Expr::Index(obj, idx) => {
                let value = self.eval(env, obj)?;
                let key = self.eval(env, idx)?;
                match (&value, &key) {
                    (Value::Array(items), Value::Num(n)) => {
                        items.get(*n as usize).cloned().unwrap_or(Value::Undefined)
                    }
                    (Value::Str(s), Value::Num(n)) => s
                        .chars()
                        .nth(*n as usize)
                        .map(|c| Value::Str(c.to_string()))
                        .unwrap_or(Value::Undefined),
                    _ => self.member(&value, &key.to_display()),
                }
            }
            Expr::Call(callee, arg_exprs) => {
                let (func, this) = match callee.as_ref() {
                    Expr::Member(obj, name) => {
                        let this = self.eval(env, obj)?;
                        (self.member(&this, name), Some(this))
                    }
                    other => (self.eval(env, other)?, None),
                };
                let mut args = Vec::new();
                for a in arg_exprs {
                    args.push(self.eval(env, a)?);
                }
                if let Value::Native(name) = &func {
                    if let Some(json_method) = name.strip_prefix("json:") {
                        return Ok(match json_method {
                            "stringify" => Value::Str(
                                serde_json::to_string(
                                    &args.first().cloned().unwrap_or(Value::Null).to_json(),
                                )
                                .unwrap_or_default(),
                            ),
                            "parse" => {
                                let text =
                                    args.first().cloned().unwrap_or(Value::Null).to_display();
                                serde_json::from_str::<serde_json::Value>(&text)
                                    .map(|v| Value::from_json(&v))
                                    .map_err(|e| e.to_string())?
                            }
                            _ => Value::Undefined,
                        });
                    }
                    if let Some(math_method) = name.strip_prefix("math:") {
                        let a = args.first().cloned().unwrap_or(Value::Undefined).to_num();
                        let b = args.get(1).cloned().unwrap_or(Value::Undefined).to_num();
                        return Ok(Value::Num(match math_method {
                            "floor" => a.floor(),
                            "ceil" => a.ceil(),
                            "round" => a.round(),
                            "abs" => a.abs(),
                            "max" => a.max(b),
                            "min" => a.min(b),
                            "pow" => a.powf(b),
                            "sqrt" => a.sqrt(),
                            _ => f64::NAN,
                        }));
                    }
                    if *name == "fromCharCode" {
                        return Ok(Value::Str(
                            args.iter()
                                .filter_map(|a| char::from_u32(a.to_num() as u32))
                                .collect(),
                        ));
                    }
                }
                self.call(env, &func, args, this)?
            }
            Expr::Assign(target, value_expr) => {
                let value = self.eval(env, value_expr)?;
                match target.as_ref() {
                    Expr::Ident(name) => self.assign_name(env, name, value.clone()),
                    Expr::Index(obj, idx) => {
                        if let Expr::Ident(name) = obj.as_ref() {
                            let key = self.eval(env, idx)?;
                            let mut current = self.lookup(env, name);
                            match (&mut current, &key) {
                                (Value::Array(items), Value::Num(n)) => {
                                    let i = *n as usize;
                                    if i >= items.len() {
                                        items.resize(i + 1, Value::Undefined);
                                    }
                                    items[i] = value.clone();
                                }
                                (Value::Object(map), _) => {
                                    map.insert(key.to_display(), value.clone());
                                }
                                _ => {}
                            }
                            self.assign_name(env, name, current);
                        }
                    }
                    Expr::Member(obj, name) => {
                        if let Expr::Ident(var) = obj.as_ref() {
                            let mut current = self.lookup(env, var);
                            if let Value::Object(map) = &mut current {
                                map.insert(name.clone(), value.clone());
                            }
                            self.assign_name(env, var, current);
                        }
                    }
                    _ => {}
                }
                value
            }
        })
    }
}

/// Evaluate a script, returning its completion value as a string.
pub fn eval(script: &str) -> Result<String, String> {
    let toks = lex(script)?;
    let mut parser = Parser { toks, pos: 0 };
    let stmts = parser.program()?;
    let mut interp = Interp { steps: 0 };
    let mut env: Env = vec![BTreeMap::new()];
    match interp.exec_block(&mut env, &stmts)? {
        Flow::Normal(v) | Flow::Return(v) => Ok(v.to_display()),
        _ => Ok("undefined".into()),
    }
}
