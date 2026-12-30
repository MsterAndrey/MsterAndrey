//! # nexus-keyshare
//!
//! Reparto de la **clave de carpeta** entre los equipos autorizados, con HPKE (RFC 9180) en modo base:
//! `DHKEM(X25519, HKDF-SHA256)`, `HKDF-SHA256`, `AES-256-GCM` (suite 1).
//!
//! - Cada equipo tiene un par de claves HPKE; la privada se guarda cifrada por el TPM del equipo.
//! - La clave de carpeta (32 bytes aleatorios) se cifra **para cada equipo** autorizado. El servidor guarda y
//!   reparte esos sobres, pero no puede abrirlos.
//! - El sobre está ligado a la organización, la carpeta, el equipo destinatario y la época (`info` de HPKE): el
//!   servidor no puede mover un sobre a otra carpeta, a otro equipo ni a otra época sin que falle el descifrado.
//! - Cada época tiene un **compromiso** público de la clave: quien recibe la clave comprueba que es la misma que
//!   tienen los demás (un miembro malicioso no puede repartir claves distintas sin que se note).
//! - El campo `suite` permite migrar a un KEM híbrido postcuántico (X-Wing) cuando su especificación sea definitiva.
//!
//! **Prototipo, no auditado.** No inventa criptografía: compone HPKE, SHA-256 y AES-GCM estándar.
#![forbid(unsafe_code)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as _, OpModeR, OpModeS, Serializable};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Suite 1: DHKEM(X25519, HKDF-SHA256) + HKDF-SHA256 + AES-256-GCM.
pub const SUITE_X25519_AES256: u16 = 1;

const INFO_LABEL: &[u8] = b"NEXUS-FOLDER-KEY-v1";
const COMMIT_LABEL: &[u8] = b"NEXUS-FOLDER-KEY-COMMIT-v1";

type Kem = X25519HkdfSha256;

/// Errores del reparto de claves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Datos mal formados (longitud, base64, hex).
    Malformed(&'static str),
    /// Suite no soportada.
    UnsupportedSuite(u16),
    /// El sobre no se pudo abrir: no es para este equipo, esta carpeta o esta época, o fue alterado.
    Open,
    /// La clave recibida no coincide con el compromiso público de la época.
    Commitment,
    /// Fallo del generador aleatorio o de HPKE al cifrar.
    Seal,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Malformed(w) => write!(f, "dato mal formado: {w}"),
            Error::UnsupportedSuite(s) => write!(f, "suite de cifrado no soportada: {s}"),
            Error::Open => f.write_str("el sobre de la clave no se pudo abrir (no es para este equipo, esta carpeta o esta época, o fue alterado)"),
            Error::Commitment => f.write_str("la clave recibida no coincide con la del resto de la carpeta"),
            Error::Seal => f.write_str("no se pudo cifrar la clave"),
        }
    }
}

impl std::error::Error for Error {}

/// Clave simétrica de una carpeta para una época. Se borra de la memoria al soltarla.
#[derive(Clone)]
pub struct FolderKey(Zeroizing<[u8; 32]>);

impl FolderKey {
    /// Genera una clave aleatoria.
    ///
    /// # Panics
    /// Si falla el generador aleatorio del sistema.
    #[must_use]
    pub fn generate() -> Self {
        let mut k = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(k.as_mut()).expect("generador aleatorio del sistema");
        FolderKey(k)
    }

    /// Bytes de la clave (para usarla como KEK de la carpeta).
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Compromiso público (hex) de la clave para una carpeta y época. No revela la clave.
    #[must_use]
    pub fn commitment(&self, folder: &str, epoch: u64) -> String {
        let mut h = Sha256::new();
        h.update(COMMIT_LABEL);
        h.update((folder.len() as u32).to_be_bytes());
        h.update(folder.as_bytes());
        h.update(epoch.to_be_bytes());
        h.update(self.0.as_ref());
        hex::encode(h.finalize())
    }
}

impl core::fmt::Debug for FolderKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("FolderKey(…)")
    }
}

/// Par de claves HPKE de un equipo.
pub struct DeviceKeyPair {
    sk: <Kem as hpke::Kem>::PrivateKey,
    pk: <Kem as hpke::Kem>::PublicKey,
}

impl DeviceKeyPair {
    /// Genera un par nuevo.
    #[must_use]
    pub fn generate() -> Self {
        let (sk, pk) = Kem::gen_keypair();
        DeviceKeyPair { sk, pk }
    }

    /// Reconstruye el par a partir de la clave privada guardada (descifrada por el TPM).
    ///
    /// # Errors
    /// Si los bytes no son una clave X25519 válida.
    pub fn from_private(bytes: &[u8]) -> Result<Self, Error> {
        let sk = <Kem as hpke::Kem>::PrivateKey::from_bytes(bytes)
            .map_err(|_| Error::Malformed("clave privada del equipo"))?;
        let pk = <Kem as hpke::Kem>::sk_to_pk(&sk);
        Ok(DeviceKeyPair { sk, pk })
    }

    /// Clave privada para guardarla cifrada con el TPM. Se borra de la memoria al soltarla.
    #[must_use]
    pub fn private_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.sk.to_bytes().to_vec())
    }

    /// Clave pública (32 bytes).
    #[must_use]
    pub fn public(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out.copy_from_slice(&self.pk.to_bytes());
        out
    }

    /// Clave pública en hex (como la registra el servidor).
    #[must_use]
    pub fn public_hex(&self) -> String {
        hex::encode(self.public())
    }
}

/// Huella legible de una clave pública para compararla por otro canal: `ab12 cd34 …` (16 bytes de SHA-256).
#[must_use]
pub fn fingerprint(public: &[u8]) -> String {
    let h = Sha256::digest(public);
    h[..16]
        .chunks(2)
        .map(hex::encode)
        .collect::<Vec<_>>()
        .join(" ")
}

/// ¿Es una clave pública HPKE válida (hex de 32 bytes, X25519)?
#[must_use]
pub fn valid_public_hex(s: &str) -> bool {
    hex::decode(s)
        .ok()
        .is_some_and(|b| b.len() == 32 && <Kem as hpke::Kem>::PublicKey::from_bytes(&b).is_ok())
}

/// A quién y para qué es un sobre.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub org: &'a str,
    pub folder: &'a str,
    pub device: &'a str,
    pub epoch: u64,
}

impl Context<'_> {
    fn info(&self) -> Vec<u8> {
        let mut v = INFO_LABEL.to_vec();
        for f in [self.org, self.folder, self.device] {
            v.extend_from_slice(&(f.len() as u32).to_be_bytes());
            v.extend_from_slice(f.as_bytes());
        }
        v.extend_from_slice(&self.epoch.to_be_bytes());
        v
    }
}

/// Sobre con la clave de carpeta cifrada para un equipo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrapped {
    pub suite: u16,
    pub epoca: u64,
    /// Clave encapsulada de HPKE (base64).
    pub enc: String,
    /// Clave de carpeta cifrada (base64).
    pub ct: String,
    /// Compromiso público de la clave de la época (hex).
    pub compromiso: String,
}

/// Cifra la clave de carpeta para el equipo destinatario.
///
/// # Errors
/// Clave pública inválida o fallo al cifrar.
pub fn wrap(
    key: &FolderKey,
    recipient_public_hex: &str,
    ctx: &Context<'_>,
) -> Result<Wrapped, Error> {
    let pkb = hex::decode(recipient_public_hex)
        .map_err(|_| Error::Malformed("clave pública del destinatario"))?;
    let pk = <Kem as hpke::Kem>::PublicKey::from_bytes(&pkb)
        .map_err(|_| Error::Malformed("clave pública del destinatario"))?;
    let (enc, ct) = hpke::single_shot_seal::<AesGcm256, HkdfSha256, Kem>(
        &OpModeS::Base,
        &pk,
        &ctx.info(),
        key.as_bytes(),
        b"",
    )
    .map_err(|_| Error::Seal)?;
    Ok(Wrapped {
        suite: SUITE_X25519_AES256,
        epoca: ctx.epoch,
        enc: B64.encode(enc.to_bytes()),
        ct: B64.encode(ct),
        compromiso: key.commitment(ctx.folder, ctx.epoch),
    })
}

/// Abre un sobre con la clave del equipo y comprueba el compromiso público de la época.
///
/// # Errors
/// Suite desconocida, sobre de otro contexto o alterado, o clave distinta de la comprometida.
pub fn unwrap(
    w: &Wrapped,
    me: &DeviceKeyPair,
    ctx: &Context<'_>,
    expected_commitment: &str,
) -> Result<FolderKey, Error> {
    if w.suite != SUITE_X25519_AES256 {
        return Err(Error::UnsupportedSuite(w.suite));
    }
    if w.epoca != ctx.epoch {
        return Err(Error::Open);
    }
    let enc_b = B64.decode(&w.enc).map_err(|_| Error::Malformed("enc"))?;
    let enc =
        <Kem as hpke::Kem>::EncappedKey::from_bytes(&enc_b).map_err(|_| Error::Malformed("enc"))?;
    let ct = B64.decode(&w.ct).map_err(|_| Error::Malformed("ct"))?;
    let pt = Zeroizing::new(
        hpke::single_shot_open::<AesGcm256, HkdfSha256, Kem>(
            &OpModeR::Base,
            &me.sk,
            &enc,
            &ctx.info(),
            &ct,
            b"",
        )
        .map_err(|_| Error::Open)?,
    );
    let bytes: [u8; 32] = pt.as_slice().try_into().map_err(|_| Error::Open)?;
    let key = FolderKey(Zeroizing::new(bytes));
    // Comparación de valores públicos: no necesita tiempo constante.
    if key.commitment(ctx.folder, ctx.epoch) != expected_commitment
        || w.compromiso != expected_commitment
    {
        return Err(Error::Commitment);
    }
    Ok(key)
}
