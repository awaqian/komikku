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
    Regex(String, String),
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
            Value::Regex(pat, flags) => format!("/{pat}/{flags}"),
        }
    }
    fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null
            | Value::Undefined
            | Value::Func(_)
            | Value::Native(_)
            | Value::Regex(..) => serde_json::Value::Null,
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
    Template(Vec<TemplatePart>),
    Regex(String, String),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
enum TemplatePart {
    Lit(String),
    Expr(String),
}

fn regex_allowed(out: &[Tok]) -> bool {
    match out.last() {
        None => true,
        Some(Tok::Punct(p)) => !matches!(*p, ")" | "]" | "++" | "--"),
        Some(Tok::Ident(name)) => matches!(
            name.as_str(),
            "return" | "typeof" | "case" | "in" | "of" | "new" | "delete" | "void" | "instanceof"
        ),
        _ => false,
    }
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
        if c == '`' {
            i += 1;
            let mut parts = Vec::new();
            let mut lit = String::new();
            while i < bytes.len() && bytes[i] != b'`' {
                if src[i..].starts_with("${") {
                    if !lit.is_empty() {
                        parts.push(TemplatePart::Lit(std::mem::take(&mut lit)));
                    }
                    let mut depth = 1usize;
                    let start = i + 2;
                    i = start;
                    while i < bytes.len() && depth > 0 {
                        match bytes[i] {
                            b'{' => depth += 1,
                            b'}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    parts.push(TemplatePart::Expr(src[start..i].to_string()));
                    i += 1;
                } else if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 1;
                    lit.push(match bytes[i] as char {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        other => other,
                    });
                    i += 1;
                } else {
                    let ch_len = src[i..].chars().next().map(|ch| ch.len_utf8()).unwrap_or(1);
                    lit.push_str(&src[i..i + ch_len]);
                    i += ch_len;
                }
            }
            i += 1;
            if !lit.is_empty() || parts.is_empty() {
                parts.push(TemplatePart::Lit(lit));
            }
            out.push(Tok::Template(parts));
            continue;
        }
        if c == '/' && regex_allowed(&out) {
            // Regex literal: scan to unescaped / outside a character class.
            let mut j = i + 1;
            let mut in_class = false;
            let mut ok = false;
            while j < bytes.len() && bytes[j] != b'\n' {
                match bytes[j] {
                    b'\\' => j += 1,
                    b'[' => in_class = true,
                    b']' => in_class = false,
                    b'/' if !in_class => {
                        ok = true;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            if ok && j > i + 1 {
                let pattern = src[i + 1..j].to_string();
                let mut k = j + 1;
                while k < bytes.len() && (bytes[k] as char).is_ascii_alphabetic() {
                    k += 1;
                }
                out.push(Tok::Regex(pattern, src[j + 1..k].to_string()));
                i = k;
                continue;
            }
        }
        if c == '"' || c == '\'' {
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
            "===", "!==", "...", "=>", "?.", "??", ">>>", "==", "!=", "<=", ">=", "&&", "||", "++",
            "--", "+=", "-=", "*=", "/=", "%=", "**", "<<", ">>",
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
    Spread(Box<Expr>),
    New(Box<Expr>, Vec<Expr>),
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
    DoWhile(Box<Stmt>, Expr),
    ForOf(String, Expr, Box<Stmt>, bool),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Try(Box<Stmt>, Option<(String, Box<Stmt>)>, Option<Box<Stmt>>),
    DeclMany(Vec<(String, Option<Expr>)>),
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
                "?." => "?.",
                "??" => "??",
                "..." => "...",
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
                // Destructuring: const [a, b] = arr; const {x, y: z} = obj;
                if matches!(self.peek(), Tok::Punct("[") | Tok::Punct("{")) {
                    let open = self.next();
                    let is_array = open == Tok::Punct("[");
                    let close = if is_array { "]" } else { "}" };
                    let mut names: Vec<(String, String)> = Vec::new(); // (key/index, local)
                    let mut idx = 0usize;
                    if !self.eat_punct(close) {
                        loop {
                            if self.eat_punct(",") {
                                idx += 1;
                                continue;
                            }
                            match self.next() {
                                Tok::Ident(n) => {
                                    if !is_array && self.eat_punct(":") {
                                        match self.next() {
                                            Tok::Ident(local) => names.push((n, local)),
                                            t => {
                                                return Err(format!(
                                                    "expected local name, got {t:?}"
                                                ))
                                            }
                                        }
                                    } else if is_array {
                                        names.push((idx.to_string(), n));
                                    } else {
                                        names.push((n.clone(), n));
                                    }
                                }
                                t => return Err(format!("expected name, got {t:?}")),
                            }
                            idx += 1;
                            if self.eat_punct(close) {
                                break;
                            }
                            self.expect_punct(",")?;
                        }
                    }
                    self.expect_punct("=")?;
                    let src_expr = self.expr()?;
                    self.eat_punct(";");
                    // Desugar via a temp + member/index declarations.
                    let mut decls = vec![("__destructure".to_string(), Some(src_expr))];
                    for (key, local) in names {
                        let access = if is_array {
                            Expr::Index(
                                Box::new(Expr::Ident("__destructure".into())),
                                Box::new(Expr::Lit(Value::Num(key.parse().unwrap_or(0.0)))),
                            )
                        } else {
                            Expr::Member(Box::new(Expr::Ident("__destructure".into())), key)
                        };
                        decls.push((local, Some(access)));
                    }
                    return Ok(Stmt::DeclMany(decls));
                }
                let mut decls = Vec::new();
                loop {
                    let name = match self.next() {
                        Tok::Ident(n) => n,
                        t => return Err(format!("expected name, got {t:?}")),
                    };
                    let init = if self.eat_punct("=") {
                        Some(self.assign()?)
                    } else {
                        None
                    };
                    decls.push((name, init));
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.eat_punct(";");
                if decls.len() == 1 {
                    let (name, init) = decls.into_iter().next().unwrap();
                    return Ok(Stmt::Decl(name, init));
                }
                return Ok(Stmt::DeclMany(decls));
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
        if self.eat_ident("do") {
            let body = Box::new(self.stmt()?);
            if !self.eat_ident("while") {
                return Err("expected while after do".into());
            }
            self.expect_punct("(")?;
            let cond = self.expr()?;
            self.expect_punct(")")?;
            self.eat_punct(";");
            return Ok(Stmt::DoWhile(body, cond));
        }
        if self.eat_ident("switch") {
            self.expect_punct("(")?;
            let disc = self.expr()?;
            self.expect_punct(")")?;
            self.expect_punct("{")?;
            let mut cases: Vec<(Option<Expr>, Vec<Stmt>)> = Vec::new();
            while !self.eat_punct("}") {
                if self.eat_ident("case") {
                    let value = self.expr()?;
                    self.expect_punct(":")?;
                    cases.push((Some(value), Vec::new()));
                } else if self.eat_ident("default") {
                    self.expect_punct(":")?;
                    cases.push((None, Vec::new()));
                } else {
                    let stmt = self.stmt()?;
                    match cases.last_mut() {
                        Some((_, body)) => body.push(stmt),
                        None => return Err("statement before first case".into()),
                    }
                }
            }
            return Ok(Stmt::Switch(disc, cases));
        }
        if self.eat_ident("try") {
            let body = Box::new(Stmt::Block(self.block()?));
            let catch = if self.eat_ident("catch") {
                let name = if self.eat_punct("(") {
                    let n = match self.next() {
                        Tok::Ident(n) => n,
                        _ => "e".into(),
                    };
                    self.expect_punct(")")?;
                    n
                } else {
                    "e".into()
                };
                Some((name, Box::new(Stmt::Block(self.block()?))))
            } else {
                None
            };
            let finally = if self.eat_ident("finally") {
                Some(Box::new(Stmt::Block(self.block()?)))
            } else {
                None
            };
            return Ok(Stmt::Try(body, catch, finally));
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
            // for (const x of xs) / for (let k in obj)
            {
                let save = self.pos;
                let mut probe = Parser {
                    toks: self.toks.clone(),
                    pos: save,
                };
                for kw in ["var", "let", "const"] {
                    probe.eat_ident(kw);
                }
                if let Tok::Ident(name) = probe.next() {
                    if probe.eat_ident("of") || probe.eat_ident("in") {
                        let is_of = matches!(&self.toks[probe.pos - 1], Tok::Ident(n) if n == "of");
                        self.pos = probe.pos;
                        let iter = self.expr()?;
                        self.expect_punct(")")?;
                        return Ok(Stmt::ForOf(name, iter, Box::new(self.stmt()?), is_of));
                    }
                }
            }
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
                "||" | "??" => 1,
                "&&" => 2,
                "==" | "!=" | "===" | "!==" => 3,
                "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                "**" => 7,
                "&" | "|" | "^" => 2,
                "<<" | ">>" | ">>>" => 5,
                _ => return None,
            })
        }
        let mut lhs = self.unary()?;
        loop {
            if let Tok::Ident(word) = self.peek().clone() {
                if (word == "in" || word == "instanceof") && 4 > min_bp {
                    self.pos += 1;
                    let rhs = self.binary(4)?;
                    lhs = Expr::Binary(
                        if word == "in" { "in" } else { "instanceof" },
                        Box::new(lhs),
                        Box::new(rhs),
                    );
                    continue;
                }
            }
            let Tok::Punct(op) = *self.peek() else { break };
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
        if *self.peek() == Tok::Punct("++") || *self.peek() == Tok::Punct("--") {
            let delta = if *self.peek() == Tok::Punct("++") {
                1.0
            } else {
                -1.0
            };
            self.pos += 1;
            let target = self.unary()?;
            return Ok(Expr::Assign(
                Box::new(target.clone()),
                Box::new(Expr::Binary(
                    "+",
                    Box::new(target),
                    Box::new(Expr::Lit(Value::Num(delta))),
                )),
            ));
        }
        if self.eat_ident("new") {
            let callee = self.postfix()?;
            // postfix already consumed call args if present.
            return Ok(match callee {
                Expr::Call(c, args) => Expr::New(c, args),
                other => Expr::New(Box::new(other), vec![]),
            });
        }
        if self.eat_ident("void") || self.eat_ident("delete") {
            let _ = self.unary()?;
            return Ok(Expr::Lit(Value::Undefined));
        }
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
            } else if self.eat_punct("?.") {
                match self.next() {
                    Tok::Ident(n) => e = Expr::Member(Box::new(e), n),
                    t => return Err(format!("expected member, got {t:?}")),
                }
            } else if self.eat_punct("(") {
                let mut args = Vec::new();
                if !self.eat_punct(")") {
                    loop {
                        if self.eat_punct("...") {
                            args.push(Expr::Spread(Box::new(self.expr()?)));
                        } else {
                            args.push(self.expr()?);
                        }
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
            Tok::Regex(pat, flags) => Ok(Expr::Lit(Value::Regex(pat, flags))),
            Tok::Template(parts) => {
                let mut expr = Expr::Lit(Value::Str(String::new()));
                for part in parts {
                    let piece = match part {
                        TemplatePart::Lit(text) => Expr::Lit(Value::Str(text)),
                        TemplatePart::Expr(src) => {
                            let toks = lex(&src)?;
                            let mut sub = Parser { toks, pos: 0 };
                            sub.expr()?
                        }
                    };
                    expr = Expr::Binary("+", Box::new(expr), Box::new(piece));
                }
                Ok(expr)
            }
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
                        if self.eat_punct("...") {
                            items.push(Expr::Spread(Box::new(self.expr()?)));
                        } else if matches!(self.peek(), Tok::Punct(",")) {
                            items.push(Expr::Lit(Value::Undefined));
                        } else {
                            items.push(self.expr()?);
                        }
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
                        if self.eat_punct("...") {
                            pairs.push(("...".to_string(), self.expr()?));
                        } else {
                            let key = match self.next() {
                                Tok::Ident(n) => n,
                                Tok::Str(s) => s,
                                Tok::Num(n) => Value::Num(n).to_display(),
                                t => return Err(format!("expected key, got {t:?}")),
                            };
                            if self.eat_punct(":") {
                                pairs.push((key, self.expr()?));
                            } else if matches!(self.peek(), Tok::Punct("(")) {
                                let func = self.func_rest()?;
                                pairs.push((key, Expr::Func(Rc::new(func))));
                            } else {
                                pairs.push((key.clone(), Expr::Ident(key)));
                            }
                        }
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
            "Object" => Value::Native("Object"),
            "Array" => Value::Native("Array"),
            "RegExp" => Value::Native("RegExp"),
            "Error" => Value::Native("Error"),
            "console" => Value::Native("console"),
            "encodeURIComponent" => Value::Native("encodeURIComponent"),
            "decodeURIComponent" => Value::Native("decodeURIComponent"),
            "encodeURI" => Value::Native("encodeURIComponent"),
            "decodeURI" => Value::Native("decodeURIComponent"),
            "atob" => Value::Native("atob"),
            "btoa" => Value::Native("btoa"),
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
            Stmt::DeclMany(decls) => {
                for (name, init) in decls {
                    let value = match init {
                        Some(e) => self.eval(env, e)?,
                        None => Value::Undefined,
                    };
                    if let Some(scope) = env.last_mut() {
                        scope.insert(name.clone(), value);
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::DoWhile(body, cond) => {
                loop {
                    self.tick()?;
                    match self.exec(env, body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    if !self.eval(env, cond)?.truthy() {
                        break;
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::ForOf(name, iter, body, is_of) => {
                let value = self.eval(env, iter)?;
                let items: Vec<Value> = match (&value, is_of) {
                    (Value::Array(items), true) => items.clone(),
                    (Value::Str(text), true) => {
                        text.chars().map(|c| Value::Str(c.to_string())).collect()
                    }
                    (Value::Array(items), false) => (0..items.len())
                        .map(|i| Value::Str(i.to_string()))
                        .collect(),
                    (Value::Object(map), false) => {
                        map.keys().map(|k| Value::Str(k.clone())).collect()
                    }
                    (Value::Str(text), false) => (0..text.chars().count())
                        .map(|i| Value::Str(i.to_string()))
                        .collect(),
                    _ => Vec::new(),
                };
                for item in items {
                    self.tick()?;
                    self.assign_name(env, name, item);
                    match self.exec(env, body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Stmt::Switch(disc, cases) => {
                let value = self.eval(env, disc)?;
                let mut start: Option<usize> = None;
                let mut default_at: Option<usize> = None;
                for (i, (case, _)) in cases.iter().enumerate() {
                    match case {
                        Some(expr) => {
                            if self.eval(env, expr)? == value {
                                start = Some(i);
                                break;
                            }
                        }
                        None => default_at = Some(i),
                    }
                }
                let mut last = Value::Undefined;
                if let Some(from) = start.or(default_at) {
                    for (_, body) in &cases[from..] {
                        for stmt in body {
                            match self.exec(env, stmt)? {
                                Flow::Break => return Ok(Flow::Normal(last)),
                                Flow::Return(v) => return Ok(Flow::Return(v)),
                                Flow::Normal(v) => last = v,
                                _ => {}
                            }
                        }
                    }
                }
                Ok(Flow::Normal(last))
            }
            Stmt::Try(body, catch, finally) => {
                let result = self.exec(env, body);
                let outcome = match result {
                    Ok(flow) => Ok(flow),
                    Err(message) => match catch {
                        Some((name, handler)) => {
                            let mut err = BTreeMap::new();
                            err.insert("message".to_string(), Value::Str(message));
                            self.assign_name(env, name, Value::Object(err));
                            self.exec(env, handler)
                        }
                        None => Err(message),
                    },
                };
                if let Some(fin) = finally {
                    let _ = self.exec(env, fin);
                }
                outcome
            }
            Stmt::Return(e) => Ok(Flow::Return(match e {
                Some(e) => self.eval(env, e)?,
                None => Value::Undefined,
            })),
            Stmt::Throw(e) => {
                let value = self.eval(env, e)?;
                Err(match &value {
                    Value::Object(map) => map
                        .get("message")
                        .map(|m| m.to_display())
                        .unwrap_or_else(|| value.to_display()),
                    _ => value.to_display(),
                })
            }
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
            "encodeURIComponent" => Value::Str(percent_encode(&arg(0).to_display())),
            "decodeURIComponent" => Value::Str(percent_decode(&arg(0).to_display())),
            "btoa" => Value::Str(base64_encode(arg(0).to_display().as_bytes())),
            "atob" => Value::Str(
                String::from_utf8_lossy(&base64_decode(&arg(0).to_display())).to_string(),
            ),
            "Error" => {
                let mut map = BTreeMap::new();
                map.insert("message".to_string(), Value::Str(arg(0).to_display()));
                Value::Object(map)
            }
            "RegExp" => Value::Regex(arg(0).to_display(), arg(1).to_display()),
            _ if name.starts_with("object:") => {
                let target = arg(0);
                match (&name["object:".len()..], &target) {
                    ("keys", Value::Object(map)) => {
                        Value::Array(map.keys().map(|k| Value::Str(k.clone())).collect())
                    }
                    ("values", Value::Object(map)) => Value::Array(map.values().cloned().collect()),
                    ("entries", Value::Object(map)) => Value::Array(
                        map.iter()
                            .map(|(k, v)| Value::Array(vec![Value::Str(k.clone()), v.clone()]))
                            .collect(),
                    ),
                    ("assign", _) => {
                        let mut out = match target {
                            Value::Object(map) => map,
                            _ => BTreeMap::new(),
                        };
                        for extra in args.iter().skip(1) {
                            if let Value::Object(map) = extra {
                                for (k, v) in map {
                                    out.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        Value::Object(out)
                    }
                    _ => Value::Undefined,
                }
            }
            _ if name.starts_with("array:") => match &name["array:".len()..] {
                "isArray" => Value::Bool(matches!(arg(0), Value::Array(_))),
                "from" => match arg(0) {
                    Value::Array(items) => Value::Array(items),
                    Value::Str(text) => {
                        Value::Array(text.chars().map(|c| Value::Str(c.to_string())).collect())
                    }
                    _ => Value::Array(vec![]),
                },
                "of" => Value::Array(args.clone()),
                _ => Value::Undefined,
            },
            _ if name.starts_with("console:") => Value::Undefined,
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
                if let Value::Regex(pat, flags) = arg(0) {
                    let mut out = Vec::new();
                    let chars: Vec<char> = s.chars().collect();
                    let mut from = 0usize;
                    let mut last = 0usize;
                    while let Some((start, end, _)) = regex_search(&pat, &flags, s, from) {
                        out.push(Value::Str(chars[last..start].iter().collect()));
                        last = end;
                        from = if end > start { end } else { end + 1 };
                        if from > chars.len() {
                            break;
                        }
                    }
                    out.push(Value::Str(chars[last..].iter().collect()));
                    return Ok(Value::Array(out));
                }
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
            (Value::Str(s), "replace") => match arg(0) {
                Value::Regex(pat, flags) => {
                    let all = flags.contains('g');
                    Value::Str(regex_replace(s, &pat, &flags, &arg(1).to_display(), all))
                }
                other => Value::Str(s.replacen(&other.to_display(), &arg(1).to_display(), 1)),
            },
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
            // --- webview-2 additions ---
            (Value::Str(s), "startsWith") => Value::Bool(s.starts_with(&arg(0).to_display())),
            (Value::Str(s), "endsWith") => Value::Bool(s.ends_with(&arg(0).to_display())),
            (Value::Str(s), "repeat") => {
                Value::Str(s.repeat((arg(0).to_num() as usize).min(100_000)))
            }
            (Value::Str(s), "padStart") | (Value::Str(s), "padEnd") => {
                let target = arg(0).to_num() as usize;
                let pad = if args.len() > 1 {
                    arg(1).to_display()
                } else {
                    " ".into()
                };
                if s.chars().count() >= target || pad.is_empty() {
                    Value::Str(s.clone())
                } else {
                    let need = target - s.chars().count();
                    let filler: String = pad.chars().cycle().take(need).collect();
                    Value::Str(if method == "padStart" {
                        format!("{filler}{s}")
                    } else {
                        format!("{s}{filler}")
                    })
                }
            }
            (Value::Str(s), "at") => {
                let chars: Vec<char> = s.chars().collect();
                let i = arg(0).to_num() as i64;
                let idx = if i < 0 { chars.len() as i64 + i } else { i };
                if idx < 0 || idx as usize >= chars.len() {
                    Value::Undefined
                } else {
                    Value::Str(chars[idx as usize].to_string())
                }
            }
            (Value::Str(s), "replaceAll") => match arg(0) {
                Value::Regex(pat, flags) => {
                    Value::Str(regex_replace(s, &pat, &flags, &arg(1).to_display(), true))
                }
                other => Value::Str(s.replace(&other.to_display(), &arg(1).to_display())),
            },
            (Value::Str(s), "match") => match arg(0) {
                Value::Regex(pat, flags) => {
                    if flags.contains('g') {
                        let mut out = Vec::new();
                        let mut from = 0usize;
                        while let Some((start, end, caps)) = regex_search(&pat, &flags, s, from) {
                            out.push(Value::Str(caps[0].clone().unwrap_or_default()));
                            from = if end > start { end } else { end + 1 };
                            if from > s.chars().count() {
                                break;
                            }
                        }
                        if out.is_empty() {
                            Value::Null
                        } else {
                            Value::Array(out)
                        }
                    } else {
                        match regex_search(&pat, &flags, s, 0) {
                            Some((_, _, caps)) => Value::Array(
                                caps.into_iter()
                                    .map(|c| c.map(Value::Str).unwrap_or(Value::Undefined))
                                    .collect(),
                            ),
                            None => Value::Null,
                        }
                    }
                }
                _ => Value::Null,
            },
            (Value::Str(s), "search") => match arg(0) {
                Value::Regex(pat, flags) => Value::Num(
                    regex_search(&pat, &flags, s, 0)
                        .map(|(a, _, _)| a as f64)
                        .unwrap_or(-1.0),
                ),
                _ => Value::Num(-1.0),
            },
            (Value::Regex(pat, flags), "test") => {
                Value::Bool(regex_search(pat, flags, &arg(0).to_display(), 0).is_some())
            }
            (Value::Regex(pat, flags), "exec") => {
                match regex_search(pat, flags, &arg(0).to_display(), 0) {
                    Some((_, _, caps)) => Value::Array(
                        caps.into_iter()
                            .map(|c| c.map(Value::Str).unwrap_or(Value::Undefined))
                            .collect(),
                    ),
                    None => Value::Null,
                }
            }
            (Value::Num(n), "toString") => {
                let radix = if args.is_empty() {
                    10
                } else {
                    arg(0).to_num() as u32
                };
                if radix == 10 || !(2..=36).contains(&radix) {
                    Value::Str(Value::Num(*n).to_display())
                } else {
                    let mut value = (*n as i64).unsigned_abs();
                    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
                    let mut out = String::new();
                    if value == 0 {
                        out.push('0');
                    }
                    while value > 0 {
                        out.push(digits[(value % radix as u64) as usize] as char);
                        value /= radix as u64;
                    }
                    if *n < 0.0 {
                        out.push('-');
                    }
                    Value::Str(out.chars().rev().collect())
                }
            }
            (Value::Num(n), "toFixed") => Value::Str(format!("{:.*}", arg(0).to_num() as usize, n)),
            (Value::Array(items), "find") | (Value::Array(items), "findIndex") => {
                let f = arg(0);
                let mut found = Value::Undefined;
                for (i, item) in items.iter().enumerate() {
                    if self
                        .call(env, &f, vec![item.clone(), Value::Num(i as f64)], None)?
                        .truthy()
                    {
                        found = if method == "find" {
                            item.clone()
                        } else {
                            Value::Num(i as f64)
                        };
                        break;
                    }
                }
                if method == "findIndex" && found == Value::Undefined {
                    Value::Num(-1.0)
                } else {
                    found
                }
            }
            (Value::Array(items), "some") | (Value::Array(items), "every") => {
                let f = arg(0);
                let mut result = method == "every";
                for (i, item) in items.iter().enumerate() {
                    let hit = self
                        .call(env, &f, vec![item.clone(), Value::Num(i as f64)], None)?
                        .truthy();
                    if method == "some" && hit {
                        result = true;
                        break;
                    }
                    if method == "every" && !hit {
                        result = false;
                        break;
                    }
                }
                Value::Bool(result)
            }
            (Value::Array(items), "forEach") => {
                let f = arg(0);
                for (i, item) in items.iter().enumerate() {
                    self.call(env, &f, vec![item.clone(), Value::Num(i as f64)], None)?;
                }
                Value::Undefined
            }
            (Value::Array(items), "reduce") => {
                let f = arg(0);
                let (mut acc, start) = if args.len() > 1 {
                    (arg(1), 0)
                } else {
                    (items.first().cloned().unwrap_or(Value::Undefined), 1)
                };
                for (i, item) in items.iter().enumerate().skip(start) {
                    acc =
                        self.call(env, &f, vec![acc, item.clone(), Value::Num(i as f64)], None)?;
                }
                acc
            }
            (Value::Array(items), "concat") => {
                let mut out = items.clone();
                for extra in &args {
                    match extra {
                        Value::Array(values) => out.extend(values.iter().cloned()),
                        other => out.push(other.clone()),
                    }
                }
                Value::Array(out)
            }
            (Value::Array(items), "flat") => {
                let mut out = Vec::new();
                for item in items {
                    match item {
                        Value::Array(values) => out.extend(values.iter().cloned()),
                        other => out.push(other.clone()),
                    }
                }
                Value::Array(out)
            }
            (Value::Array(items), "at") => {
                let i = arg(0).to_num() as i64;
                let idx = if i < 0 { items.len() as i64 + i } else { i };
                if idx < 0 || idx as usize >= items.len() {
                    Value::Undefined
                } else {
                    items[idx as usize].clone()
                }
            }
            (Value::Array(items), "push") => Value::Num((items.len() + args.len()) as f64),
            (Value::Array(items), "pop") => items.last().cloned().unwrap_or(Value::Undefined),
            (Value::Array(items), "shift") => items.first().cloned().unwrap_or(Value::Undefined),
            (Value::Array(items), "unshift") => Value::Num((items.len() + args.len()) as f64),
            (Value::Array(items), "splice") => {
                let start = (arg(0).to_num() as i64).clamp(0, items.len() as i64) as usize;
                let delete = if args.len() > 1 {
                    (arg(1).to_num() as i64).clamp(0, (items.len() - start) as i64) as usize
                } else {
                    items.len() - start
                };
                Value::Array(items[start..start + delete].to_vec())
            }
            (Value::Object(map), "hasOwnProperty") => {
                Value::Bool(map.contains_key(&arg(0).to_display()))
            }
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
            Value::Native("Object") => {
                Value::Native(Box::leak(format!("object:{name}").into_boxed_str()))
            }
            Value::Native("Array") => {
                Value::Native(Box::leak(format!("array:{name}").into_boxed_str()))
            }
            Value::Native("console") => {
                Value::Native(Box::leak(format!("console:{name}").into_boxed_str()))
            }
            Value::Regex(pat, _) if name == "source" => Value::Str(pat.clone()),
            Value::Regex(..) | Value::Num(_) | Value::Bool(_) => {
                Value::Native(Box::leak(format!("method:{name}").into_boxed_str()))
            }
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
                    match item {
                        Expr::Spread(inner) => match self.eval(env, inner)? {
                            Value::Array(values) => out.extend(values),
                            Value::Str(text) => {
                                out.extend(text.chars().map(|c| Value::Str(c.to_string())))
                            }
                            _ => {}
                        },
                        other => out.push(self.eval(env, other)?),
                    }
                }
                Value::Array(out)
            }
            Expr::Spread(inner) => self.eval(env, inner)?,
            Expr::New(callee, arg_exprs) => {
                let func = self.eval(env, callee)?;
                let mut args = Vec::new();
                for a in arg_exprs {
                    args.push(self.eval(env, a)?);
                }
                match &func {
                    Value::Native("RegExp") => Value::Regex(
                        args.first()
                            .cloned()
                            .unwrap_or(Value::Undefined)
                            .to_display(),
                        args.get(1)
                            .cloned()
                            .unwrap_or(Value::Undefined)
                            .to_display(),
                    ),
                    Value::Native("Error") => {
                        let mut map = BTreeMap::new();
                        map.insert(
                            "message".to_string(),
                            Value::Str(
                                args.first()
                                    .cloned()
                                    .unwrap_or(Value::Undefined)
                                    .to_display(),
                            ),
                        );
                        Value::Object(map)
                    }
                    Value::Native("Array") => Value::Array(args),
                    _ => self.call(env, &func, args, None)?,
                }
            }
            Expr::Object(pairs) => {
                let mut map = BTreeMap::new();
                for (k, v) in pairs {
                    if k == "..." {
                        if let Value::Object(extra) = self.eval(env, v)? {
                            map.extend(extra);
                        }
                    } else {
                        map.insert(k.clone(), self.eval(env, v)?);
                    }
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
                            Value::Regex(..) => "object",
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
                if *op == "??" {
                    let l = self.eval(env, lhs)?;
                    return if matches!(l, Value::Null | Value::Undefined) {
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
                    "<<" => Value::Num(((l.to_num() as i64) << ((r.to_num() as u32) & 31)) as f64),
                    ">>" => Value::Num(((l.to_num() as i64) >> ((r.to_num() as u32) & 31)) as f64),
                    ">>>" => Value::Num(
                        (((l.to_num() as i64) as u64) >> ((r.to_num() as u32) & 31)) as f64,
                    ),
                    "in" => Value::Bool(match &r {
                        Value::Object(map) => map.contains_key(&l.to_display()),
                        Value::Array(items) => {
                            l.to_num() >= 0.0 && (l.to_num() as usize) < items.len()
                        }
                        _ => false,
                    }),
                    "instanceof" => Value::Bool(matches!(
                        (&l, &r),
                        (Value::Array(_), Value::Native("Array"))
                            | (Value::Str(_), Value::Native("String"))
                            | (Value::Num(_), Value::Native("Number"))
                            | (Value::Regex(..), Value::Native("RegExp"))
                            | (Value::Object(_), Value::Native("Object"))
                    )),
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
                    match a {
                        Expr::Spread(inner) => match self.eval(env, inner)? {
                            Value::Array(values) => args.extend(values),
                            other => args.push(other),
                        },
                        other => args.push(self.eval(env, other)?),
                    }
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
                let result = self.call(env, &func, args.clone(), this.clone())?;
                // Mutating array methods write back to the variable.
                if let Expr::Member(obj, name) = callee.as_ref() {
                    if let Expr::Ident(var) = obj.as_ref() {
                        if let Some(Value::Array(items)) = &this {
                            let mutated: Option<Vec<Value>> = match name.as_str() {
                                "push" => {
                                    let mut v = items.clone();
                                    v.extend(args.iter().cloned());
                                    Some(v)
                                }
                                "pop" => {
                                    let mut v = items.clone();
                                    v.pop();
                                    Some(v)
                                }
                                "shift" => {
                                    let mut v = items.clone();
                                    if !v.is_empty() {
                                        v.remove(0);
                                    }
                                    Some(v)
                                }
                                "unshift" => {
                                    let mut v = args.clone();
                                    v.extend(items.iter().cloned());
                                    Some(v)
                                }
                                "splice" => {
                                    let start =
                                        (args.first().cloned().unwrap_or(Value::Undefined).to_num()
                                            as i64)
                                            .clamp(0, items.len() as i64)
                                            as usize;
                                    let delete = if args.len() > 1 {
                                        (args[1].to_num() as i64)
                                            .clamp(0, (items.len() - start) as i64)
                                            as usize
                                    } else {
                                        items.len() - start
                                    };
                                    let mut v: Vec<Value> = items[..start].to_vec();
                                    v.extend(args.iter().skip(2).cloned());
                                    v.extend(items[start + delete..].iter().cloned());
                                    Some(v)
                                }
                                "sort" | "reverse" => match &result {
                                    Value::Array(v) => Some(v.clone()),
                                    _ => None,
                                },
                                _ => None,
                            };
                            if let Some(v) = mutated {
                                self.assign_name(env, var, Value::Array(v));
                            }
                        }
                    }
                }
                result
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

// --- Mini regex engine (subset) -------------------------------------------
// Supports literals, ., classes [a-z]/[^..], escapes \d\w\s\D\W\S and
// escaped punctuation, quantifiers * + ? {n} {n,} {n,m} (greedy + lazy),
// anchors ^ $, groups (capturing and (?:..)), alternation |. Backtracking
// with a step cap; catastrophic patterns fail clean instead of hanging.

#[derive(Debug, Clone)]
enum ReNode {
    Char(char),
    Any,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
        kinds: Vec<char>,
    },
    Start,
    End,
    Group(Option<usize>, Vec<Vec<ReNode>>),
    Repeat(Box<ReNode>, usize, Option<usize>, bool),
}

struct ReParser {
    chars: Vec<char>,
    pos: usize,
    groups: usize,
}

impl ReParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek();
        self.pos += 1;
        c
    }
    fn parse_alt(&mut self) -> Result<Vec<Vec<ReNode>>, String> {
        let mut alts = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            alts.push(self.parse_seq()?);
        }
        Ok(alts)
    }
    fn parse_seq(&mut self) -> Result<Vec<ReNode>, String> {
        let mut nodes = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.parse_atom()?;
            let atom = match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    let lazy = self.eat_lazy();
                    ReNode::Repeat(Box::new(atom), 0, None, lazy)
                }
                Some('+') => {
                    self.pos += 1;
                    let lazy = self.eat_lazy();
                    ReNode::Repeat(Box::new(atom), 1, None, lazy)
                }
                Some('?') => {
                    self.pos += 1;
                    let lazy = self.eat_lazy();
                    ReNode::Repeat(Box::new(atom), 0, Some(1), lazy)
                }
                Some('{') => {
                    let save = self.pos;
                    self.pos += 1;
                    let mut min_s = String::new();
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        min_s.push(self.next().unwrap());
                    }
                    let mut max: Option<Option<usize>> = None;
                    if self.peek() == Some(',') {
                        self.pos += 1;
                        let mut max_s = String::new();
                        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                            max_s.push(self.next().unwrap());
                        }
                        max = Some(if max_s.is_empty() {
                            None
                        } else {
                            max_s.parse().ok()
                        });
                    }
                    if self.peek() == Some('}') && !min_s.is_empty() {
                        self.pos += 1;
                        let min: usize = min_s.parse().unwrap_or(0);
                        let max = match max {
                            None => Some(min),
                            Some(m) => m,
                        };
                        let lazy = self.eat_lazy();
                        ReNode::Repeat(Box::new(atom), min, max, lazy)
                    } else {
                        self.pos = save;
                        atom
                    }
                }
                _ => atom,
            };
            nodes.push(atom);
        }
        Ok(nodes)
    }
    fn eat_lazy(&mut self) -> bool {
        if self.peek() == Some('?') {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn parse_atom(&mut self) -> Result<ReNode, String> {
        match self.next() {
            Some('.') => Ok(ReNode::Any),
            Some('^') => Ok(ReNode::Start),
            Some('$') => Ok(ReNode::End),
            Some('(') => {
                let capturing = if self.peek() == Some('?') {
                    self.pos += 1;
                    if self.peek() == Some(':') {
                        self.pos += 1;
                    }
                    false
                } else {
                    true
                };
                let index = if capturing {
                    self.groups += 1;
                    Some(self.groups)
                } else {
                    None
                };
                let alts = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err("unterminated group".into());
                }
                Ok(ReNode::Group(index, alts))
            }
            Some('[') => {
                let negated = if self.peek() == Some('^') {
                    self.pos += 1;
                    true
                } else {
                    false
                };
                let mut ranges = Vec::new();
                let mut kinds = Vec::new();
                let mut first = true;
                loop {
                    match self.next() {
                        None => return Err("unterminated class".into()),
                        Some(']') if !first => break,
                        Some('\\') => match self.next() {
                            Some(k @ ('d' | 'w' | 's' | 'D' | 'W' | 'S')) => kinds.push(k),
                            Some(c) => ranges.push((c, c)),
                            None => return Err("bad escape".into()),
                        },
                        Some(c) => {
                            if self.peek() == Some('-')
                                && self.chars.get(self.pos + 1).is_some_and(|n| *n != ']')
                            {
                                self.pos += 1;
                                let hi = self.next().unwrap();
                                ranges.push((c, hi));
                            } else {
                                ranges.push((c, c));
                            }
                        }
                    }
                    first = false;
                }
                Ok(ReNode::Class {
                    negated,
                    ranges,
                    kinds,
                })
            }
            Some('\\') => match self.next() {
                Some(k @ ('d' | 'w' | 's' | 'D' | 'W' | 'S')) => Ok(ReNode::Class {
                    negated: false,
                    ranges: vec![],
                    kinds: vec![k],
                }),
                Some('n') => Ok(ReNode::Char('\n')),
                Some('t') => Ok(ReNode::Char('\t')),
                Some('r') => Ok(ReNode::Char('\r')),
                Some(c) => Ok(ReNode::Char(c)),
                None => Err("bad escape".into()),
            },
            Some(c) => Ok(ReNode::Char(c)),
            None => Err("unexpected end of pattern".into()),
        }
    }
}

fn class_matches(
    negated: bool,
    ranges: &[(char, char)],
    kinds: &[char],
    c: char,
    ci: bool,
) -> bool {
    let kind_ok = |k: char| match k {
        'd' => c.is_ascii_digit(),
        'D' => !c.is_ascii_digit(),
        'w' => c.is_ascii_alphanumeric() || c == '_',
        'W' => !(c.is_ascii_alphanumeric() || c == '_'),
        's' => c.is_whitespace(),
        'S' => !c.is_whitespace(),
        _ => false,
    };
    let mut hit = kinds.iter().any(|k| kind_ok(*k))
        || ranges.iter().any(|(lo, hi)| {
            (*lo <= c && c <= *hi)
                || (ci
                    && lo.to_ascii_lowercase() <= c.to_ascii_lowercase()
                    && c.to_ascii_lowercase() <= hi.to_ascii_lowercase())
        });
    if negated {
        hit = !hit;
    }
    hit
}

type Captures = Vec<Option<(usize, usize)>>;

fn re_match_seq(
    nodes: &[ReNode],
    text: &[char],
    pos: usize,
    caps: &mut Captures,
    ci: bool,
    steps: &mut u64,
) -> Option<usize> {
    *steps += 1;
    if *steps > 500_000 {
        return None;
    }
    let Some((node, rest)) = nodes.split_first() else {
        return Some(pos);
    };
    match node {
        ReNode::Char(c) => {
            let ok = text
                .get(pos)
                .is_some_and(|t| t == c || (ci && t.eq_ignore_ascii_case(c)));
            if ok {
                re_match_seq(rest, text, pos + 1, caps, ci, steps)
            } else {
                None
            }
        }
        ReNode::Any => {
            if pos < text.len() && text[pos] != '\n' {
                re_match_seq(rest, text, pos + 1, caps, ci, steps)
            } else {
                None
            }
        }
        ReNode::Class {
            negated,
            ranges,
            kinds,
        } => {
            let ok = text
                .get(pos)
                .is_some_and(|t| class_matches(*negated, ranges, kinds, *t, ci));
            if ok {
                re_match_seq(rest, text, pos + 1, caps, ci, steps)
            } else {
                None
            }
        }
        ReNode::Start => {
            if pos == 0 {
                re_match_seq(rest, text, pos, caps, ci, steps)
            } else {
                None
            }
        }
        ReNode::End => {
            if pos == text.len() {
                re_match_seq(rest, text, pos, caps, ci, steps)
            } else {
                None
            }
        }
        ReNode::Group(index, alts) => {
            for alt in alts {
                let mut trial = caps.clone();
                // Match the group body first for the capture span, then rest.
                if let Some(body_end) = re_match_seq(alt, text, pos, &mut trial, ci, steps) {
                    if let Some(i) = index {
                        if *i >= trial.len() {
                            trial.resize(i + 1, None);
                        }
                        trial[*i] = Some((pos, body_end));
                    }
                    if let Some(end) = re_match_seq(rest, text, body_end, &mut trial, ci, steps) {
                        *caps = trial;
                        return Some(end);
                    }
                }
            }
            None
        }
        ReNode::Repeat(inner, min, max, lazy) => {
            #[allow(clippy::too_many_arguments)]
            fn rep(
                inner: &ReNode,
                rest: &[ReNode],
                text: &[char],
                pos: usize,
                count: usize,
                min: usize,
                max: Option<usize>,
                lazy: bool,
                caps: &mut Captures,
                ci: bool,
                steps: &mut u64,
            ) -> Option<usize> {
                *steps += 1;
                if *steps > 500_000 {
                    return None;
                }
                let can_more = max.map(|m| count < m).unwrap_or(true);
                let try_more = |caps: &mut Captures, steps: &mut u64| -> Option<usize> {
                    if !can_more {
                        return None;
                    }
                    let mut trial = caps.clone();
                    let next = re_match_seq(
                        std::slice::from_ref(inner),
                        text,
                        pos,
                        &mut trial,
                        ci,
                        steps,
                    )?;
                    if next == pos && count >= min {
                        return None;
                    }
                    let end = rep(
                        inner,
                        rest,
                        text,
                        next,
                        count + 1,
                        min,
                        max,
                        lazy,
                        &mut trial,
                        ci,
                        steps,
                    )?;
                    *caps = trial;
                    Some(end)
                };
                if lazy {
                    if count >= min {
                        let mut trial = caps.clone();
                        if let Some(end) = re_match_seq(rest, text, pos, &mut trial, ci, steps) {
                            *caps = trial;
                            return Some(end);
                        }
                    }
                    try_more(caps, steps)
                } else {
                    if let Some(end) = try_more(caps, steps) {
                        return Some(end);
                    }
                    if count >= min {
                        let mut trial = caps.clone();
                        if let Some(end) = re_match_seq(rest, text, pos, &mut trial, ci, steps) {
                            *caps = trial;
                            return Some(end);
                        }
                    }
                    None
                }
            }
            rep(
                inner, rest, text, pos, 0, *min, *max, *lazy, caps, ci, steps,
            )
        }
    }
}

/// Find the first match at or after `from` (char index). Returns
/// (start, end, captures) in char indices; capture 0 is the whole match.
pub fn regex_search(
    pattern: &str,
    flags: &str,
    text: &str,
    from: usize,
) -> Option<(usize, usize, Vec<Option<String>>)> {
    let mut parser = ReParser {
        chars: pattern.chars().collect(),
        pos: 0,
        groups: 0,
    };
    let alts = parser.parse_alt().ok()?;
    let chars: Vec<char> = text.chars().collect();
    let ci = flags.contains('i');
    let anchored = pattern.starts_with('^');
    let mut steps = 0u64;
    for start in from..=chars.len() {
        for alt in &alts {
            let mut caps: Captures = vec![None; parser.groups + 1];
            if let Some(end) = re_match_seq(alt, &chars, start, &mut caps, ci, &mut steps) {
                caps[0] = Some((start, end));
                let captures = caps
                    .iter()
                    .map(|c| c.map(|(a, b)| chars[a..b].iter().collect::<String>()))
                    .collect();
                return Some((start, end, captures));
            }
        }
        if anchored {
            break;
        }
    }
    None
}

pub fn regex_replace(
    text: &str,
    pattern: &str,
    flags: &str,
    replacement: &str,
    all: bool,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut from = 0usize;
    let mut last = 0usize;
    while let Some((start, end, caps)) = regex_search(pattern, flags, text, from) {
        out.extend(&chars[last..start]);
        // $1..$9 and $& substitution.
        let mut rep = String::new();
        let mut rchars = replacement.chars().peekable();
        while let Some(c) = rchars.next() {
            if c == '$' {
                match rchars.peek() {
                    Some('&') => {
                        rchars.next();
                        rep.push_str(caps[0].as_deref().unwrap_or(""));
                    }
                    Some(d) if d.is_ascii_digit() => {
                        let idx = rchars.next().unwrap() as usize - '0' as usize;
                        if let Some(Some(cap)) = caps.get(idx) {
                            rep.push_str(cap);
                        }
                    }
                    _ => rep.push('$'),
                }
            } else {
                rep.push(c);
            }
        }
        out.push_str(&rep);
        last = end;
        if !all {
            break;
        }
        from = if end > start { end } else { end + 1 };
        if from > chars.len() {
            break;
        }
    }
    out.extend(&chars[last..]);
    out
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'!'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(text: &str) -> Vec<u8> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}
