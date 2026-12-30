use nexus_client::desktop::{ServerConfig, allowed_get, approval_summary, validate_server_url};
use nexus_trust::note::{Checkpoint, NoteSigner};
use serde_json::json;

#[test]
fn solo_https_salvo_en_este_equipo() {
    assert!(validate_server_url("https://nexus.bufete.example").is_ok());
    assert!(validate_server_url("http://127.0.0.1:8443").is_ok());
    assert!(validate_server_url("http://localhost:8443").is_ok());
    assert!(validate_server_url("http://nexus.bufete.example").is_err());
    assert!(validate_server_url("ftp://x").is_err());
}

#[test]
fn la_interfaz_solo_pide_consultas_permitidas() {
    assert!(allowed_get("/v1/people"));
    assert!(!allowed_get("/v1/blobs/f/o/1"));
    assert!(!allowed_get("/v1/people/p-1/suspend"));
    assert!(!allowed_get("/v1/people?x=1"));
}

#[test]
fn el_texto_de_aprobacion_lo_compone_el_motor() {
    let people =
        json!([{ "id": "p-1", "nombre": "Laura M." }, { "id": "p-4", "nombre": "Andrés R." }]);
    let folders = json!([{ "id": "f-9", "nombre": "Caso 2026-114" }]);
    let a = json!({ "accion": { "tipo": "acceso", "folder": "f-9", "person": "p-4" }, "solicitante": "p-1" });
    assert_eq!(
        approval_summary(&a, &people, &folders),
        "Aprobar: dar acceso a Andrés R. a la carpeta «Caso 2026-114». Solicitada por Laura M."
    );
    // Quien aprueba puede no ver la carpeta: entonces usa los nombres que adjunta el servidor a la solicitud.
    let c = json!({ "accion": { "tipo": "acceso", "folder": "f-12", "person": "p-4" }, "solicitante": "p-1", "nombres": { "f-12": "Caso Ribera vs. Andina" } });
    assert!(approval_summary(&c, &people, &json!([])).contains("«Caso Ribera vs. Andina»"));
    let b = json!({ "accion": { "tipo": "baja", "person": "p-4" }, "solicitante": "p-1" });
    assert!(approval_summary(&b, &people, &folders).contains("dar de baja a Andrés R."));
}

#[test]
fn la_conexion_guardada_conserva_la_clave_fijada_y_el_ultimo_checkpoint() {
    let key = NoteSigner::from_seed("nexuscube.com.co/trust/x", &[5u8; 32]).unwrap();
    let mut cfg = ServerConfig {
        url: "https://nexus.example".into(),
        device_id: "d-7".into(),
        trust_name: "nexuscube.com.co/trust/x".into(),
        trust_public: hex::encode(key.verifier().public()),
        last_checkpoint: None,
        hpke_huella: None,
    };
    let mut m = cfg.monitor().unwrap();
    let note = key.sign(&Checkpoint {
        origin: "nexuscube.com.co/trust/x".into(),
        size: 3,
        root: [1; 32],
    });
    m.check(&note, |_, _| Ok(Vec::new())).unwrap();
    cfg.remember(&m);

    let path = std::env::temp_dir().join(format!("nexus-cfg-{}.json", std::process::id()));
    cfg.save(&path).unwrap();
    let back = ServerConfig::load(&path).unwrap().unwrap();
    assert_eq!(back, cfg);
    // El monitor reconstruido rechaza un rollback respecto al checkpoint guardado.
    let mut m2 = back.monitor().unwrap();
    let older = key.sign(&Checkpoint {
        origin: "nexuscube.com.co/trust/x".into(),
        size: 2,
        root: [1; 32],
    });
    assert!(m2.check(&older, |_, _| Ok(Vec::new())).is_err());
    let _ = std::fs::remove_file(path);
}
