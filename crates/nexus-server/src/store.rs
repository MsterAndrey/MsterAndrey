//! Persistencia: estado de la organización, copias cifradas inmutables y registro NEXUS TRUST.
//!
//! Escritura previa (write-ahead): cada cambio se calcula sobre una copia del estado, su evento se añade al
//! registro TRUST y sólo entonces se guarda y se aplica. Si el registro no se puede escribir, el cambio no ocurre.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use nexus_trust::log::TransparencyLog;
use nexus_trust::note::NoteSigner;
use serde::{Deserialize, Serialize};

use crate::org::{Event, Org, OrgError};

#[derive(Debug)]
pub enum StoreError {
    Org(OrgError),
    Io(String),
    Corrupt(&'static str),
    Exists,
    NotFound,
}

impl From<OrgError> for StoreError {
    fn from(e: OrgError) -> Self {
        StoreError::Org(e)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e.to_string())
    }
}

impl From<nexus_trust::Error> for StoreError {
    fn from(e: nexus_trust::Error) -> Self {
        StoreError::Io(e.to_string())
    }
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    origin: String,
    audit_size: u64,
    org: Org,
}

/// Almacén del servidor.
pub struct Store {
    dir: PathBuf,
    pub org: Org,
    pub log: TransparencyLog,
    pub signer: NoteSigner,
    origin: String,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(tmp, path)?;
    Ok(())
}

fn write_new_private(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

/// Nombre de clave de los checkpoints de este servidor.
fn key_name(origin: &str) -> String {
    origin.replace([' ', '+'], "-")
}

impl Store {
    /// Inicializa un servidor nuevo en `dir` (debe no existir o estar vacío).
    ///
    /// # Errors
    /// Si ya hay un servidor en `dir` o falla la escritura.
    pub fn init(dir: impl AsRef<Path>, origin: &str, org: Org) -> Result<Self, StoreError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(dir.join("blobs"))?;
        if dir.join("state.json").exists() {
            return Err(StoreError::Exists);
        }
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| StoreError::Io(e.to_string()))?;
        // DESARROLLO: la clave de firma de checkpoints en archivo. Producción: HSM con quórum (docs/02).
        write_new_private(
            &dir.join("trust-signing-key.dev"),
            hex::encode(seed).as_bytes(),
        )?;
        let signer = NoteSigner::from_seed(&key_name(origin), &seed)?;
        let log = TransparencyLog::open(origin, dir.join("trust.log"))?;
        let mut s = Store {
            dir,
            org,
            log,
            signer,
            origin: origin.to_owned(),
        };
        let admin = s.org.people.keys().next().cloned().unwrap_or_default();
        let boot = Event {
            ts: 0,
            actor: admin,
            que: format!("Creó la organización «{}»", s.org.nombre),
            objeto: None,
        };
        s.log
            .append(&serde_json::to_vec(&boot).map_err(|e| StoreError::Io(e.to_string()))?)?;
        s.save()?;
        Ok(s)
    }

    /// Abre un servidor existente y comprueba que el registro no fue recortado.
    ///
    /// # Errors
    /// Si falta, está dañado o el registro tiene menos entradas que las anotadas en el estado.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, StoreError> {
        let dir = dir.as_ref().to_path_buf();
        let st: StateFile = serde_json::from_slice(&fs::read(dir.join("state.json"))?)
            .map_err(|_| StoreError::Corrupt("state.json"))?;
        let seed_hex = fs::read_to_string(dir.join("trust-signing-key.dev"))?;
        let seed: [u8; 32] = hex::decode(seed_hex.trim())
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or(StoreError::Corrupt("clave de firma"))?;
        let signer = NoteSigner::from_seed(&key_name(&st.origin), &seed)?;
        let log = TransparencyLog::open(&st.origin, dir.join("trust.log"))?;
        if log.size() < st.audit_size {
            return Err(StoreError::Corrupt(
                "el registro TRUST tiene menos entradas de las esperadas (posible recorte)",
            ));
        }
        Ok(Store {
            dir,
            org: st.org,
            log,
            signer,
            origin: st.origin,
        })
    }

    fn save(&self) -> Result<(), StoreError> {
        let st = StateFile {
            origin: self.origin.clone(),
            audit_size: self.log.size(),
            org: self.org.clone(),
        };
        write_atomic(
            &self.dir.join("state.json"),
            &serde_json::to_vec_pretty(&st).map_err(|e| StoreError::Io(e.to_string()))?,
        )
    }

    /// Aplica un cambio con escritura previa en TRUST. Devuelve el resultado y el recibo (índice en el registro).
    ///
    /// # Errors
    /// Error de reglas (sin cambios) o de escritura.
    pub fn commit<T>(
        &mut self,
        f: impl FnOnce(&mut Org) -> Result<(T, Event), OrgError>,
    ) -> Result<(T, u64), StoreError> {
        let mut next = self.org.clone();
        let (out, event) = f(&mut next)?;
        let receipt = self
            .log
            .append(&serde_json::to_vec(&event).map_err(|e| StoreError::Io(e.to_string()))?)?;
        let prev = std::mem::replace(&mut self.org, next);
        if let Err(e) = self.save() {
            self.org = prev;
            return Err(e);
        }
        Ok((out, receipt))
    }

    fn blob_path(&self, folder: &str, object: &str, version: u64) -> Result<PathBuf, StoreError> {
        let ok = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        if !ok(folder) || !ok(object) {
            return Err(StoreError::Corrupt("identificador inválido"));
        }
        Ok(self
            .dir
            .join("blobs")
            .join(folder)
            .join(object)
            .join(format!("v{version}")))
    }

    /// Guarda una copia cifrada (inmutable: falla si ya existe esa versión).
    ///
    /// # Errors
    /// [`StoreError::Exists`] si la versión ya existe.
    pub fn put_blob(
        &self,
        folder: &str,
        object: &str,
        version: u64,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        let p = self.blob_path(folder, object, version)?;
        if let Some(d) = p.parent() {
            fs::create_dir_all(d)?;
        }
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                f.write_all(bytes)?;
                f.sync_all()?;
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(StoreError::Exists),
            Err(e) => Err(e.into()),
        }
    }

    /// Lee una copia cifrada.
    ///
    /// # Errors
    /// [`StoreError::NotFound`] si no existe.
    pub fn get_blob(
        &self,
        folder: &str,
        object: &str,
        version: u64,
    ) -> Result<Vec<u8>, StoreError> {
        fs::read(self.blob_path(folder, object, version)?).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                StoreError::NotFound
            } else {
                e.into()
            }
        })
    }
}
