//! # nexus-trust
//!
//! Registro de auditoría de NEXUS CUBE con integridad verificable por terceros (ADR-0006):
//! - [`merkle`]: árbol de Merkle de RFC 9162 (Certificate Transparency v2): raíz, pruebas de inclusión y de
//!   consistencia.
//! - [`note`]: checkpoints firmados con Ed25519 en el formato *signed note* de C2SP.
//! - [`witness`]: testigos que sólo co-firman un checkpoint si es consistente con el último que vieron
//!   (detectan reescrituras, rollback y «vista dividida»).
//! - [`log`]: registro de sólo anexado en archivo.
//!
//! No implementa primitivas: SHA-256 (`sha2`) y Ed25519 (`ed25519-dalek`). **Prototipo, no auditado.**
#![forbid(unsafe_code)]

pub mod log;
pub mod merkle;
pub mod note;
pub mod witness;

/// Errores de NEXUS TRUST.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Índice o tamaño fuera de rango.
    OutOfRange,
    /// Una prueba de inclusión o de consistencia no verifica.
    InvalidProof,
    /// Formato de checkpoint o de firma inválido.
    Malformed(&'static str),
    /// Ninguna firma válida de la clave esperada.
    BadSignature,
    /// El checkpoint es más antiguo que el último visto (posible rollback).
    Rollback { visto: u64, recibido: u64 },
    /// Mismo tamaño, raíz distinta: el registro muestra historias distintas (vista dividida).
    SplitView,
    /// No se alcanzó el número mínimo de testigos.
    NotEnoughWitnesses { requeridos: usize, validos: usize },
    /// Error de archivo.
    Io(String),
    /// El archivo del registro está dañado.
    Corrupt,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::OutOfRange => f.write_str("índice o tamaño fuera de rango"),
            Error::InvalidProof => f.write_str("la prueba no verifica"),
            Error::Malformed(w) => write!(f, "formato inválido: {w}"),
            Error::BadSignature => f.write_str("firma inválida o ausente"),
            Error::Rollback { visto, recibido } => {
                write!(
                    f,
                    "rollback: ya se vio el tamaño {visto} y llegó {recibido}"
                )
            }
            Error::SplitView => f.write_str("vista dividida: mismo tamaño con raíz distinta"),
            Error::NotEnoughWitnesses {
                requeridos,
                validos,
            } => {
                write!(f, "testigos insuficientes: {validos} de {requeridos}")
            }
            Error::Io(e) => write!(f, "error de archivo: {e}"),
            Error::Corrupt => f.write_str("el registro está dañado"),
        }
    }
}

impl std::error::Error for Error {}

/// Hash SHA-256 de 32 bytes.
pub type Hash = [u8; 32];
