//! # nexus-cipher-lang
//!
//! **CIPHER**, subconjunto de **políticas de autorización** (docs/08): `permit`, `forbid` y `require_approval`.
//!
//! Garantías de esta implementación (con pruebas):
//! - **Denegar por defecto:** sin un `permit` aplicable, la decisión es `deny`. `forbid` prevalece sobre `permit`.
//! - **C6 — los errores nunca conceden:** un atributo ausente, tipos incompatibles o un desbordamiento hacen que un
//!   `permit` no aplique y que un `forbid` o un `require_approval` cuenten como aplicables (deniegan).
//! - **C2 — total:** no hay bucles, funciones ni recursión; la profundidad y el número de pasos están acotados.
//! - **C4 — determinista:** no hay reloj ni azar; el tiempo entra como atributo de la petición.
//! - **Explicable:** cada decisión incluye la traza de qué política aplicó y por qué.
//! - **Sin autoridad:** las políticas no pueden llamar a nada; sólo leen la petición.
//!
//! **Prototipo, no auditado.** La gramática y la semántica deben revisarlas especialistas en lenguajes y métodos
//! formales antes de usarlas en producción (docs/08). Aún no implementa entidades, detecciones ni playbooks.
#![forbid(unsafe_code)]

pub mod ast;
pub mod eval;
pub mod lexer;
pub mod parser;

use std::collections::BTreeSet;

use ast::{BinOp, Expr, Program};
pub use eval::{Decision, Efecto, Pendiente, Traza, evaluate};

/// Posición en el código fuente (línea y columna, desde 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

/// Error de compilación con su posición.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub pos: Pos,
    pub msg: String,
}

impl CompileError {
    pub(crate) fn new(pos: Pos, msg: impl Into<String>) -> Self {
        CompileError {
            pos,
            msg: msg.into(),
        }
    }
}

impl core::fmt::Display for CompileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "línea {}, columna {}: {}",
            self.pos.line, self.pos.col, self.msg
        )
    }
}

impl std::error::Error for CompileError {}

/// Variables que una política puede leer.
pub const ROOTS: [&str; 5] = ["principal", "action", "resource", "device", "request"];
/// Niveles de garantía de la autenticación (ordenados).
pub const LEVELS: [&str; 3] = ["AAL1", "AAL2", "AAL3"];
/// Clasificaciones (ordenadas de menor a mayor sensibilidad).
pub const CLASSES: [&str; 4] = ["Public", "Internal", "Confidential", "Restricted"];

/// Tipo conocido en compilación (comprobación ligera; lo desconocido se comprueba al evaluar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Bool,
    Int,
    Str,
    Dur,
    Level,
    Class,
    Action,
    List,
    Any,
}

fn ty_name(t: Ty) -> &'static str {
    match t {
        Ty::Bool => "booleano",
        Ty::Int => "número",
        Ty::Str => "texto",
        Ty::Dur => "duración",
        Ty::Level => "nivel de garantía",
        Ty::Class => "clasificación",
        Ty::Action => "acción",
        Ty::List => "lista",
        Ty::Any => "valor",
    }
}

fn compatible(a: Ty, b: Ty) -> bool {
    a == b
        || a == Ty::Any
        || b == Ty::Any
        || matches!((a, b), (Ty::Dur, Ty::Int) | (Ty::Int, Ty::Dur))
}

fn check(e: &Expr) -> Result<Ty, CompileError> {
    Ok(match e {
        Expr::Bool(_) => Ty::Bool,
        Expr::Int(_) => Ty::Int,
        Expr::Str(_) => Ty::Str,
        Expr::Dur(_) => Ty::Dur,
        Expr::Path(_, _) => Ty::Action,
        Expr::Name(n, pos) => {
            if ROOTS.contains(&n.as_str()) {
                if n == "action" { Ty::Action } else { Ty::Any }
            } else if LEVELS.contains(&n.as_str()) {
                Ty::Level
            } else if CLASSES.contains(&n.as_str()) {
                Ty::Class
            } else {
                return Err(CompileError::new(
                    *pos,
                    format!(
                        "nombre desconocido «{n}» (se puede usar: {})",
                        ROOTS.join(", ")
                    ),
                ));
            }
        }
        Expr::Field(base, _, pos) => {
            let t = check(base)?;
            if !matches!(t, Ty::Any) {
                return Err(CompileError::new(
                    *pos,
                    format!("un {} no tiene atributos", ty_name(t)),
                ));
            }
            Ty::Any
        }
        Expr::List(items) => {
            for i in items {
                check(i)?;
            }
            Ty::List
        }
        Expr::Not(x) => {
            bool_operand(x)?;
            Ty::Bool
        }
        Expr::And(a, b) | Expr::Or(a, b) => {
            bool_operand(a)?;
            bool_operand(b)?;
            Ty::Bool
        }
        Expr::Bin(op, a, b, pos) => {
            // En `is` y `has`, la derecha es un nombre de tipo o de atributo, no una variable.
            let ta = check(a)?;
            let tb = if matches!(op, BinOp::Is | BinOp::Has) {
                Ty::Any
            } else {
                check(b)?
            };
            match op {
                BinOp::Is | BinOp::Has => Ty::Bool,
                BinOp::In => {
                    if !matches!(tb, Ty::List | Ty::Any | Ty::Str) {
                        return Err(CompileError::new(
                            *pos,
                            "«in» necesita una lista, un grupo o un atributo a la derecha",
                        ));
                    }
                    Ty::Bool
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    if !compatible(ta, tb)
                        && !(matches!(ta, Ty::Str)
                            && matches!(tb, Ty::Level | Ty::Class | Ty::Action))
                        && !(matches!(tb, Ty::Str)
                            && matches!(ta, Ty::Level | Ty::Class | Ty::Action))
                    {
                        return Err(CompileError::new(
                            *pos,
                            format!(
                                "no se puede comparar un {} con un {}",
                                ty_name(ta),
                                ty_name(tb)
                            ),
                        ));
                    }
                    if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
                        && [ta, tb]
                            .iter()
                            .any(|t| matches!(t, Ty::Bool | Ty::Str | Ty::Action | Ty::List))
                    {
                        return Err(CompileError::new(*pos, "ese tipo de valor no tiene orden"));
                    }
                    Ty::Bool
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                    for t in [ta, tb] {
                        if !matches!(t, Ty::Int | Ty::Dur | Ty::Any) {
                            return Err(CompileError::new(
                                *pos,
                                format!("no se puede operar aritméticamente con un {}", ty_name(t)),
                            ));
                        }
                    }
                    if ta == Ty::Dur || tb == Ty::Dur {
                        Ty::Dur
                    } else if ta == Ty::Int && tb == Ty::Int {
                        Ty::Int
                    } else {
                        Ty::Any
                    }
                }
            }
        }
    })
}

fn bool_operand(e: &Expr) -> Result<(), CompileError> {
    let t = check(e)?;
    if matches!(t, Ty::Bool | Ty::Any) {
        Ok(())
    } else {
        Err(CompileError::new(
            Pos { line: 0, col: 0 },
            format!("se esperaba un booleano y hay un {}", ty_name(t)),
        ))
    }
}

/// Compila un programa CIPHER: análisis léxico, sintáctico y comprobaciones estáticas.
///
/// # Errors
/// El primer error encontrado, con línea y columna.
pub fn compile(src: &str) -> Result<Program, CompileError> {
    let toks = lexer::lex(src)?;
    let program = parser::Parser::new(toks).program()?;
    let mut names = BTreeSet::new();
    for p in &program.policies {
        if !names.insert(p.name.clone()) {
            return Err(CompileError::new(
                p.pos,
                format!("la política «{}» está repetida", p.name),
            ));
        }
        let t = check(&p.when).map_err(|e| {
            if e.pos.line == 0 {
                CompileError::new(p.pos, e.msg)
            } else {
                e
            }
        })?;
        if !matches!(t, Ty::Bool | Ty::Any) {
            return Err(CompileError::new(
                p.pos,
                format!(
                    "la condición de «{}» debe ser un booleano, no un {}",
                    p.name,
                    ty_name(t)
                ),
            ));
        }
        if let Some(ex) = p.approval.as_ref().and_then(|a| a.excluding.as_ref()) {
            check(ex)?;
        }
    }
    if program.policies.is_empty() {
        return Err(CompileError::new(
            Pos { line: 1, col: 1 },
            "el módulo no tiene políticas",
        ));
    }
    Ok(program)
}
