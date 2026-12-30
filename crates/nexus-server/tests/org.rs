//! Reglas de la organización (núcleo puro, sin HTTP).

use std::collections::BTreeSet;

use nexus_server::org::{
    APPROVAL_TTL, Cargo, EstadoPersona, EstadoSolicitud, Funcion, Org, OrgError,
};

const T: u64 = 1_000_000;

/// Bufete con: Laura (socia, admin+custodio), Ricardo (socio, custodio), Andrés (asociado), Camila (asociada).
fn bufete() -> (Org, String, String, String, String) {
    let mut o = Org::bootstrap(
        "Bufete Demo",
        "Laura M.",
        "laura@demo.example",
        "PC-LAURA",
        "pk-laura",
    );
    let laura = o.people.keys().next().unwrap().clone();
    let alta = |o: &mut Org, n: &str, c: &str, cargo, f: BTreeSet<Funcion>, pk: &str| {
        let (id, _) = o
            .invite(T, &laura, n, c, cargo, f, &format!("h-{pk}"))
            .unwrap();
        o.enroll(T, &format!("h-{pk}"), &format!("PC-{pk}"), pk)
            .unwrap();
        id
    };
    let ricardo = alta(
        &mut o,
        "Ricardo V.",
        "ricardo@demo.example",
        Cargo::Socio,
        [Funcion::Custodio].into(),
        "pk-ricardo",
    );
    let andres = alta(
        &mut o,
        "Andrés R.",
        "andres@demo.example",
        Cargo::Asociado,
        BTreeSet::new(),
        "pk-andres",
    );
    let camila = alta(
        &mut o,
        "Camila T.",
        "camila@demo.example",
        Cargo::Asociado,
        BTreeSet::new(),
        "pk-camila",
    );
    o.finish_setup(T, &laura).unwrap();
    (o, laura, ricardo, andres, camila)
}

#[test]
fn invitacion_y_registro_de_equipo_de_un_solo_uso() {
    let (mut o, laura, ..) = bufete();
    let (id, _) = o
        .invite(
            T,
            &laura,
            "Jorge P.",
            "jorge@demo.example",
            Cargo::Asistente,
            BTreeSet::new(),
            "h-jorge",
        )
        .unwrap();
    assert_eq!(o.people[&id].estado, EstadoPersona::Invitado);
    o.enroll(T, "h-jorge", "PC-JORGE", "pk-jorge").unwrap();
    assert_eq!(o.people[&id].estado, EstadoPersona::Activo);
    assert!(
        matches!(
            o.enroll(T, "h-jorge", "OTRO", "pk-otro"),
            Err(OrgError::NoAutorizado(_))
        ),
        "el código no se reutiliza"
    );
    assert!(matches!(
        o.enroll(T, "h-falso", "OTRO", "pk-otro"),
        Err(OrgError::NoAutorizado(_))
    ));
}

#[test]
fn solo_administracion_de_identidad_invita_y_suspende() {
    let (mut o, _laura, _ricardo, andres, camila) = bufete();
    assert!(matches!(
        o.invite(
            T,
            &andres,
            "X",
            "x@demo.example",
            Cargo::Asistente,
            BTreeSet::new(),
            "h"
        ),
        Err(OrgError::NoAutorizado(_))
    ));
    assert!(matches!(
        o.suspend(T, &andres, &camila),
        Err(OrgError::NoAutorizado(_))
    ));
}

#[test]
fn tras_la_configuracion_inicial_las_funciones_privilegiadas_requieren_dos_custodios() {
    let (mut o, laura, ricardo, andres, _) = bufete();
    assert!(!o.configuracion_inicial);
    assert!(matches!(
        o.invite(
            T,
            &laura,
            "Nuevo",
            "nuevo@demo.example",
            Cargo::Socio,
            [Funcion::Custodio].into(),
            "h"
        ),
        Err(OrgError::NoAutorizado(_))
    ));
    // La solicitud necesita 2 custodios distintos de quien solicita y de la persona afectada: sólo queda Ricardo.
    assert!(matches!(
        o.request_functions(T, &laura, &andres, [Funcion::Custodio].into()),
        Err(OrgError::Conflicto(_))
    ));
    let _ = ricardo;
}

#[test]
fn suspender_es_inmediato_y_revoca_equipos() {
    let (mut o, laura, _, andres, _) = bufete();
    o.suspend(T, &laura, &andres).unwrap();
    assert_eq!(o.people[&andres].estado, EstadoPersona::Suspendido);
    assert!(
        o.devices
            .values()
            .filter(|d| d.person_id == andres)
            .all(|d| !d.activo)
    );
    let dev = o
        .devices
        .values()
        .find(|d| d.person_id == andres)
        .unwrap()
        .id
        .clone();
    assert!(o.actor_of(&dev).is_err(), "un equipo revocado no actúa");
    assert!(
        matches!(o.suspend(T, &laura, &laura), Err(OrgError::Invalido(_))),
        "nadie se suspende a sí mismo"
    );
}

#[test]
fn acceso_lo_aprueba_el_responsable_y_nadie_se_autoaprueba() {
    let (mut o, laura, ricardo, andres, camila) = bufete();
    let (f, _) = o.create_folder(T, &laura, "Caso 2026-114", None).unwrap();
    // Laura (responsable) solicita para Andrés: aprueba otro socio (Ricardo), no ella.
    let (a, _) = o.request_access(T, &laura, &f, &andres).unwrap();
    assert!(
        matches!(o.approve(T, &laura, &a), Err(OrgError::NoAutorizado(_))),
        "autoaprobación"
    );
    assert!(
        matches!(o.approve(T, &camila, &a), Err(OrgError::NoAutorizado(_))),
        "persona no autorizada"
    );
    assert_eq!(
        o.approve(T, &ricardo, &a).unwrap().0,
        EstadoSolicitud::Aprobada
    );
    assert!(o.is_member(&andres, &f));
    // Retirar es inmediato.
    o.revoke_access(T, &laura, &f, &andres).unwrap();
    assert!(!o.is_member(&andres, &f));
}

#[test]
fn conflicto_de_intereses_bloquea_el_acceso() {
    let (mut o, laura, ricardo, _andres, camila) = bufete();
    let (andina, _) = o
        .create_folder(T, &laura, "Constructora Andina", None)
        .unwrap();
    let (ribera, _) = o
        .create_folder(T, &laura, "Caso Ribera vs. Andina", Some(&andina))
        .unwrap();
    let (a, _) = o.request_access(T, &laura, &andina, &camila).unwrap();
    o.approve(T, &ricardo, &a).unwrap();
    match o.request_access(T, &laura, &ribera, &camila) {
        Err(OrgError::Conflicto(m)) => assert!(m.contains("Conflicto de intereses")),
        other => panic!("debía bloquearse: {other:?}"),
    }
}

#[test]
fn la_baja_necesita_dos_custodios_y_lo_revoca_todo() {
    let (mut o, laura, ricardo, andres, camila) = bufete();
    // Camila pasa a custodia durante... no: tras la configuración, sólo hay dos custodios (Laura y Ricardo).
    // Laura solicita la baja de Andrés: los aprobadores serían custodios distintos de Laura y Andrés → sólo Ricardo.
    assert!(
        matches!(
            o.request_offboarding(T, &laura, &andres),
            Err(OrgError::Conflicto(_))
        ),
        "no hay 2 custodios disponibles"
    );
    // Con un tercer custodio (vía configuración inicial en otra organización) sí funciona:
    let mut o2 = Org::bootstrap("Firma", "Ana", "ana@x.example", "PC", "pk-ana");
    let ana = o2.people.keys().next().unwrap().clone();
    let alta = |o: &mut Org, n: &str, f: BTreeSet<Funcion>| {
        let (id, _) = o
            .invite(
                T,
                &ana,
                n,
                &format!("{n}@x.example"),
                Cargo::Socio,
                f,
                &format!("h-{n}"),
            )
            .unwrap();
        o.enroll(T, &format!("h-{n}"), "PC", &format!("pk-{n}"))
            .unwrap();
        id
    };
    let b = alta(&mut o2, "b", [Funcion::Custodio].into());
    let c = alta(&mut o2, "c", [Funcion::Custodio].into());
    let d = alta(&mut o2, "d", BTreeSet::new());
    o2.finish_setup(T, &ana).unwrap();
    let (a, _) = o2.request_offboarding(T, &ana, &d).unwrap();
    assert_eq!(o2.approve(T, &b, &a).unwrap().0, EstadoSolicitud::Pendiente);
    assert!(
        matches!(o2.approve(T, &b, &a), Err(OrgError::Invalido(_))),
        "no se aprueba dos veces"
    );
    assert_eq!(o2.approve(T, &c, &a).unwrap().0, EstadoSolicitud::Aprobada);
    assert_eq!(o2.people[&d].estado, EstadoPersona::Baja);
    let _ = (ricardo, camila);
}

#[test]
fn las_solicitudes_caducan() {
    let (mut o, laura, ricardo, andres, _) = bufete();
    let (f, _) = o.create_folder(T, &laura, "Caso", None).unwrap();
    let (a, _) = o.request_access(T, &laura, &f, &andres).unwrap();
    assert!(matches!(
        o.approve(T + APPROVAL_TTL + 1, &ricardo, &a),
        Err(OrgError::Invalido(_))
    ));
    assert_eq!(o.approvals[&a].estado, EstadoSolicitud::Caducada);
}

#[test]
fn solo_los_socios_crean_carpetas_y_solo_miembros_acceden() {
    let (mut o, laura, _, andres, camila) = bufete();
    assert!(matches!(
        o.create_folder(T, &andres, "X", None),
        Err(OrgError::NoAutorizado(_))
    ));
    let (f, _) = o.create_folder(T, &laura, "Caso", None).unwrap();
    assert!(o.is_member(&laura, &f));
    assert!(!o.is_member(&camila, &f));
    // La administración de identidad no obtiene acceso al contenido por serlo: Laura es miembro por ser responsable.
}

#[test]
fn reactivar_necesita_otro_administrador() {
    let (mut o, laura, _, andres, _) = bufete();
    o.suspend(T, &laura, &andres).unwrap();
    // No hay otro administrador de identidad: la solicitud no puede crearse.
    assert!(matches!(
        o.request_reactivation(T, &laura, &andres),
        Err(OrgError::Conflicto(_))
    ));
}
