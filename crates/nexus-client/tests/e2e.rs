//! Extremo a extremo: servidor NEXUS real escuchando en un puerto local + clientes con llaves distintas.

use std::net::SocketAddr;

use nexus_client::{Client, ClientError, SoftwareSigner, TrustMonitor, TrustStatus};
use nexus_server::api::{AppState, router};
use nexus_server::org::Org;
use nexus_server::store::Store;
use nexus_trust::note::{Checkpoint, NoteSigner, open_checkpoint};
use serde_json::json;

/// Arranca el servidor en un hilo propio y devuelve su URL y el identificador del equipo de la administradora.
fn start_server(tag: &str, admin: &SoftwareSigner) -> (String, String, std::path::PathBuf) {
    use nexus_client::DeviceSigner;
    let dir = std::env::temp_dir().join(format!("nexus-client-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let org = Org::bootstrap(
        "Bufete Demo",
        "Laura M.",
        "laura@demo.example",
        "PC-LAURA",
        &hex::encode(admin.public_key_sec1()),
    );
    let device = org.devices.keys().next().unwrap().clone();
    let store = Store::init(&dir, "nexuscube.com.co/trust/e2e", org).unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<SocketAddr>();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(listener.local_addr().unwrap()).unwrap();
            axum::serve(listener, router(AppState::new(store)))
                .await
                .unwrap();
        });
    });
    let addr = rx.recv().unwrap();
    (format!("http://{addr}"), device, dir)
}

fn onboard(
    admin: &Client,
    url: &str,
    nombre: &str,
    cargo: &str,
    funciones: serde_json::Value,
) -> (String, Client) {
    let r = admin
        .post("/v1/people", &json!({ "nombre": nombre, "correo": format!("{}@demo.example", nombre.to_lowercase().replace(' ', ".")), "cargo": cargo, "funciones": funciones }))
        .unwrap();
    let mut c = Client::new(url, None, Box::new(SoftwareSigner::generate()));
    c.enroll(r["codigo"].as_str().unwrap(), &format!("PC-{nombre}"))
        .unwrap();
    (r["person_id"].as_str().unwrap().to_owned(), c)
}

#[test]
fn flujo_real_entre_equipos_con_el_cliente_como_testigo() {
    let laura_key = SoftwareSigner::generate();
    let (url, laura_dev, dir) = start_server("flow", &laura_key);
    let laura = Client::new(&url, Some(laura_dev), Box::new(laura_key));

    // La clave de TRUST se fija la primera vez (en producción se verifica por un canal aparte, docs/18).
    let mut monitor = TrustMonitor::new(laura.trust_key().unwrap(), None);
    assert!(matches!(
        monitor
            .check(&laura.checkpoint_note().unwrap(), |a, b| laura
                .consistency(a, b))
            .unwrap(),
        TrustStatus::Inicial(_)
    ));

    assert_eq!(laura.get("/v1/me").unwrap()["nombre"], "Laura M.");
    let (_ricardo_id, ricardo) = onboard(&laura, &url, "Ricardo V", "Socio", json!(["custodio"]));
    let (_sofia_id, _sofia) = onboard(&laura, &url, "Sofia L", "Asistente", json!(["custodio"]));
    let (andres_id, andres) = onboard(&laura, &url, "Andres R", "Asociado", json!([]));
    laura.post("/v1/setup/finish", &json!(null)).unwrap();

    let folder = laura
        .post("/v1/folders", &json!({ "nombre": "Caso 2026-114" }))
        .unwrap()["folder_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let approval = laura
        .post(
            &format!("/v1/folders/{folder}/access"),
            &json!({ "person_id": andres_id }),
        )
        .unwrap()["approval_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Autoaprobación rechazada con un mensaje legible.
    let e = laura
        .post(&format!("/v1/approvals/{approval}/approve"), &json!(null))
        .unwrap_err();
    assert_eq!(e.status, 403);
    assert!(e.message.contains("propias solicitudes"), "{e}");
    let r = ricardo
        .post(&format!("/v1/approvals/{approval}/approve"), &json!(null))
        .unwrap();
    assert_eq!(r["estado"], "aprobada");

    // Copia cifrada: Andrés sube, Laura descarga; nadie sobrescribe.
    let subida = andres
        .put_blob(&folder, "obj-1", 1, b"NCOB-bytes-cifrados")
        .unwrap();
    assert_eq!(
        laura.get_blob(&folder, "obj-1", 1).unwrap(),
        b"NCOB-bytes-cifrados"
    );
    assert_eq!(
        andres
            .put_blob(&folder, "obj-1", 1, b"otro")
            .unwrap_err()
            .status,
        409
    );

    // El registro creció de forma consistente y el recibo de la subida está incluido.
    let note = laura.checkpoint_note().unwrap();
    assert!(matches!(
        monitor
            .check(&note, |a, b| laura.consistency(a, b))
            .unwrap(),
        TrustStatus::Consistente { .. }
    ));
    let cp = monitor.last().unwrap().clone();
    laura
        .verify_receipt(subida["recibo"].as_u64().unwrap(), &cp)
        .unwrap();

    // Retirar el acceso es inmediato para el cliente de Andrés.
    laura
        .delete(&format!("/v1/folders/{folder}/members/{andres_id}"))
        .unwrap();
    assert_eq!(
        andres.get_blob(&folder, "obj-1", 1).unwrap_err().status,
        403
    );

    // Un equipo sin registrar no puede firmar peticiones.
    let anon = Client::new(&url, None, Box::new(SoftwareSigner::generate()));
    assert!(anon.get("/v1/me").is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn el_monitor_detecta_firma_falsa_rollback_y_vista_dividida() {
    let key = NoteSigner::from_seed("nexuscube.com.co/trust/m", &[4u8; 32]).unwrap();
    let cp = |size, b| Checkpoint {
        origin: "nexuscube.com.co/trust/m".into(),
        size,
        root: [b; 32],
    };
    let mut m = TrustMonitor::new(key.verifier(), None);
    let no_proof = |_: u64, _: u64| -> Result<Vec<[u8; 32]>, ClientError> { Ok(Vec::new()) };

    assert!(matches!(
        m.check(&key.sign(&cp(5, 1)), no_proof).unwrap(),
        TrustStatus::Inicial(5)
    ));
    // Firma de otra clave con el mismo nombre.
    let impostor = NoteSigner::from_seed("nexuscube.com.co/trust/m", &[9u8; 32]).unwrap();
    assert!(
        m.check(&impostor.sign(&cp(6, 2)), no_proof)
            .unwrap_err()
            .message
            .contains("firma inválida")
    );
    // Rollback.
    assert!(
        m.check(&key.sign(&cp(3, 1)), no_proof)
            .unwrap_err()
            .message
            .contains("retrocedió")
    );
    // Vista dividida.
    assert!(
        m.check(&key.sign(&cp(5, 7)), no_proof)
            .unwrap_err()
            .message
            .contains("vista dividida")
    );
    // Crecimiento sin prueba válida (reescritura).
    assert!(
        m.check(&key.sign(&cp(8, 3)), no_proof)
            .unwrap_err()
            .message
            .contains("no es consistente")
    );
    // El monitor conserva el último checkpoint bueno.
    let (good, _) = open_checkpoint(&key.sign(&cp(5, 1)), &key.verifier()).unwrap();
    assert_eq!(m.last(), Some(&good));
}

/// El texto canónico del cliente es idéntico al del servidor (si no, ninguna firma verificaría).
#[test]
fn canonical_identico_al_del_servidor() {
    for (m, p, b) in [
        ("GET", "/v1/me", &b""[..]),
        ("POST", "/v1/people?x=1", b"{\"a\":1}"),
        ("PUT", "/v1/blobs/f/o/1", b"\x00\xff"),
    ] {
        assert_eq!(
            nexus_client::canonical(m, p, 42, "nonce-1234567890ab", b),
            nexus_server::auth::canonical(m, p, 42, "nonce-1234567890ab", b)
        );
    }
}
