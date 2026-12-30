//! CIPHER AI con un modelo local («Jarvis»). El modelo sólo ve los nombres de las carpetas y propone; el motor
//! valida y la restauración la ejecuta `restore_at` tras Windows Hello (ADR-0008).

use std::path::PathBuf;

use nexus_cipher_ai::{CarpetaVisible, LocalModel, Propuesta, is_local_endpoint};
use serde_json::{Value, json};
use tauri::{Manager, State};

use crate::AppState;

fn cfg_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("cipher-ai.json"))
}

fn load(app: &tauri::AppHandle) -> Result<Option<LocalModel>, String> {
    match std::fs::read(cfg_path(app)?) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| format!("configuración de CIPHER AI dañada: {e}")),
        Err(_) => Ok(None),
    }
}

#[tauri::command]
pub fn ai_status(app: tauri::AppHandle) -> Result<Value, String> {
    Ok(match load(&app)? {
        Some(m) => {
            json!({ "configurado": true, "nombre": m.nombre, "endpoint": m.endpoint, "modelo": m.modelo })
        }
        None => json!({ "configurado": false }),
    })
}

/// Guarda la conexión con el modelo local tras comprobar que responde y que el modelo existe.
#[tauri::command]
pub async fn ai_configure(
    app: tauri::AppHandle,
    nombre: String,
    endpoint: String,
    modelo: String,
) -> Result<Value, String> {
    let m = LocalModel {
        nombre: nombre.trim().chars().take(40).collect(),
        endpoint: endpoint.trim().trim_end_matches('/').to_owned(),
        modelo: modelo.trim().chars().take(120).collect(),
    };
    if !is_local_endpoint(&m.endpoint) {
        return Err(nexus_cipher_ai::Error::NoLocal.to_string());
    }
    let m2 = m.clone();
    let modelos = tauri::async_runtime::spawn_blocking(move || m2.probar())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if !modelos.iter().any(|x| x == &m.modelo) {
        return Err(format!(
            "el servidor local no tiene el modelo «{}». Disponibles: {}",
            m.modelo,
            modelos.join(", ")
        ));
    }
    let path = cfg_path(&app)?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({ "nombre": m.nombre, "modelos": modelos }))
}

/// Pide a Jarvis una propuesta de recuperación. No ejecuta nada.
#[tauri::command]
pub async fn ai_propose(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    peticion: String,
    offset_min: i32,
) -> Result<Propuesta, String> {
    if !(-840..=840).contains(&offset_min) {
        return Err("zona horaria inválida".into());
    }
    let m = load(&app)?.ok_or("CIPHER AI no está configurado")?;
    let carpetas: Vec<CarpetaVisible> = crate::with_vault(&state, |v| {
        Ok(v.compartments()?
            .into_iter()
            .map(|c| CarpetaVisible {
                id: c.id.hex(),
                nombre: c.name,
            })
            .collect())
    })?;
    if carpetas.is_empty() {
        return Err("todavía no tienes carpetas protegidas".into());
    }
    let ahora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    tauri::async_runtime::spawn_blocking(move || {
        m.proponer(&peticion, &carpetas, ahora, offset_min)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
