//! Checkpoints firmados en el formato *signed note* de C2SP (<https://c2sp.org/signed-note>,
//! <https://c2sp.org/tlog-checkpoint>), con Ed25519.
//!
//! ```text
//! <origen>\n<tamaño>\n<raíz en base64>\n
//! \n
//! — <nombre de clave> <base64(id de clave (4 bytes) ‖ firma)>\n
//! ```
//! `id de clave = SHA-256(nombre ‖ 0x0A ‖ 0x01 ‖ clave pública)[:4]`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{Error, Hash};

/// Contenido de un checkpoint: el estado del registro en un instante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// Identificador único del registro (p. ej. `nexuscube.com.co/trust/org-123`).
    pub origin: String,
    pub size: u64,
    pub root: Hash,
}

impl Checkpoint {
    /// Texto firmado.
    #[must_use]
    pub fn body(&self) -> String {
        format!(
            "{}\n{}\n{}\n",
            self.origin,
            self.size,
            B64.encode(self.root)
        )
    }

    /// Interpreta el texto de un checkpoint.
    ///
    /// # Errors
    /// [`Error::Malformed`] si no tiene el formato esperado.
    pub fn parse_body(body: &str) -> Result<Self, Error> {
        let mut lines = body.split('\n');
        let origin = lines
            .next()
            .filter(|s| !s.is_empty())
            .ok_or(Error::Malformed("origen"))?;
        let size = lines
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or(Error::Malformed("tamaño"))?;
        let root_b = lines
            .next()
            .and_then(|s| B64.decode(s).ok())
            .ok_or(Error::Malformed("raíz"))?;
        let root: Hash = root_b.try_into().map_err(|_| Error::Malformed("raíz"))?;
        Ok(Checkpoint {
            origin: origin.to_owned(),
            size,
            root,
        })
    }
}

/// Firmante Ed25519 con nombre (registro o testigo).
pub struct NoteSigner {
    name: String,
    key: SigningKey,
}

/// Verificador de un nombre de clave concreto.
#[derive(Clone)]
pub struct NoteVerifier {
    pub name: String,
    key: VerifyingKey,
}

fn key_id(name: &str, public: &VerifyingKey) -> [u8; 4] {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update([0x0A, 0x01]);
    h.update(public.as_bytes());
    let d = h.finalize();
    [d[0], d[1], d[2], d[3]]
}

impl NoteSigner {
    /// Genera una clave nueva.
    ///
    /// # Errors
    /// [`Error::Malformed`] si el nombre no es válido; [`Error::Io`] si falla el generador aleatorio.
    pub fn generate(name: &str) -> Result<Self, Error> {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(seed.as_mut()).map_err(|e| Error::Io(e.to_string()))?;
        Self::from_seed(name, &seed)
    }

    /// Crea un firmante a partir de una semilla de 32 bytes (pruebas o clave guardada).
    ///
    /// # Errors
    /// [`Error::Malformed`] si el nombre está vacío o contiene espacios o `+`.
    pub fn from_seed(name: &str, seed: &[u8; 32]) -> Result<Self, Error> {
        if name.is_empty() || name.contains([' ', '\n', '+']) {
            return Err(Error::Malformed("nombre de clave"));
        }
        Ok(NoteSigner {
            name: name.to_owned(),
            key: SigningKey::from_bytes(seed),
        })
    }

    /// Verificador correspondiente (clave pública).
    #[must_use]
    pub fn verifier(&self) -> NoteVerifier {
        NoteVerifier {
            name: self.name.clone(),
            key: self.key.verifying_key(),
        }
    }

    /// Línea de firma `— nombre base64(id ‖ firma)` sobre `body`.
    #[must_use]
    pub fn sign_line(&self, body: &str) -> String {
        let sig = self.key.sign(body.as_bytes());
        let mut blob = key_id(&self.name, &self.key.verifying_key()).to_vec();
        blob.extend_from_slice(&sig.to_bytes());
        format!("— {} {}\n", self.name, B64.encode(blob))
    }

    /// Nota completa: cuerpo, línea en blanco y firma.
    #[must_use]
    pub fn sign(&self, cp: &Checkpoint) -> String {
        let body = cp.body();
        format!("{body}\n{}", self.sign_line(&body))
    }
}

impl NoteVerifier {
    /// Construye un verificador a partir de la clave pública (32 bytes).
    ///
    /// # Errors
    /// [`Error::Malformed`] si la clave no es válida.
    pub fn from_public(name: &str, public: &[u8; 32]) -> Result<Self, Error> {
        let key =
            VerifyingKey::from_bytes(public).map_err(|_| Error::Malformed("clave pública"))?;
        Ok(NoteVerifier {
            name: name.to_owned(),
            key,
        })
    }

    /// Clave pública.
    #[must_use]
    pub fn public(&self) -> [u8; 32] {
        self.key.to_bytes()
    }

    /// ¿Contiene `sig_lines` una firma válida de esta clave sobre `body`?
    #[must_use]
    pub fn verifies(&self, body: &str, sig_lines: &[&str]) -> bool {
        let id = key_id(&self.name, &self.key);
        sig_lines.iter().any(|line| {
            let Some(rest) = line.strip_prefix("— ") else {
                return false;
            };
            let Some((name, b64)) = rest.split_once(' ') else {
                return false;
            };
            if name != self.name {
                return false;
            }
            let Ok(blob) = B64.decode(b64.trim_end()) else {
                return false;
            };
            if blob.len() != 4 + 64 || blob[..4] != id {
                return false;
            }
            let Ok(sig) = Signature::from_slice(&blob[4..]) else {
                return false;
            };
            self.key.verify(body.as_bytes(), &sig).is_ok()
        })
    }
}

/// Separa una nota firmada en (cuerpo, líneas de firma).
///
/// # Errors
/// [`Error::Malformed`] si no hay separación entre cuerpo y firmas.
pub fn split_note(note: &str) -> Result<(&str, Vec<&str>), Error> {
    let idx = note
        .find("\n\n")
        .ok_or(Error::Malformed("nota sin firmas"))?;
    let body = &note[..=idx];
    let sigs: Vec<&str> = note[idx + 2..].lines().filter(|l| !l.is_empty()).collect();
    if sigs.is_empty() {
        return Err(Error::Malformed("nota sin firmas"));
    }
    Ok((body, sigs))
}

/// Verifica una nota firmada por `log` y devuelve su checkpoint.
///
/// # Errors
/// Formato inválido o sin firma válida del registro.
pub fn open_checkpoint(note: &str, log: &NoteVerifier) -> Result<(Checkpoint, Vec<String>), Error> {
    let (body, sigs) = split_note(note)?;
    if !log.verifies(body, &sigs) {
        return Err(Error::BadSignature);
    }
    let cp = Checkpoint::parse_body(body)?;
    Ok((cp, sigs.into_iter().map(str::to_owned).collect()))
}

/// Verifica la firma del registro y al menos `threshold` testigos distintos.
///
/// # Errors
/// [`Error::BadSignature`] o [`Error::NotEnoughWitnesses`].
pub fn verify_with_witnesses(
    note: &str,
    log: &NoteVerifier,
    witnesses: &[NoteVerifier],
    threshold: usize,
) -> Result<Checkpoint, Error> {
    let (body, sigs) = split_note(note)?;
    if !log.verifies(body, &sigs) {
        return Err(Error::BadSignature);
    }
    let validos = witnesses.iter().filter(|w| w.verifies(body, &sigs)).count();
    if validos < threshold {
        return Err(Error::NotEnoughWitnesses {
            requeridos: threshold,
            validos,
        });
    }
    Checkpoint::parse_body(body)
}
