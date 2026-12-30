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
        "list_compartments" | "activity" => Ok(json!([])),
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

fn main() {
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
