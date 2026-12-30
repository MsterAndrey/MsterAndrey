//! **Sólo para desarrollo.** Arranca un NEXUS Server real con una firma de ejemplo y expone, en
//! `POST http://127.0.0.1:<puerto>/invoke/<persona>`, los mismos comandos que `desktop/src-tauri/src/server.rs`,
//! firmando con llaves de software. Sirve para probar la consola de administración en un navegador sin Windows.
//!
//! `cargo run -p nexus-client --example puente_ui -- 18600`

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::post;
use nexus_client::desktop::{allowed_get, approval_summary};
use nexus_client::{Client, DeviceSigner, SoftwareSigner, TrustMonitor, TrustStatus};
use nexus_server::api::{AppState, router};
use nexus_server::org::Org;
use nexus_server::store::Store;
use serde_json::{Value, json};

struct Perfil {
    client: Client,
    monitor: TrustMonitor,
    hpke: nexus_keyshare::DeviceKeyPair,
}

type Perfiles = Arc<Mutex<HashMap<String, Perfil>>>;

fn start_server() -> String {
    let dir = std::env::temp_dir().join(format!("nexus-puente-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let laura = SoftwareSigner::generate();
    let org = Org::bootstrap(
        "Bufete Demo S.A.S.",
        "Laura M.",
        "laura@bufete.example",
        "PC-LAURA",
        &hex::encode(laura.public_key_sec1()),
    );
    let dev = org.devices.keys().next().unwrap().clone();
    let store = Store::init(&dir, "nexuscube.com.co/trust/bufete-demo", org).unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<SocketAddr>();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(async move {
                let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                tx.send(l.local_addr().unwrap()).unwrap();
                axum::serve(l, router(AppState::new(store))).await.unwrap();
            });
    });
    let url = format!("http://{}", rx.recv().unwrap());
    std::fs::write(std::env::temp_dir().join("nexus-puente-laura.dev"), &dev).unwrap();
    // La llave de Laura se guarda en el proceso: se devuelve con el cliente.
    LAURA.lock().unwrap().replace((dev, laura));
    url
}

static LAURA: Mutex<Option<(String, SoftwareSigner)>> = Mutex::new(None);

fn seed(url: &str) -> HashMap<String, Perfil> {
    let (dev, key) = LAURA.lock().unwrap().take().unwrap();
    let laura = Client::new(url, Some(dev), Box::new(key));
    let alta = |nombre: &str, correo: &str, cargo: &str, f: Value| {
        let r = laura
            .post(
                "/v1/people",
                &json!({ "nombre": nombre, "correo": correo, "cargo": cargo, "funciones": f }),
            )
            .unwrap();
        let mut c = Client::new(url, None, Box::new(SoftwareSigner::generate()));
        c.enroll(
            r["codigo"].as_str().unwrap(),
            &format!("PC-{}", nombre.split(' ').next().unwrap().to_uppercase()),
        )
        .unwrap();
        (r["person_id"].as_str().unwrap().to_owned(), c)
    };
    let (_, ricardo) = alta(
        "Ricardo V.",
        "ricardo@bufete.example",
        "Socio",
        json!(["custodio"]),
    );
    let (_, sofia) = alta(
        "Sofía L.",
        "sofia@bufete.example",
        "Asistente",
        json!(["custodio"]),
    );
    let (andres_id, andres) = alta("Andrés R.", "andres@bufete.example", "Asociado", json!([]));
    let (camila_id, camila) = alta("Camila T.", "camila@bufete.example", "Asociado", json!([]));
    laura.post("/v1/setup/finish", &Value::Null).unwrap();
    let andina = laura
        .post("/v1/folders", &json!({ "nombre": "Constructora Andina" }))
        .unwrap()["folder_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let caso = laura
        .post(
            "/v1/folders",
            &json!({ "nombre": "Caso Ribera vs. Andina", "conflicto_con": andina }),
        )
        .unwrap()["folder_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let a = laura
        .post(
            &format!("/v1/folders/{andina}/access"),
            &json!({ "person_id": camila_id }),
        )
        .unwrap();
    ricardo
        .post(
            &format!(
                "/v1/approvals/{}/approve",
                a["approval_id"].as_str().unwrap()
            ),
            &Value::Null,
        )
        .unwrap();
    laura
        .post(
            &format!("/v1/folders/{caso}/access"),
            &json!({ "person_id": andres_id }),
        )
        .unwrap();
    let mut m = HashMap::new();
    for (n, c) in [
        ("laura", laura),
        ("ricardo", ricardo),
        ("sofia", sofia),
        ("andres", andres),
        ("camila", camila),
    ] {
        let monitor = TrustMonitor::new(c.trust_key().unwrap(), None);
        let hpke = nexus_keyshare::DeviceKeyPair::generate();
        c.register_hpke(&hpke).unwrap();
        m.insert(
            n.to_owned(),
            Perfil {
                client: c,
                monitor,
                hpke,
            },
        );
    }
    m
}

fn safe(id: &str) -> Result<String, String> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Ok(id.to_owned())
    } else {
        Err("identificador inválido".into())
    }
}

fn dispatch(p: &mut Perfil, cmd: &str, a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_owned();
    let c = &p.client;
    let e = |x: nexus_client::ClientError| x.to_string();
    match cmd {
        "unlock" => {
            let me = c.get("/v1/me").map_err(e)?;
            Ok(json!({ "usuario": me["nombre"], "organizacion": me["organizacion"] }))
        }
        "lock" => Ok(Value::Null),
        "activity" => Ok(json!([])),
        "list_compartments" => Ok(json!([
            { "id": "c-andina", "tipo": "cliente", "nombre": "Constructora Andina", "archivos": 12 },
            { "id": "c-114", "tipo": "caso", "nombre": "Caso 2026-114", "archivos": 4 },
        ])),
        "list_files" => Ok(json!([])),
        "add_files" => {
            // Simula a un ransomware que guarda 12 archivos cifrados seguidos en la carpeta.
            let id = s("id");
            let mut sen = SENTINEL.lock().unwrap();
            let ahora = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let mut guardados = 0;
            for i in 0..12u64 {
                if sen.congelada(&id).is_some() {
                    return Err(format!(
                        "Se guardaron {guardados} archivo(s). SENTINEL congeló esta carpeta (sólo lectura) por un posible ransomware. Revisa el aviso de SENTINEL arriba; tus versiones anteriores están intactas."
                    ));
                }
                let mut x = (i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let datos: Vec<u8> = (0..20_000)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        (x >> 24) as u8
                    })
                    .collect();
                let nombre = format!("Contrato {i}.pdf.locked");
                sen.observar(
                    ahora,
                    &id,
                    &nombre,
                    &nexus_sentinel::analizar(&nombre, &datos),
                );
                guardados += 1;
            }
            Ok(json!(guardados))
        }
        "sentinel_status" => {
            let sen = SENTINEL.lock().unwrap();
            let nombres = [
                ("c-andina", "Constructora Andina"),
                ("c-114", "Caso 2026-114"),
            ];
            let nom = |id: &str| nombres.iter().find(|n| n.0 == id).map(|n| n.1);
            let e = sen.estado();
            let alertas: Vec<Value> = e
                .alertas
                .iter()
                .rev()
                .map(|a| {
                    let mut v = serde_json::to_value(a).unwrap();
                    v["nombre_carpeta"] = json!(nom(&a.carpeta));
                    v
                })
                .collect();
            let congeladas: Vec<Value> = e
                .congeladas
                .iter()
                .map(|(id, c)| json!([id, nom(id), c.desde]))
                .collect();
            Ok(json!({ "alertas": alertas, "congeladas": congeladas, "simulacion": false }))
        }
        "sentinel_unfreeze" => {
            eprintln!("[Windows Hello simulado] descongelar {}", s("id"));
            SENTINEL
                .lock()
                .unwrap()
                .descongelar(0, &s("id"), "Laura")
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "sentinel_freeze" => {
            SENTINEL.lock().unwrap().congelar(0, &s("id"), "Laura");
            Ok(Value::Null)
        }
        "sentinel_suppress" => {
            eprintln!("[Windows Hello simulado] excepción {} h", a["horas"]);
            let ahora = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            SENTINEL
                .lock()
                .unwrap()
                .suprimir(
                    ahora,
                    &s("id"),
                    a["horas"].as_u64().unwrap_or(0) * 3600,
                    &s("motivo"),
                    "Laura",
                )
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "sentinel_ack" => {
            SENTINEL
                .lock()
                .unwrap()
                .atender(a["alerta"].as_u64().unwrap_or(0));
            Ok(Value::Null)
        }
        "ai_status" => Ok(
            json!({ "configurado": true, "nombre": "Jarvis", "endpoint": modelo_url(), "modelo": "jarvis" }),
        ),
        "ai_propose" => {
            let m = nexus_cipher_ai::LocalModel {
                nombre: "Jarvis".into(),
                endpoint: modelo_url(),
                modelo: "jarvis".into(),
            };
            let carpetas = vec![
                nexus_cipher_ai::CarpetaVisible {
                    id: "c-andina".into(),
                    nombre: "Constructora Andina".into(),
                },
                nexus_cipher_ai::CarpetaVisible {
                    id: "c-114".into(),
                    nombre: "Caso 2026-114".into(),
                },
            ];
            let ahora = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let off = a["offsetMin"].as_i64().unwrap_or(-300) as i32;
            let p = m
                .proponer(&s("peticion"), &carpetas, ahora, off)
                .map_err(|x| x.to_string())?;
            serde_json::to_value(p).map_err(|x| x.to_string())
        }
        "restore_at" => {
            eprintln!(
                "[Windows Hello simulado] restaurar {} al instante {}",
                s("id"),
                a["at"]
            );
            Ok(
                json!({ "restaurados": 4, "no_presentes": 0, "carpeta": "Recuperado con Jarvis", "ubicacion": "C:/NexusCube/Recuperado" }),
            )
        }
        "device_status" => Ok(
            json!({ "equipo": "PUENTE-DE-PRUEBAS", "windows": "No aplica (navegador de pruebas)", "ultimaSincronizacion": "—", "modoSinConexionHasta": null, "checks": [] }),
        ),
        "server_status" => Ok(json!({ "conectado": true, "url": "puente local" })),
        "admin_get" => {
            let path = s("path");
            if !allowed_get(&path) {
                return Err("consulta no permitida".into());
            }
            c.get(&path).map_err(e)
        }
        "admin_invite" => c
            .post(
                "/v1/people",
                &json!({ "nombre": s("nombre"), "correo": s("correo"), "cargo": s("cargo") }),
            )
            .map_err(e),
        "admin_action" => {
            let id = safe(&s("id"))?;
            let otro = a["otro"].as_str().map(safe).transpose()?;
            match (s("accion").as_str(), otro.as_deref()) {
                ("suspender", None) => c.post(&format!("/v1/people/{id}/suspend"), &Value::Null),
                ("baja", None) => c.post(&format!("/v1/people/{id}/offboarding"), &Value::Null),
                ("reactivar", None) => {
                    c.post(&format!("/v1/people/{id}/reactivation"), &Value::Null)
                }
                ("revocar_equipo", None) => {
                    c.post(&format!("/v1/devices/{id}/revoke"), &Value::Null)
                }
                ("rechazar", None) => c.post(&format!("/v1/approvals/{id}/reject"), &Value::Null),
                ("solicitar_acceso", Some(o)) => c.post(
                    &format!("/v1/folders/{id}/access"),
                    &json!({ "person_id": o }),
                ),
                ("retirar_acceso", Some(o)) => c.delete(&format!("/v1/folders/{id}/members/{o}")),
                _ => return Err("acción no permitida".into()),
            }
            .map_err(e)
        }
        "admin_approve" => {
            let id = safe(&s("id"))?;
            let list = c.get("/v1/approvals").map_err(e)?;
            let ap = list
                .as_array()
                .and_then(|l| l.iter().find(|x| x["id"] == id.as_str()))
                .cloned()
                .ok_or("la solicitud no existe")?;
            let texto = approval_summary(
                &ap,
                &c.get("/v1/people").map_err(e)?,
                &c.get("/v1/folders").map_err(e)?,
            );
            eprintln!("[Windows Hello simulado] {texto}");
            c.post(&format!("/v1/approvals/{id}/approve"), &Value::Null)
                .map_err(e)
        }
        "trust_check" => {
            let note = c.checkpoint_note().map_err(e)?;
            match p
                .monitor
                .check(&note, |x, y| c.consistency(x, y))
                .map_err(e)?
            {
                TrustStatus::Inicial(n) => Ok(json!({ "estado": "inicial", "entradas": n })),
                TrustStatus::Consistente { antes, ahora } => {
                    Ok(json!({ "estado": "consistente", "antes": antes, "entradas": ahora }))
                }
            }
        }
        "keys_sync" => {
            serde_json::to_value(c.sync_folder_keys(&p.hpke).map_err(e)?).map_err(|x| x.to_string())
        }
        other => Err(format!(
            "comando «{other}» no disponible en el puente de pruebas"
        )),
    }
}

async fn invoke(
    State(perfiles): State<Perfiles>,
    Path(quien): Path<String>,
    body: Bytes,
) -> impl IntoResponse {
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let out = tokio::task::spawn_blocking(move || {
        let mut map = perfiles.lock().unwrap();
        let p = map
            .get_mut(&quien)
            .ok_or_else(|| format!("persona desconocida: {quien}"))?;
        dispatch(p, req["cmd"].as_str().unwrap_or_default(), &req["args"])
    })
    .await
    .unwrap();
    axum::Json(match out {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e }),
    })
}

/// Modelo local simulado (interfaz de Ollama/LM Studio): propone «ayer a las 18:00» para la carpeta mencionada.
static MODELO: Mutex<Option<String>> = Mutex::new(None);
static SENTINEL: std::sync::LazyLock<Mutex<nexus_sentinel::Sentinel>> =
    std::sync::LazyLock::new(|| {
        Mutex::new(nexus_sentinel::Sentinel::new(
            Default::default(),
            Default::default(),
        ))
    });

fn modelo_url() -> String {
    MODELO.lock().unwrap().clone().unwrap_or_default()
}

fn start_fake_model() {
    let (tx, rx) = std::sync::mpsc::channel::<SocketAddr>();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async move {
            let app = Router::new()
                .route("/v1/models", axum::routing::get(|| async { axum::Json(json!({ "data": [{ "id": "jarvis" }] })) }))
                .route(
                    "/v1/chat/completions",
                    post(|body: Bytes| async move {
                        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let peticion = v["messages"][1]["content"].as_str().unwrap_or_default().rsplit("Petición de la persona:").next().unwrap_or_default().to_lowercase();
                        let ahora = v["messages"][1]["content"].as_str().unwrap_or_default().split("\"ahora\":\"").nth(1).unwrap_or("").chars().take(25).collect::<String>();
                        let carpeta = if peticion.contains("andina") { "c-andina" } else { "c-114" };
                        // Ayer a las 18:00 en la zona de «ahora».
                        let fecha = &ahora[..10];
                        let zona = &ahora[19..];
                        let ayer = { let d: u32 = fecha[8..10].parse().unwrap_or(2); format!("{}{:02}", &fecha[..8], d.saturating_sub(1).max(1)) };
                        let contenido = json!({ "carpeta_id": carpeta, "momento": format!("{ayer}T18:00:00{zona}"), "explicacion": "Entiendo que quieres la carpeta como estaba ayer a las 6 de la tarde." }).to_string();
                        axum::Json(json!({ "choices": [{ "message": { "content": contenido } }] }))
                    }),
                );
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(l.local_addr().unwrap()).unwrap();
            axum::serve(l, app).await.unwrap();
        });
    });
    *MODELO.lock().unwrap() = Some(format!("http://{}/v1", rx.recv().unwrap()));
}

fn main() {
    start_fake_model();
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(18600);
    let url = start_server();
    let perfiles: Perfiles = Arc::new(Mutex::new(seed(&url)));
    println!(
        "NEXUS Server en {url}; puente en http://127.0.0.1:{port}/invoke/<laura|ricardo|sofia|andres|camila>"
    );
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(async move {
            let app = Router::new()
                .route("/invoke/{quien}", post(invoke))
                .with_state(perfiles);
            let l = tokio::net::TcpListener::bind(("127.0.0.1", port))
                .await
                .unwrap();
            axum::serve(l, app).await.unwrap();
        });
}
