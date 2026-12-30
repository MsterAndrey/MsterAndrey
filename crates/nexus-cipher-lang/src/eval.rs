//! Evaluación de políticas: determinista, acotada y que deniega ante cualquier error.

use serde::Serialize;
use serde_json::{Map, Value as Json};

use crate::ast::{BinOp, Expr, Kind, Program};
use crate::{CLASSES, LEVELS};

/// Pasos máximos de evaluación por decisión (C2).
pub const MAX_STEPS: usize = 10_000;

#[derive(Debug, Clone, PartialEq)]
enum V {
    Bool(bool),
    Int(i64),
    Str(String),
    Dur(u64),
    Level(u8),
    Class(u8),
    Action(String),
    List(Vec<V>),
    Rec(Map<String, Json>),
}

fn from_json(j: &Json) -> Result<V, String> {
    Ok(match j {
        Json::Bool(b) => V::Bool(*b),
        Json::Number(n) => V::Int(n.as_i64().ok_or("número no entero o fuera de rango")?),
        Json::String(s) => V::Str(s.clone()),
        Json::Array(a) => V::List(a.iter().map(from_json).collect::<Result<_, _>>()?),
        Json::Object(o) => V::Rec(o.clone()),
        Json::Null => return Err("atributo nulo".into()),
    })
}

fn level_of(s: &str) -> Option<u8> {
    LEVELS.iter().position(|x| *x == s).map(|i| i as u8)
}
fn class_of(s: &str) -> Option<u8> {
    CLASSES.iter().position(|x| *x == s).map(|i| i as u8)
}

/// Igualdad con las coerciones permitidas (texto de la petición ↔ nivel, clasificación o acción).
fn eq(a: &V, b: &V) -> Result<bool, String> {
    Ok(match (a, b) {
        (V::Str(s), V::Level(l)) | (V::Level(l), V::Str(s)) => {
            level_of(s).ok_or_else(|| format!("«{s}» no es un nivel de garantía"))? == *l
        }
        (V::Str(s), V::Class(c)) | (V::Class(c), V::Str(s)) => {
            class_of(s).ok_or_else(|| format!("«{s}» no es una clasificación"))? == *c
        }
        (V::Str(s), V::Action(x)) | (V::Action(x), V::Str(s)) => s == x,
        (V::Dur(d), V::Int(i)) | (V::Int(i), V::Dur(d)) => i64::try_from(*d).ok() == Some(*i),
        (V::Rec(_), _) | (_, V::Rec(_)) => {
            return Err("no se pueden comparar registros completos".into());
        }
        (V::Bool(_), V::Bool(_))
        | (V::Int(_), V::Int(_))
        | (V::Str(_), V::Str(_))
        | (V::Dur(_), V::Dur(_))
        | (V::Level(_), V::Level(_))
        | (V::Class(_), V::Class(_))
        | (V::Action(_), V::Action(_)) => a == b,
        (V::List(x), V::List(y)) => {
            if x.len() != y.len() {
                return Ok(false);
            }
            for (p, q) in x.iter().zip(y) {
                if !eq(p, q)? {
                    return Ok(false);
                }
            }
            true
        }
        _ => return Err("tipos incompatibles en la comparación".into()),
    })
}

fn ord(a: &V, b: &V) -> Result<std::cmp::Ordering, String> {
    let lv = |v: &V| match v {
        V::Level(l) => Some(*l),
        V::Str(s) => level_of(s),
        _ => None,
    };
    let cv = |v: &V| match v {
        V::Class(c) => Some(*c),
        V::Str(s) => class_of(s),
        _ => None,
    };
    match (a, b) {
        (V::Int(x), V::Int(y)) => Ok(x.cmp(y)),
        (V::Dur(x), V::Dur(y)) => Ok(x.cmp(y)),
        (V::Dur(x), V::Int(y)) => Ok(i128::from(*x).cmp(&i128::from(*y))),
        (V::Int(x), V::Dur(y)) => Ok(i128::from(*x).cmp(&i128::from(*y))),
        _ if matches!(a, V::Level(_)) || matches!(b, V::Level(_)) => match (lv(a), lv(b)) {
            (Some(x), Some(y)) => Ok(x.cmp(&y)),
            _ => Err("nivel de garantía no válido".into()),
        },
        _ if matches!(a, V::Class(_)) || matches!(b, V::Class(_)) => match (cv(a), cv(b)) {
            (Some(x), Some(y)) => Ok(x.cmp(&y)),
            _ => Err("clasificación no válida".into()),
        },
        _ => Err("esos valores no tienen orden".into()),
    }
}

struct Ctx<'a> {
    req: &'a Json,
    steps: usize,
}

impl Ctx<'_> {
    fn eval(&mut self, e: &Expr) -> Result<V, String> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err("se superó el presupuesto de evaluación".into());
        }
        Ok(match e {
            Expr::Bool(b) => V::Bool(*b),
            Expr::Int(n) => V::Int(*n),
            Expr::Str(s) => V::Str(s.clone()),
            Expr::Dur(d) => V::Dur(*d),
            Expr::Path(p, _) => V::Action(p.join("::")),
            Expr::Name(n, _) => {
                if let Some(l) = level_of(n) {
                    V::Level(l)
                } else if let Some(c) = class_of(n) {
                    V::Class(c)
                } else if n == "action" {
                    match self.req.get("action") {
                        Some(Json::String(s)) => V::Action(s.clone()),
                        _ => return Err("la petición no indica la acción".into()),
                    }
                } else {
                    from_json(
                        self.req
                            .get(n)
                            .ok_or_else(|| format!("la petición no tiene «{n}»"))?,
                    )?
                }
            }
            Expr::Field(base, f, _) => match self.eval(base)? {
                V::Rec(m) => from_json(m.get(f).ok_or_else(|| format!("falta el atributo «{f}»"))?)
                    .map_err(|x| format!("{f}: {x}"))?,
                _ => {
                    return Err(format!(
                        "no se puede leer «{f}» de un valor que no es un registro"
                    ));
                }
            },
            Expr::List(items) => V::List(
                items
                    .iter()
                    .map(|i| self.eval(i))
                    .collect::<Result<_, _>>()?,
            ),
            Expr::Not(x) => V::Bool(!self.bool(x)?),
            Expr::And(a, b) => V::Bool(self.bool(a)? && self.bool(b)?),
            Expr::Or(a, b) => V::Bool(self.bool(a)? || self.bool(b)?),
            Expr::Bin(op, a, b, _) => self.bin(*op, a, b)?,
        })
    }

    fn bool(&mut self, e: &Expr) -> Result<bool, String> {
        match self.eval(e)? {
            V::Bool(b) => Ok(b),
            _ => Err("se esperaba un booleano".into()),
        }
    }

    fn bin(&mut self, op: BinOp, a: &Expr, b: &Expr) -> Result<V, String> {
        if op == BinOp::Is || op == BinOp::Has {
            let Expr::Name(name, _) = b else {
                return Err("se esperaba un nombre".into());
            };
            return match self.eval(a)? {
                V::Rec(m) => Ok(V::Bool(if op == BinOp::Is {
                    m.get("type").and_then(Json::as_str) == Some(name.as_str())
                } else {
                    m.get(name).is_some_and(|v| !v.is_null())
                })),
                _ => Err(format!(
                    "«{}» necesita un registro a la izquierda",
                    if op == BinOp::Is { "is" } else { "has" }
                )),
            };
        }
        let (x, y) = (self.eval(a)?, self.eval(b)?);
        Ok(match op {
            BinOp::Eq => V::Bool(eq(&x, &y)?),
            BinOp::Ne => V::Bool(!eq(&x, &y)?),
            BinOp::Lt => V::Bool(ord(&x, &y)?.is_lt()),
            BinOp::Le => V::Bool(ord(&x, &y)?.is_le()),
            BinOp::Gt => V::Bool(ord(&x, &y)?.is_gt()),
            BinOp::Ge => V::Bool(ord(&x, &y)?.is_ge()),
            BinOp::In => V::Bool(member(&x, &y)?),
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => arith(op, &x, &y)?,
            BinOp::Is | BinOp::Has => unreachable!(),
        })
    }
}

/// `x in y`: pertenencia a una lista; `principal in "grupo"` (por `principal.groups`);
/// `principal in registro` (por `registro.members` e `id`).
fn member(x: &V, y: &V) -> Result<bool, String> {
    let id_of = |v: &V| match v {
        V::Rec(m) => m
            .get("id")
            .and_then(Json::as_str)
            .map(|s| V::Str(s.to_owned())),
        other => Some(other.clone()),
    };
    match (x, y) {
        (_, V::List(items)) => {
            let needle = id_of(x).ok_or("el valor de la izquierda no tiene «id»")?;
            for it in items {
                if eq(
                    &needle,
                    &id_of(it).ok_or("un elemento de la lista no tiene «id»")?,
                )? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        (V::Rec(m), V::Str(group)) => {
            let groups = m.get("groups").ok_or("falta el atributo «groups»")?;
            let gs = groups.as_array().ok_or("«groups» debe ser una lista")?;
            Ok(gs.iter().any(|g| g.as_str() == Some(group.as_str())))
        }
        (V::Rec(_), V::Rec(r)) => {
            let members = r
                .get("members")
                .and_then(Json::as_array)
                .ok_or("el grupo no tiene «members»")?;
            let id = id_of(x).ok_or("falta el atributo «id»")?;
            Ok(members
                .iter()
                .any(|m| matches!(&id, V::Str(s) if m.as_str() == Some(s))))
        }
        _ => Err("«in» no se puede usar con esos valores".into()),
    }
}

fn arith(op: BinOp, x: &V, y: &V) -> Result<V, String> {
    let ovf = || "desbordamiento aritmético".to_string();
    match (x, y) {
        (V::Int(a), V::Int(b)) => Ok(V::Int(match op {
            BinOp::Add => a.checked_add(*b).ok_or_else(ovf)?,
            BinOp::Sub => a.checked_sub(*b).ok_or_else(ovf)?,
            BinOp::Mul => a.checked_mul(*b).ok_or_else(ovf)?,
            BinOp::Div => a
                .checked_div(*b)
                .ok_or("división por cero o desbordamiento")?,
            _ => unreachable!(),
        })),
        (V::Dur(a), V::Dur(b)) if matches!(op, BinOp::Add | BinOp::Sub) => Ok(V::Dur(match op {
            BinOp::Add => a.checked_add(*b).ok_or_else(ovf)?,
            _ => a.checked_sub(*b).ok_or("duración negativa")?,
        })),
        _ => Err("operación aritmética no válida para esos valores".into()),
    }
}

/// Efecto de la decisión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Efecto {
    Permit,
    Deny,
    /// Permitido sólo cuando se reúnan las aprobaciones indicadas.
    Pending,
}

/// Aprobación que hace falta reunir.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pendiente {
    pub politica: String,
    pub quorum: u32,
    pub de: String,
    pub excluyendo: Option<Json>,
    pub expira_s: Option<u64>,
}

/// Una línea de la traza.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Traza {
    pub politica: String,
    pub tipo: Kind,
    /// `aplica`, `no aplica` o `error: …`.
    pub resultado: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descripcion: Option<String>,
}

/// Decisión con su explicación.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decision {
    pub efecto: Efecto,
    /// Motivo en lenguaje claro.
    pub motivo: String,
    pub aprobaciones: Vec<Pendiente>,
    pub traza: Vec<Traza>,
}

fn to_json(v: &V) -> Json {
    match v {
        V::Bool(b) => Json::Bool(*b),
        V::Int(i) => Json::from(*i),
        V::Str(s) | V::Action(s) => Json::String(s.clone()),
        V::Dur(d) => Json::from(*d),
        V::Level(l) => Json::String(LEVELS[*l as usize].into()),
        V::Class(c) => Json::String(CLASSES[*c as usize].into()),
        V::List(l) => Json::Array(l.iter().map(to_json).collect()),
        V::Rec(m) => m.get("id").cloned().unwrap_or(Json::Object(m.clone())),
    }
}

/// Evalúa todas las políticas sobre una petición (`principal`, `action`, `resource`, `device`, `request`).
#[must_use]
pub fn evaluate(program: &Program, request: &Json) -> Decision {
    let mut traza = Vec::new();
    let (mut permits, mut forbids, mut approvals) = (Vec::new(), Vec::new(), Vec::new());
    for p in &program.policies {
        let mut ctx = Ctx {
            req: request,
            steps: 0,
        };
        let r = ctx.bool(&p.when);
        let resultado = match &r {
            Ok(true) => "aplica".to_owned(),
            Ok(false) => "no aplica".to_owned(),
            Err(e) => format!("error: {e}"),
        };
        traza.push(Traza {
            politica: p.name.clone(),
            tipo: p.kind,
            resultado,
            descripcion: p.doc.clone(),
        });
        // C6: un error nunca concede. Cuenta como aplicable en forbid y require_approval; no aplica en permit.
        let aplica = match (p.kind, &r) {
            (_, Ok(b)) => *b,
            (Kind::Permit, Err(_)) => false,
            (_, Err(_)) => true,
        };
        if !aplica {
            continue;
        }
        match p.kind {
            Kind::Permit => permits.push(p.name.clone()),
            Kind::Forbid => forbids.push((p.name.clone(), r.is_err())),
            Kind::RequireApproval => {
                let a = p
                    .approval
                    .as_ref()
                    .expect("require_approval siempre tiene aprobación");
                let excluyendo = match &a.excluding {
                    Some(ex) => match (Ctx {
                        req: request,
                        steps: 0,
                    })
                    .eval(ex)
                    {
                        Ok(v) => Some(to_json(&v)),
                        Err(e) => {
                            forbids.push((format!("{} (excluding: {e})", p.name), true));
                            continue;
                        }
                    },
                    None => None,
                };
                if r.is_err() {
                    forbids.push((p.name.clone(), true));
                    continue;
                }
                approvals.push(Pendiente {
                    politica: p.name.clone(),
                    quorum: a.quorum,
                    de: format!("{}(\"{}\")", a.selector.0, a.selector.1),
                    excluyendo,
                    expira_s: a.expires_s,
                });
            }
        }
    }
    let (efecto, motivo) = if let Some((f, error)) = forbids.first() {
        (
            Efecto::Deny,
            if *error {
                format!("Denegado: la política «{f}» no se pudo evaluar y, por seguridad, deniega.")
            } else {
                format!("Denegado por la política «{f}».")
            },
        )
    } else if permits.is_empty() {
        (
            Efecto::Deny,
            "Denegado: ninguna política lo permite (denegar por defecto).".to_owned(),
        )
    } else if !approvals.is_empty() {
        (
            Efecto::Pending,
            format!(
                "Permitido por «{}» cuando se reúnan las aprobaciones requeridas.",
                permits[0]
            ),
        )
    } else {
        (
            Efecto::Permit,
            format!("Permitido por la política «{}».", permits[0]),
        )
    };
    let aprobaciones = if efecto == Efecto::Pending {
        approvals
    } else {
        Vec::new()
    };
    Decision {
        efecto,
        motivo,
        aprobaciones,
        traza,
    }
}
