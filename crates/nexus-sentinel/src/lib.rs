//! # nexus-sentinel
//!
//! **NEXUS SENTINEL, primera fase** (docs/10 §A.1: detección sobre eventos propios de NEXUS).
//!
//! Observa cada versión nueva que entra en la bóveda local y busca la huella del ransomware (docs/07 §7.5):
//! muchas versiones en poco tiempo cuyo contenido **parece cifrado** (entropía alta y sin la firma de ningún formato
//! conocido), archivos que **cambian de formato** a «cifrado» y **notas de rescate**.
//!
//! Respuesta (docs/10 §A.4), sólo acciones **reversibles**:
//! - severidad alta ⇒ **congelar la carpeta** (sólo lectura: no se aceptan versiones nuevas). Las versiones
//!   anteriores ya son inmutables; congelar evita que se llene de basura cifrada y avisa a la persona.
//! - **Disyuntor:** más de `max_auto` congelamientos en `periodo_auto_s` ⇒ sólo propone.
//! - **Modo simulación:** registra lo que habría hecho, sin hacerlo.
//! - **Supresiones** con caducidad obligatoria y motivo (§A.5).
//! - Descongelar lo decide una persona (la aplicación pide Windows Hello).
//!
//! **Privacidad:** las alertas guardan identificadores de carpeta, recuentos y extensiones; nunca nombres de archivo
//! ni contenido.
//!
//! **Prototipo, no auditado.** Los umbrales no están calibrados con datos reales: habrá falsos positivos (p. ej.
//! archivos cifrados legítimamente) y falsos negativos (ransomware que cifra lento o conserva la cabecera).
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

/// Formato reconocido por su firma (primeros bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tipo {
    Pdf,
    /// ZIP y formatos basados en ZIP (docx, xlsx, pptx, odt…).
    Zip,
    /// Office antiguo (doc, xls) y otros contenedores OLE.
    Ole,
    Png,
    Jpeg,
    Gif,
    Webp,
    Mp4,
    Mp3,
    Gzip,
    SieteZip,
    Rar,
    /// Texto (UTF-8 válido sin caracteres de control raros).
    Texto,
    /// Sin firma conocida.
    Desconocido,
}

/// Lo que SENTINEL necesita saber de una escritura: nunca el contenido.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Muestra {
    pub tipo: Tipo,
    /// Entropía de Shannon en bits por byte (0 a 8), sobre como mucho el primer MiB.
    pub entropia: f64,
    pub tam: u64,
    /// Extensión en minúsculas, saneada y recortada (sin el punto).
    pub extension: String,
    /// El nombre se parece a una nota de rescate.
    pub nota_de_rescate: bool,
}

const MUESTRA_MAX: usize = 1 << 20;

fn tipo_de(b: &[u8]) -> Tipo {
    let starts = |m: &[u8]| b.starts_with(m);
    if starts(b"%PDF-") {
        Tipo::Pdf
    } else if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        Tipo::Zip
    } else if starts(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        Tipo::Ole
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        Tipo::Png
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        Tipo::Jpeg
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Tipo::Gif
    } else if starts(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        Tipo::Webp
    } else if b.get(4..8) == Some(b"ftyp") {
        Tipo::Mp4
    } else if starts(b"ID3") || (b.len() > 1 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0) {
        Tipo::Mp3
    } else if starts(&[0x1F, 0x8B]) {
        Tipo::Gzip
    } else if starts(b"7z\xBC\xAF\x27\x1C") {
        Tipo::SieteZip
    } else if starts(b"Rar!\x1A\x07") {
        Tipo::Rar
    } else {
        let s = &b[..b.len().min(4096)];
        // Se tolera un carácter UTF-8 cortado al final de la muestra.
        let texto = match std::str::from_utf8(s) {
            Ok(t) => Some(t),
            Err(e) if s.len() - e.valid_up_to() < 4 => {
                std::str::from_utf8(&s[..e.valid_up_to()]).ok()
            }
            Err(_) => None,
        };
        match texto {
            Some(t)
                if !t
                    .chars()
                    .any(|c| c.is_control() && !"\n\r\t\u{c}".contains(c)) =>
            {
                Tipo::Texto
            }
            _ => Tipo::Desconocido,
        }
    }
}

fn entropia(b: &[u8]) -> f64 {
    let b = &b[..b.len().min(MUESTRA_MAX)];
    if b.is_empty() {
        return 0.0;
    }
    let mut f = [0u64; 256];
    for &x in b {
        f[x as usize] += 1;
    }
    let n = b.len() as f64;
    f.iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / n;
            -p * p.log2()
        })
        .sum()
}

fn extension_de(nombre: &str) -> String {
    match nombre.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => ext
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(12)
            .collect::<String>()
            .to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn parece_nota(nombre: &str) -> bool {
    let n = nombre.to_lowercase();
    let pistas = [
        "decrypt",
        "descifrar",
        "recover",
        "recuperar_archivos",
        "ransom",
        "rescate",
        "how_to_restore",
        "restore_files",
        "read_me_to",
    ];
    pistas.iter().any(|p| n.contains(p))
}

/// Analiza una escritura antes de guardarla. El contenido no sale de esta función.
#[must_use]
pub fn analizar(nombre: &str, contenido: &[u8]) -> Muestra {
    Muestra {
        tipo: tipo_de(contenido),
        entropia: entropia(contenido),
        tam: contenido.len() as u64,
        extension: extension_de(nombre),
        nota_de_rescate: parece_nota(nombre),
    }
}

/// Configuración (los valores por defecto están pensados para un equipo de escritorio; no están calibrados).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub ventana_s: u64,
    /// Versiones «que parecen cifradas» en la ventana para alerta alta.
    pub umbral: usize,
    /// Fracción mínima de esas versiones sobre el total de la ventana.
    pub fraccion: f64,
    pub entropia_min: f64,
    /// Por debajo de este tamaño la entropía estimada no es fiable.
    pub tam_min: u64,
    /// Archivos que pasan de un formato conocido a «parece cifrado» para alerta alta.
    pub umbral_cambios: usize,
    pub max_auto: usize,
    pub periodo_auto_s: u64,
    pub simulacion: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            ventana_s: 300,
            umbral: 10,
            fraccion: 0.6,
            entropia_min: 7.5,
            tam_min: 4096,
            umbral_cambios: 3,
            max_auto: 3,
            periodo_auto_s: 3600,
            simulacion: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severidad {
    Media,
    Alta,
}

/// Qué hizo SENTINEL con la alerta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accion {
    /// Carpeta congelada (sólo lectura). Inversa: descongelar, decidido por una persona.
    Congelada,
    /// Modo simulación: se habría congelado.
    Simulada,
    /// El disyuntor está activo: se propone congelar, no se hace.
    Propuesta,
    /// Severidad media: sólo se avisa.
    SoloAviso,
    /// Había una supresión vigente para esa carpeta.
    Suprimida,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidencia {
    pub versiones: usize,
    pub parecen_cifradas: usize,
    pub cambios_de_formato: usize,
    /// Extensión → número de versiones (las 5 más frecuentes entre las que parecen cifradas).
    pub extensiones: BTreeMap<String, usize>,
    pub ventana_s: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alerta {
    pub id: u64,
    pub ts: u64,
    pub regla: String,
    pub severidad: Severidad,
    pub carpeta: String,
    pub evidencia: Evidencia,
    pub explicacion: String,
    pub accion: Accion,
    #[serde(default)]
    pub atendida: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Congelamiento {
    pub desde: u64,
    pub alerta: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supresion {
    pub hasta: u64,
    pub motivo: String,
}

/// Registro de una acción y de su inversa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registro {
    pub ts: u64,
    pub accion: String,
    pub carpeta: String,
    pub quien: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inversa: Option<String>,
}

/// Estado persistente (se guarda como JSON junto a la bóveda).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Estado {
    pub congeladas: BTreeMap<String, Congelamiento>,
    pub supresiones: BTreeMap<String, Supresion>,
    pub alertas: Vec<Alerta>,
    pub registro: Vec<Registro>,
    pub siguiente_id: u64,
    /// Instantes de los congelamientos automáticos (para el disyuntor).
    pub automaticas: Vec<u64>,
}

const MAX_ALERTAS: usize = 200;
const MAX_REGISTRO: usize = 500;
/// Duración máxima de una supresión.
pub const MAX_SUPRESION_S: u64 = 72 * 3600;

#[derive(Debug, Clone)]
struct Obs {
    ts: u64,
    cifrada: bool,
    cambio: bool,
    extension: String,
}

/// Errores de las operaciones manuales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NoCongelada,
    SupresionInvalida(&'static str),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NoCongelada => f.write_str("esa carpeta no está congelada"),
            Error::SupresionInvalida(m) => write!(f, "supresión no válida: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// Motor de SENTINEL para un equipo.
pub struct Sentinel {
    pub cfg: Config,
    estado: Estado,
    ventanas: HashMap<String, VecDeque<Obs>>,
    /// Último formato conocido de cada archivo (sólo en memoria).
    formatos: HashMap<(String, String), Tipo>,
    /// Carpetas con alerta media ya emitida en la ventana actual (evita repetirla).
    avisadas: HashMap<(String, &'static str), u64>,
}

impl Sentinel {
    #[must_use]
    pub fn new(cfg: Config, estado: Estado) -> Self {
        Sentinel {
            cfg,
            estado,
            ventanas: HashMap::new(),
            formatos: HashMap::new(),
            avisadas: HashMap::new(),
        }
    }

    #[must_use]
    pub fn estado(&self) -> &Estado {
        &self.estado
    }

    #[must_use]
    pub fn congelada(&self, carpeta: &str) -> Option<&Congelamiento> {
        self.estado.congeladas.get(carpeta)
    }

    fn parece_cifrada(&self, m: &Muestra) -> bool {
        m.tipo == Tipo::Desconocido
            && m.tam >= self.cfg.tam_min
            && m.entropia >= self.cfg.entropia_min
    }

    /// Registra una escritura ya guardada y devuelve las alertas nuevas (con la respuesta ya aplicada).
    pub fn observar(&mut self, ts: u64, carpeta: &str, archivo: &str, m: &Muestra) -> Vec<Alerta> {
        let cifrada = self.parece_cifrada(m);
        let clave = (carpeta.to_owned(), archivo.to_owned());
        let previo = self.formatos.insert(clave, m.tipo);
        let cambio = cifrada && previo.is_some_and(|t| t != Tipo::Desconocido);
        let v = self.ventanas.entry(carpeta.to_owned()).or_default();
        v.push_back(Obs {
            ts,
            cifrada,
            cambio,
            extension: m.extension.clone(),
        });
        let desde = ts.saturating_sub(self.cfg.ventana_s);
        while v.front().is_some_and(|o| o.ts < desde) {
            v.pop_front();
        }
        if v.len() > 10_000 {
            v.pop_front();
        }
        let total = v.len();
        let cifradas = v.iter().filter(|o| o.cifrada).count();
        let cambios = v.iter().filter(|o| o.cambio).count();
        let mut ext: HashMap<&str, usize> = HashMap::new();
        for o in v.iter().filter(|o| o.cifrada) {
            *ext.entry(if o.extension.is_empty() {
                "(sin extensión)"
            } else {
                &o.extension
            })
            .or_default() += 1;
        }
        let mut ext: Vec<_> = ext.into_iter().collect();
        ext.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let evidencia = Evidencia {
            versiones: total,
            parecen_cifradas: cifradas,
            cambios_de_formato: cambios,
            extensiones: ext
                .into_iter()
                .take(5)
                .map(|(k, n)| (k.to_owned(), n))
                .collect(),
            ventana_s: self.cfg.ventana_s,
        };
        let min = self.cfg.ventana_s / 60;

        let mut out = Vec::new();
        if self.estado.congeladas.contains_key(carpeta) {
            return out;
        }
        let masivo =
            cifradas >= self.cfg.umbral && (cifradas as f64) >= self.cfg.fraccion * total as f64;
        let formato = cambios >= self.cfg.umbral_cambios;
        if masivo || formato {
            let (regla, explicacion) = if formato {
                (
                    "cambio_de_formato",
                    format!(
                        "{cambios} archivos que antes tenían un formato reconocible ahora parecen cifrados (en {min} min). Es el patrón típico del ransomware."
                    ),
                )
            } else {
                (
                    "cifrado_masivo",
                    format!(
                        "{cifradas} de {total} versiones nuevas en {min} min parecen cifradas (entropía alta y sin formato reconocible). Es el patrón típico del ransomware."
                    ),
                )
            };
            out.push(self.alertar(
                ts,
                regla,
                Severidad::Alta,
                carpeta,
                evidencia.clone(),
                explicacion,
            ));
        } else {
            let mut media = |s: &mut Self, regla: &'static str, texto: String| {
                let k = (carpeta.to_owned(), regla);
                if s.avisadas
                    .get(&k)
                    .is_none_or(|t| ts.saturating_sub(*t) > s.cfg.ventana_s)
                {
                    s.avisadas.insert(k, ts);
                    out.push(s.alertar(
                        ts,
                        regla,
                        Severidad::Media,
                        carpeta,
                        evidencia.clone(),
                        texto,
                    ));
                }
            };
            if m.nota_de_rescate {
                media(self, "nota_de_rescate", "Se guardó un archivo cuyo nombre se parece a una nota de rescate. Revísalo antes de abrirlo.".into());
            } else if cifradas * 2 >= self.cfg.umbral
                && (cifradas as f64) >= self.cfg.fraccion * total as f64
            {
                media(
                    self,
                    "cifrado_parcial",
                    format!(
                        "{cifradas} versiones nuevas en {min} min parecen cifradas. Si no las cifraste tú, revisa el equipo."
                    ),
                );
            }
        }
        out
    }

    fn alertar(
        &mut self,
        ts: u64,
        regla: &str,
        severidad: Severidad,
        carpeta: &str,
        evidencia: Evidencia,
        explicacion: String,
    ) -> Alerta {
        self.estado.siguiente_id += 1;
        let id = self.estado.siguiente_id;
        let suprimida = self
            .estado
            .supresiones
            .get(carpeta)
            .is_some_and(|s| s.hasta > ts);
        let desde = ts.saturating_sub(self.cfg.periodo_auto_s);
        self.estado.automaticas.retain(|t| *t >= desde);
        let accion = match severidad {
            Severidad::Media => Accion::SoloAviso,
            Severidad::Alta if suprimida => Accion::Suprimida,
            Severidad::Alta if self.cfg.simulacion => Accion::Simulada,
            Severidad::Alta if self.estado.automaticas.len() >= self.cfg.max_auto => {
                Accion::Propuesta
            }
            Severidad::Alta => Accion::Congelada,
        };
        if accion == Accion::Congelada {
            self.estado.automaticas.push(ts);
            self.estado.congeladas.insert(
                carpeta.to_owned(),
                Congelamiento {
                    desde: ts,
                    alerta: id,
                },
            );
            self.registrar(Registro {
                ts,
                accion: format!("congelar (alerta #{id})"),
                carpeta: carpeta.to_owned(),
                quien: "SENTINEL".into(),
                inversa: Some("descongelar".into()),
            });
        }
        let a = Alerta {
            id,
            ts,
            regla: regla.to_owned(),
            severidad,
            carpeta: carpeta.to_owned(),
            evidencia,
            explicacion,
            accion,
            atendida: false,
        };
        self.estado.alertas.push(a.clone());
        if self.estado.alertas.len() > MAX_ALERTAS {
            let sobra = self.estado.alertas.len() - MAX_ALERTAS;
            self.estado.alertas.drain(..sobra);
        }
        a
    }

    fn registrar(&mut self, r: Registro) {
        self.estado.registro.push(r);
        if self.estado.registro.len() > MAX_REGISTRO {
            let sobra = self.estado.registro.len() - MAX_REGISTRO;
            self.estado.registro.drain(..sobra);
        }
    }

    /// Congela una carpeta a mano (p. ej. tras una alerta «propuesta» o «simulada»).
    pub fn congelar(&mut self, ts: u64, carpeta: &str, quien: &str) {
        if self.estado.congeladas.contains_key(carpeta) {
            return;
        }
        self.estado.congeladas.insert(
            carpeta.to_owned(),
            Congelamiento {
                desde: ts,
                alerta: 0,
            },
        );
        self.registrar(Registro {
            ts,
            accion: "congelar".into(),
            carpeta: carpeta.to_owned(),
            quien: quien.to_owned(),
            inversa: Some("descongelar".into()),
        });
    }

    /// Descongela una carpeta (la aplicación exige Windows Hello antes de llamar aquí).
    ///
    /// # Errors
    /// [`Error::NoCongelada`].
    pub fn descongelar(&mut self, ts: u64, carpeta: &str, quien: &str) -> Result<(), Error> {
        let c = self
            .estado
            .congeladas
            .remove(carpeta)
            .ok_or(Error::NoCongelada)?;
        for a in
            self.estado.alertas.iter_mut().filter(|a| {
                a.carpeta == carpeta && a.ts >= c.desde.saturating_sub(self.cfg.ventana_s)
            })
        {
            a.atendida = true;
        }
        // La ventana se reinicia: lo ya visto no vuelve a congelarla de inmediato.
        self.ventanas.remove(carpeta);
        self.registrar(Registro {
            ts,
            accion: "descongelar".into(),
            carpeta: carpeta.to_owned(),
            quien: quien.to_owned(),
            inversa: Some("congelar".into()),
        });
        Ok(())
    }

    /// Suprime las acciones automáticas sobre una carpeta durante un tiempo acotado (§A.5). Las alertas se siguen registrando.
    ///
    /// # Errors
    /// Duración fuera de 1 s – 72 h o motivo vacío.
    pub fn suprimir(
        &mut self,
        ts: u64,
        carpeta: &str,
        duracion_s: u64,
        motivo: &str,
        quien: &str,
    ) -> Result<(), Error> {
        if duracion_s == 0 || duracion_s > MAX_SUPRESION_S {
            return Err(Error::SupresionInvalida(
                "la duración debe ser de hasta 72 horas",
            ));
        }
        let motivo = motivo.trim();
        if motivo.chars().count() < 5 {
            return Err(Error::SupresionInvalida("hace falta un motivo"));
        }
        let motivo: String = motivo.chars().take(200).collect();
        self.estado.supresiones.insert(
            carpeta.to_owned(),
            Supresion {
                hasta: ts + duracion_s,
                motivo: motivo.clone(),
            },
        );
        self.registrar(Registro {
            ts,
            accion: format!("suprimir {} h: {motivo}", duracion_s.div_ceil(3600)),
            carpeta: carpeta.to_owned(),
            quien: quien.to_owned(),
            inversa: None,
        });
        Ok(())
    }

    /// Marca una alerta como revisada.
    pub fn atender(&mut self, id: u64) -> bool {
        self.estado
            .alertas
            .iter_mut()
            .find(|a| a.id == id)
            .map(|a| a.atendida = true)
            .is_some()
    }
}
