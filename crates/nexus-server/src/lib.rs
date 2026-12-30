//! # nexus-server
//!
//! Servidor de organización de NEXUS CUBE (docs/03): personas, equipos, carpetas, aprobaciones M-de-N,
//! copias cifradas inmutables y registro de auditoría NEXUS TRUST.
//!
//! **Prototipo, no auditado.** Debe ejecutarse detrás de TLS. La clave de firma de checkpoints está en un archivo
//! de desarrollo; en producción, en un HSM con quórum.
#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod org;
pub mod org_keys;
pub mod store;
