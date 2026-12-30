//! NEXUS SENTINEL en el equipo: vigila las escrituras en la bóveda y congela (sólo lectura) una carpeta ante un
//! patrón de ransomware. Descongelar o suprimir lo decide una persona con Windows Hello, aquí en Rust.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nexus_sentinel::{Alerta, Config, Estado, Sentinel};
use serde::Serialize;
use tauri::{State, WebviewWindow};

use crate::{AppState, data_dir, require_hello, with_vault};

pub(crate) struct SentinelState(pub Mutex<Option<(Sentinel, PathBuf)>>);

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Carga el estado guardado. Un archivo dañado no desactiva la protección: se conserva aparte y se empieza de cero.
pub(crate) fn load(dir: &Path) -> Sentinel {
    let path = dir.join("sentinel.json");
    let estado = match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice::<Estado>(&b).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, dir.join("sentinel.dañado.json"));
            Estado::default()
        }),
        Err(_) => Estado::default(),
    };
    Sentinel::new(Config::default(), estado)
}

fn save(s: &Sentinel, path: &Path) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(s.estado()).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub(crate) fn open(app: &tauri::AppHandle, st: &SentinelState) -> Result<(), String> {
    let dir = data_dir(app)?;
    *st.0.lock().map_err(|_| "estado interno no disponible")? =
        Some((load(&dir), dir.join("sentinel.json")));
    Ok(())
}

/// Mensaje si la carpeta está congelada.
pub(crate) fn check_writable(st: &SentinelState, carpeta: &str) -> Result<(), String> {
    let g = st.0.lock().map_err(|_| "estado interno no disponible")?;
    if let Some((s, _)) = g.as_ref() {
        if s.congelada(carpeta).is_some() {
            return Err("SENTINEL congeló esta carpeta (sólo lectura) por un posible ransomware. Revisa el aviso de SENTINEL arriba; tus versiones anteriores están intactas.".into());
        }
    }
    Ok(())
}

/// Registra una escritura ya guardada. Devuelve las alertas nuevas.
pub(crate) fn observe(
    st: &SentinelState,
    carpeta: &str,
    archivo: &str,
    contenido: &[u8],
) -> Result<Vec<Alerta>, String> {
    let m = nexus_sentinel::analizar(archivo, contenido);
    let mut g = st.0.lock().map_err(|_| "estado interno no disponible")?;
    let Some((s, path)) = g.as_mut() else {
        return Ok(Vec::new());
    };
    let alertas = s.observar(now(), carpeta, archivo, &m);
    if !alertas.is_empty() {
        save(s, path)?;
    }
    Ok(alertas)
}

#[derive(Serialize)]
pub(crate) struct AlertaDto {
    #[serde(flatten)]
    alerta: Alerta,
    nombre_carpeta: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct StatusDto {
    alertas: Vec<AlertaDto>,
    congeladas: Vec<(String, Option<String>, u64)>,
    simulacion: bool,
}

fn nombres(state: &State<'_, AppState>) -> std::collections::HashMap<String, String> {
    with_vault(state, |v| v.compartments())
        .map(|cs| cs.into_iter().map(|c| (c.id.hex(), c.name)).collect())
        .unwrap_or_default()
}

fn with<T>(
    st: &SentinelState,
    f: impl FnOnce(&mut Sentinel, &Path) -> Result<T, String>,
) -> Result<T, String> {
    let mut g = st.0.lock().map_err(|_| "estado interno no disponible")?;
    let (s, path) = g.as_mut().ok_or("NEXUS CUBE está bloqueado")?;
    f(s, path)
}

#[tauri::command]
pub(crate) fn sentinel_status(
    state: State<'_, AppState>,
    st: State<'_, SentinelState>,
) -> Result<StatusDto, String> {
    let n = nombres(&state);
    with(&st, |s, _| {
        let e = s.estado();
        Ok(StatusDto {
            alertas: e
                .alertas
                .iter()
                .rev()
                .take(50)
                .map(|a| AlertaDto {
                    nombre_carpeta: n.get(&a.carpeta).cloned(),
                    alerta: a.clone(),
                })
                .collect(),
            congeladas: e
                .congeladas
                .iter()
                .map(|(id, c)| (id.clone(), n.get(id).cloned(), c.desde))
                .collect(),
            simulacion: s.cfg.simulacion,
        })
    })
}

fn nombre_de(state: &State<'_, AppState>, id: &str) -> Result<String, String> {
    nombres(state)
        .remove(id)
        .ok_or_else(|| "la carpeta no existe".into())
}

/// Descongelar devuelve la escritura a la carpeta: lo confirma la persona con Windows Hello.
#[tauri::command]
pub(crate) async fn sentinel_unfreeze(
    window: WebviewWindow,
    state: State<'_, AppState>,
    st: State<'_, SentinelState>,
    id: String,
) -> Result<(), String> {
    let nombre = nombre_de(&state, &id)?;
    require_hello(&window, format!("Descongelar «{nombre}»: confirmo que revisé la alerta de SENTINEL y el equipo está limpio")).await?;
    let quien = std::env::var("USERNAME").unwrap_or_else(|_| "Usuario".into());
    with(&st, |s, p| {
        s.descongelar(now(), &id, &quien)
            .map_err(|e| e.to_string())?;
        save(s, p)
    })
}

/// Congelar a mano es reversible y de bajo impacto: no pide Windows Hello.
#[tauri::command]
pub(crate) fn sentinel_freeze(
    state: State<'_, AppState>,
    st: State<'_, SentinelState>,
    id: String,
) -> Result<(), String> {
    nombre_de(&state, &id)?;
    let quien = std::env::var("USERNAME").unwrap_or_else(|_| "Usuario".into());
    with(&st, |s, p| {
        s.congelar(now(), &id, &quien);
        save(s, p)
    })
}

#[tauri::command]
pub(crate) async fn sentinel_suppress(
    window: WebviewWindow,
    state: State<'_, AppState>,
    st: State<'_, SentinelState>,
    id: String,
    horas: u64,
    motivo: String,
) -> Result<(), String> {
    let nombre = nombre_de(&state, &id)?;
    if !(1..=72).contains(&horas) {
        return Err("La supresión debe durar entre 1 y 72 horas.".into());
    }
    require_hello(&window, format!("Durante {horas} h, SENTINEL no congelará «{nombre}» (las alertas se seguirán registrando)")).await?;
    let quien = std::env::var("USERNAME").unwrap_or_else(|_| "Usuario".into());
    with(&st, |s, p| {
        s.suprimir(now(), &id, horas * 3600, &motivo, &quien)
            .map_err(|e| e.to_string())?;
        save(s, p)
    })
}

#[tauri::command]
pub(crate) fn sentinel_ack(st: State<'_, SentinelState>, alerta: u64) -> Result<(), String> {
    with(&st, |s, p| {
        if s.atender(alerta) {
            save(s, p)
        } else {
            Err("la alerta no existe".into())
        }
    })
}
