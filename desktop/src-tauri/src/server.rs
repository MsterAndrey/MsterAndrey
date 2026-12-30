//! Conexión con NEXUS Server: registro del equipo (llave en el TPM), consola de administración y vigilancia
//! continua de NEXUS TRUST. La interfaz sólo dispone de comandos concretos: no puede firmar peticiones arbitrarias.

use std::path::PathBuf;
use std::sync::Mutex;

use nexus_client::desktop::{ServerConfig, allowed_get, approval_summary, validate_server_url};
use nexus_client::{Client, DeviceSigner, TrustMonitor, TrustStatus};
use nexus_keyshare::DeviceKeyPair;
use nexus_tpm::TpmDeviceKey;
use serde_json::{Value, json};
use tauri::{Manager, State, WebviewWindow};

/// Firma de peticiones con la llave del equipo guardada en el TPM.
struct TpmSigner(TpmDeviceKey);

impl DeviceSigner for TpmSigner {
    fn public_key_sec1(&self) -> Vec<u8> {
        self.0.public_key_sec1().unwrap_or_default()
    }
    fn sign(&self, message: &[u8]) -> Result<[u8; 64], String> {
        self.0.sign(message).map_err(|e| e.to_string())
    }
}

struct Conn {
    client: Client,
    monitor: TrustMonitor,
    cfg: ServerConfig,
}

/// Estado de la conexión con el servidor.
pub struct ServerState {
    conn: Mutex<Option<Conn>>,
}

impl ServerState {
    pub fn new() -> Self {
        ServerState {
            conn: Mutex::new(None),
        }
    }
}

fn cfg_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("server.json"))
}

fn hpke_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("hpke-key.tpm"))
}

/// Clave de cifrado (HPKE) del equipo: la privada se guarda cifrada por el TPM y sólo se descifra al usarla.
fn hpke_key(app: &tauri::AppHandle) -> Result<DeviceKeyPair, String> {
    let sealed = std::fs::read(hpke_path(app)?)
        .map_err(|_| "este equipo no tiene clave de cifrado registrada".to_string())?;
    let private = nexus_tpm::unseal_with_tpm(&sealed).map_err(|e| e.to_string())?;
    DeviceKeyPair::from_private(&private).map_err(|e| e.to_string())
}

fn signer() -> Result<Box<dyn DeviceSigner>, String> {
    Ok(Box::new(TpmSigner(
        TpmDeviceKey::open().map_err(|e| e.to_string())?,
    )))
}

/// Ejecuta `f` con la conexión activa (en un hilo de fondo, porque las peticiones son bloqueantes).
async fn with_conn<T: Send + 'static>(
    app: &tauri::AppHandle,
    f: impl FnOnce(&mut Conn) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ServerState>();
        let mut guard = state
            .conn
            .lock()
            .map_err(|_| "estado interno no disponible".to_string())?;
        if guard.is_none() {
            let path = cfg_path(&app)?;
            let cfg = ServerConfig::load(&path)
                .map_err(|e| e.to_string())?
                .ok_or("este equipo no está conectado a un servidor de NEXUS CUBE")?;
            let monitor = cfg.monitor().map_err(|e| e.to_string())?;
            let client = Client::new(&cfg.url, Some(cfg.device_id.clone()), signer()?);
            *guard = Some(Conn {
                client,
                monitor,
                cfg,
            });
        }
        f(guard.as_mut().expect("conexión presente"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn server_status(app: tauri::AppHandle) -> Result<Value, String> {
    let cfg = ServerConfig::load(&cfg_path(&app)?).map_err(|e| e.to_string())?;
    Ok(match cfg {
        Some(c) => {
            json!({ "conectado": true, "url": c.url, "entradas": c.last_checkpoint.map(|x| x.1), "huella": c.hpke_huella })
        }
        None => json!({ "conectado": false }),
    })
}

/// Registra este equipo en el servidor con el código de invitación (la llave se crea en el TPM y nunca sale de él).
#[tauri::command]
pub async fn server_connect(
    app: tauri::AppHandle,
    state: State<'_, ServerState>,
    url: String,
    codigo: String,
) -> Result<Value, String> {
    validate_server_url(&url).map_err(|e| e.to_string())?;
    let path = cfg_path(&app)?;
    let hpath = hpke_path(&app)?;
    let equipo = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Equipo".into());
    let conn = tauri::async_runtime::spawn_blocking(move || -> Result<Conn, String> {
        let mut client = Client::new(url.trim(), None, signer()?);
        let device_id = client
            .enroll(codigo.trim(), &equipo)
            .map_err(|e| e.to_string())?;
        // Se fija la clave de TRUST del servidor en este primer contacto (comprobarla por otro canal, docs/18).
        let key = client.trust_key().map_err(|e| e.to_string())?;
        let mut monitor = TrustMonitor::new(key.clone(), None);
        let note = client.checkpoint_note().map_err(|e| e.to_string())?;
        monitor
            .check(&note, |a, b| client.consistency(a, b))
            .map_err(|e| e.to_string())?;
        // Clave de cifrado del equipo para recibir claves de carpeta: la privada queda cifrada por el TPM.
        let kp = DeviceKeyPair::generate();
        let sealed = nexus_tpm::seal_with_tpm(&kp.private_bytes()).map_err(|e| e.to_string())?;
        if let Some(d) = hpath.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&hpath, sealed).map_err(|e| e.to_string())?;
        let huella = client.register_hpke(&kp).map_err(|e| e.to_string())?;
        let mut cfg = ServerConfig {
            url: url.trim().to_owned(),
            device_id,
            trust_name: key.name.clone(),
            trust_public: hex::encode(key.public()),
            last_checkpoint: None,
            hpke_huella: Some(huella),
        };
        cfg.remember(&monitor);
        cfg.save(&path).map_err(|e| e.to_string())?;
        Ok(Conn {
            client,
            monitor,
            cfg,
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let device = conn.cfg.device_id.clone();
    *state
        .conn
        .lock()
        .map_err(|_| "estado interno no disponible".to_string())? = Some(conn);
    Ok(json!({ "device_id": device }))
}

/// Consulta de lectura (sólo las rutas de la lista permitida).
#[tauri::command]
pub async fn admin_get(app: tauri::AppHandle, path: String) -> Result<Value, String> {
    if !allowed_get(&path) {
        return Err("consulta no permitida".into());
    }
    with_conn(&app, move |c| {
        c.client.get(&path).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn admin_invite(
    app: tauri::AppHandle,
    nombre: String,
    correo: String,
    cargo: String,
) -> Result<Value, String> {
    with_conn(&app, move |c| {
        c.client
            .post(
                "/v1/people",
                &json!({ "nombre": nombre, "correo": correo, "cargo": cargo }),
            )
            .map_err(|e| e.to_string())
    })
    .await
}

fn safe_id(id: &str) -> Result<&str, String> {
    if !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    {
        Ok(id)
    } else {
        Err("identificador inválido".into())
    }
}

/// Acciones administrativas que reducen permisos o crean solicitudes (no requieren Windows Hello en el equipo:
/// el servidor exige las aprobaciones de otras personas cuando corresponde).
#[tauri::command]
pub async fn admin_action(
    app: tauri::AppHandle,
    accion: String,
    id: String,
    otro: Option<String>,
) -> Result<Value, String> {
    let id = safe_id(&id)?.to_owned();
    let otro = match otro {
        Some(o) => Some(safe_id(&o)?.to_owned()),
        None => None,
    };
    with_conn(&app, move |c| {
        let r = match (accion.as_str(), otro.as_deref()) {
            ("suspender", None) => c
                .client
                .post(&format!("/v1/people/{id}/suspend"), &Value::Null),
            ("baja", None) => c
                .client
                .post(&format!("/v1/people/{id}/offboarding"), &Value::Null),
            ("reactivar", None) => c
                .client
                .post(&format!("/v1/people/{id}/reactivation"), &Value::Null),
            ("revocar_equipo", None) => c
                .client
                .post(&format!("/v1/devices/{id}/revoke"), &Value::Null),
            ("rechazar", None) => c
                .client
                .post(&format!("/v1/approvals/{id}/reject"), &Value::Null),
            ("solicitar_acceso", Some(person)) => c.client.post(
                &format!("/v1/folders/{id}/access"),
                &json!({ "person_id": person }),
            ),
            ("retirar_acceso", Some(person)) => c
                .client
                .delete(&format!("/v1/folders/{id}/members/{person}")),
            _ => return Err("acción no permitida".into()),
        };
        r.map_err(|e| e.to_string())
    })
    .await
}

/// Aprueba una solicitud. Windows Hello se pide aquí, con un texto compuesto por el motor a partir del servidor.
#[tauri::command]
pub async fn admin_approve(
    app: tauri::AppHandle,
    window: WebviewWindow,
    id: String,
) -> Result<Value, String> {
    let id = safe_id(&id)?.to_owned();
    let id2 = id.clone();
    let summary = with_conn(&app, move |c| {
        let approvals = c.client.get("/v1/approvals").map_err(|e| e.to_string())?;
        let a = approvals
            .as_array()
            .and_then(|l| l.iter().find(|x| x["id"] == id2.as_str()))
            .cloned()
            .ok_or("la solicitud no existe")?;
        let people = c.client.get("/v1/people").map_err(|e| e.to_string())?;
        let folders = c.client.get("/v1/folders").map_err(|e| e.to_string())?;
        Ok(approval_summary(&a, &people, &folders))
    })
    .await?;
    crate::require_hello(&window, summary).await?;
    with_conn(&app, move |c| {
        c.client
            .post(&format!("/v1/approvals/{id}/approve"), &Value::Null)
            .map_err(|e| e.to_string())
    })
    .await
}

/// Genera y entrega las claves de carpeta pendientes (carpetas nuevas, accesos aprobados, rotaciones).
#[tauri::command]
pub async fn keys_sync(app: tauri::AppHandle) -> Result<Value, String> {
    let kp = hpke_key(&app)?;
    with_conn(&app, move |c| {
        let r = c.client.sync_folder_keys(&kp).map_err(|e| e.to_string())?;
        serde_json::to_value(r).map_err(|e| e.to_string())
    })
    .await
}

/// Comprueba el registro NEXUS TRUST: el equipo actúa como testigo y guarda el último checkpoint aceptado.
#[tauri::command]
pub async fn trust_check(app: tauri::AppHandle) -> Result<Value, String> {
    let path = cfg_path(&app)?;
    with_conn(&app, move |c| {
        let note = c.client.checkpoint_note().map_err(|e| e.to_string())?;
        let client = &c.client;
        let status = c
            .monitor
            .check(&note, |a, b| client.consistency(a, b))
            .map_err(|e| e.to_string())?;
        c.cfg.remember(&c.monitor);
        c.cfg.save(&path).map_err(|e| e.to_string())?;
        Ok(match status {
            TrustStatus::Inicial(n) => json!({ "estado": "inicial", "entradas": n }),
            TrustStatus::Consistente { antes, ahora } => {
                json!({ "estado": "consistente", "antes": antes, "entradas": ahora })
            }
        })
    })
    .await
}
