//! Pruebas de extremo a extremo de la API, con peticiones firmadas con ECDSA P-256 reales.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use http_body_util::BodyExt;
use nexus_server::api::{AppState, router};
use nexus_server::auth::canonical;
use nexus_server::org::Org;
use nexus_server::store::Store;
use nexus_trust::merkle::{verify_consistency, verify_inclusion};
use nexus_trust::note::{NoteVerifier, open_checkpoint};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Equipo de prueba con su clave P-256 (en producción, dentro del TPM).
struct Dev {
    id: String,
    key: SigningKey,
}

fn new_key(seed: u8) -> SigningKey {
    let mut b = [seed; 32];
    b[0] = 1;
    SigningKey::from_bytes(&b.into()).unwrap()
}

fn pk_hex(k: &SigningKey) -> String {
    hex::encode(k.verifying_key().to_encoded_point(false).as_bytes())
}

struct Env {
    app: Router,
    clock: Arc<AtomicU64>,
    nonce: AtomicU64,
    dir: std::path::PathBuf,
}

impl Env {
    fn new(tag: &str) -> (Self, Dev) {
        let dir = std::env::temp_dir().join(format!("nexus-server-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = new_key(11);
        let org = Org::bootstrap(
            "Bufete Demo",
            "Laura M.",
            "laura@demo.example",
            "PC-LAURA",
            &pk_hex(&key),
        );
        let device = org.devices.keys().next().unwrap().clone();
        let store = Store::init(&dir, "nexuscube.com.co/trust/bufete-demo", org).unwrap();
        let clock = Arc::new(AtomicU64::new(1_800_000_000));
        let c = clock.clone();
        let app = router(AppState::with_clock(
            store,
            Box::new(move || c.load(Ordering::Relaxed)),
        ));
        (
            Env {
                app,
                clock,
                nonce: AtomicU64::new(1),
                dir,
            },
            Dev { id: device, key },
        )
    }

    fn now(&self) -> u64 {
        self.clock.load(Ordering::Relaxed)
    }

    async fn send(&self, req: Request<Body>) -> (StatusCode, Value) {
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            code,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }

    fn signed(&self, dev: &Dev, method: &str, path: &str, body: Vec<u8>) -> Request<Body> {
        let ts = self.now();
        let nonce = format!("nonce-{:016}", self.nonce.fetch_add(1, Ordering::Relaxed));
        let sig: Signature = dev
            .key
            .sign(canonical(method, path, ts, &nonce, &body).as_bytes());
        Request::builder()
            .method(method)
            .uri(path)
            .header("x-nexus-device", &dev.id)
            .header("x-nexus-timestamp", ts.to_string())
            .header("x-nexus-nonce", nonce)
            .header("x-nexus-signature", B64.encode(sig.to_bytes()))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap()
    }

    async fn call(&self, dev: &Dev, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let b = if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&body).unwrap()
        };
        self.send(self.signed(dev, method, path, b)).await
    }

    /// Invita y registra el equipo de una persona.
    async fn onboard(
        &self,
        admin: &Dev,
        nombre: &str,
        cargo: &str,
        funciones: Value,
        seed: u8,
    ) -> (String, Dev) {
        let (c, r) = self
            .call(admin, "POST", "/v1/people", json!({ "nombre": nombre, "correo": format!("{seed}@demo.example"), "cargo": cargo, "funciones": funciones }))
            .await;
        assert_eq!(c, StatusCode::OK, "{r}");
        let key = new_key(seed);
        let req = Request::builder()
            .method("POST")
            .uri("/v1/enroll")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&json!({ "codigo": r["codigo"], "equipo": format!("PC-{seed}"), "public_key": pk_hex(&key) })).unwrap()))
            .unwrap();
        let (c2, r2) = self.send(req).await;
        assert_eq!(c2, StatusCode::OK, "{r2}");
        (
            r["person_id"].as_str().unwrap().to_owned(),
            Dev {
                id: r2["device_id"].as_str().unwrap().to_owned(),
                key,
            },
        )
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn sin_firma_o_con_firma_alterada_no_hay_acceso() {
    let (env, laura) = Env::new("auth");
    let (c, _) = env
        .send(
            Request::builder()
                .uri("/v1/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(c, StatusCode::UNAUTHORIZED);

    // Firma válida para otra ruta: rechazada.
    let mut req = env.signed(&laura, "GET", "/v1/people", Vec::new());
    *req.uri_mut() = "/v1/me".parse().unwrap();
    assert_eq!(env.send(req).await.0, StatusCode::UNAUTHORIZED);

    // Otra clave con el identificador de Laura: rechazada.
    let impostor = Dev {
        id: laura.id.clone(),
        key: new_key(99),
    };
    assert_eq!(
        env.call(&impostor, "GET", "/v1/me", Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );

    // Marca de tiempo fuera de margen.
    let req = env.signed(&laura, "GET", "/v1/me", Vec::new());
    env.clock.fetch_add(10_000, Ordering::Relaxed);
    assert_eq!(env.send(req).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn una_peticion_repetida_se_rechaza() {
    let (env, laura) = Env::new("replay");
    let req = env.signed(&laura, "GET", "/v1/me", Vec::new());
    let (parts, body) = req.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let again = Request::from_parts(parts.clone(), Body::from(bytes.clone()));
    assert_eq!(
        env.send(Request::from_parts(parts, Body::from(bytes)))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(env.send(again).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn flujo_completo_de_la_firma() {
    let (env, laura) = Env::new("flow");
    let (c, me) = env.call(&laura, "GET", "/v1/me", Value::Null).await;
    assert_eq!(c, StatusCode::OK);
    assert_eq!(me["nombre"], "Laura M.");

    let (_ricardo_id, ricardo) = env
        .onboard(&laura, "Ricardo V.", "Socio", json!(["custodio"]), 21)
        .await;
    let (andres_id, andres) = env
        .onboard(&laura, "Andrés R.", "Asociado", json!([]), 22)
        .await;
    let (_sofia_id, _sofia) = env
        .onboard(&laura, "Sofía L.", "Asistente", json!(["custodio"]), 23)
        .await;
    assert_eq!(
        env.call(&laura, "POST", "/v1/setup/finish", Value::Null)
            .await
            .0,
        StatusCode::OK
    );

    // Laura crea una carpeta y solicita acceso para Andrés.
    let (_, f) = env
        .call(
            &laura,
            "POST",
            "/v1/folders",
            json!({ "nombre": "Caso 2026-114" }),
        )
        .await;
    let folder = f["folder_id"].as_str().unwrap().to_owned();
    let (_, a) = env
        .call(
            &laura,
            "POST",
            &format!("/v1/folders/{folder}/access"),
            json!({ "person_id": andres_id }),
        )
        .await;
    let approval = a["approval_id"].as_str().unwrap().to_owned();

    // Andrés aún no puede subir ni leer copias de la carpeta.
    let blob_path = format!("/v1/blobs/{folder}/obj-1/1");
    assert_eq!(
        env.send(env.signed(&andres, "PUT", &blob_path, b"cifrado".to_vec()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    // Ricardo no es miembro de la carpeta, pero la solicitud le dice qué aprueba (y nada más).
    let (_, lista) = env
        .call(&ricardo, "GET", "/v1/approvals", Value::Null)
        .await;
    let sol = lista
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == approval.as_str())
        .unwrap();
    assert_eq!(sol["nombres"][&folder], "Caso 2026-114");
    let (_, carpetas) = env.call(&ricardo, "GET", "/v1/folders", Value::Null).await;
    assert!(
        carpetas.as_array().unwrap().is_empty(),
        "no ve la lista de carpetas"
    );

    // Laura no puede autoaprobar; Ricardo sí aprueba.
    assert_eq!(
        env.call(
            &laura,
            "POST",
            &format!("/v1/approvals/{approval}/approve"),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (c, r) = env
        .call(
            &ricardo,
            "POST",
            &format!("/v1/approvals/{approval}/approve"),
            Value::Null,
        )
        .await;
    assert_eq!(c, StatusCode::OK, "{r}");
    assert_eq!(r["estado"], "aprobada");

    // Ahora Andrés sube una versión cifrada; es inmutable.
    let (c, r) = env
        .send(env.signed(
            &andres,
            "PUT",
            &blob_path,
            b"NCOB...bytes cifrados".to_vec(),
        ))
        .await;
    assert_eq!(c, StatusCode::OK, "{r}");
    assert_eq!(
        env.send(env.signed(&andres, "PUT", &blob_path, b"sobrescribir".to_vec()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let res = env
        .app
        .clone()
        .oneshot(env.signed(&laura, "GET", &blob_path, Vec::new()))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        &res.into_body().collect().await.unwrap().to_bytes()[..],
        b"NCOB...bytes cifrados"
    );

    // Laura retira el acceso: inmediato.
    assert_eq!(
        env.call(
            &laura,
            "DELETE",
            &format!("/v1/folders/{folder}/members/{andres_id}"),
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        env.send(env.signed(&andres, "GET", &blob_path, Vec::new()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Suspender a Andrés deja su equipo sin acceso a la API.
    assert_eq!(
        env.call(
            &laura,
            "POST",
            &format!("/v1/people/{andres_id}/suspend"),
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        env.call(&andres, "GET", "/v1/me", Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn el_registro_trust_es_verificable_por_un_tercero() {
    let (env, laura) = Env::new("trust");
    let (_, key) = env
        .send(
            Request::builder()
                .uri("/v1/trust/key")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let pk: [u8; 32] = hex::decode(key["public_key"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let verifier = NoteVerifier::from_public(key["nombre"].as_str().unwrap(), &pk).unwrap();

    let note1 = env
        .send(
            Request::builder()
                .uri("/v1/trust/checkpoint")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .1;
    let (cp1, _) = open_checkpoint(note1.as_str().unwrap(), &verifier).unwrap();

    // Cada acción devuelve un recibo; se puede probar su inclusión en el checkpoint siguiente.
    let (_, f) = env
        .call(
            &laura,
            "POST",
            "/v1/folders",
            json!({ "nombre": "Caso auditado" }),
        )
        .await;
    let recibo = f["recibo"].as_u64().unwrap();
    let note2 = env
        .send(
            Request::builder()
                .uri("/v1/trust/checkpoint")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .1;
    let (cp2, _) = open_checkpoint(note2.as_str().unwrap(), &verifier).unwrap();
    assert!(cp2.size > cp1.size);

    let (_, inc) = env
        .send(
            Request::builder()
                .uri(format!(
                    "/v1/trust/inclusion?index={recibo}&size={}",
                    cp2.size
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let leaf: [u8; 32] = B64
        .decode(inc["leaf_hash"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let proof: Vec<[u8; 32]> = inc["proof"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| B64.decode(h.as_str().unwrap()).unwrap().try_into().unwrap())
        .collect();
    assert_eq!(
        verify_inclusion(&leaf, recibo, cp2.size, &proof, &cp2.root),
        Ok(())
    );

    let (_, con) = env
        .send(
            Request::builder()
                .uri(format!(
                    "/v1/trust/consistency?old={}&new={}",
                    cp1.size, cp2.size
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let cproof: Vec<[u8; 32]> = con["proof"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| B64.decode(h.as_str().unwrap()).unwrap().try_into().unwrap())
        .collect();
    assert_eq!(
        verify_consistency(cp1.size, cp2.size, &cproof, &cp1.root, &cp2.root),
        Ok(())
    );

    // Los eventos (con nombres) exigen autenticación.
    assert_eq!(
        env.send(
            Request::builder()
                .uri("/v1/trust/entries")
                .body(Body::empty())
                .unwrap()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (c, e) = env
        .call(&laura, "GET", "/v1/trust/entries?desde=0", Value::Null)
        .await;
    assert_eq!(c, StatusCode::OK);
    assert!(e["entradas"].as_array().unwrap().iter().any(|x| {
        x["evento"]["que"]
            .as_str()
            .unwrap_or("")
            .contains("Caso auditado")
    }));
}

#[tokio::test]
async fn el_estado_sobrevive_al_reinicio_y_detecta_recortes_del_registro() {
    let dir = std::env::temp_dir().join(format!("nexus-server-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let key = new_key(11);
    let org = Org::bootstrap(
        "Bufete Demo",
        "Laura M.",
        "laura@demo.example",
        "PC-LAURA",
        &pk_hex(&key),
    );
    let laura_id = org.people.keys().next().unwrap().clone();
    {
        let mut s = Store::init(&dir, "nexuscube.com.co/trust/r", org).unwrap();
        s.commit(|o| o.create_folder(1, &laura_id, "Persistente", None))
            .unwrap();
    }
    let s = Store::open(&dir).unwrap();
    assert!(s.org.folders.values().any(|f| f.nombre == "Persistente"));
    drop(s);
    // Recortar la última entrada del registro TRUST: el servidor se niega a arrancar.
    let log = dir.join("trust.log");
    let text = std::fs::read_to_string(&log).unwrap();
    let cut: String = text
        .lines()
        .take(text.lines().count() - 1)
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&log, cut).unwrap();
    assert!(Store::open(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
