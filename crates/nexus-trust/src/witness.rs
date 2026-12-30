//! Testigo de NEXUS TRUST.
//!
//! Recuerda el último checkpoint de cada registro. Sólo co-firma uno nuevo si:
//! 1. está firmado por la clave conocida del registro;
//! 2. no es más antiguo que el último visto (rollback);
//! 3. si tiene el mismo tamaño, tiene la misma raíz (vista dividida);
//! 4. si es mayor, una prueba de consistencia demuestra que extiende al anterior (nada se reescribió).
//!
//! Basta con un testigo honesto, que también puede ser el propio cliente, para que una manipulación del
//! operador quede en evidencia.

use std::collections::HashMap;

use crate::merkle::verify_consistency;
use crate::note::{Checkpoint, NoteSigner, NoteVerifier, open_checkpoint};
use crate::{Error, Hash};

/// Testigo con su clave y su memoria del último checkpoint por registro.
pub struct Witness {
    signer: NoteSigner,
    logs: HashMap<String, NoteVerifier>,
    seen: HashMap<String, (u64, Hash)>,
}

impl Witness {
    /// Crea un testigo con su firmante.
    #[must_use]
    pub fn new(signer: NoteSigner) -> Self {
        Witness {
            signer,
            logs: HashMap::new(),
            seen: HashMap::new(),
        }
    }

    /// Registra la clave pública de un registro que este testigo vigila.
    pub fn watch(&mut self, origin: &str, log: NoteVerifier) {
        self.logs.insert(origin.to_owned(), log);
    }

    /// Verificador público del testigo.
    #[must_use]
    pub fn verifier(&self) -> NoteVerifier {
        self.signer.verifier()
    }

    /// Último estado visto de un registro.
    #[must_use]
    pub fn last_seen(&self, origin: &str) -> Option<(u64, Hash)> {
        self.seen.get(origin).copied()
    }

    /// Comprueba el checkpoint y, si es consistente, devuelve la nota con la co-firma añadida.
    ///
    /// # Errors
    /// Firma inválida, registro no vigilado, rollback, vista dividida o prueba de consistencia inválida.
    pub fn cosign(&mut self, note: &str, consistency: &[Hash]) -> Result<String, Error> {
        let body_end = note.find("\n\n").ok_or(Error::Malformed("nota"))?;
        let origin = note[..body_end]
            .lines()
            .next()
            .ok_or(Error::Malformed("origen"))?;
        let log = self.logs.get(origin).ok_or(Error::BadSignature)?;
        let (cp, _) = open_checkpoint(note, log)?;
        self.check(&cp, consistency)?;
        self.seen.insert(cp.origin.clone(), (cp.size, cp.root));
        Ok(format!("{note}{}", self.signer.sign_line(&cp.body())))
    }

    fn check(&self, cp: &Checkpoint, consistency: &[Hash]) -> Result<(), Error> {
        let Some(&(size, root)) = self.seen.get(&cp.origin) else {
            return Ok(());
        };
        if cp.size < size {
            return Err(Error::Rollback {
                visto: size,
                recibido: cp.size,
            });
        }
        if cp.size == size {
            return if cp.root == root {
                Ok(())
            } else {
                Err(Error::SplitView)
            };
        }
        verify_consistency(size, cp.size, consistency, &root, &cp.root)
    }
}
