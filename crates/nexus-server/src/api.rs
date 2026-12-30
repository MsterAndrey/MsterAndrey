//! API HTTP de NEXUS Server (JSON). Todas las rutas salvo el registro de equipo y las pruebas públicas de
//! NEXUS TRUST exigen una petición firmada por un equipo activo de una persona activa (ver [`crate::auth`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::auth::{MAX_SKEW, NonceCache, canonical, valid_public_key, verify};
use crate::org::{Cargo, EstadoPersona, Funcion, Org, OrgError, PersonId};
use crate::store::{Store, StoreError};

/// Tamaño máximo de una copia cifrada en esta versión.
pub const MAX_BLOB: usize = 256 * 1024 * 1024 + 4096;

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// Estado compartido del servidor.
pub struct AppState {
    pub store: Mutex<Store>,
    nonces: Mutex<NonceCache>,
    clock: Clock,
}

impl AppState {
    /// Crea el estado con el reloj del sistema.
    #[must_use]
    pub fn new(store: Store) -> Arc<Self> {
        Self::with_clock(
            store,
            Box::new(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs())
            }),
        )
    }

    /// Crea el estado con un reloj dado (pruebas).
    #[must_use]
    pub fn with_clock(store: Store, clock: Clock) -> Arc<Self> {
        Arc::new(AppState {
            store: Mutex::new(store),
            nonces: Mutex::new(NonceCache::default()),
            clock,
        })
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }
}

type Shared = Arc<AppState>;

/// Error de la API: se responde como `{"error": "..."}` con el código HTTP adecuado.
#[derive(Debug)]
pub enum ApiError {
    Unauthorized(String),
    BadRequest(String),
    Org(OrgError),
    Store(StoreError),
}

impl From<OrgError> for ApiError {
    fn from(e: OrgError) -> Self {
        ApiError::Org(e)
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Org(o) => ApiError::Org(o),
            other => ApiError::Store(other),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, msg) = match self {
            ApiError::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::Org(e) => (
                match e {
                    OrgError::NoAutorizado(_) => StatusCode::FORBIDDEN,
                    OrgError::NoExiste(_) => StatusCode::NOT_FOUND,
                    OrgError::Conflicto(_) => StatusCode::CONFLICT,
                    OrgError::Invalido(_) => StatusCode::BAD_REQUEST,
                },
                e.to_string(),
            ),
            ApiError::Store(StoreError::Exists) => (
                StatusCode::CONFLICT,
                "esa versión ya existe y no se puede sobrescribir".into(),
            ),
            ApiError::Store(StoreError::NotFound) => (StatusCode::NOT_FOUND, "no existe".into()),
            ApiError::Store(StoreError::Corrupt(m)) => (StatusCode::BAD_REQUEST, m.to_string()),
            ApiError::Store(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("error interno: {e:?}"),
            ),
        };
        (code, Json(json!({ "error": msg }))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

fn header<'a>(h: &'a HeaderMap, name: &str) -> Result<&'a str, ApiError> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::Unauthorized(format!("falta la cabecera {name}")))
}

/// Comprueba la firma del equipo y devuelve la persona que actúa.
fn authenticate(
    st: &AppState,
    method: &Method,
    uri: &Uri,
    h: &HeaderMap,
    body: &[u8],
) -> Result<PersonId, ApiError> {
    let device = header(h, "x-nexus-device")?;
    let ts: u64 = header(h, "x-nexus-timestamp")?
        .parse()
        .map_err(|_| ApiError::Unauthorized("marca de tiempo inválida".into()))?;
    let nonce = header(h, "x-nexus-nonce")?;
    let sig = header(h, "x-nexus-signature")?;
    let now = st.now();
    if ts.abs_diff(now) > MAX_SKEW {
        return Err(ApiError::Unauthorized(
            "la marca de tiempo está fuera del margen permitido".into(),
        ));
    }
    if nonce.len() < 16 || nonce.len() > 64 {
        return Err(ApiError::Unauthorized("nonce inválido".into()));
    }
    let (person, pk) = {
        let store = st
            .store
            .lock()
            .map_err(|_| ApiError::Unauthorized("servidor no disponible".into()))?;
        let person = store
            .org
            .actor_of(device)
            .map_err(|e| ApiError::Unauthorized(e.to_string()))?
            .id
            .clone();
        let pk = store
            .org
            .devices
            .get(device)
            .map(|d| d.public_key.clone())
            .unwrap_or_default();
        (person, pk)
    };
    let path = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
    if !verify(&pk, &canonical(method.as_str(), path, ts, nonce, body), sig) {
        return Err(ApiError::Unauthorized("firma del equipo inválida".into()));
    }
    let fresh = st
        .nonces
        .lock()
        .map_err(|_| ApiError::Unauthorized("servidor no disponible".into()))?
        .check_and_insert(device, nonce, now);
    if !fresh {
        return Err(ApiError::Unauthorized(
            "petición repetida (nonce ya usado)".into(),
        ));
    }
    Ok(person)
}

fn parse<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|e| ApiError::BadRequest(format!("JSON inválido: {e}")))
}

fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn lock(st: &AppState) -> Result<std::sync::MutexGuard<'_, Store>, ApiError> {
    st.store
        .lock()
        .map_err(|_| ApiError::Unauthorized("servidor no disponible".into()))
}

fn has(org: &Org, person: &str, f: Funcion) -> bool {
    org.people
        .get(person)
        .is_some_and(|p| p.funciones.contains(&f))
}

// ───────────────────────── Personas y equipos ─────────────────────────

#[derive(Deserialize)]
struct EnrollReq {
    codigo: String,
    equipo: String,
    public_key: String,
}

async fn enroll(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let r: EnrollReq = parse(&body)?;
    if !valid_public_key(&r.public_key) {
        return Err(ApiError::BadRequest(
            "clave pública de equipo inválida (se espera P-256 SEC1 en hex)".into(),
        ));
    }
    let now = st.now();
    let (device_id, recibo) =
        lock(&st)?.commit(|o| o.enroll(now, &sha256_hex(&r.codigo), &r.equipo, &r.public_key))?;
    Ok(Json(json!({ "device_id": device_id, "recibo": recibo })))
}

async fn me(State(st): State<Shared>, m: Method, u: Uri, h: HeaderMap, body: Bytes) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let p = s
        .org
        .people
        .get(&actor)
        .ok_or(OrgError::NoExiste("persona"))?;
    Ok(Json(json!({
        "id": p.id, "nombre": p.nombre, "cargo": p.cargo, "funciones": p.funciones,
        "organizacion": s.org.nombre, "configuracion_inicial": s.org.configuracion_inicial
    })))
}

async fn list_people(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let people: Vec<Value> = s
        .org
        .people
        .values()
        .map(|p| {
            let equipos = s.org.devices.values().filter(|d| d.person_id == p.id && d.activo).count();
            json!({ "id": p.id, "nombre": p.nombre, "correo": p.correo, "cargo": p.cargo, "funciones": p.funciones, "estado": p.estado, "equipos": equipos })
        })
        .collect();
    Ok(Json(json!(people)))
}

#[derive(Deserialize)]
struct InviteReq {
    nombre: String,
    correo: String,
    cargo: Cargo,
    #[serde(default)]
    funciones: BTreeSet<Funcion>,
}

async fn invite(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let r: InviteReq = parse(&body)?;
    let mut raw = [0u8; 24];
    getrandom::getrandom(&mut raw).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let codigo = B64URL.encode(raw);
    let now = st.now();
    let (id, recibo) = lock(&st)?.commit(|o| {
        o.invite(
            now,
            &actor,
            &r.nombre,
            &r.correo,
            r.cargo,
            r.funciones.clone(),
            &sha256_hex(&codigo),
        )
    })?;
    // El código se entrega una sola vez y por un canal aparte (docs/18); el servidor sólo guarda su hash.
    Ok(Json(
        json!({ "person_id": id, "codigo": codigo, "recibo": recibo }),
    ))
}

async fn suspend(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let ((), recibo) = lock(&st)?.commit(|o| o.suspend(now, &actor, &id))?;
    Ok(Json(json!({ "recibo": recibo })))
}

async fn reactivation(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let (a, recibo) = lock(&st)?.commit(|o| o.request_reactivation(now, &actor, &id))?;
    Ok(Json(json!({ "approval_id": a, "recibo": recibo })))
}

async fn offboarding(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let (a, recibo) = lock(&st)?.commit(|o| o.request_offboarding(now, &actor, &id))?;
    Ok(Json(json!({ "approval_id": a, "recibo": recibo })))
}

#[derive(Deserialize)]
struct FunctionsReq {
    funciones: BTreeSet<Funcion>,
}

async fn functions(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let r: FunctionsReq = parse(&body)?;
    let now = st.now();
    let (a, recibo) =
        lock(&st)?.commit(|o| o.request_functions(now, &actor, &id, r.funciones.clone()))?;
    Ok(Json(json!({ "approval_id": a, "recibo": recibo })))
}

async fn finish_setup(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let ((), recibo) = lock(&st)?.commit(|o| o.finish_setup(now, &actor))?;
    Ok(Json(json!({ "recibo": recibo })))
}

async fn list_devices(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let admin = has(&s.org, &actor, Funcion::AdminIdentidad);
    let list: Vec<Value> = s
        .org
        .devices
        .values()
        .filter(|d| admin || d.person_id == actor)
        .map(|d| json!({ "id": d.id, "person_id": d.person_id, "nombre": d.nombre, "activo": d.activo }))
        .collect();
    Ok(Json(json!(list)))
}

/// Equipo autenticado (sólo tras `authenticate`).
fn device_header(h: &HeaderMap) -> String {
    h.get("x-nexus-device")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

#[derive(Deserialize)]
struct HpkeReq {
    public_key: String,
}

async fn register_hpke(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    authenticate(&st, &m, &u, &h, &body)?;
    let r: HpkeReq = parse(&body)?;
    if !nexus_keyshare::valid_public_hex(&r.public_key) {
        return Err(ApiError::BadRequest(
            "clave pública de cifrado inválida (X25519, hex de 32 bytes)".into(),
        ));
    }
    let huella = nexus_keyshare::fingerprint(&hex::decode(&r.public_key).unwrap_or_default());
    let device = device_header(&h);
    let now = st.now();
    let ((), recibo) =
        lock(&st)?.commit(|o| o.register_hpke(now, &device, &r.public_key, &huella))?;
    Ok(Json(json!({ "recibo": recibo, "huella": huella })))
}

async fn folder_keys(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    authenticate(&st, &m, &u, &h, &body)?;
    let device = device_header(&h);
    let s = lock(&st)?;
    let v = s.org.keys_view(&device, &id)?;
    Ok(Json(serde_json::to_value(v).unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
struct SobreReq {
    suite: u16,
    epoca: u64,
    enc: String,
    ct: String,
    compromiso: String,
}

async fn put_folder_key(
    State(st): State<Shared>,
    Path((id, target)): Path<(String, String)>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    authenticate(&st, &m, &u, &h, &body)?;
    let r: SobreReq = parse(&body)?;
    let device = device_header(&h);
    let now = st.now();
    let sobre = crate::org::Sobre {
        suite: r.suite,
        epoca: r.epoca,
        enc: r.enc,
        ct: r.ct,
        compromiso: r.compromiso,
        autor: String::new(),
    };
    let ((), recibo) = lock(&st)?.commit(|o| o.put_sobre(now, &device, &id, &target, sobre))?;
    Ok(Json(json!({ "recibo": recibo })))
}

async fn revoke_device(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let ((), recibo) = lock(&st)?.commit(|o| o.revoke_device(now, &actor, &id))?;
    Ok(Json(json!({ "recibo": recibo })))
}

// ───────────────────────── Carpetas y aprobaciones ─────────────────────────

async fn list_folders(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let admin = has(&s.org, &actor, Funcion::AdminIdentidad);
    let list: Vec<Value> = s
        .org
        .folders
        .values()
        .filter(|f| admin || f.miembros.contains(&actor))
        .map(|f| json!({ "id": f.id, "nombre": f.nombre, "responsable": f.responsable, "conflicto_con": f.conflicto_con, "miembros": f.miembros }))
        .collect();
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
struct FolderReq {
    nombre: String,
    conflicto_con: Option<String>,
}

async fn create_folder(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let r: FolderReq = parse(&body)?;
    let now = st.now();
    let (id, recibo) = lock(&st)?
        .commit(|o| o.create_folder(now, &actor, &r.nombre, r.conflicto_con.as_deref()))?;
    Ok(Json(json!({ "folder_id": id, "recibo": recibo })))
}

#[derive(Deserialize)]
struct AccessReq {
    person_id: String,
}

async fn request_access(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let r: AccessReq = parse(&body)?;
    let now = st.now();
    let (a, recibo) = lock(&st)?.commit(|o| o.request_access(now, &actor, &id, &r.person_id))?;
    Ok(Json(json!({ "approval_id": a, "recibo": recibo })))
}

async fn revoke_access(
    State(st): State<Shared>,
    Path((id, person)): Path<(String, String)>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let ((), recibo) = lock(&st)?.commit(|o| o.revoke_access(now, &actor, &id, &person))?;
    Ok(Json(json!({ "recibo": recibo })))
}

async fn request_export(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let (a, recibo) = lock(&st)?.commit(|o| o.request_export(now, &actor, &id))?;
    Ok(Json(json!({ "approval_id": a, "recibo": recibo })))
}

fn approval_names(org: &crate::org::Org, a: &crate::org::Approval) -> Value {
    use crate::org::Accion;
    let mut m = serde_json::Map::new();
    let mut person = |id: &str| {
        if let Some(p) = org.people.get(id) {
            m.insert(id.to_owned(), Value::String(p.nombre.clone()));
        }
    };
    person(&a.solicitante);
    a.aprobadores.iter().for_each(|x| person(x));
    a.aprobaciones.iter().for_each(|(x, _)| person(x));
    let (folder, target) = match &a.accion {
        Accion::Acceso { folder, person } => (Some(folder), Some(person)),
        Accion::Exportacion { folder } => (Some(folder), None),
        Accion::Baja { person } | Accion::Reactivar { person } => (None, Some(person)),
        Accion::Funciones { person, .. } => (None, Some(person)),
    };
    if let Some(t) = target {
        person(t);
    }
    if let Some(f) = folder.and_then(|f| org.folders.get(f)) {
        m.insert(f.id.clone(), Value::String(f.nombre.clone()));
    }
    Value::Object(m)
}

async fn list_approvals(
    State(st): State<Shared>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let admin = has(&s.org, &actor, Funcion::AdminIdentidad);
    let list: Vec<Value> = s
        .org
        .approvals
        .values()
        .filter(|a| admin || a.solicitante == actor || a.aprobadores.contains(&actor))
        .map(|a| {
            let mut v = serde_json::to_value(a).unwrap_or(Value::Null);
            // Nombres de lo que involucra la solicitud, para que quien aprueba sepa qué aprueba aunque no sea
            // miembro de la carpeta (no da acceso a la lista de carpetas ni a su contenido).
            v["nombres"] = approval_names(&s.org, a);
            v
        })
        .collect();
    Ok(Json(json!(list)))
}

async fn approve(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let mut s = lock(&st)?;
    match s.commit(|o| o.approve(now, &actor, &id)) {
        Ok((estado, recibo)) => Ok(Json(json!({ "estado": estado, "recibo": recibo }))),
        Err(e) => {
            // Una solicitud caducada se marca como tal aunque la aprobación falle.
            if s.org.approvals.get(&id).is_some_and(|a| {
                now > a.expira && a.estado == crate::org::EstadoSolicitud::Pendiente
            }) {
                let _ = s.commit(|o| {
                    o.approvals.get_mut(&id).expect("existe").estado =
                        crate::org::EstadoSolicitud::Caducada;
                    Ok((
                        (),
                        crate::org::Event {
                            ts: now,
                            actor: actor.clone(),
                            que: "La solicitud caducó".into(),
                            objeto: Some(id.clone()),
                        },
                    ))
                });
            }
            Err(e.into())
        }
    }
}

async fn reject(
    State(st): State<Shared>,
    Path(id): Path<String>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let now = st.now();
    let ((), recibo) = lock(&st)?.commit(|o| o.reject(now, &actor, &id))?;
    Ok(Json(json!({ "recibo": recibo })))
}

// ───────────────────────── Copias cifradas ─────────────────────────

/// Sube una versión cifrada (el servidor nunca ve el contenido en claro). Inmutable.
async fn put_blob(
    State(st): State<Shared>,
    Path((folder, object, version)): Path<(String, String, u64)>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    if body.len() > MAX_BLOB {
        return Err(ApiError::BadRequest(
            "el bloque supera el tamaño máximo".into(),
        ));
    }
    let now = st.now();
    let mut s = lock(&st)?;
    if !s.org.is_member(&actor, &folder) {
        return Err(OrgError::NoAutorizado("no eres miembro de esta carpeta").into());
    }
    // Escritura previa: comprobar, anotar en TRUST y sólo entonces guardar (inmutable).
    if s.get_blob(&folder, &object, version).is_ok() {
        return Err(StoreError::Exists.into());
    }
    let digest = hex::encode(Sha256::digest(&body));
    let ((), recibo) = s.commit(|_| {
        Ok((
            (),
            crate::org::Event {
                ts: now,
                actor: actor.clone(),
                que: format!("Subió la versión {version} cifrada (sha256 {digest})"),
                objeto: Some(format!("{folder}/{object}")),
            },
        ))
    })?;
    s.put_blob(&folder, &object, version, &body)?;
    Ok(Json(json!({ "recibo": recibo, "sha256": digest })))
}

async fn get_blob(
    State(st): State<Shared>,
    Path((folder, object, version)): Path<(String, String, u64)>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    if !s.org.is_member(&actor, &folder) {
        return Err(OrgError::NoAutorizado("no eres miembro de esta carpeta").into());
    }
    let bytes = s.get_blob(&folder, &object, version)?;
    Ok((
        StatusCode::OK,
        [("content-type", "application/octet-stream")],
        bytes,
    )
        .into_response())
}

// ───────────────────────── NEXUS TRUST ─────────────────────────

/// Checkpoint firmado actual (público: lo consultan los testigos).
async fn checkpoint(State(st): State<Shared>) -> Result<Response, ApiError> {
    let s = lock(&st)?;
    let note = s
        .log
        .checkpoint(&s.signer)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [("content-type", "text/plain; charset=utf-8")],
        note,
    )
        .into_response())
}

/// Clave pública de los checkpoints (para configurar testigos y verificadores).
async fn trust_key(State(st): State<Shared>) -> ApiResult {
    let s = lock(&st)?;
    let v = s.signer.verifier();
    Ok(Json(
        json!({ "nombre": v.name, "public_key": hex::encode(v.public()), "origin": s.log.origin() }),
    ))
}

#[derive(Deserialize)]
struct InclusionQ {
    index: u64,
    size: u64,
}

async fn inclusion(State(st): State<Shared>, Query(q): Query<InclusionQ>) -> ApiResult {
    let s = lock(&st)?;
    let proof = s
        .log
        .prove_inclusion(q.index, q.size)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let leaf = s
        .log
        .entry(q.index)
        .map(nexus_trust::merkle::leaf_hash)
        .ok_or_else(|| ApiError::BadRequest("índice inexistente".into()))?;
    Ok(Json(
        json!({ "leaf_hash": B64.encode(leaf), "proof": proof.iter().map(|h| B64.encode(h)).collect::<Vec<_>>() }),
    ))
}

#[derive(Deserialize)]
struct ConsistencyQ {
    old: u64,
    new: u64,
}

async fn consistency(State(st): State<Shared>, Query(q): Query<ConsistencyQ>) -> ApiResult {
    let s = lock(&st)?;
    let proof = s
        .log
        .prove_consistency(q.old, q.new)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(
        json!({ "proof": proof.iter().map(|h| B64.encode(h)).collect::<Vec<_>>() }),
    ))
}

#[derive(Deserialize)]
struct EntriesQ {
    #[serde(default)]
    desde: u64,
    #[serde(default = "default_limit")]
    limite: u64,
}

fn default_limit() -> u64 {
    100
}

/// Eventos del registro (contienen nombres): sólo auditoría, custodios o administración de identidad.
async fn entries(
    State(st): State<Shared>,
    Query(q): Query<EntriesQ>,
    m: Method,
    u: Uri,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let actor = authenticate(&st, &m, &u, &h, &body)?;
    let s = lock(&st)?;
    let p = s
        .org
        .people
        .get(&actor)
        .ok_or(OrgError::NoExiste("persona"))?;
    if p.estado != EstadoPersona::Activo || p.funciones.is_empty() {
        return Err(OrgError::NoAutorizado(
            "requiere una función de auditoría, custodia o administración",
        )
        .into());
    }
    let end = (q.desde + q.limite.min(500)).min(s.log.size());
    let list: Vec<Value> = (q.desde..end)
        .filter_map(|i| s.log.entry(i).map(|e| json!({ "indice": i, "evento": serde_json::from_slice::<Value>(e).unwrap_or(Value::Null) })))
        .collect();
    Ok(Json(json!({ "tamano": s.log.size(), "entradas": list })))
}

/// Rutas de la API.
pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/v1/enroll", post(enroll))
        .route("/v1/me", get(me))
        .route("/v1/people", get(list_people).post(invite))
        .route("/v1/people/{id}/suspend", post(suspend))
        .route("/v1/people/{id}/reactivation", post(reactivation))
        .route("/v1/people/{id}/offboarding", post(offboarding))
        .route("/v1/people/{id}/functions", post(functions))
        .route("/v1/setup/finish", post(finish_setup))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{id}/revoke", post(revoke_device))
        .route("/v1/devices/me/hpke", post(register_hpke))
        .route("/v1/folders/{id}/keys", get(folder_keys))
        .route("/v1/folders/{id}/keys/{device}", put(put_folder_key))
        .route("/v1/folders", get(list_folders).post(create_folder))
        .route("/v1/folders/{id}/access", post(request_access))
        .route("/v1/folders/{id}/members/{person}", delete(revoke_access))
        .route("/v1/folders/{id}/export", post(request_export))
        .route("/v1/approvals", get(list_approvals))
        .route("/v1/approvals/{id}/approve", post(approve))
        .route("/v1/approvals/{id}/reject", post(reject))
        .route(
            "/v1/blobs/{folder}/{object}/{version}",
            put(put_blob).get(get_blob),
        )
        .route("/v1/trust/checkpoint", get(checkpoint))
        .route("/v1/trust/key", get(trust_key))
        .route("/v1/trust/inclusion", get(inclusion))
        .route("/v1/trust/consistency", get(consistency))
        .route("/v1/trust/entries", get(entries))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BLOB))
        .with_state(state)
}
