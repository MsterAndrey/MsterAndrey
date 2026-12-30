//! Reparto de claves de carpeta (núcleo puro). El servidor guarda sobres HPKE que no puede abrir y aplica las
//! reglas: sólo los miembros entregan claves, sólo a equipos activos de miembros, y nadie sobrescribe un sobre.
//! Cuando alguien pierde el acceso, la carpeta cambia de época y los miembros deben rotar la clave.

use serde::Serialize;

use crate::org::{DeviceId, Org, OrgError, R, Sobre, ev};

/// Suite HPKE aceptada (ver `nexus-keyshare`).
pub const SUITE: u16 = 1;

/// Equipo de un miembro que todavía no tiene la clave de la época actual.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pendiente {
    pub device_id: DeviceId,
    pub person_id: String,
    pub hpke_key: String,
}

/// Lo que un equipo miembro necesita saber de las claves de una carpeta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VistaClaves {
    pub org: String,
    pub folder_id: String,
    pub epoca: u64,
    /// Compromiso de la época actual (si ya existe una clave para ella).
    pub compromiso: Option<String>,
    /// Todos los compromisos (para abrir versiones antiguas con su época).
    pub compromisos: std::collections::BTreeMap<u64, String>,
    /// Sobres para el equipo que pregunta, de todas las épocas.
    pub mios: Vec<Sobre>,
    /// Equipos de miembros sin la clave de la época actual (con su clave pública HPKE).
    pub pendientes: Vec<Pendiente>,
}

fn hex32(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Org {
    /// Sube la época de todas las carpetas de las que es miembro una persona.
    pub(crate) fn rotate_folders_of(&mut self, person: &str) {
        for f in self
            .folders
            .values_mut()
            .filter(|f| f.miembros.contains(person))
        {
            f.epoca += 1;
        }
    }

    fn active_device_of(&self, device: &str) -> Result<&crate::org::Device, OrgError> {
        self.devices
            .get(device)
            .filter(|d| d.activo)
            .ok_or(OrgError::NoAutorizado("equipo no activo"))
    }

    /// Registra la clave pública HPKE del propio equipo (una sola vez; para cambiarla se registra otro equipo).
    ///
    /// # Errors
    /// Equipo inactivo, clave ya registrada o mal formada.
    pub fn register_hpke(
        &mut self,
        now: u64,
        device: &str,
        public_hex: &str,
        huella: &str,
    ) -> R<()> {
        let d = self.active_device_of(device)?;
        if d.hpke_key.is_some() {
            return Err(OrgError::Conflicto(
                "Este equipo ya tiene una clave de cifrado registrada.".into(),
            ));
        }
        if !hex32(public_hex) {
            return Err(OrgError::Invalido("clave pública de cifrado"));
        }
        if self
            .devices
            .values()
            .any(|x| x.hpke_key.as_deref() == Some(public_hex))
        {
            return Err(OrgError::Conflicto(
                "Esa clave de cifrado ya está registrada.".into(),
            ));
        }
        let (person, nombre) = (d.person_id.clone(), d.nombre.clone());
        self.devices.get_mut(device).expect("existe").hpke_key = Some(public_hex.to_owned());
        Ok((
            (),
            ev(
                now,
                &person,
                format!("Registró la clave de cifrado del equipo {nombre} (huella {huella})"),
                Some(device),
            ),
        ))
    }

    /// Guarda el sobre de la clave de la época actual para un equipo de un miembro.
    ///
    /// # Errors
    /// No miembro, destinatario no válido, época antigua, compromiso distinto o sobre ya existente.
    pub fn put_sobre(
        &mut self,
        now: u64,
        actor_device: &str,
        folder: &str,
        target: &str,
        s: Sobre,
    ) -> R<()> {
        let actor = self.active_device_of(actor_device)?.person_id.clone();
        let f = self.folder(folder)?;
        if !f.miembros.contains(&actor) {
            return Err(OrgError::NoAutorizado(
                "sólo los miembros de la carpeta entregan su clave",
            ));
        }
        let t = self
            .active_device_of(target)
            .map_err(|_| OrgError::Invalido("el equipo destinatario no está activo"))?;
        if !f.miembros.contains(&t.person_id) {
            return Err(OrgError::NoAutorizado(
                "el equipo destinatario no pertenece a un miembro de la carpeta",
            ));
        }
        if t.hpke_key.is_none() {
            return Err(OrgError::Invalido(
                "el equipo destinatario no tiene clave de cifrado",
            ));
        }
        if s.suite != SUITE {
            return Err(OrgError::Invalido("suite de cifrado no soportada"));
        }
        if s.epoca != f.epoca {
            return Err(OrgError::Conflicto(format!(
                "La carpeta está en la época {}; el sobre es de la {}.",
                f.epoca, s.epoca
            )));
        }
        if !hex32(&s.compromiso) || s.enc.len() > 128 || s.ct.len() > 256 {
            return Err(OrgError::Invalido("sobre mal formado"));
        }
        if let Some(c) = f.compromisos.get(&f.epoca) {
            if c != &s.compromiso {
                return Err(OrgError::Conflicto(
                    "La clave no coincide con la que ya usa la carpeta en esta época.".into(),
                ));
            }
        }
        let key = format!("{}:{target}", f.epoca);
        if f.sobres.contains_key(&key) {
            return Err(OrgError::Conflicto(
                "Ese equipo ya tiene la clave de esta época.".into(),
            ));
        }
        let (fnombre, tnombre, epoca) = (f.nombre.clone(), t.nombre.clone(), f.epoca);
        let f = self.folders.get_mut(folder).expect("existe");
        f.compromisos
            .entry(epoca)
            .or_insert_with(|| s.compromiso.clone());
        f.sobres.insert(
            key,
            Sobre {
                autor: actor_device.to_owned(),
                ..s
            },
        );
        Ok((
            (),
            ev(
                now,
                &actor,
                format!("Entregó la clave de «{fnombre}» (época {epoca}) al equipo {tnombre}"),
                Some(folder),
            ),
        ))
    }

    /// Vista de claves para un equipo miembro.
    ///
    /// # Errors
    /// Si el equipo no está activo o su persona no es miembro.
    pub fn keys_view(&self, device: &str, folder: &str) -> Result<VistaClaves, OrgError> {
        let d = self.active_device_of(device)?;
        let f = self.folder(folder)?;
        if !f.miembros.contains(&d.person_id) {
            return Err(OrgError::NoAutorizado("no eres miembro de la carpeta"));
        }
        let mios = f
            .sobres
            .iter()
            .filter(|(k, _)| k.rsplit_once(':').is_some_and(|(_, dev)| dev == device))
            .map(|(_, s)| s.clone())
            .collect();
        let pendientes = self
            .devices
            .values()
            .filter(|x| x.activo && f.miembros.contains(&x.person_id))
            .filter(|x| !f.sobres.contains_key(&format!("{}:{}", f.epoca, x.id)))
            .filter_map(|x| {
                x.hpke_key.as_ref().map(|k| Pendiente {
                    device_id: x.id.clone(),
                    person_id: x.person_id.clone(),
                    hpke_key: k.clone(),
                })
            })
            .collect();
        Ok(VistaClaves {
            org: self.nombre.clone(),
            folder_id: f.id.clone(),
            epoca: f.epoca,
            compromiso: f.compromisos.get(&f.epoca).cloned(),
            compromisos: f.compromisos.clone(),
            mios,
            pendientes,
        })
    }
}
