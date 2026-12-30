//! Árbol sintáctico del subconjunto de políticas.

use crate::Pos;

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Bool(bool),
    Int(i64),
    Str(String),
    Dur(u64),
    /// Variable raíz (`principal`, `action`, `resource`, `device`, `request`) o constante (`AAL2`, `Restricted`).
    Name(String, Pos),
    /// `vault::Read`
    Path(Vec<String>, Pos),
    Field(Box<Expr>, String, Pos),
    List(Vec<Expr>),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>, Pos),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Is,
    Has,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Permit,
    Forbid,
    RequireApproval,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Approval {
    pub quorum: u32,
    /// `group("custodians")` o `role("oncall")`: (tipo, nombre).
    pub selector: (String, String),
    #[serde(skip)]
    pub excluding: Option<Expr>,
    pub expires_s: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub doc: Option<String>,
    pub kind: Kind,
    pub name: String,
    pub when: Expr,
    pub approval: Option<Approval>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub module: String,
    pub version: i64,
    pub imports: Vec<String>,
    pub policies: Vec<Policy>,
}
