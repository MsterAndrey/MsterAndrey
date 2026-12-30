//! Analizador léxico de CIPHER.

use crate::{CompileError, Pos};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    Str(String),
    /// Duración en segundos.
    Dur(u64),
    Doc(String),
    Sym(&'static str),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

const SYMS: [&str; 20] = [
    "::", "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "(", ")", "[", "]", "{", "}", ",",
    ".", ":",
];

/// Tamaño máximo de un programa (evita entradas desmesuradas).
pub const MAX_SOURCE: usize = 256 * 1024;

pub fn lex(src: &str) -> Result<Vec<Token>, CompileError> {
    if src.len() > MAX_SOURCE {
        return Err(CompileError::new(
            Pos { line: 1, col: 1 },
            "el programa es demasiado grande",
        ));
    }
    let chars: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut col) = (0usize, 1usize, 1usize);
    let mut out = Vec::new();
    macro_rules! adv {
        () => {{
            if chars[i] == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            i += 1;
        }};
    }
    while i < chars.len() {
        let c = chars[i];
        let pos = Pos { line, col };
        if c.is_whitespace() {
            adv!();
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            let doc = chars.get(i + 2) == Some(&'/');
            let start = i + if doc { 3 } else { 2 };
            while i < chars.len() && chars[i] != '\n' {
                adv!();
            }
            if doc {
                out.push(Token {
                    tok: Tok::Doc(chars[start..i].iter().collect::<String>().trim().to_owned()),
                    pos,
                });
            }
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                adv!();
            }
            let text: String = chars[start..i].iter().collect();
            let n: i64 = text
                .parse()
                .map_err(|_| CompileError::new(pos, "número demasiado grande"))?;
            let unit = chars.get(i).copied();
            let mult = match unit {
                Some('s') => Some(1u64),
                Some('m') => Some(60),
                Some('h') => Some(3600),
                Some('d') => Some(86_400),
                _ => None,
            };
            let unit_ends = !chars
                .get(i + 1)
                .is_some_and(|ch| ch.is_alphanumeric() || *ch == '_');
            if let (Some(m), true) = (mult, unit_ends) {
                adv!();
                let secs = u64::try_from(n)
                    .ok()
                    .and_then(|v| v.checked_mul(m))
                    .ok_or_else(|| CompileError::new(pos, "duración demasiado grande"))?;
                out.push(Token {
                    tok: Tok::Dur(secs),
                    pos,
                });
            } else {
                out.push(Token {
                    tok: Tok::Int(n),
                    pos,
                });
            }
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                adv!();
            }
            out.push(Token {
                tok: Tok::Ident(chars[start..i].iter().collect()),
                pos,
            });
            continue;
        }
        if c == '"' {
            adv!();
            let mut s = String::new();
            loop {
                match chars.get(i) {
                    None | Some('\n') => return Err(CompileError::new(pos, "texto sin cerrar")),
                    Some('"') => {
                        adv!();
                        break;
                    }
                    Some('\\') => {
                        adv!();
                        match chars.get(i) {
                            Some('"') => s.push('"'),
                            Some('\\') => s.push('\\'),
                            Some('n') => s.push('\n'),
                            _ => {
                                return Err(CompileError::new(
                                    Pos { line, col },
                                    "secuencia de escape no válida",
                                ));
                            }
                        }
                        adv!();
                    }
                    Some(&ch) => {
                        s.push(ch);
                        adv!();
                    }
                }
            }
            out.push(Token {
                tok: Tok::Str(s),
                pos,
            });
            continue;
        }
        let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if let Some(sym) = SYMS.iter().find(|s| rest.starts_with(**s)) {
            for _ in 0..sym.chars().count() {
                adv!();
            }
            out.push(Token {
                tok: Tok::Sym(sym),
                pos,
            });
            continue;
        }
        return Err(CompileError::new(pos, format!("carácter inesperado «{c}»")));
    }
    out.push(Token {
        tok: Tok::Eof,
        pos: Pos { line, col },
    });
    Ok(out)
}
