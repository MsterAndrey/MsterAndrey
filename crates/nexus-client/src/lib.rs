//! # nexus-client
//!
//! Cliente de NEXUS Server para la aplicación de escritorio:
//! - Firma cada petición con la llave del equipo mediante [`DeviceSigner`] (en Windows, la llave vive en el TPM).
//! - [`TrustMonitor`]: recuerda el último checkpoint de NEXUS TRUST y exige una prueba de consistencia para aceptar
//!   el siguiente. El propio equipo actúa como testigo: detecta rollback, reescrituras y vistas divididas.
//!
//! **Prototipo, no auditado.** En producción, la URL del servidor debe ser `https://`.
#![forbid(unsafe_code)]

pub mod desktop;
pub mod keys;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use nexus_trust::Hash;
use nexus_trust::merkle::{verify_consistency, verify_inclusion};
use nexus_trust::note::{Checkpoint, NoteVerifier, open_checkpoint};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Firma de peticiones con la llave del equipo (ECDSA P-256, firma r‖s de 64 bytes sobre SHA-256).
pub trait DeviceSigner: Send + Sync {
    /// Clave pública SEC1 sin comprimir (65 bytes).
    fn public_key_sec1(&self) -> Vec<u8>;
    /// Firma `message` (la implementación aplica SHA-256).
    ///
    /// # Errors
    /// Si la llave no está disponible o la firma falla.
    fn sign(&self, message: &[u8]) -> Result<[u8; 64], String>;
}

/// Llave de software. **Sólo para desarrollo y pruebas**: en Windows se usa la llave del TPM (`nexus-tpm`).
pub struct SoftwareSigner(p256::ecdsa::SigningKey);

impl SoftwareSigner {
    /// Genera una llave aleatoria.
    ///
    /// # Panics
    /// Si falla el generador aleatorio del sistema.
    #[must_use]
    pub fn generate() -> Self {
        loop {
            let mut b = [0u8; 32];
            getrandom::getrandom(&mut b).expect("generador aleatorio del sistema");
            if let Ok(k) = p256::ecdsa::SigningKey::from_bytes(&b.into()) {
                return SoftwareSigner(k);
            }
        }
    }
}

impl DeviceSigner for SoftwareSigner {
    fn public_key_sec1(&self) -> Vec<u8> {
        self.0
            .verifying_key()
            .to_encoded_point(false)
            .as_bytes()
            .to_vec()
    }
    fn sign(&self, message: &[u8]) -> Result<[u8; 64], String> {
        use p256::ecdsa::signature::Signer;
        let sig: p256::ecdsa::Signature = self.0.sign(message);
        Ok(sig.to_bytes().into())
    }
}

/// Error del cliente: código HTTP (0 si no hubo respuesta) y mensaje para mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    pub status: u16,
    pub message: String,
}

impl core::fmt::Display for ClientError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ClientError {}

pub(crate) fn err(status: u16, message: impl Into<String>) -> ClientError {
    ClientError {
        status,
        message: message.into(),
    }
}

/// Texto canónico firmado (debe coincidir con `nexus_server::auth::canonical`; lo comprueban las pruebas).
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

/// Cliente de NEXUS Server.
pub struct Client {
    base: String,
    device_id: Option<String>,
    signer: Box<dyn DeviceSigner>,
    agent: ureq::Agent,
}

impl Client {
    /// Crea un cliente. `device_id` es `None` hasta registrar el equipo.
    #[must_use]
    pub fn new(base_url: &str, device_id: Option<String>, signer: Box<dyn DeviceSigner>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        Client {
            base: base_url.trim_end_matches('/').to_owned(),
            device_id,
            signer,
            agent,
        }
    }

    /// Identificador del equipo registrado.
    #[must_use]
    pub fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    fn handle(r: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, ClientError> {
        match r {
            Ok(resp) => Ok(resp),
            Err(ureq::Error::Status(code, resp)) => {
                let msg = resp
                    .into_json::<Value>()
                    .ok()
                    .and_then(|v| v["error"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| format!("error del servidor ({code})"));
                Err(err(code, msg))
            }
            Err(e) => Err(err(0, format!("no se pudo contactar con el servidor: {e}"))),
        }
    }

    pub(crate) fn signed(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> Result<ureq::Response, ClientError> {
        let device = self
            .device_id
            .as_deref()
            .ok_or_else(|| err(0, "este equipo aún no está registrado en el servidor"))?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut raw = [0u8; 16];
        getrandom::getrandom(&mut raw).map_err(|e| err(0, e.to_string()))?;
        let nonce = hex::encode(raw);
        let sig = self
            .signer
            .sign(canonical(method, path, ts, &nonce, body).as_bytes())
            .map_err(|e| err(0, e))?;
        let req = self
            .agent
            .request(method, &format!("{}{path}", self.base))
            .set("x-nexus-device", device)
            .set("x-nexus-timestamp", &ts.to_string())
            .set("x-nexus-nonce", &nonce)
            .set("x-nexus-signature", &B64.encode(sig))
            .set("content-type", "application/json");
        Self::handle(if body.is_empty() {
            req.call()
        } else {
            req.send_bytes(body)
        })
    }

    fn json(&self, method: &str, path: &str, body: &Value) -> Result<Value, ClientError> {
        let b = if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(body).map_err(|e| err(0, e.to_string()))?
        };
        self.signed(method, path, &b)?
            .into_json()
            .map_err(|e| err(0, format!("respuesta inválida: {e}")))
    }

    /// GET firmado.
    ///
    /// # Errors
    /// Error HTTP o de red.
    pub fn get(&self, path: &str) -> Result<Value, ClientError> {
        self.json("GET", path, &Value::Null)
    }

    /// POST firmado con cuerpo JSON.
    ///
    /// # Errors
    /// Error HTTP o de red.
    pub fn post(&self, path: &str, body: &Value) -> Result<Value, ClientError> {
        self.json("POST", path, body)
    }

    /// DELETE firmado.
    ///
    /// # Errors
    /// Error HTTP o de red.
    pub fn delete(&self, path: &str) -> Result<Value, ClientError> {
        self.json("DELETE", path, &Value::Null)
    }

    /// Registra este equipo con el código de invitación. Guarda y devuelve su identificador.
    ///
    /// # Errors
    /// Código inválido o error de red.
    pub fn enroll(&mut self, codigo: &str, equipo: &str) -> Result<String, ClientError> {
        let body = json!({ "codigo": codigo, "equipo": equipo, "public_key": hex::encode(self.signer.public_key_sec1()) });
        let v: Value = Self::handle(
            self.agent
                .post(&format!("{}/v1/enroll", self.base))
                .send_json(body),
        )?
        .into_json()
        .map_err(|e| err(0, e.to_string()))?;
        let id = v["device_id"]
            .as_str()
            .ok_or_else(|| err(0, "respuesta sin identificador de equipo"))?
            .to_owned();
        self.device_id = Some(id.clone());
        Ok(id)
    }

    /// Sube una versión cifrada (inmutable).
    ///
    /// # Errors
    /// No miembro, versión existente o error de red.
    pub fn put_blob(
        &self,
        folder: &str,
        object: &str,
        version: u64,
        bytes: &[u8],
    ) -> Result<Value, ClientError> {
        self.signed(
            "PUT",
            &format!("/v1/blobs/{folder}/{object}/{version}"),
            bytes,
        )?
        .into_json()
        .map_err(|e| err(0, e.to_string()))
    }

    /// Descarga una versión cifrada.
    ///
    /// # Errors
    /// No miembro, inexistente o error de red.
    pub fn get_blob(
        &self,
        folder: &str,
        object: &str,
        version: u64,
    ) -> Result<Vec<u8>, ClientError> {
        let resp = self.signed(
            "GET",
            &format!("/v1/blobs/{folder}/{object}/{version}"),
            &[],
        )?;
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut resp.into_reader(), &mut out)
            .map_err(|e| err(0, e.to_string()))?;
        Ok(out)
    }

    fn public(&self, path: &str) -> Result<ureq::Response, ClientError> {
        Self::handle(self.agent.get(&format!("{}{path}", self.base)).call())
    }

    /// Clave pública de checkpoints que anuncia el servidor (para fijarla la primera vez).
    ///
    /// # Errors
    /// Error de red o respuesta inválida.
    pub fn trust_key(&self) -> Result<NoteVerifier, ClientError> {
        let v: Value = self
            .public("/v1/trust/key")?
            .into_json()
            .map_err(|e| err(0, e.to_string()))?;
        let pk: [u8; 32] = hex::decode(v["public_key"].as_str().unwrap_or_default())
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| err(0, "clave de TRUST inválida"))?;
        NoteVerifier::from_public(v["nombre"].as_str().unwrap_or_default(), &pk)
            .map_err(|e| err(0, e.to_string()))
    }

    /// Checkpoint actual (texto firmado).
    ///
    /// # Errors
    /// Error de red.
    pub fn checkpoint_note(&self) -> Result<String, ClientError> {
        self.public("/v1/trust/checkpoint")?
            .into_string()
            .map_err(|e| err(0, e.to_string()))
    }

    fn hashes(v: &Value) -> Result<Vec<Hash>, ClientError> {
        v["proof"]
            .as_array()
            .ok_or_else(|| err(0, "prueba ausente"))?
            .iter()
            .map(|h| {
                B64.decode(h.as_str().unwrap_or_default())
                    .ok()
                    .and_then(|b| b.try_into().ok())
                    .ok_or_else(|| err(0, "hash inválido"))
            })
            .collect()
    }

    /// Prueba de consistencia entre dos tamaños.
    ///
    /// # Errors
    /// Error de red o prueba mal formada.
    pub fn consistency(&self, old: u64, new: u64) -> Result<Vec<Hash>, ClientError> {
        let v: Value = self
            .public(&format!("/v1/trust/consistency?old={old}&new={new}"))?
            .into_json()
            .map_err(|e| err(0, e.to_string()))?;
        Self::hashes(&v)
    }

    /// Comprueba que un recibo (índice) está incluido en el checkpoint dado.
    ///
    /// # Errors
    /// Si la prueba no verifica o hay error de red.
    pub fn verify_receipt(&self, receipt: u64, cp: &Checkpoint) -> Result<(), ClientError> {
        let v: Value = self
            .public(&format!(
                "/v1/trust/inclusion?index={receipt}&size={}",
                cp.size
            ))?
            .into_json()
            .map_err(|e| err(0, e.to_string()))?;
        let leaf: Hash = B64
            .decode(v["leaf_hash"].as_str().unwrap_or_default())
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| err(0, "hoja inválida"))?;
        verify_inclusion(&leaf, receipt, cp.size, &Self::hashes(&v)?, &cp.root)
            .map_err(|e| err(0, format!("el recibo no está en el registro: {e}")))
    }
}

/// El equipo como testigo de NEXUS TRUST: acepta un checkpoint nuevo sólo si es consistente con el último visto.
#[derive(Clone)]
pub struct TrustMonitor {
    key: NoteVerifier,
    last: Option<Checkpoint>,
}

/// Resultado de una comprobación del registro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustStatus {
    /// Primer checkpoint visto (se fija como referencia).
    Inicial(u64),
    /// El registro creció de forma consistente.
    Consistente { antes: u64, ahora: u64 },
}

impl TrustMonitor {
    /// Crea un monitor con la clave fijada del servidor y, opcionalmente, el último checkpoint guardado.
    #[must_use]
    pub fn new(key: NoteVerifier, last: Option<Checkpoint>) -> Self {
        TrustMonitor { key, last }
    }

    /// Último checkpoint aceptado (para guardarlo en disco).
    #[must_use]
    pub fn last(&self) -> Option<&Checkpoint> {
        self.last.as_ref()
    }

    /// Verifica un checkpoint firmado con la prueba de consistencia que se obtenga con `fetch_proof(antes, ahora)`.
    ///
    /// # Errors
    /// Firma inválida, otro origen, rollback, vista dividida o reescritura.
    pub fn check(
        &mut self,
        note: &str,
        fetch_proof: impl FnOnce(u64, u64) -> Result<Vec<Hash>, ClientError>,
    ) -> Result<TrustStatus, ClientError> {
        let (cp, _) = open_checkpoint(note, &self.key)
            .map_err(|e| err(0, format!("checkpoint con firma inválida: {e}")))?;
        let status = match &self.last {
            None => TrustStatus::Inicial(cp.size),
            Some(prev) => {
                if prev.origin != cp.origin {
                    return Err(err(0, "el servidor cambió de registro (origen distinto)"));
                }
                if cp.size < prev.size {
                    return Err(err(
                        0,
                        format!(
                            "ALERTA: el registro retrocedió de {} a {} entradas",
                            prev.size, cp.size
                        ),
                    ));
                }
                if cp.size == prev.size {
                    if cp.root != prev.root {
                        return Err(err(
                            0,
                            "ALERTA: mismo tamaño con contenido distinto (vista dividida)",
                        ));
                    }
                } else {
                    let proof = fetch_proof(prev.size, cp.size)?;
                    verify_consistency(prev.size, cp.size, &proof, &prev.root, &cp.root)
                        .map_err(|_| err(0, "ALERTA: el registro no es consistente con el anterior (posible reescritura)"))?;
                }
                TrustStatus::Consistente {
                    antes: prev.size,
                    ahora: cp.size,
                }
            }
        };
        self.last = Some(cp);
        Ok(status)
    }
}
