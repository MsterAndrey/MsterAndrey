//! Reparto de claves de carpeta entre equipos reales contra un NEXUS Server real.

use std::net::SocketAddr;

use nexus_client::{Client, DeviceSigner, SoftwareSigner};
use nexus_keyshare::DeviceKeyPair;
use nexus_server::api::{AppState, router};
use nexus_server::org::Org;
use nexus_server::store::Store;
use serde_json::{Value, json};

struct Persona {
    id: String,
    c: Client,
    k: DeviceKeyPair,
}

fn start(tag: &str) -> (String, Persona, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nexus-keys-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let key = SoftwareSigner::generate();
    let org = Org::bootstrap(
        "Bufete Demo",
        "Laura M.",
        "laura@demo.example",
        "PC-LAURA",
        &hex::encode(key.public_key_sec1()),
    );
    let (pid, dev) = (
        org.people.keys().next().unwrap().clone(),
        org.devices.keys().next().unwrap().clone(),
    );
    let store = Store::init(&dir, "nexuscube.com.co/trust/keys", org).unwrap();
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
    let laura = Persona {
        id: pid,
        c: Client::new(&url, Some(dev), Box::new(key)),
        k: DeviceKeyPair::generate(),
    };
    laura.c.register_hpke(&laura.k).unwrap();
    (url, laura, dir)
}

fn alta(admin: &Client, url: &str, nombre: &str, cargo: &str, f: Value) -> Persona {
    let r = admin.post("/v1/people", &json!({ "nombre": nombre, "correo": format!("{nombre}@demo.example"), "cargo": cargo, "funciones": f })).unwrap();
    let mut c = Client::new(url, None, Box::new(SoftwareSigner::generate()));
    c.enroll(r["codigo"].as_str().unwrap(), "PC").unwrap();
    let k = DeviceKeyPair::generate();
    let huella = c.register_hpke(&k).unwrap();
    assert_eq!(huella, nexus_keyshare::fingerprint(&k.public()));
    Persona {
        id: r["person_id"].as_str().unwrap().to_owned(),
        c,
        k,
    }
}

#[test]
fn la_clave_de_carpeta_llega_solo_a_los_miembros_y_rota_al_retirar_accesos() {
    let (url, laura, dir) = start("flow");
    let ricardo = alta(&laura.c, &url, "Ricardo", "Socio", json!(["custodio"]));
    let _sofia = alta(&laura.c, &url, "Sofia", "Asistente", json!(["custodio"]));
    let andres = alta(&laura.c, &url, "Andres", "Asociado", json!([]));
    laura.c.post("/v1/setup/finish", &Value::Null).unwrap();

    // Carpeta nueva: el equipo de Laura genera la clave de la época 1 y se la entrega a sí mismo.
    let f = laura
        .c
        .post("/v1/folders", &json!({ "nombre": "Caso 2026-114" }))
        .unwrap()["folder_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (e1, k1) = laura.c.folder_key(&f, &laura.k).unwrap();
    assert_eq!(e1, 1);
    // Pedirla otra vez devuelve la misma (no genera otra).
    assert_eq!(
        laura.c.folder_key(&f, &laura.k).unwrap().1.as_bytes(),
        k1.as_bytes()
    );

    // Ricardo (no miembro) no ve ni los sobres.
    assert_eq!(ricardo.c.folder_keys(&f).unwrap_err().status, 403);

    // Andrés obtiene acceso (aprueba Ricardo), pero hasta que un miembro se conecte no tiene la clave.
    let a = laura
        .c
        .post(
            &format!("/v1/folders/{f}/access"),
            &json!({ "person_id": andres.id }),
        )
        .unwrap();
    ricardo
        .c
        .post(
            &format!(
                "/v1/approvals/{}/approve",
                a["approval_id"].as_str().unwrap()
            ),
            &Value::Null,
        )
        .unwrap();
    assert!(
        andres
            .c
            .folder_key(&f, &andres.k)
            .unwrap_err()
            .message
            .contains("todavía no tiene la clave")
    );
    assert_eq!(laura.c.share_pending(&f, &laura.k).unwrap(), 1);
    assert_eq!(
        laura.c.share_pending(&f, &laura.k).unwrap(),
        0,
        "no se entrega dos veces"
    );
    let (_, k1_andres) = andres.c.folder_key(&f, &andres.k).unwrap();
    assert_eq!(
        k1_andres.as_bytes(),
        k1.as_bytes(),
        "Andrés recibe la misma clave"
    );

    // Un miembro no puede entregar la clave a quien no es miembro ni sobrescribir un sobre.
    let v = laura.c.folder_keys(&f).unwrap();
    let mine = v["mios"][0].clone();
    let ricardo_dev = ricardo.c.device_id().unwrap().to_owned();
    let e = andres
        .c
        .put_raw(&format!("/v1/folders/{f}/keys/{ricardo_dev}"), &mine)
        .unwrap_err();
    assert_eq!(e.status, 403, "{e}");
    let laura_dev = laura.c.device_id().unwrap().to_owned();
    assert_eq!(
        andres
            .c
            .put_raw(&format!("/v1/folders/{f}/keys/{laura_dev}"), &mine)
            .unwrap_err()
            .status,
        409
    );

    // Laura retira el acceso de Andrés: la carpeta pasa a la época 2 y la nueva clave no le llega.
    laura
        .c
        .delete(&format!("/v1/folders/{f}/members/{}", andres.id))
        .unwrap();
    assert_eq!(andres.c.folder_keys(&f).unwrap_err().status, 403);
    let (e2, k2) = laura.c.folder_key(&f, &laura.k).unwrap();
    assert_eq!(e2, 2);
    assert_ne!(
        k2.as_bytes(),
        k1.as_bytes(),
        "clave nueva tras retirar el acceso"
    );
    // Las versiones antiguas siguen abriéndose con la clave de su época.
    assert_eq!(
        laura.c.folder_key_at(&f, &laura.k, 1).unwrap().as_bytes(),
        k1.as_bytes()
    );

    // Todo quedó en NEXUS TRUST (sin claves, sólo hechos).
    let ent = laura.c.get("/v1/trust/entries?desde=0&limite=500").unwrap();
    let textos: Vec<&str> = ent["entradas"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["evento"]["que"].as_str())
        .collect();
    assert!(
        textos
            .iter()
            .any(|t| t.contains("Entregó la clave de «Caso 2026-114» (época 1) al equipo PC"))
    );
    assert!(
        textos
            .iter()
            .any(|t| t.contains("Registró la clave de cifrado del equipo"))
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn suspender_o_revocar_un_equipo_obliga_a_rotar() {
    let (url, laura, dir) = start("rot");
    let ricardo = alta(&laura.c, &url, "Ricardo", "Socio", json!(["custodio"]));
    let _sofia = alta(&laura.c, &url, "Sofia", "Asistente", json!(["custodio"]));
    let andres = alta(&laura.c, &url, "Andres", "Asociado", json!([]));
    laura.c.post("/v1/setup/finish", &Value::Null).unwrap();
    let f = laura
        .c
        .post("/v1/folders", &json!({ "nombre": "Caso" }))
        .unwrap()["folder_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let a = laura
        .c
        .post(
            &format!("/v1/folders/{f}/access"),
            &json!({ "person_id": andres.id }),
        )
        .unwrap();
    ricardo
        .c
        .post(
            &format!(
                "/v1/approvals/{}/approve",
                a["approval_id"].as_str().unwrap()
            ),
            &Value::Null,
        )
        .unwrap();
    laura.c.folder_key(&f, &laura.k).unwrap();
    assert_eq!(laura.c.folder_keys(&f).unwrap()["epoca"], 1);
    // Revocar el equipo de Andrés (p. ej., robado): la clave debe rotar aunque Andrés siga siendo miembro.
    let dev = andres.c.device_id().unwrap().to_owned();
    laura
        .c
        .post(&format!("/v1/devices/{dev}/revoke"), &Value::Null)
        .unwrap();
    let v = laura.c.folder_keys(&f).unwrap();
    assert_eq!(v["epoca"], 2);
    assert!(
        v["compromiso"].is_null(),
        "la época nueva aún no tiene clave"
    );
    let (_, k2) = laura.c.folder_key(&f, &laura.k).unwrap();
    assert_eq!(
        laura.c.folder_keys(&f).unwrap()["pendientes"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "el equipo revocado no figura"
    );
    let _ = k2;
    let _ = std::fs::remove_dir_all(dir);
}
