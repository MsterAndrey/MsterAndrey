//! Autenticación de peticiones firmadas por el equipo (ECDSA P-256 / SHA-256).
//!
//! ```text
//! NEXUS-REQ-v1\n<MÉTODO>\n<ruta y consulta>\n<marca de tiempo UNIX>\n<nonce>\n<sha256(cuerpo) en hex>
//! ```
//! Cabeceras: `x-nexus-device`, `x-nexus-timestamp`, `x-nexus-nonce`, `x-nexus-signature` (base64 de r‖s, 64 bytes).
//! En producción la clave privada vive en el TPM del equipo y la firma se autoriza con Windows Hello.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

/// Margen de reloj aceptado.
pub const MAX_SKEW: u64 = 300;

/// Texto canónico que firma el equipo.
#[must_use]
pub fn canonical(
    method: &str,
    path_and_query: &str,
    timestamp: u64,
    nonce: &str,
    body: &[u8],
) -> String {
    format!(
        "NEXUS-REQ-v1\n{method}\n{path_and_query}\n{timestamp}\n{nonce}\n{}",
        hex::encode(Sha256::digest(body))
    )
}

/// Verifica la firma de `message` con una clave pública SEC1 en hex.
#[must_use]
pub fn verify(public_key_hex: &str, message: &str, signature_b64: &str) -> bool {
    let Ok(pk) = hex::decode(public_key_hex) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_sec1_bytes(&pk) else {
        return false;
    };
    let Ok(sig_bytes) = B64.decode(signature_b64) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&sig_bytes) else {
        return false;
    };
    vk.verify(message.as_bytes(), &sig).is_ok()
}

/// ¿Es una clave pública P-256 válida?
#[must_use]
pub fn valid_public_key(public_key_hex: &str) -> bool {
    hex::decode(public_key_hex)
        .ok()
        .is_some_and(|pk| VerifyingKey::from_sec1_bytes(&pk).is_ok())
}

/// Memoria de nonces recientes contra repeticiones.
#[derive(Default)]
pub struct NonceCache {
    seen: HashMap<String, u64>,
}

impl NonceCache {
    /// Registra el nonce; `false` si ya se usó dentro de la ventana.
    pub fn check_and_insert(&mut self, device: &str, nonce: &str, now: u64) -> bool {
        self.seen
            .retain(|_, t| now.saturating_sub(*t) <= 2 * MAX_SKEW);
        let key = format!("{device}:{nonce}");
        if self.seen.contains_key(&key) {
            return false;
        }
        self.seen.insert(key, now);
        true
    }
}
