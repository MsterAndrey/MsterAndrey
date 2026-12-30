//! Registro de transparencia de sólo anexado, persistido en un archivo (una entrada en base64 por línea).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;

use crate::merkle::{consistency_proof, inclusion_proof, leaf_hash, root};
use crate::note::{Checkpoint, NoteSigner};
use crate::{Error, Hash};

/// Registro de transparencia.
pub struct TransparencyLog {
    origin: String,
    path: Option<PathBuf>,
    entries: Vec<Vec<u8>>,
    leaves: Vec<Hash>,
}

impl TransparencyLog {
    /// Registro sólo en memoria.
    #[must_use]
    pub fn in_memory(origin: &str) -> Self {
        TransparencyLog {
            origin: origin.to_owned(),
            path: None,
            entries: Vec::new(),
            leaves: Vec::new(),
        }
    }

    /// Abre (o crea) un registro persistido en `path`.
    ///
    /// # Errors
    /// [`Error::Io`] o [`Error::Corrupt`].
    pub fn open(origin: &str, path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref().to_path_buf();
        let mut log = TransparencyLog {
            origin: origin.to_owned(),
            path: Some(path.clone()),
            entries: Vec::new(),
            leaves: Vec::new(),
        };
        match fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines() {
                    let data = B64.decode(line).map_err(|_| Error::Corrupt)?;
                    log.leaves.push(leaf_hash(&data));
                    log.entries.push(data);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Io(e.to_string())),
        }
        Ok(log)
    }

    /// Origen (identificador del registro).
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Número de entradas.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.leaves.len() as u64
    }

    /// Añade una entrada y devuelve su índice (el «recibo»).
    ///
    /// # Errors
    /// [`Error::Io`] si falla la escritura.
    pub fn append(&mut self, data: &[u8]) -> Result<u64, Error> {
        if let Some(p) = &self.path {
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .map_err(|e| Error::Io(e.to_string()))?;
            f.write_all(format!("{}\n", B64.encode(data)).as_bytes())
                .map_err(|e| Error::Io(e.to_string()))?;
            f.sync_all().map_err(|e| Error::Io(e.to_string()))?;
        }
        self.leaves.push(leaf_hash(data));
        self.entries.push(data.to_vec());
        Ok(self.size() - 1)
    }

    /// Entrada por índice.
    #[must_use]
    pub fn entry(&self, index: u64) -> Option<&[u8]> {
        self.entries
            .get(usize::try_from(index).ok()?)
            .map(Vec::as_slice)
    }

    /// Raíz del árbol de tamaño `size` (por defecto, el actual).
    ///
    /// # Errors
    /// [`Error::OutOfRange`] si `size` supera el tamaño actual.
    pub fn root_at(&self, size: u64) -> Result<Hash, Error> {
        let n = usize::try_from(size).map_err(|_| Error::OutOfRange)?;
        if n > self.leaves.len() {
            return Err(Error::OutOfRange);
        }
        Ok(root(&self.leaves[..n]))
    }

    /// Checkpoint actual firmado por `signer`.
    ///
    /// # Errors
    /// No debería fallar salvo estado inconsistente.
    pub fn checkpoint(&self, signer: &NoteSigner) -> Result<String, Error> {
        let cp = Checkpoint {
            origin: self.origin.clone(),
            size: self.size(),
            root: self.root_at(self.size())?,
        };
        Ok(signer.sign(&cp))
    }

    /// Prueba de inclusión de `index` en el árbol de tamaño `size`.
    ///
    /// # Errors
    /// [`Error::OutOfRange`].
    pub fn prove_inclusion(&self, index: u64, size: u64) -> Result<Vec<Hash>, Error> {
        let n = usize::try_from(size).map_err(|_| Error::OutOfRange)?;
        if n > self.leaves.len() {
            return Err(Error::OutOfRange);
        }
        inclusion_proof(
            usize::try_from(index).map_err(|_| Error::OutOfRange)?,
            &self.leaves[..n],
        )
    }

    /// Prueba de consistencia entre los tamaños `old` y `new`.
    ///
    /// # Errors
    /// [`Error::OutOfRange`].
    pub fn prove_consistency(&self, old: u64, new: u64) -> Result<Vec<Hash>, Error> {
        let n = usize::try_from(new).map_err(|_| Error::OutOfRange)?;
        if n > self.leaves.len() {
            return Err(Error::OutOfRange);
        }
        consistency_proof(
            usize::try_from(old).map_err(|_| Error::OutOfRange)?,
            &self.leaves[..n],
        )
    }
}
