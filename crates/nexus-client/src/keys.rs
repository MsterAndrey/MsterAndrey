//! Claves de carpeta compartidas entre equipos (HPKE, `nexus-keyshare`). El servidor sólo ve sobres cifrados.

use nexus_keyshare::{Context, DeviceKeyPair, FolderKey, Wrapped, unwrap, wrap};
use serde_json::{Value, json};

use crate::{Client, ClientError, err};

fn sobre(v: &Value) -> Result<Wrapped, ClientError> {
    serde_json::from_value(v.clone()).map_err(|e| err(0, format!("sobre mal formado: {e}")))
}

impl Client {
    /// Registra la clave pública HPKE de este equipo. Devuelve su huella para compararla por otro canal.
    ///
    /// # Errors
    /// Ya registrada o error de red.
    pub fn register_hpke(&self, kp: &DeviceKeyPair) -> Result<String, ClientError> {
        let r = self.post(
            "/v1/devices/me/hpke",
            &json!({ "public_key": kp.public_hex() }),
        )?;
        Ok(r["huella"].as_str().unwrap_or_default().to_owned())
    }

    /// Estado de las claves de una carpeta para este equipo.
    ///
    /// # Errors
    /// No miembro o error de red.
    pub fn folder_keys(&self, folder: &str) -> Result<Value, ClientError> {
        self.get(&format!("/v1/folders/{folder}/keys"))
    }

    fn me(&self) -> Result<String, ClientError> {
        self.device_id()
            .map(str::to_owned)
            .ok_or_else(|| err(0, "este equipo aún no está registrado"))
    }

    /// Abre la clave de una época concreta con el sobre de este equipo.
    ///
    /// # Errors
    /// Sin sobre para esa época, sobre de otro contexto o clave distinta de la comprometida.
    pub fn folder_key_at(
        &self,
        folder: &str,
        kp: &DeviceKeyPair,
        epoch: u64,
    ) -> Result<FolderKey, ClientError> {
        let v = self.folder_keys(folder)?;
        self.open_from(&v, folder, kp, epoch)
    }

    fn open_from(
        &self,
        v: &Value,
        folder: &str,
        kp: &DeviceKeyPair,
        epoch: u64,
    ) -> Result<FolderKey, ClientError> {
        let me = self.me()?;
        let org = v["org"].as_str().unwrap_or_default();
        let compromiso = v["compromisos"][epoch.to_string()]
            .as_str()
            .ok_or_else(|| {
                err(
                    0,
                    format!("la carpeta no tiene clave para la época {epoch}"),
                )
            })?;
        let w = v["mios"]
            .as_array()
            .and_then(|l| l.iter().find(|s| s["epoca"].as_u64() == Some(epoch)))
            .ok_or_else(|| err(0, "este equipo todavía no tiene la clave: otro miembro debe conectarse para entregársela"))?;
        let ctx = Context {
            org,
            folder,
            device: &me,
            epoch,
        };
        unwrap(&sobre(w)?, kp, &ctx, compromiso).map_err(|e| err(0, e.to_string()))
    }

    fn deliver(&self, v: &Value, folder: &str, key: &FolderKey) -> Result<usize, ClientError> {
        let org = v["org"].as_str().unwrap_or_default();
        let epoch = v["epoca"].as_u64().unwrap_or_default();
        let mut n = 0;
        for p in v["pendientes"].as_array().into_iter().flatten() {
            let device = p["device_id"].as_str().unwrap_or_default();
            let ctx = Context {
                org,
                folder,
                device,
                epoch,
            };
            let w = wrap(key, p["hpke_key"].as_str().unwrap_or_default(), &ctx)
                .map_err(|e| err(0, e.to_string()))?;
            match self.signed(
                "PUT",
                &format!("/v1/folders/{folder}/keys/{device}"),
                &serde_json::to_vec(&w).map_err(|e| err(0, e.to_string()))?,
            ) {
                Ok(_) => n += 1,
                // Otro miembro ya se lo entregó entretanto.
                Err(e) if e.status == 409 && e.message.contains("ya tiene la clave") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }

    /// Clave de la época actual. Si la época todavía no tiene clave (carpeta nueva o tras retirar un acceso),
    /// la genera este equipo y la entrega a todos los equipos de los miembros, incluido él mismo.
    ///
    /// # Errors
    /// Sin sobre para este equipo todavía, o error de red o de cifrado.
    pub fn folder_key(
        &self,
        folder: &str,
        kp: &DeviceKeyPair,
    ) -> Result<(u64, FolderKey), ClientError> {
        let v = self.folder_keys(folder)?;
        let epoch = v["epoca"].as_u64().unwrap_or_default();
        if v["compromiso"].is_null() {
            let key = FolderKey::generate();
            match self.deliver(&v, folder, &key) {
                Ok(_) => {}
                // Otro miembro generó la clave de esta época al mismo tiempo: se usa la suya.
                Err(e) if e.status == 409 => {
                    return Ok((epoch, self.folder_key_at(folder, kp, epoch)?));
                }
                Err(e) => return Err(e),
            }
            // Comprobación: el propio sobre abre y coincide con el compromiso.
            return Ok((epoch, self.folder_key_at(folder, kp, epoch)?));
        }
        Ok((epoch, self.open_from(&v, folder, kp, epoch)?))
    }

    /// Entrega la clave de la época actual a los equipos de miembros que aún no la tienen. Devuelve cuántos.
    ///
    /// # Errors
    /// Si este equipo no tiene la clave actual o hay error de red.
    pub fn share_pending(&self, folder: &str, kp: &DeviceKeyPair) -> Result<usize, ClientError> {
        let v = self.folder_keys(folder)?;
        if v["pendientes"].as_array().is_none_or(Vec::is_empty) {
            return Ok(0);
        }
        let epoch = v["epoca"].as_u64().unwrap_or_default();
        let key = self.open_from(&v, folder, kp, epoch)?;
        self.deliver(&v, folder, &key)
    }
}

impl Client {
    /// PUT firmado con cuerpo JSON (uso interno y pruebas).
    ///
    /// # Errors
    /// Error HTTP o de red.
    #[doc(hidden)]
    pub fn put_raw(&self, path: &str, body: &Value) -> Result<Value, ClientError> {
        let b = serde_json::to_vec(body).map_err(|e| err(0, e.to_string()))?;
        self.signed("PUT", path, &b)?
            .into_json()
            .map_err(|e| err(0, e.to_string()))
    }
}

/// Resultado de sincronizar las claves de todas las carpetas de las que es miembro este equipo.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SyncResumen {
    /// Carpetas para las que este equipo generó la clave de una época nueva.
    pub generadas: usize,
    /// Sobres entregados a equipos de otros miembros.
    pub entregadas: usize,
    /// Carpetas cuya clave este equipo aún no tiene (espera a que otro miembro se la entregue).
    pub esperando: usize,
}

impl Client {
    /// Recorre las carpetas de las que es miembro: genera la clave si la época no tiene, y entrega la clave a los
    /// equipos pendientes. Lo hace la app sola al abrir la consola o tras aprobar un acceso.
    ///
    /// # Errors
    /// Error de red al listar las carpetas.
    pub fn sync_folder_keys(&self, kp: &DeviceKeyPair) -> Result<SyncResumen, ClientError> {
        let me = self.get("/v1/me")?;
        let yo = me["id"].as_str().unwrap_or_default().to_owned();
        let folders = self.get("/v1/folders")?;
        let mut r = SyncResumen::default();
        for f in folders.as_array().into_iter().flatten() {
            let miembro = f["miembros"]
                .as_array()
                .is_some_and(|m| m.iter().any(|x| x == yo.as_str()));
            let Some(id) = f["id"].as_str().filter(|_| miembro) else {
                continue;
            };
            let v = self.folder_keys(id)?;
            if v["compromiso"].is_null() {
                self.folder_key(id, kp)?;
                r.generadas += 1;
                continue;
            }
            match self.share_pending(id, kp) {
                Ok(n) => r.entregadas += n,
                Err(e) if e.message.contains("todavía no tiene la clave") => r.esperando += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(r)
    }
}
