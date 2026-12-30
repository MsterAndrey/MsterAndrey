//! Reglas de la organización (núcleo puro, sin HTTP).

use std::collections::BTreeSet;

use nexus_server::org::{
    APPROVAL_TTL, Cargo, EstadoPersona, EstadoSolicitud, Funcion, MIN_CUSTODIOS, Org, OrgError,
};

const T: u64 = 1_000_000;

struct B {
    o: Org,
    laura: String,
    ricardo: String,
    sofia: String,
    andres: String,
    camila: String,
}

fn alta(o: &mut Org, admin: &str, n: &str, cargo: Cargo, f: BTreeSet<Funcion>) -> String {
    let (id, _) = o
        .invite(
            T,
            admin,
            n,
            &format!("{n}@demo.example"),
            cargo,
            f,
            &format!("h-{n}"),
        )
        .unwrap();
    o.enroll(T, &format!("h-{n}"), &format!("PC-{n}"), &format!("pk-{n}"))
        .unwrap();
    id
}

/// Bufete con tres custodios: Laura (socia, administración + custodia), Ricardo (socio) y Sofía (persona de confianza).
fn bufete() -> B {
    let mut o = Org::bootstrap(
        "Bufete Demo",
        "Laura M.",
        "laura@demo.example",
        "PC-LAURA",
        "pk-laura",
    );
    let laura = o.people.keys().next().unwrap().clone();
    let ricardo = alta(
        &mut o,
        &laura,
        "Ricardo",
        Cargo::Socio,
        [Funcion::Custodio].into(),
    );
    let sofia = alta(
        &mut o,
        &laura,
        "Sofia",
        Cargo::Asistente,
        [Funcion::Custodio].into(),
    );
    let andres = alta(&mut o, &laura, "Andres", Cargo::Asociado, BTreeSet::new());
    let camila = alta(&mut o, &laura, "Camila", Cargo::Asociado, BTreeSet::new());
    o.finish_setup(T, &laura).unwrap();
    B {
        o,
        laura,
        ricardo,
        sofia,
        andres,
        camila,
    }
}

#[test]
fn hacen_falta_tres_custodios_para_cerrar_la_configuracion() {
    assert_eq!(MIN_CUSTODIOS, 3);
    let mut o = Org::bootstrap("Firma", "Ana", "ana@x.example", "PC", "pk-ana");
    let ana = o.people.keys().next().unwrap().clone();
    alta(
        &mut o,
        &ana,
        "Beto",
        Cargo::Socio,
        [Funcion::Custodio].into(),
    );
    assert!(
        matches!(o.finish_setup(T, &ana), Err(OrgError::Conflicto(m)) if m.contains("3 custodios"))
    );
    alta(
        &mut o,
        &ana,
        "Carla",
        Cargo::Asistente,
        [Funcion::Custodio].into(),
    );
    o.finish_setup(T, &ana).unwrap();
    assert!(
        matches!(o.finish_setup(T, &ana), Err(OrgError::Invalido(_))),
        "irreversible y una sola vez"
    );
}

#[test]
fn invitacion_y_registro_de_equipo_de_un_solo_uso() {
    let mut b = bufete();
    let (id, _) =
        b.o.invite(
            T,
            &b.laura,
            "Jorge P.",
            "jorge@demo.example",
            Cargo::Asistente,
            BTreeSet::new(),
            "h-jorge",
        )
        .unwrap();
    assert_eq!(b.o.people[&id].estado, EstadoPersona::Invitado);
    b.o.enroll(T, "h-jorge", "PC-JORGE", "pk-jorge").unwrap();
    assert_eq!(b.o.people[&id].estado, EstadoPersona::Activo);
    assert!(
        matches!(
            b.o.enroll(T, "h-jorge", "OTRO", "pk-otro"),
            Err(OrgError::NoAutorizado(_))
        ),
        "el código no se reutiliza"
    );
    assert!(matches!(
        b.o.enroll(T, "h-falso", "OTRO", "pk-otro"),
        Err(OrgError::NoAutorizado(_))
    ));
}

#[test]
fn solo_administracion_de_identidad_invita_y_suspende() {
    let mut b = bufete();
    assert!(matches!(
        b.o.invite(
            T,
            &b.andres,
            "X",
            "x@demo.example",
            Cargo::Asistente,
            BTreeSet::new(),
            "h"
        ),
        Err(OrgError::NoAutorizado(_))
    ));
    assert!(matches!(
        b.o.suspend(T, &b.andres, &b.camila),
        Err(OrgError::NoAutorizado(_))
    ));
}

#[test]
fn tras_la_configuracion_las_funciones_privilegiadas_requieren_dos_custodios() {
    let mut b = bufete();
    assert!(!b.o.configuracion_inicial);
    assert!(matches!(
        b.o.invite(
            T,
            &b.laura,
            "Nuevo",
            "nuevo@demo.example",
            Cargo::Socio,
            [Funcion::Custodio].into(),
            "h"
        ),
        Err(OrgError::NoAutorizado(_))
    ));
    let (a, _) =
        b.o.request_functions(T, &b.laura, &b.andres, [Funcion::Auditor].into())
            .unwrap();
    assert!(
        matches!(
            b.o.approve(T, &b.andres, &a),
            Err(OrgError::NoAutorizado(_))
        ),
        "la persona afectada no aprueba"
    );
    assert_eq!(
        b.o.approve(T, &b.ricardo, &a).unwrap().0,
        EstadoSolicitud::Pendiente
    );
    assert_eq!(
        b.o.approve(T, &b.sofia, &a).unwrap().0,
        EstadoSolicitud::Aprobada
    );
    assert!(b.o.people[&b.andres].funciones.contains(&Funcion::Auditor));
}

#[test]
fn suspender_es_inmediato_y_revoca_equipos() {
    let mut b = bufete();
    b.o.suspend(T, &b.laura, &b.andres).unwrap();
    assert_eq!(b.o.people[&b.andres].estado, EstadoPersona::Suspendido);
    let dev =
        b.o.devices
            .values()
            .find(|d| d.person_id == b.andres)
            .unwrap()
            .id
            .clone();
    assert!(b.o.actor_of(&dev).is_err(), "un equipo revocado no actúa");
    assert!(
        matches!(
            b.o.suspend(T, &b.laura, &b.laura),
            Err(OrgError::Invalido(_))
        ),
        "nadie se suspende a sí mismo"
    );
}

#[test]
fn acceso_lo_aprueba_el_responsable_y_nadie_se_autoaprueba() {
    let mut b = bufete();
    let (f, _) =
        b.o.create_folder(T, &b.laura, "Caso 2026-114", None)
            .unwrap();
    // Laura (responsable) solicita para Andrés: aprueba otro socio (Ricardo), no ella.
    let (a, _) = b.o.request_access(T, &b.laura, &f, &b.andres).unwrap();
    assert!(
        matches!(b.o.approve(T, &b.laura, &a), Err(OrgError::NoAutorizado(_))),
        "autoaprobación"
    );
    assert!(
        matches!(
            b.o.approve(T, &b.camila, &a),
            Err(OrgError::NoAutorizado(_))
        ),
        "persona no autorizada"
    );
    assert_eq!(
        b.o.approve(T, &b.ricardo, &a).unwrap().0,
        EstadoSolicitud::Aprobada
    );
    assert!(b.o.is_member(&b.andres, &f));
    b.o.revoke_access(T, &b.laura, &f, &b.andres).unwrap();
    assert!(!b.o.is_member(&b.andres, &f), "retirar es inmediato");
}

#[test]
fn conflicto_de_intereses_bloquea_el_acceso() {
    let mut b = bufete();
    let (andina, _) =
        b.o.create_folder(T, &b.laura, "Constructora Andina", None)
            .unwrap();
    let (ribera, _) =
        b.o.create_folder(T, &b.laura, "Caso Ribera vs. Andina", Some(&andina))
            .unwrap();
    let (a, _) = b.o.request_access(T, &b.laura, &andina, &b.camila).unwrap();
    b.o.approve(T, &b.ricardo, &a).unwrap();
    match b.o.request_access(T, &b.laura, &ribera, &b.camila) {
        Err(OrgError::Conflicto(m)) => assert!(m.contains("Conflicto de intereses")),
        other => panic!("debía bloquearse: {other:?}"),
    }
}

#[test]
fn la_baja_necesita_dos_custodios_y_lo_revoca_todo() {
    let mut b = bufete();
    let (f, _) = b.o.create_folder(T, &b.laura, "Caso", None).unwrap();
    let (a0, _) = b.o.request_access(T, &b.laura, &f, &b.andres).unwrap();
    b.o.approve(T, &b.ricardo, &a0).unwrap();
    let (a, _) = b.o.request_offboarding(T, &b.laura, &b.andres).unwrap();
    assert!(matches!(
        b.o.approve(T, &b.laura, &a),
        Err(OrgError::NoAutorizado(_))
    ));
    assert_eq!(
        b.o.approve(T, &b.ricardo, &a).unwrap().0,
        EstadoSolicitud::Pendiente
    );
    assert!(
        matches!(b.o.approve(T, &b.ricardo, &a), Err(OrgError::Invalido(_))),
        "no se aprueba dos veces"
    );
    assert_eq!(
        b.o.approve(T, &b.sofia, &a).unwrap().0,
        EstadoSolicitud::Aprobada
    );
    assert_eq!(b.o.people[&b.andres].estado, EstadoPersona::Baja);
    assert!(!b.o.is_member(&b.andres, &f));
    assert!(
        b.o.devices
            .values()
            .filter(|d| d.person_id == b.andres)
            .all(|d| !d.activo)
    );
}

#[test]
fn las_solicitudes_caducan() {
    let mut b = bufete();
    let (f, _) = b.o.create_folder(T, &b.laura, "Caso", None).unwrap();
    let (a, _) = b.o.request_access(T, &b.laura, &f, &b.andres).unwrap();
    assert!(matches!(
        b.o.approve(T + APPROVAL_TTL + 1, &b.ricardo, &a),
        Err(OrgError::Invalido(_))
    ));
    assert_eq!(b.o.approvals[&a].estado, EstadoSolicitud::Caducada);
}

#[test]
fn solo_los_socios_crean_carpetas() {
    let mut b = bufete();
    assert!(matches!(
        b.o.create_folder(T, &b.andres, "X", None),
        Err(OrgError::NoAutorizado(_))
    ));
    let (f, _) = b.o.create_folder(T, &b.laura, "Caso", None).unwrap();
    assert!(b.o.is_member(&b.laura, &f));
    assert!(!b.o.is_member(&b.camila, &f));
}

#[test]
fn reactivar_necesita_otro_administrador() {
    let mut b = bufete();
    b.o.suspend(T, &b.laura, &b.andres).unwrap();
    assert!(matches!(
        b.o.request_reactivation(T, &b.laura, &b.andres),
        Err(OrgError::Conflicto(_))
    ));
}

mod claves {
    use super::*;
    use nexus_server::org::Sobre;

    fn sobre(epoca: u64, compromiso: &str) -> Sobre {
        Sobre {
            suite: 1,
            epoca,
            enc: "ZW5j".into(),
            ct: "Y3Q=".into(),
            compromiso: compromiso.into(),
            autor: String::new(),
        }
    }
    fn dev(o: &Org, p: &str) -> String {
        o.devices
            .values()
            .find(|d| d.person_id == p)
            .unwrap()
            .id
            .clone()
    }

    #[test]
    fn reglas_de_los_sobres() {
        let mut b = bufete();
        let (f, _) = b.o.create_folder(T, &b.laura, "Caso", None).unwrap();
        let (dl, da) = (dev(&b.o, &b.laura), dev(&b.o, &b.andres));
        let c1 = "a".repeat(64);
        // Sin clave HPKE registrada, el equipo no puede recibir sobres.
        assert!(matches!(
            b.o.put_sobre(T, &dl, &f, &dl, sobre(1, &c1)),
            Err(OrgError::Invalido(_))
        ));
        b.o.register_hpke(T, &dl, &"1".repeat(64), "h").unwrap();
        assert!(
            matches!(
                b.o.register_hpke(T, &dl, &"2".repeat(64), "h"),
                Err(OrgError::Conflicto(_))
            ),
            "una sola vez"
        );
        b.o.register_hpke(T, &da, &"3".repeat(64), "h").unwrap();
        // Suite desconocida y época equivocada.
        let mut s = sobre(1, &c1);
        s.suite = 9;
        assert!(matches!(
            b.o.put_sobre(T, &dl, &f, &dl, s),
            Err(OrgError::Invalido(_))
        ));
        assert!(matches!(
            b.o.put_sobre(T, &dl, &f, &dl, sobre(2, &c1)),
            Err(OrgError::Conflicto(_))
        ));
        b.o.put_sobre(T, &dl, &f, &dl, sobre(1, &c1)).unwrap();
        // Andrés no es miembro: ni entrega ni recibe, ni ve la carpeta.
        assert!(matches!(
            b.o.put_sobre(T, &da, &f, &dl, sobre(1, &c1)),
            Err(OrgError::NoAutorizado(_))
        ));
        assert!(matches!(
            b.o.put_sobre(T, &dl, &f, &da, sobre(1, &c1)),
            Err(OrgError::NoAutorizado(_))
        ));
        assert!(b.o.keys_view(&da, &f).is_err());
        // Con acceso, aparece como pendiente; un compromiso distinto en la misma época se rechaza.
        let (a, _) = b.o.request_access(T, &b.laura, &f, &b.andres).unwrap();
        b.o.approve(T, &b.ricardo, &a).unwrap();
        assert_eq!(b.o.keys_view(&dl, &f).unwrap().pendientes.len(), 1);
        assert!(matches!(
            b.o.put_sobre(T, &dl, &f, &da, sobre(1, &"b".repeat(64))),
            Err(OrgError::Conflicto(_))
        ));
        b.o.put_sobre(T, &dl, &f, &da, sobre(1, &c1)).unwrap();
        assert!(b.o.keys_view(&dl, &f).unwrap().pendientes.is_empty());
        assert_eq!(b.o.keys_view(&da, &f).unwrap().mios.len(), 1);
        // Retirar el acceso sube la época; la baja de un miembro también.
        b.o.revoke_access(T, &b.laura, &f, &b.andres).unwrap();
        assert_eq!(b.o.folders[&f].epoca, 2);
        assert!(b.o.keys_view(&dl, &f).unwrap().compromiso.is_none());
    }
}
