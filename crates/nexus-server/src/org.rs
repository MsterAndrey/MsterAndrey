//! Núcleo de reglas de la organización (sin HTTP, sin E/S): puro y determinista para poder probarlo a fondo.
//!
//! Reglas (ADR-0007, ADR-0011, docs/06):
//! - Administrar personas no da acceso al contenido: aquí no existe ninguna operación sobre el contenido cifrado.
//! - Reducir permisos es inmediato; ampliarlos crea una solicitud que deben aprobar otras personas.
//! - Nadie aprueba sus propias solicitudes; sólo aprueban las personas autorizadas; las solicitudes caducan.
//! - Asignar funciones privilegiadas (administración de identidad, custodio) requiere dos custodios, salvo durante
//!   la configuración inicial, que se cierra de forma explícita e irreversible.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Custodios activos mínimos para cerrar la configuración inicial (decisión P-E1: con dos no se podría dar de baja a nadie).
pub const MIN_CUSTODIOS: usize = 3;

/// Validez de una solicitud: 24 horas.
pub const APPROVAL_TTL: u64 = 24 * 60 * 60;

pub type PersonId = String;
pub type DeviceId = String;
pub type FolderId = String;
pub type ApprovalId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cargo {
    Socio,
    Asociado,
    Asistente,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Funcion {
    AdminIdentidad,
    Custodio,
    Auditor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoPersona {
    Invitado,
    Activo,
    Suspendido,
    Baja,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: PersonId,
    pub nombre: String,
    pub correo: String,
    pub cargo: Cargo,
    pub funciones: BTreeSet<Funcion>,
    pub estado: EstadoPersona,
    /// SHA-256 (hex) del código de invitación de un solo uso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitacion: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    pub person_id: PersonId,
    pub nombre: String,
    /// Clave pública ECDSA P-256 (SEC1, en hex). En producción, generada dentro del TPM.
    pub public_key: String,
    pub activo: bool,
    /// Clave pública HPKE (X25519, hex) para recibir claves de carpeta. Se registra una sola vez.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hpke_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: FolderId,
    pub nombre: String,
    pub responsable: PersonId,
    /// Carpeta contraparte: nadie puede ser miembro de ambas (conflicto de intereses).
    pub conflicto_con: Option<FolderId>,
    pub miembros: BTreeSet<PersonId>,
    /// Época de la clave de carpeta. Sube cada vez que alguien pierde el acceso (hay que rotar la clave).
    #[serde(default = "epoca_inicial")]
    pub epoca: u64,
    /// Compromiso público de la clave de cada época (lo fija el primer sobre de la época).
    #[serde(default)]
    pub compromisos: BTreeMap<u64, String>,
    /// Sobres con la clave cifrada para cada equipo: clave `"{época}:{equipo}"`. El servidor no puede abrirlos.
    #[serde(default)]
    pub sobres: BTreeMap<String, Sobre>,
}

fn epoca_inicial() -> u64 {
    1
}

/// Sobre HPKE con la clave de carpeta para un equipo (ver `nexus-keyshare`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sobre {
    pub suite: u16,
    pub epoca: u64,
    pub enc: String,
    pub ct: String,
    pub compromiso: String,
    /// Equipo que lo entregó.
    pub autor: DeviceId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Accion {
    Acceso {
        folder: FolderId,
        person: PersonId,
    },
    Exportacion {
        folder: FolderId,
    },
    Baja {
        person: PersonId,
    },
    Reactivar {
        person: PersonId,
    },
    Funciones {
        person: PersonId,
        funciones: BTreeSet<Funcion>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoSolicitud {
    Pendiente,
    Aprobada,
    Rechazada,
    Caducada,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub id: ApprovalId,
    pub accion: Accion,
    pub solicitante: PersonId,
    pub aprobadores: BTreeSet<PersonId>,
    pub requeridas: usize,
    pub aprobaciones: Vec<(PersonId, u64)>,
    pub estado: EstadoSolicitud,
    pub creada: u64,
    pub expira: u64,
}

/// Errores de reglas. Los mensajes se muestran tal cual en la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrgError {
    NoAutorizado(&'static str),
    NoExiste(&'static str),
    Conflicto(String),
    Invalido(&'static str),
}

impl core::fmt::Display for OrgError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OrgError::NoAutorizado(m) => write!(f, "No autorizado: {m}"),
            OrgError::NoExiste(m) => write!(f, "No existe: {m}"),
            OrgError::Conflicto(m) => f.write_str(m),
            OrgError::Invalido(m) => write!(f, "Solicitud inválida: {m}"),
        }
    }
}

impl std::error::Error for OrgError {}

/// Evento resultante de una acción (se registra en NEXUS TRUST antes de aplicarse).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub ts: u64,
    pub actor: PersonId,
    pub que: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objeto: Option<String>,
}

/// Estado completo de la organización.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Org {
    pub nombre: String,
    pub configuracion_inicial: bool,
    pub people: BTreeMap<PersonId, Person>,
    pub devices: BTreeMap<DeviceId, Device>,
    pub folders: BTreeMap<FolderId, Folder>,
    pub approvals: BTreeMap<ApprovalId, Approval>,
    seq: u64,
}

pub(crate) type R<T> = Result<(T, Event), OrgError>;

pub(crate) fn ev(ts: u64, actor: &str, que: impl Into<String>, objeto: Option<&str>) -> Event {
    Event {
        ts,
        actor: actor.to_owned(),
        que: que.into(),
        objeto: objeto.map(str::to_owned),
    }
}

impl Org {
    /// Crea la organización con su primera persona (Socio, administración de identidad y custodio) y su equipo.
    #[must_use]
    pub fn bootstrap(
        nombre: &str,
        admin_nombre: &str,
        admin_correo: &str,
        device_nombre: &str,
        public_key: &str,
    ) -> Self {
        let mut org = Org {
            nombre: nombre.to_owned(),
            configuracion_inicial: true,
            people: BTreeMap::new(),
            devices: BTreeMap::new(),
            folders: BTreeMap::new(),
            approvals: BTreeMap::new(),
            seq: 0,
        };
        let pid = org.next("p");
        org.people.insert(
            pid.clone(),
            Person {
                id: pid.clone(),
                nombre: admin_nombre.to_owned(),
                correo: admin_correo.to_owned(),
                cargo: Cargo::Socio,
                funciones: [Funcion::AdminIdentidad, Funcion::Custodio].into(),
                estado: EstadoPersona::Activo,
                invitacion: None,
            },
        );
        let did = org.next("d");
        org.devices.insert(
            did.clone(),
            Device {
                id: did,
                person_id: pid,
                nombre: device_nombre.to_owned(),
                public_key: public_key.to_owned(),
                activo: true,
                hpke_key: None,
            },
        );
        org
    }

    fn next(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}-{}", self.seq)
    }

    pub(crate) fn person(&self, id: &str) -> Result<&Person, OrgError> {
        self.people.get(id).ok_or(OrgError::NoExiste("persona"))
    }

    pub(crate) fn folder(&self, id: &str) -> Result<&Folder, OrgError> {
        self.folders.get(id).ok_or(OrgError::NoExiste("carpeta"))
    }

    /// Persona activa detrás de un equipo activo.
    ///
    /// # Errors
    /// Si el equipo o la persona no existen o no están activos.
    pub fn actor_of(&self, device: &str) -> Result<&Person, OrgError> {
        let d = self
            .devices
            .get(device)
            .ok_or(OrgError::NoAutorizado("equipo desconocido"))?;
        if !d.activo {
            return Err(OrgError::NoAutorizado("el equipo está revocado"));
        }
        let p = self.person(&d.person_id)?;
        if p.estado != EstadoPersona::Activo {
            return Err(OrgError::NoAutorizado("la persona no está activa"));
        }
        Ok(p)
    }

    fn require(&self, actor: &str, f: Funcion) -> Result<&Person, OrgError> {
        let p = self.person(actor)?;
        if p.estado != EstadoPersona::Activo || !p.funciones.contains(&f) {
            return Err(OrgError::NoAutorizado(match f {
                Funcion::AdminIdentidad => "requiere la función de administración de identidad",
                Funcion::Custodio => "requiere la función de custodio",
                Funcion::Auditor => "requiere la función de auditoría",
            }));
        }
        Ok(p)
    }

    fn active_with(&self, f: Funcion, except: &[&str]) -> BTreeSet<PersonId> {
        self.people
            .values()
            .filter(|p| {
                p.estado == EstadoPersona::Activo
                    && p.funciones.contains(&f)
                    && !except.contains(&p.id.as_str())
            })
            .map(|p| p.id.clone())
            .collect()
    }

    fn new_approval(
        &mut self,
        now: u64,
        actor: &str,
        accion: Accion,
        aprobadores: BTreeSet<PersonId>,
        requeridas: usize,
        que: String,
    ) -> R<ApprovalId> {
        if aprobadores.len() < requeridas {
            return Err(OrgError::Conflicto(format!(
                "No hay suficientes personas habilitadas para aprobarla (se necesitan {requeridas}, hay {}).",
                aprobadores.len()
            )));
        }
        let id = self.next("a");
        self.approvals.insert(
            id.clone(),
            Approval {
                id: id.clone(),
                accion,
                solicitante: actor.to_owned(),
                aprobadores,
                requeridas,
                aprobaciones: Vec::new(),
                estado: EstadoSolicitud::Pendiente,
                creada: now,
                expira: now + APPROVAL_TTL,
            },
        );
        Ok((id.clone(), ev(now, actor, que, Some(&id))))
    }

    /// Invita a una persona. Devuelve su identificador; el código de invitación lo genera la capa superior.
    ///
    /// # Errors
    /// Sin función de administración de identidad, correo repetido o funciones privilegiadas fuera de la configuración inicial.
    // Cada parámetro es un dato distinto de la invitación; agruparlos no aporta claridad.
    #[allow(clippy::too_many_arguments)]
    pub fn invite(
        &mut self,
        now: u64,
        actor: &str,
        nombre: &str,
        correo: &str,
        cargo: Cargo,
        funciones: BTreeSet<Funcion>,
        invitacion_hash: &str,
    ) -> R<PersonId> {
        self.require(actor, Funcion::AdminIdentidad)?;
        if nombre.trim().is_empty() || !correo.contains('@') {
            return Err(OrgError::Invalido("nombre o correo"));
        }
        if self
            .people
            .values()
            .any(|p| p.correo.eq_ignore_ascii_case(correo))
        {
            return Err(OrgError::Conflicto(
                "Ya existe una persona con ese correo.".into(),
            ));
        }
        let privilegiadas = funciones
            .iter()
            .any(|f| matches!(f, Funcion::AdminIdentidad | Funcion::Custodio));
        if privilegiadas && !self.configuracion_inicial {
            return Err(OrgError::NoAutorizado(
                "las funciones privilegiadas se asignan con una solicitud aprobada por dos custodios",
            ));
        }
        let id = self.next("p");
        self.people.insert(
            id.clone(),
            Person {
                id: id.clone(),
                nombre: nombre.trim().to_owned(),
                correo: correo.to_owned(),
                cargo,
                funciones,
                estado: EstadoPersona::Invitado,
                invitacion: Some(invitacion_hash.to_owned()),
            },
        );
        Ok((
            id.clone(),
            ev(
                now,
                actor,
                format!("Invitó a {} ({cargo:?})", nombre.trim()),
                Some(&id),
            ),
        ))
    }

    /// Registra el equipo de una persona invitada con su código de invitación (de un solo uso).
    ///
    /// # Errors
    /// Código inválido o ya usado.
    pub fn enroll(
        &mut self,
        now: u64,
        invitacion_hash: &str,
        device_nombre: &str,
        public_key: &str,
    ) -> R<DeviceId> {
        let pid = self
            .people
            .values()
            .find(|p| {
                p.estado == EstadoPersona::Invitado
                    && p.invitacion.as_deref() == Some(invitacion_hash)
            })
            .map(|p| p.id.clone())
            .ok_or(OrgError::NoAutorizado(
                "código de invitación inválido o ya usado",
            ))?;
        if self.devices.values().any(|d| d.public_key == public_key) {
            return Err(OrgError::Conflicto(
                "Esa clave de equipo ya está registrada.".into(),
            ));
        }
        let did = self.next("d");
        self.devices.insert(
            did.clone(),
            Device {
                id: did.clone(),
                person_id: pid.clone(),
                nombre: device_nombre.to_owned(),
                public_key: public_key.to_owned(),
                activo: true,
                hpke_key: None,
            },
        );
        let p = self.people.get_mut(&pid).expect("existe");
        p.estado = EstadoPersona::Activo;
        p.invitacion = None;
        Ok((
            did.clone(),
            ev(
                now,
                &pid,
                format!("Registró el equipo {device_nombre}"),
                Some(&did),
            ),
        ))
    }

    /// Cierra la configuración inicial. Exige al menos [`MIN_CUSTODIOS`] custodios activos. Irreversible.
    ///
    /// # Errors
    /// Sin función de administración o con menos de dos custodios.
    pub fn finish_setup(&mut self, now: u64, actor: &str) -> R<()> {
        self.require(actor, Funcion::AdminIdentidad)?;
        if !self.configuracion_inicial {
            return Err(OrgError::Invalido(
                "la configuración inicial ya estaba cerrada",
            ));
        }
        if self.active_with(Funcion::Custodio, &[]).len() < MIN_CUSTODIOS {
            return Err(OrgError::Conflicto(format!(
                "Se necesitan al menos {MIN_CUSTODIOS} custodios activos antes de cerrar la configuración inicial."
            )));
        }
        self.configuracion_inicial = false;
        Ok((
            (),
            ev(
                now,
                actor,
                "Cerró la configuración inicial: desde ahora las funciones privilegiadas requieren dos custodios",
                None,
            ),
        ))
    }

    /// Suspende a una persona: inmediato y reversible (con aprobación).
    ///
    /// # Errors
    /// Sin función de administración, o intento de suspenderse a sí mismo.
    pub fn suspend(&mut self, now: u64, actor: &str, person: &str) -> R<()> {
        self.require(actor, Funcion::AdminIdentidad)?;
        if actor == person {
            return Err(OrgError::Invalido("no puedes suspenderte a ti mismo"));
        }
        let nombre = self.person(person)?.nombre.clone();
        self.people.get_mut(person).expect("existe").estado = EstadoPersona::Suspendido;
        for d in self.devices.values_mut().filter(|d| d.person_id == person) {
            d.activo = false;
        }
        self.rotate_folders_of(person);
        Ok((
            (),
            ev(
                now,
                actor,
                format!("Suspendió a {nombre}: equipos revocados"),
                Some(person),
            ),
        ))
    }

    /// Solicita reactivar a una persona suspendida (la aprueba otro administrador de identidad).
    ///
    /// # Errors
    /// Sin función de administración o persona no suspendida.
    pub fn request_reactivation(&mut self, now: u64, actor: &str, person: &str) -> R<ApprovalId> {
        self.require(actor, Funcion::AdminIdentidad)?;
        let p = self.person(person)?;
        if p.estado != EstadoPersona::Suspendido {
            return Err(OrgError::Invalido("la persona no está suspendida"));
        }
        let que = format!("Solicitó reactivar a {}", p.nombre);
        let aprob = self.active_with(Funcion::AdminIdentidad, &[actor, person]);
        self.new_approval(
            now,
            actor,
            Accion::Reactivar {
                person: person.into(),
            },
            aprob,
            1,
            que,
        )
    }

    /// Solicita la baja de una persona (dos custodios, ni quien solicita ni la persona afectada).
    ///
    /// # Errors
    /// Sin función de administración o auto-baja.
    pub fn request_offboarding(&mut self, now: u64, actor: &str, person: &str) -> R<ApprovalId> {
        self.require(actor, Funcion::AdminIdentidad)?;
        if actor == person {
            return Err(OrgError::Invalido("no puedes solicitar tu propia baja"));
        }
        let que = format!("Solicitó la baja de {}", self.person(person)?.nombre);
        let aprob = self.active_with(Funcion::Custodio, &[actor, person]);
        self.new_approval(
            now,
            actor,
            Accion::Baja {
                person: person.into(),
            },
            aprob,
            2,
            que,
        )
    }

    /// Solicita asignar funciones (dos custodios, excepto quien solicita y la persona afectada).
    ///
    /// # Errors
    /// Sin función de administración.
    pub fn request_functions(
        &mut self,
        now: u64,
        actor: &str,
        person: &str,
        funciones: BTreeSet<Funcion>,
    ) -> R<ApprovalId> {
        self.require(actor, Funcion::AdminIdentidad)?;
        let que = format!(
            "Solicitó cambiar las funciones de {} a {funciones:?}",
            self.person(person)?.nombre
        );
        let aprob = self.active_with(Funcion::Custodio, &[actor, person]);
        self.new_approval(
            now,
            actor,
            Accion::Funciones {
                person: person.into(),
                funciones,
            },
            aprob,
            2,
            que,
        )
    }

    /// Crea una carpeta protegida. Sólo los socios; quien la crea es responsable y primer miembro.
    ///
    /// # Errors
    /// Si el actor no es socio o la contraparte no existe.
    pub fn create_folder(
        &mut self,
        now: u64,
        actor: &str,
        nombre: &str,
        conflicto_con: Option<&str>,
    ) -> R<FolderId> {
        let p = self.person(actor)?;
        if p.estado != EstadoPersona::Activo || p.cargo != Cargo::Socio {
            return Err(OrgError::NoAutorizado(
                "sólo los socios crean carpetas de clientes o casos",
            ));
        }
        if nombre.trim().is_empty() {
            return Err(OrgError::Invalido("nombre de la carpeta"));
        }
        if let Some(c) = conflicto_con {
            self.folder(c)?;
        }
        let id = self.next("f");
        self.folders.insert(
            id.clone(),
            Folder {
                id: id.clone(),
                nombre: nombre.trim().to_owned(),
                responsable: actor.to_owned(),
                conflicto_con: conflicto_con.map(str::to_owned),
                miembros: [actor.to_owned()].into(),
                epoca: 1,
                compromisos: BTreeMap::new(),
                sobres: BTreeMap::new(),
            },
        );
        if let Some(c) = conflicto_con {
            self.folders.get_mut(c).expect("existe").conflicto_con = Some(id.clone());
        }
        Ok((
            id.clone(),
            ev(
                now,
                actor,
                format!("Creó la carpeta «{}»", nombre.trim()),
                Some(&id),
            ),
        ))
    }

    fn conflict_for(&self, folder: &Folder, person: &str) -> Option<String> {
        let rival = self.folders.get(folder.conflicto_con.as_deref()?)?;
        rival.miembros.contains(person).then(|| {
            format!(
                "Conflicto de intereses: {} ya trabaja en «{}», contraparte de «{}».",
                self.people
                    .get(person)
                    .map_or("la persona", |p| p.nombre.as_str()),
                rival.nombre,
                folder.nombre
            )
        })
    }

    /// Solicita dar acceso a una carpeta. Aprueba el socio responsable (u otro socio si el responsable es quien solicita).
    ///
    /// # Errors
    /// Sin permiso, persona no activa, ya miembro o conflicto de intereses.
    pub fn request_access(
        &mut self,
        now: u64,
        actor: &str,
        folder: &str,
        person: &str,
    ) -> R<ApprovalId> {
        let a = self.person(actor)?;
        let f = self.folder(folder)?.clone();
        if a.estado != EstadoPersona::Activo
            || !(f.miembros.contains(actor) || a.funciones.contains(&Funcion::AdminIdentidad))
        {
            return Err(OrgError::NoAutorizado(
                "sólo miembros de la carpeta o administración de identidad pueden solicitarlo",
            ));
        }
        let p = self.person(person)?;
        if p.estado != EstadoPersona::Activo {
            return Err(OrgError::Invalido("la persona no está activa"));
        }
        if f.miembros.contains(person) {
            return Err(OrgError::Invalido("ya tiene acceso"));
        }
        if let Some(c) = self.conflict_for(&f, person) {
            return Err(OrgError::Conflicto(c));
        }
        let aprobadores: BTreeSet<PersonId> = if f.responsable == actor {
            self.people
                .values()
                .filter(|x| {
                    x.estado == EstadoPersona::Activo
                        && x.cargo == Cargo::Socio
                        && x.id != actor
                        && x.id != person
                })
                .map(|x| x.id.clone())
                .collect()
        } else {
            [f.responsable.clone()]
                .into_iter()
                .filter(|r| r != person)
                .collect()
        };
        let que = format!("Solicitó acceso para {} a «{}»", p.nombre, f.nombre);
        self.new_approval(
            now,
            actor,
            Accion::Acceso {
                folder: folder.into(),
                person: person.into(),
            },
            aprobadores,
            1,
            que,
        )
    }

    /// Retira un acceso: inmediato. Lo hace el responsable de la carpeta o la administración de identidad.
    ///
    /// # Errors
    /// Sin permiso, o intento de retirar al responsable.
    pub fn revoke_access(&mut self, now: u64, actor: &str, folder: &str, person: &str) -> R<()> {
        let a = self.person(actor)?;
        let f = self.folder(folder)?;
        if !(f.responsable == actor || a.funciones.contains(&Funcion::AdminIdentidad)) {
            return Err(OrgError::NoAutorizado(
                "lo hace el socio responsable o la administración de identidad",
            ));
        }
        if f.responsable == person {
            return Err(OrgError::Invalido(
                "no se puede retirar al responsable de la carpeta",
            ));
        }
        let nombre = self.person(person)?.nombre.clone();
        let fnombre = f.nombre.clone();
        let f = self.folders.get_mut(folder).expect("existe");
        if f.miembros.remove(person) {
            f.epoca += 1;
        }
        Ok((
            (),
            ev(
                now,
                actor,
                format!("Retiró el acceso de {nombre} a «{fnombre}»"),
                Some(folder),
            ),
        ))
    }

    /// Solicita exportar una carpeta (dos custodios distintos de quien solicita).
    ///
    /// # Errors
    /// Si el actor no es miembro.
    pub fn request_export(&mut self, now: u64, actor: &str, folder: &str) -> R<ApprovalId> {
        let f = self.folder(folder)?;
        if !f.miembros.contains(actor) {
            return Err(OrgError::NoAutorizado(
                "sólo los miembros de la carpeta pueden solicitar su exportación",
            ));
        }
        let que = format!("Solicitó exportar «{}»", f.nombre);
        let aprob = self.active_with(Funcion::Custodio, &[actor]);
        self.new_approval(
            now,
            actor,
            Accion::Exportacion {
                folder: folder.into(),
            },
            aprob,
            2,
            que,
        )
    }

    /// Aprueba una solicitud. Al alcanzar el quórum, la acción se ejecuta.
    ///
    /// # Errors
    /// Autoaprobación, no autorizado, ya aprobada por esta persona, caducada o no pendiente.
    pub fn approve(&mut self, now: u64, actor: &str, id: &str) -> R<EstadoSolicitud> {
        let a = self
            .approvals
            .get(id)
            .ok_or(OrgError::NoExiste("solicitud"))?
            .clone();
        if a.estado != EstadoSolicitud::Pendiente {
            return Err(OrgError::Invalido("la solicitud ya no está pendiente"));
        }
        if now > a.expira {
            self.approvals.get_mut(id).expect("existe").estado = EstadoSolicitud::Caducada;
            return Err(OrgError::Invalido("la solicitud caducó"));
        }
        if a.solicitante == actor {
            return Err(OrgError::NoAutorizado(
                "nadie aprueba sus propias solicitudes",
            ));
        }
        if !a.aprobadores.contains(actor) || self.person(actor)?.estado != EstadoPersona::Activo {
            return Err(OrgError::NoAutorizado(
                "no estás entre las personas que pueden aprobar esta solicitud",
            ));
        }
        if a.aprobaciones.iter().any(|(p, _)| p == actor) {
            return Err(OrgError::Invalido("ya aprobaste esta solicitud"));
        }
        let n = {
            let ap = self.approvals.get_mut(id).expect("existe");
            ap.aprobaciones.push((actor.to_owned(), now));
            ap.aprobaciones.len()
        };
        if n < a.requeridas {
            return Ok((
                EstadoSolicitud::Pendiente,
                ev(
                    now,
                    actor,
                    format!("Aprobó ({n} de {})", a.requeridas),
                    Some(id),
                ),
            ));
        }
        self.execute(&a.accion)?;
        self.approvals.get_mut(id).expect("existe").estado = EstadoSolicitud::Aprobada;
        Ok((
            EstadoSolicitud::Aprobada,
            ev(
                now,
                actor,
                format!("Aprobó ({n} de {}) y se ejecutó", a.requeridas),
                Some(id),
            ),
        ))
    }

    fn execute(&mut self, accion: &Accion) -> Result<(), OrgError> {
        match accion {
            Accion::Acceso { folder, person } => {
                let f = self.folder(folder)?.clone();
                if let Some(c) = self.conflict_for(&f, person) {
                    return Err(OrgError::Conflicto(c));
                }
                self.folders
                    .get_mut(folder)
                    .expect("existe")
                    .miembros
                    .insert(person.clone());
            }
            Accion::Exportacion { .. } => {}
            Accion::Baja { person } => {
                self.people
                    .get_mut(person)
                    .ok_or(OrgError::NoExiste("persona"))?
                    .estado = EstadoPersona::Baja;
                for d in self.devices.values_mut().filter(|d| &d.person_id == person) {
                    d.activo = false;
                }
                for f in self.folders.values_mut() {
                    if f.miembros.contains(person) {
                        // Pierde (o deja de poder usar) el acceso: la clave de la carpeta debe rotar.
                        f.epoca += 1;
                    }
                    if &f.responsable != person {
                        f.miembros.remove(person);
                    }
                }
            }
            Accion::Reactivar { person } => {
                self.people
                    .get_mut(person)
                    .ok_or(OrgError::NoExiste("persona"))?
                    .estado = EstadoPersona::Activo;
            }
            Accion::Funciones { person, funciones } => {
                self.people
                    .get_mut(person)
                    .ok_or(OrgError::NoExiste("persona"))?
                    .funciones = funciones.clone();
            }
        }
        Ok(())
    }

    /// Rechaza una solicitud (cualquiera de sus aprobadores).
    ///
    /// # Errors
    /// No autorizado o no pendiente.
    pub fn reject(&mut self, now: u64, actor: &str, id: &str) -> R<()> {
        let a = self
            .approvals
            .get_mut(id)
            .ok_or(OrgError::NoExiste("solicitud"))?;
        if a.estado != EstadoSolicitud::Pendiente {
            return Err(OrgError::Invalido("la solicitud ya no está pendiente"));
        }
        if !a.aprobadores.contains(actor) {
            return Err(OrgError::NoAutorizado(
                "no estás entre las personas que pueden decidir esta solicitud",
            ));
        }
        a.estado = EstadoSolicitud::Rechazada;
        Ok(((), ev(now, actor, "Rechazó la solicitud", Some(id))))
    }

    /// Revoca un equipo: inmediato. Lo hace la administración de identidad o el dueño del equipo.
    ///
    /// # Errors
    /// Sin permiso o equipo inexistente.
    pub fn revoke_device(&mut self, now: u64, actor: &str, device: &str) -> R<()> {
        let d = self
            .devices
            .get(device)
            .ok_or(OrgError::NoExiste("equipo"))?;
        let admin = self
            .person(actor)?
            .funciones
            .contains(&Funcion::AdminIdentidad);
        if !(admin || d.person_id == actor) {
            return Err(OrgError::NoAutorizado(
                "lo hace la administración de identidad o el dueño del equipo",
            ));
        }
        let nombre = d.nombre.clone();
        let owner = d.person_id.clone();
        self.devices.get_mut(device).expect("existe").activo = false;
        self.rotate_folders_of(&owner);
        Ok((
            (),
            ev(
                now,
                actor,
                format!("Revocó el equipo {nombre}"),
                Some(device),
            ),
        ))
    }

    /// ¿Puede esta persona leer y escribir las copias cifradas de la carpeta?
    #[must_use]
    pub fn is_member(&self, person: &str, folder: &str) -> bool {
        self.folders
            .get(folder)
            .is_some_and(|f| f.miembros.contains(person))
    }
}
