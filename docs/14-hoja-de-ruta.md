# 14. Hoja de ruta, complejidad, recursos y dependencias

> Las duraciones son **estimaciones de orden de magnitud** para planificación, con alta incertidumbre (±50 %). Dependen del tamaño y la experiencia del equipo, que aún no está definido.

## 14.1 Fases

### Fase 0 — Fundamentos (≈ 1–2 meses)
- Decisiones del fundador ([preguntas](16-preguntas-fundador.md)).
- Revisión externa de este documento por criptógrafo y arquitecto de seguridad.
- Repositorio con CI, firma de commits, protección de ramas, SCA, SAST y plantillas de ADR.
- DFDs detallados y modelo de amenazas v2.
**Salida:** arquitectura aprobada, presupuesto, equipo inicial.

### Fase 1 — Prototipo de un componente (≈ 2–3 meses)  <a id="fase-1"></a>
**Componente:** `nexus-envelope` — librería Rust de envoltura de claves de VAULT:
- Formato `NCOBJ v1` (§2.4), AEAD `NC-AEAD-1`, envoltura `NC-WRAP-1` contra un KMS simulado y contra SoftHSM (PKCS#11).
- Vinculación de contexto por AAD; zeroización; rechazo de suites desconocidas.
- Vectores de prueba propios + Wycheproof para AEAD.
- Fuzzing del parser de cabecera; tests de propiedades (mezcla entre tenants falla, rollback de versión falla).
- CBOM generado automáticamente.

**Por qué este componente:** pequeño, crítico, verificable de forma aislada, y base de VAULT. Errores aquí serían catastróficos, por eso se valida primero.

**Criterio de salida:** ver [plan de pruebas §15.4](15-plan-pruebas.md#154-criterios-objetivos-de-aprobación-y-rechazo) + revisión criptográfica externa sin hallazgos críticos abiertos.

En paralelo (diseño, no código de producción): especificación completa de CIPHER v0.2 y prototipo del parser.

### Fase 2 — MVP de piloto cerrado (≈ 6–9 meses)
> Incluye la **herramienta de diagnóstico de equipos** (ADR-0012): un ejecutable firmado, de sólo lectura y sin conexión a red, que el cliente ejecuta antes de la venta. Informa si cada equipo tiene TPM 2.0 activo, la versión de Windows y el estado de Secure Boot, BitLocker y actualizaciones. No envía datos: produce un informe local que el cliente decide compartir.
> Ajuste tras la ronda 1: el MVP es **NEXUS CUBE Desktop para Windows** + NEXUS Server gestionado (región compatible para Colombia) + portal de distribución. El dashboard web de administración se mantiene sólo para los administradores. Pilotos con 2–5 empresas colombianas de 100 a 1 000 empleados de los sectores **legal y salud** (p. ej. 2–3 firmas de abogados y 1–2 IPS o clínicas medianas).
- NEXUS ID (passkeys, DPoP, dispositivos, recuperación con periodo de espera).
- PDP con CIPHER (sólo subconjunto de políticas) + análisis SMT básico.
- VAULT modo gestionado + versionado + Object Lock + restauración.
- TRUST con log por tenant, checkpoints y un testigo externo + verificador CLI de código abierto.
- Dashboard: módulos 1, 4, 6, 10, 12, 15.
- Pentest externo + auditoría de código de componentes críticos.
**Salida:** 2–5 clientes piloto con datos no críticos; SOC 2 Type I iniciado.

### Fase 3 — Producto (≈ 9–12 meses)
- SENTINEL (ingesta, reglas, correlación, respuesta con salvaguardas) e integración con EDRs.
- CIPHER detecciones y playbooks; evaluador de referencia y verificación formal parcial.
- CIPHER AI (sólo lectura + propuestas con confirmación).
- VAULT E2EE y HYOK; KEM híbrido PQ en envoltura de destinatarios.
- Credenciales verificables (SD-JWT VC).
- Agente de endpoint ligero.
- Red team externo; SOC 2 Type II; ISO 27001.

### Fase 4 — Expansión (≥ 12 meses)
- Hardware NEXUS CUBE (diseño fabricable, certificaciones).
- Despliegue soberano/on-prem para infraestructura crítica.
- FROST/umbral, ZKP, TEEs.
- Validación FIPS 140-3 del módulo criptográfico (si el mercado lo exige).

## 14.2 Estimación de complejidad por módulo

| Módulo | Complejidad | Motivo principal | Riesgo técnico |
|---|---|---|---|
| CORE + PDP | Alta | Corrección de autorización en todos los caminos | Alto |
| NEXUS ID | Alta | Recuperación, compatibilidad de autenticadores, UX | Medio |
| VAULT | Alta | Criptografía + streaming + inmutabilidad + recuperación | Alto |
| CIPHER (lenguaje) | Muy alta | Diseño de lenguaje, tipos, SMT, verificación | Alto |
| CIPHER AI | Media-Alta | Defensas contra inyección, evaluación continua | Alto (problema abierto) |
| SENTINEL | Muy alta (si se construye EDR) / Media (si se integra) | Volumen de datos, calidad de detección | Medio |
| TRUST | Media | Reutiliza tlogs existentes | Bajo-Medio |
| Dashboard | Media | 15 módulos, accesibilidad | Bajo |
| Hardware | Muy alta | NRE, certificación, cadena de suministro | Muy alto |

## 14.3 Recursos (equipo mínimo orientativo)

| Fase | Perfiles |
|---|---|
| 0–1 | 1 arquitecto/a de seguridad (líder técnico), 1 ingeniero/a Rust con experiencia criptográfica, consultor criptógrafo externo (por horas), asesor legal de privacidad (por horas) |
| 2 | + 2 backend (Go/Rust), 1 frontend, 1 SRE/plataforma, 1 especialista en identidad, ½ diseñador UX; pentest externo |
| 3 | + 1–2 ingenieros de lenguajes/compiladores, 2 ingeniería de detección, 1 ML/IA, 1 GRC/cumplimiento; red team externo |
| 4 | + equipo de hardware (2–4) o socio ODM, laboratorios de certificación |

## 14.4 Dependencias

```mermaid
flowchart LR
  F0["Fase 0<br/>decisiones + revisión"] --> ENV["nexus-envelope"]
  ENV --> VAULT
  SPIRE["Identidad de servicios"] --> CORE
  ID["NEXUS ID"] --> PDP
  CIPHERP["CIPHER (políticas)"] --> PDP
  PDP --> VAULT & CORE
  TRUST --> VAULT & CORE & ID
  PDP --> SENT["SENTINEL"]
  CIPHERD["CIPHER (detección/playbooks)"] --> SENT
  SENT --> AI["CIPHER AI"]
  PDP --> AI
  VAULT --> HW["Hardware CUBE"]
  TRUST --> HW
```

Dependencias externas críticas: proveedor de HSM/KMS, proveedor cloud, bibliotecas criptográficas auditadas, proveedor de verificación documental/prueba de vida, proveedor o modelo LLM, testigos externos de TRUST, laboratorios de certificación.

## 14.5 Costes a estimar (no estimados aquí)

No se dan cifras económicas sin datos del mercado objetivo, país y estructura salarial. Partidas a presupuestar: equipo, HSM/KMS, infraestructura cloud, auditorías y pentests, certificaciones (SOC 2, ISO 27001, FIPS 140-3, CC), asesoría legal multi-jurisdicción, seguros de ciberriesgo, y en Fase 4 NRE de hardware.

## 14.6 Plan para un fundador independiente (situación actual)

Situación declarada por el fundador: trabaja solo, sin equipo ni presupuesto por ahora. Las estimaciones de §14.3 suponen un equipo; este plan describe lo que se puede avanzar mientras tanto **sin bajar el listón de seguridad**.

**Lo que se puede hacer solo (con asistencia de IA y herramientas gratuitas)**
| Trabajo | Estado |
|---|---|
| Arquitectura, modelo de amenazas, decisiones (ADR) | Hecho, versión inicial |
| Sitio de presentación e identidad visual | Hecho (falta registrar el dominio) |
| Prototipo `nexus-envelope` con pruebas, vectores oficiales y fuzzing | Hecho (falta la revisión externa) |
| Integración continua gratuita (GitHub Actions) | Configurada |
| Herramienta de diagnóstico TPM ([`crates/nexus-diagnostico`](../crates/nexus-diagnostico/)) | Hecha; falta probarla en equipos Windows físicos y firmar el `.exe` |
| Prototipo de interfaz de la aplicación de escritorio ([`desktop/`](../desktop/)) con contrato de servicio tipado | Hecho (datos ficticios) |
| Motor del almacén local ([`crates/nexus-vault-local`](../crates/nexus-vault-local/)) | Hecho (claves de desarrollo; falta TPM) |
| Almacén de claves con TPM 2.0 ([`crates/nexus-tpm`](../crates/nexus-tpm/)) y aplicación de Windows con instalador | Hecho; falta la primera prueba en un equipo real |
| Prototipo de la consola de administración (personas, accesos, aprobaciones M-de-N) | Hecho (datos ficticios; requiere NEXUS Server) |
| NEXUS TRUST ([`crates/nexus-trust`](../crates/nexus-trust/)): registro Merkle, checkpoints firmados, testigos | Hecho |
| NEXUS Server ([`crates/nexus-server`](../crates/nexus-server/)): personas, equipos, aprobaciones M-de-N, copias cifradas, auditoría | Hecho (prototipo) |
| Consola de administración conectada al servidor ([`crates/nexus-client`](../crates/nexus-client/)), llave del equipo en el TPM | Hecho (pendiente de prueba en hardware) |
| Reparto de claves de carpeta entre equipos con HPKE ([`crates/nexus-keyshare`](../crates/nexus-keyshare/), ADR-0013) | Hecho (prototipo) |
| Sincronización de copias cifradas de archivos entre equipos | Pendiente |
| CIPHER AI con «Jarvis» como modelo local ([`crates/nexus-cipher-ai`](../crates/nexus-cipher-ai/)): propone recuperaciones, nunca ejecuta | Hecho (falta probar con el Jarvis real) |
| Lenguaje CIPHER, subconjunto de políticas ([`crates/nexus-cipher-lang`](../crates/nexus-cipher-lang/)) | Hecho (prototipo, sin revisión formal) |
| SENTINEL básico ([`crates/nexus-sentinel`](../crates/nexus-sentinel/)): cifrado masivo en la bóveda ⇒ carpeta congelada (reversible) | Hecho (umbrales sin calibrar) |
| Sincronización de copias cifradas entre equipos (con las claves de carpeta HPKE) | Siguiente |
| Siguientes prototipos pequeños: parser de CIPHER, verificador de TRUST | Por hacer |

**Lo que NO se debe hacer solo**
- Usar el sistema con datos reales de clientes antes de una revisión criptográfica y un pentest externos.
- Venderlo como "seguro" sin esa evidencia (reglas 13 y 14).
- Diseñar hardware propio.

**Opciones de bajo coste para conseguir revisión externa** [VERIFICAR condiciones vigentes]
1. **Publicar como código abierto** la especificación, `nexus-envelope` y el futuro verificador de TRUST. Permite revisión gratuita de la comunidad y genera confianza. Antes, decidir la licencia (Q16).
2. **Convocatorias de financiamiento** para innovación y ciberseguridad: en Colombia, entidades como iNNpulsa, MinCiencias o los programas del MinTIC; a nivel internacional, fondos para software de seguridad de código abierto. Este repositorio ya sirve como dossier técnico.
3. **Universidades colombianas** con grupos de investigación en criptografía o seguridad: convenios de revisión o proyectos de grado.
4. **Auditoría acotada:** contratar sólo la revisión de `nexus-envelope` y del formato NCOBJ (alcance pequeño = coste menor), en lugar de todo el sistema.

**Primer hito realista:** con el prototipo revisado externamente, la herramienta de diagnóstico TPM y una demo funcional de cifrado y recuperación en Windows, buscar 1–2 empresas piloto (legal o salud) **con datos ficticios** y un primer socio técnico o cofundador.
