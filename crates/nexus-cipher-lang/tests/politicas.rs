use nexus_cipher_lang::{Efecto, compile, evaluate};
use proptest::prelude::*;
use serde_json::{Value, json};

const BUFETE: &str = include_str!("../ejemplos/bufete.cipher");

fn base() -> Value {
    serde_json::from_str(include_str!("../ejemplos/peticion.json")).unwrap()
}

fn decide(req: &Value) -> nexus_cipher_lang::Decision {
    evaluate(&compile(BUFETE).unwrap(), req)
}

#[test]
fn el_ejemplo_de_la_especificacion_compila() {
    let p = compile(BUFETE).unwrap();
    assert_eq!(p.module, "bufete.vault.policies");
    assert_eq!(p.version, 3);
    assert_eq!(p.policies.len(), 4);
    assert_eq!(
        p.policies[0].doc.as_deref(),
        Some("Los miembros del grupo propietario pueden leer si su equipo cumple la postura.")
    );
}

#[test]
fn miembro_con_postura_y_aal2_lee() {
    let d = decide(&base());
    assert_eq!(d.efecto, Efecto::Permit, "{d:?}");
    assert_eq!(d.motivo, "Permitido por la política «read_compartment».");
    assert_eq!(d.traza[0].resultado, "aplica");
}

#[test]
fn forbid_prevalece_sobre_permit() {
    let mut r = base();
    r["resource"]["classification"] = json!("Restricted");
    let d = decide(&r);
    assert_eq!(d.efecto, Efecto::Deny);
    assert!(d.motivo.contains("read_restricted_without_aal3"));
    r["request"]["assurance"] = json!("AAL3");
    assert_eq!(decide(&r).efecto, Efecto::Permit);
}

#[test]
fn denegar_por_defecto() {
    let mut r = base();
    r["principal"]["groups"] = json!(["otro-caso"]);
    let d = decide(&r);
    assert_eq!(d.efecto, Efecto::Deny);
    assert!(d.motivo.contains("ninguna política"));
    let mut r = base();
    r["action"] = json!("vault::Delete");
    assert_eq!(decide(&r).efecto, Efecto::Deny);
}

#[test]
fn un_atributo_ausente_nunca_concede() {
    // Falta la postura del equipo: el permit falla y no aplica.
    let mut r = base();
    r["device"] = json!({});
    let d = decide(&r);
    assert_eq!(d.efecto, Efecto::Deny);
    assert!(
        d.traza[0]
            .resultado
            .starts_with("error: falta el atributo «posture»"),
        "{:?}",
        d.traza[0]
    );
    // Falta la clasificación: el forbid no se puede evaluar y deniega por seguridad.
    let mut r = base();
    r["resource"]
        .as_object_mut()
        .unwrap()
        .remove("classification");
    let d = decide(&r);
    assert_eq!(d.efecto, Efecto::Deny);
    assert!(d.motivo.contains("no se pudo evaluar"));
    // Un valor de nivel inventado tampoco.
    let mut r = base();
    r["request"]["assurance"] = json!("AAL9");
    assert_eq!(decide(&r).efecto, Efecto::Deny);
}

#[test]
fn exportar_queda_pendiente_de_dos_custodios() {
    let mut r = base();
    r["action"] = json!("vault::Export");
    let d = decide(&r);
    assert_eq!(d.efecto, Efecto::Pending, "{d:?}");
    assert_eq!(d.aprobaciones.len(), 1);
    let a = &d.aprobaciones[0];
    assert_eq!(
        (a.quorum, a.de.as_str(), a.excluyendo.clone(), a.expira_s),
        (2, "group(\"custodians\")", Some(json!("p-4")), Some(86_400))
    );
    // Sin ser miembro: denegado, aunque haya regla de aprobación.
    r["principal"]["groups"] = json!([]);
    assert_eq!(decide(&r).efecto, Efecto::Deny);
}

#[test]
fn es_determinista() {
    let r = base();
    assert_eq!(decide(&r), decide(&r));
}

#[test]
fn desbordamiento_y_division_por_cero_deniegan() {
    let p = compile("module m version 1\npermit a when request.n * 9223372036854775807 > 0\npermit b when 10 / request.cero == 1").unwrap();
    let d = evaluate(&p, &json!({ "request": { "n": 2, "cero": 0 } }));
    assert_eq!(d.efecto, Efecto::Deny);
    assert!(d.traza[0].resultado.contains("desbordamiento"));
    assert!(d.traza[1].resultado.contains("división por cero"));
}

#[test]
fn errores_de_compilacion_con_posicion() {
    let casos = [
        (
            "module m version 1\npermit a when usuario.admin",
            "nombre desconocido «usuario»",
        ),
        (
            "module m version 1\npermit a when leer_disco()",
            "llamadas a funciones no están permitidas",
        ),
        (
            "module m version 1\npermit a when true\npermit a when true",
            "repetida",
        ),
        (
            "module m version 1\npermit a when 1 == \"uno\"",
            "no se puede comparar",
        ),
        (
            "module m version 1\npermit a when true quorum 2 of group(\"x\")",
            "sólo se usa en require_approval",
        ),
        (
            "module m version 1\nrequire_approval a when true",
            "necesita «quorum",
        ),
        (
            "module m version 1\npermit a when \"sin cerrar",
            "texto sin cerrar",
        ),
        (
            "module m version 1\nentity X { a: Int }",
            "todavía no está soportado",
        ),
        (
            "module m version 1\npermit a when 5",
            "debe ser un booleano",
        ),
        (
            "module m version 1\npermit a when true and 3",
            "se esperaba un booleano",
        ),
        (
            "module m version 1\npermit a when AAL2 < \"x\"",
            "no tiene orden",
        ),
        ("module m version 1", "no tiene políticas"),
        (
            "module m version 1\nrequire_approval a when true quorum 0 of group(\"x\")",
            "entre 1 y 20",
        ),
        (
            "module m version 1\nrequire_approval a when true quorum 1 of group(\"x\") expires 90d",
            "hasta 30d",
        ),
    ];
    for (src, esperado) in casos {
        let e = compile(src).unwrap_err();
        assert!(e.msg.contains(esperado), "{src:?} → {e}");
        assert!(e.pos.line >= 1);
    }
    let e = compile("module m version 1\npermit a when\n   usuario").unwrap_err();
    assert_eq!((e.pos.line, e.pos.col), (3, 4));
}

#[test]
fn entradas_hostiles_no_tumban_el_compilador() {
    let profundo = format!(
        "module m version 1\npermit a when {}true{}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    assert!(
        compile(&profundo)
            .unwrap_err()
            .msg
            .contains("demasiado anidada")
    );
    let nots = format!(
        "module m version 1\npermit a when {}true",
        "not ".repeat(5000)
    );
    assert!(
        compile(&nots)
            .unwrap_err()
            .msg
            .contains("demasiado anidada")
    );
    let grande = "x".repeat(300 * 1024);
    assert!(
        compile(&grande)
            .unwrap_err()
            .msg
            .contains("demasiado grande")
    );
}

proptest! {
    #[test]
    fn compilar_texto_arbitrario_nunca_falla_de_forma_abrupta(s in "\\PC{0,400}") {
        let _ = compile(&s);
    }

    #[test]
    fn peticiones_arbitrarias_nunca_permiten_sin_ser_miembro(
        grupos in proptest::collection::vec("[a-z0-9-]{1,12}", 0..4),
        nivel in "[A-Z0-9]{0,5}",
        cifrado in any::<bool>(),
    ) {
        prop_assume!(!grupos.iter().any(|g| g == "caso-2026-114"));
        let mut r = base();
        r["principal"]["groups"] = json!(grupos);
        r["request"]["assurance"] = json!(nivel);
        r["device"]["posture"]["disk_encrypted"] = json!(cifrado);
        prop_assert_eq!(decide(&r).efecto, Efecto::Deny);
    }
}
