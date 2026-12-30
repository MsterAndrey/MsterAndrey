//! Lógica de la aplicación de escritorio que no depende de Windows (probada en cualquier sistema):
//! configuración de la conexión, consultas permitidas y textos de confirmación para Windows Hello.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use nexus_trust::note::{Checkpoint, NoteVerifier};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ClientError, TrustMonitor};

/// Conexión guardada del equipo con su servidor. No contiene secretos: la llave del equipo vive en el TPM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub url: String,
    pub device_id: String,
    /// Clave de checkpoints de NEXUS TRUST fijada al conectar (nombre y clave pública en hex).
    pub trust_name: String,
    pub trust_public: String,
    /// Último checkpoint aceptado: (origen, tamaño, raíz en base64).
    pub last_checkpoint: Option<(String, u64, String)>,
    /// Huella de la clave de cifrado (HPKE) de este equipo, para compararla por otro canal.
    #[serde(default)]
    pub hpke_huella: Option<String>,
}

impl ServerConfig {
    /// Lee la configuración guardada, si existe.
    ///
    /// # Errors
    /// Si existe pero está dañada.
    pub fn load(path: &Path) -> Result<Option<Self>, ClientError> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| crate::err(0, format!("configuración dañada: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(crate::err(0, e.to_string())),
        }
    }

    /// Guarda la configuración de forma atómica.
    ///
    /// # Errors
    /// Error de escritura.
    pub fn save(&self, path: &Path) -> Result<(), ClientError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| crate::err(0, e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(|e| crate::err(0, e.to_string()))?,
        )
        .map_err(|e| crate::err(0, e.to_string()))?;
        std::fs::rename(tmp, path).map_err(|e| crate::err(0, e.to_string()))
    }

    /// Reconstruye el monitor de TRUST con la clave fijada y el último checkpoint aceptado.
    ///
    /// # Errors
    /// Si la clave o el checkpoint guardados no son válidos.
    pub fn monitor(&self) -> Result<TrustMonitor, ClientError> {
        let pk: [u8; 32] = hex::decode(&self.trust_public)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| crate::err(0, "clave de TRUST guardada inválida"))?;
        let key = NoteVerifier::from_public(&self.trust_name, &pk)
            .map_err(|e| crate::err(0, e.to_string()))?;
        let last = match &self.last_checkpoint {
            None => None,
            Some((origin, size, root)) => {
                let root: [u8; 32] = B64
                    .decode(root)
                    .ok()
                    .and_then(|b| b.try_into().ok())
                    .ok_or_else(|| crate::err(0, "checkpoint guardado inválido"))?;
                Some(Checkpoint {
                    origin: origin.clone(),
                    size: *size,
                    root,
                })
            }
        };
        Ok(TrustMonitor::new(key, last))
    }

    /// Actualiza el último checkpoint aceptado a partir del monitor.
    pub fn remember(&mut self, monitor: &TrustMonitor) {
        self.last_checkpoint = monitor
            .last()
            .map(|c| (c.origin.clone(), c.size, B64.encode(c.root)));
    }
}

/// Exige `https://`, salvo para pruebas en este mismo equipo (`localhost` / `127.0.0.1`).
///
/// # Errors
/// Si la URL no es segura.
pub fn validate_server_url(url: &str) -> Result<(), ClientError> {
    let u = url.trim();
    let local = u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost");
    if u.starts_with("https://") || local {
        Ok(())
    } else {
        Err(crate::err(
            0,
            "la dirección del servidor debe empezar por https://",
        ))
    }
}

/// Consultas de lectura que la interfaz puede pedir. Cualquier otra ruta se rechaza.
pub const ALLOWED_GETS: [&str; 6] = [
    "/v1/me",
    "/v1/people",
    "/v1/folders",
    "/v1/approvals",
    "/v1/devices",
    "/v1/trust/entries?desde=0&limite=500",
];

/// ¿Es una consulta permitida?
#[must_use]
pub fn allowed_get(path: &str) -> bool {
    ALLOWED_GETS.contains(&path)
}

fn name_of(list: &Value, id: &str) -> String {
    list.as_array()
        .and_then(|a| a.iter().find(|x| x["id"] == id))
        .and_then(|x| x["nombre"].as_str())
        .unwrap_or(id)
        .to_owned()
}

/// Texto que la persona confirma con Windows Hello al aprobar. Lo compone el motor con datos del servidor,
/// no la interfaz, para que una pantalla manipulada no pueda hacer aprobar otra cosa.
#[must_use]
pub fn approval_summary(approval: &Value, people: &Value, folders: &Value) -> String {
    let a = &approval["accion"];
    // Primero los nombres que el servidor adjunta a la solicitud; si faltan, las listas visibles para esta persona.
    let named = |id: &str, list: &Value| {
        approval["nombres"][id]
            .as_str()
            .map_or_else(|| name_of(list, id), str::to_owned)
    };
    let p = |k: &str| named(a[k].as_str().unwrap_or_default(), people);
    let f = |k: &str| named(a[k].as_str().unwrap_or_default(), folders);
    let que = match a["tipo"].as_str().unwrap_or_default() {
        "acceso" => format!(
            "dar acceso a {} a la carpeta «{}»",
            p("person"),
            f("folder")
        ),
        "exportacion" => format!("exportar la carpeta «{}»", f("folder")),
        "baja" => format!(
            "dar de baja a {} (retirar todos sus accesos y revocar sus equipos)",
            p("person")
        ),
        "reactivar" => format!("reactivar a {}", p("person")),
        "funciones" => format!("cambiar las funciones de {}", p("person")),
        _ => "una solicitud de tipo desconocido".to_owned(),
    };
    let solicitante = named(approval["solicitante"].as_str().unwrap_or_default(), people);
    format!(
        "Aprobar: {que}. Solicitada por {}.",
        solicitante.trim_end_matches('.')
    )
}
