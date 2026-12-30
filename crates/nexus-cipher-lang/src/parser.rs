//! Analizador sintáctico (descenso recursivo con profundidad acotada).

use crate::ast::{Approval, BinOp, Expr, Kind, Policy, Program};
use crate::lexer::{Tok, Token};
use crate::{CompileError, Pos};

/// Profundidad máxima de anidamiento de expresiones (evita desbordar la pila con entradas hostiles).
pub const MAX_DEPTH: usize = 64;

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    depth: usize,
}

type R<T> = Result<T, CompileError>;

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        Parser {
            toks,
            i: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].pos
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.i].tok.clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }
    fn err<T>(&self, msg: impl Into<String>) -> R<T> {
        Err(CompileError::new(self.pos(), msg))
    }
    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == kw)
    }
    fn kw(&mut self, kw: &str) -> R<()> {
        if self.is_kw(kw) {
            self.bump();
            Ok(())
        } else {
            self.err(format!("se esperaba «{kw}»"))
        }
    }
    fn sym(&mut self, s: &str) -> R<()> {
        if matches!(self.peek(), Tok::Sym(x) if *x == s) {
            self.bump();
            Ok(())
        } else {
            self.err(format!("se esperaba «{s}»"))
        }
    }
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }
    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Ident(s) if !RESERVED.contains(&s.as_str()) => {
                self.bump();
                Ok(s)
            }
            Tok::Ident(s) => self.err(format!("«{s}» es una palabra reservada")),
            _ => self.err("se esperaba un nombre"),
        }
    }
    fn qualified(&mut self) -> R<String> {
        let mut s = self.ident()?;
        while self.is_sym(".") {
            self.bump();
            if self.is_sym("{") {
                // import a.b.{X, Y}
                self.bump();
                let mut names = vec![self.ident()?];
                while self.is_sym(",") {
                    self.bump();
                    names.push(self.ident()?);
                }
                self.sym("}")?;
                return Ok(format!("{s}.{{{}}}", names.join(", ")));
            }
            s.push('.');
            s.push_str(&self.ident()?);
        }
        Ok(s)
    }

    pub fn program(&mut self) -> R<Program> {
        self.kw("module")?;
        let module = self.qualified()?;
        self.kw("version")?;
        let version = match self.bump() {
            Tok::Int(n) if n >= 0 => n,
            _ => return self.err("la versión debe ser un número"),
        };
        let mut imports = Vec::new();
        while self.is_kw("import") {
            self.bump();
            imports.push(self.qualified()?);
        }
        let mut policies = Vec::new();
        loop {
            let mut doc: Option<String> = None;
            while let Tok::Doc(d) = self.peek().clone() {
                self.bump();
                doc = Some(match doc {
                    Some(prev) => format!("{prev} {d}"),
                    None => d,
                });
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            policies.push(self.policy(doc)?);
        }
        Ok(Program {
            module,
            version,
            imports,
            policies,
        })
    }

    fn policy(&mut self, doc: Option<String>) -> R<Policy> {
        let pos = self.pos();
        let kind = match self.peek() {
            Tok::Ident(s) if s == "permit" => Kind::Permit,
            Tok::Ident(s) if s == "forbid" => Kind::Forbid,
            Tok::Ident(s) if s == "require_approval" => Kind::RequireApproval,
            Tok::Ident(s)
                if ["entity", "detection", "playbook", "fn", "const"].contains(&s.as_str()) =>
            {
                return self.err(format!(
                    "«{s}» todavía no está soportado en esta versión (sólo políticas)"
                ));
            }
            _ => return self.err("se esperaba permit, forbid o require_approval"),
        };
        self.bump();
        let name = self.ident()?;
        self.kw("when")?;
        let when = self.expr()?;
        let approval = if self.is_kw("quorum") {
            if kind != Kind::RequireApproval {
                return self.err("«quorum» sólo se usa en require_approval");
            }
            self.bump();
            let quorum = match self.bump() {
                Tok::Int(n) if (1..=20).contains(&n) => n as u32,
                _ => return self.err("el quórum debe ser un número entre 1 y 20"),
            };
            self.kw("of")?;
            let sel_kind = self.ident()?;
            if sel_kind != "group" && sel_kind != "role" {
                return self.err("el selector debe ser group(\"…\") o role(\"…\")");
            }
            self.sym("(")?;
            let sel_name = match self.bump() {
                Tok::Str(s) if !s.is_empty() => s,
                _ => return self.err("se esperaba el nombre del grupo entre comillas"),
            };
            self.sym(")")?;
            let excluding = if self.is_kw("excluding") {
                self.bump();
                Some(self.expr()?)
            } else {
                None
            };
            let expires_s = if self.is_kw("expires") {
                self.bump();
                match self.bump() {
                    Tok::Dur(d) if d > 0 && d <= 30 * 86_400 => Some(d),
                    _ => return self.err("«expires» debe ser una duración de hasta 30d"),
                }
            } else {
                None
            };
            Some(Approval {
                quorum,
                selector: (sel_kind, sel_name),
                excluding,
                expires_s,
            })
        } else {
            if kind == Kind::RequireApproval {
                return self.err("require_approval necesita «quorum N of group(\"…\")»");
            }
            None
        };
        Ok(Policy {
            doc,
            kind,
            name,
            when,
            approval,
            pos,
        })
    }

    fn enter(&mut self) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("expresión demasiado anidada");
        }
        Ok(())
    }

    pub fn expr(&mut self) -> R<Expr> {
        self.enter()?;
        let mut l = self.and()?;
        while self.is_kw("or") {
            self.bump();
            l = Expr::Or(Box::new(l), Box::new(self.and()?));
        }
        self.depth -= 1;
        Ok(l)
    }
    fn and(&mut self) -> R<Expr> {
        let mut l = self.not()?;
        while self.is_kw("and") {
            self.bump();
            l = Expr::And(Box::new(l), Box::new(self.not()?));
        }
        Ok(l)
    }
    fn not(&mut self) -> R<Expr> {
        if self.is_kw("not") {
            self.bump();
            self.enter()?;
            let e = Expr::Not(Box::new(self.not()?));
            self.depth -= 1;
            return Ok(e);
        }
        self.cmp()
    }
    fn cmp(&mut self) -> R<Expr> {
        let l = self.add()?;
        let pos = self.pos();
        let op = match self.peek() {
            Tok::Sym("==") => BinOp::Eq,
            Tok::Sym("!=") => BinOp::Ne,
            Tok::Sym("<") => BinOp::Lt,
            Tok::Sym("<=") => BinOp::Le,
            Tok::Sym(">") => BinOp::Gt,
            Tok::Sym(">=") => BinOp::Ge,
            Tok::Ident(s) if s == "in" => BinOp::In,
            Tok::Ident(s) if s == "is" => BinOp::Is,
            Tok::Ident(s) if s == "has" => BinOp::Has,
            _ => return Ok(l),
        };
        self.bump();
        let r = if matches!(op, BinOp::Is | BinOp::Has) {
            Expr::Name(self.ident()?, self.pos())
        } else {
            self.add()?
        };
        Ok(Expr::Bin(op, Box::new(l), Box::new(r), pos))
    }
    fn add(&mut self) -> R<Expr> {
        let mut l = self.mul()?;
        loop {
            let pos = self.pos();
            let op = match self.peek() {
                Tok::Sym("+") => BinOp::Add,
                Tok::Sym("-") => BinOp::Sub,
                _ => return Ok(l),
            };
            self.bump();
            l = Expr::Bin(op, Box::new(l), Box::new(self.mul()?), pos);
        }
    }
    fn mul(&mut self) -> R<Expr> {
        let mut l = self.unary()?;
        loop {
            let pos = self.pos();
            let op = match self.peek() {
                Tok::Sym("*") => BinOp::Mul,
                Tok::Sym("/") => BinOp::Div,
                _ => return Ok(l),
            };
            self.bump();
            l = Expr::Bin(op, Box::new(l), Box::new(self.unary()?), pos);
        }
    }
    fn unary(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        while self.is_sym(".") {
            let pos = self.pos();
            self.bump();
            e = Expr::Field(Box::new(e), self.ident()?, pos);
        }
        Ok(e)
    }
    fn primary(&mut self) -> R<Expr> {
        let pos = self.pos();
        match self.bump() {
            Tok::Int(n) => Ok(Expr::Int(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Dur(d) => Ok(Expr::Dur(d)),
            Tok::Ident(s) if s == "true" => Ok(Expr::Bool(true)),
            Tok::Ident(s) if s == "false" => Ok(Expr::Bool(false)),
            Tok::Ident(s) if !RESERVED.contains(&s.as_str()) => {
                if self.is_sym("::") {
                    let mut parts = vec![s];
                    while self.is_sym("::") {
                        self.bump();
                        parts.push(self.ident()?);
                    }
                    Ok(Expr::Path(parts, pos))
                } else if self.is_sym("(") {
                    self.err("las llamadas a funciones no están permitidas en las políticas")
                } else {
                    Ok(Expr::Name(s, pos))
                }
            }
            Tok::Sym("(") => {
                let e = self.expr()?;
                self.sym(")")?;
                Ok(e)
            }
            Tok::Sym("[") => {
                let mut items = Vec::new();
                if !self.is_sym("]") {
                    items.push(self.expr()?);
                    while self.is_sym(",") {
                        self.bump();
                        if items.len() >= 256 {
                            return self.err("lista demasiado larga");
                        }
                        items.push(self.expr()?);
                    }
                }
                self.sym("]")?;
                Ok(Expr::List(items))
            }
            Tok::Ident(s) => Err(CompileError::new(
                pos,
                format!("«{s}» no puede aparecer aquí"),
            )),
            _ => Err(CompileError::new(pos, "se esperaba una expresión")),
        }
    }
}

const RESERVED: [&str; 19] = [
    "module",
    "version",
    "import",
    "permit",
    "forbid",
    "require_approval",
    "when",
    "and",
    "or",
    "not",
    "in",
    "is",
    "has",
    "quorum",
    "of",
    "excluding",
    "expires",
    "true",
    "false",
];
