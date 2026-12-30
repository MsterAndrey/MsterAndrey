# NEXUS CUBE

> *Security must be engineered, not promised.*

NEXUS CUBE es una propuesta de **infraestructura de seguridad empresarial**: identidad verificable, almacenamiento cifrado y compartimentado, un lenguaje de políticas/operaciones de seguridad (CIPHER), un asistente de IA con autorización externa, detección y respuesta, y un registro de auditoría con integridad verificable.

## Estado del proyecto

| Etapa | Estado |
|---|---|
| 1 — Investigación | **Borrador inicial** (este repositorio) |
| 2 — Arquitectura | **Borrador inicial** (este repositorio) |
| 3 — Revisión adversarial | **Parcial**: modelo de amenazas y registro de riesgos iniciales; falta revisión externa |
| 4 — Prototipo | **En curso**: [`nexus-envelope`](crates/nexus-envelope/) (cifrado de objetos de VAULT) implementado |
| 5 — Validación | **Parcial**: pruebas internas y fuzzing ([resultados](docs/resultados/2026-11-16-nexus-envelope.md)); falta revisión criptográfica externa |
| 6 — Integración | No iniciado |

**El único código del producto es el prototipo `nexus-envelope`, que no está auditado. No hay auditorías externas ni certificaciones.** Todo lo descrito es diseño propuesto y debe ser revisado por especialistas independientes antes de implementarse. Cualquier afirmación de este repositorio que suene a capacidad existente es un error y debe reportarse.

> **¿Quieres probarlo en tu computador?** Sigue la guía [INSTALAR.md](INSTALAR.md).

## Índice de documentación

| # | Documento | Contenido |
|---|---|---|
| 0 | [Resumen ejecutivo](docs/00-resumen-ejecutivo.md) | Visión, alcance, propiedades de seguridad objetivo, no-objetivos |
| 1 | [Investigación tecnológica](docs/01-investigacion-tecnologica.md) | Estándares, madurez (probado / experimental / original), estado del arte |
| 2 | [Especificación criptográfica preliminar](docs/02-especificacion-criptografica.md) | Primitivas, usos, jerarquía de claves, agilidad criptográfica |
| 3 | [Arquitectura general](docs/03-arquitectura-general.md) | Módulos, diagrama de componentes, flujos, puntos únicos de fallo |
| 4 | [Modelo de amenazas inicial](docs/04-modelo-amenazas.md) | STRIDE por módulo, ATT&CK, 14 escenarios con controles y pruebas |
| 5 | [Registro de riesgos](docs/05-registro-riesgos.md) | Riesgos técnicos, de proyecto, regulatorios y de negocio |
| 6 | [NEXUS ID](docs/06-nexus-id.md) | Identidad, passkeys, biometría local, recuperación, revocación |
| 7 | [NEXUS VAULT](docs/07-nexus-vault.md) | Cifrado por tenant, envoltura de claves, versionado, anti-ransomware |
| 8 | [CIPHER (lenguaje)](docs/08-cipher-lenguaje.md) | Filosofía, sintaxis, gramática, tipos, capacidades, compilador |
| 9 | [CIPHER AI](docs/09-cipher-ai.md) | Arquitectura de IA con autorización externa y defensa contra inyección |
| 10 | [SENTINEL y TRUST](docs/10-sentinel-trust.md) | Detección/respuesta con salvaguardas; auditoría verificable |
| 11 | [Hardware NEXUS CUBE](docs/11-hardware.md) | Dispositivo físico: concepto vs. diseño fabricable |
| 12 | [Propuesta visual del dashboard](docs/12-dashboard-ux.md) | Identidad visual, 15 módulos de interfaz, fuentes de datos reales |
| 13 | [Tecnologías recomendadas](docs/13-tecnologias.md) | Selección y justificación por criterio |
| 14 | [Hoja de ruta y estimación](docs/14-hoja-de-ruta.md) | Fases, complejidad, recursos, dependencias |
| 15 | [Plan de pruebas](docs/15-plan-pruebas.md) | Tipos de prueba y criterios objetivos de aprobación/rechazo |
| 16 | [Preguntas para el fundador](docs/16-preguntas-fundador.md) | Decisiones que bloquean el avance |
| 17 | [NEXUS CUBE Desktop](docs/17-aplicacion-escritorio.md) | Aplicación instalada local-first, capas de cifrado, claves en TPM |
| 18 | [Web y distribución segura](docs/18-distribucion-segura.md) | Web independiente; proceso estricto de solicitud y descarga |
| 19 | [Modelos de pago](docs/19-modelo-negocio.md) | Planes, complementos, canales, facturación (hipótesis) |
| 20 | [Marco normativo Colombia](docs/20-marco-colombia.md) | Ley 1581, SIC, SFC, delitos informáticos (requiere abogado) |
| — | [ADR](docs/adr/) | Registros de decisiones de arquitectura |

## Código

| Ruta | Contenido |
|---|---|
| [`crates/nexus-envelope`](crates/nexus-envelope/) | Prototipo Fase 1: cifrado de objetos con envoltura de claves (Rust). **No usar con datos reales** |
| [`crates/nexus-vault-local`](crates/nexus-vault-local/) | Motor del almacén local: carpetas cifradas por cliente/caso, versiones inmutables, recuperación, registro encadenado. **Claves sólo de desarrollo** |
| [`crates/nexus-trust`](crates/nexus-trust/) | NEXUS TRUST: registro de auditoría verificable (Merkle RFC 9162, checkpoints C2SP, testigos) |
| [`crates/nexus-server`](crates/nexus-server/) | NEXUS Server (prototipo): organización, equipos, aprobaciones M-de-N, copias cifradas, auditoría |
| [`crates/nexus-keyshare`](crates/nexus-keyshare/) | Reparto de claves de carpeta entre equipos con HPKE (RFC 9180) |
| [`crates/nexus-cipher-ai`](crates/nexus-cipher-ai/) | CIPHER AI con un modelo local («Jarvis»): propone, el motor valida, nunca ejecuta |
| [`crates/nexus-cipher-lang`](crates/nexus-cipher-lang/) | Lenguaje CIPHER: políticas permit/forbid/require_approval; deniega ante errores |
| [`crates/nexus-sentinel`](crates/nexus-sentinel/) | SENTINEL básico: detección de ransomware en la bóveda y congelamiento reversible |
| [`crates/nexus-client`](crates/nexus-client/) | Cliente de NEXUS Server: peticiones firmadas por el equipo (TPM) y verificación de NEXUS TRUST |
| [`crates/nexus-diagnostico`](crates/nexus-diagnostico/) | Herramienta de diagnóstico de equipos Windows (TPM 2.0, Windows 11, Secure Boot, BitLocker) para antes de la venta |
| [`desktop/`](desktop/) | Prototipo navegable de la aplicación de escritorio (datos ficticios, sin cifrado real) |
| [`web/`](web/) | Sitio de presentación y demostración de CIPHER AI |
| [`.github/workflows/ci.yml`](.github/workflows/ci.yml) | Pruebas automáticas en cada cambio |

## Sitio web

La carpeta [`web/`](web/) contiene el sitio de presentación de NEXUS CUBE, el sistema de marca (logotipos SVG) y una demostración de la interfaz de CIPHER AI con datos ficticios. Es independiente del sistema. Instrucciones en [web/README.md](web/README.md).

## Reglas innegociables

Las reglas del proyecto (sin criptografía propia, sin claves maestras universales, sin administrador omnipotente, sin biometría como clave, IA sin autoautorización, etc.) están recogidas en el [resumen ejecutivo](docs/00-resumen-ejecutivo.md#reglas-innegociables) y se trazan a controles concretos en el [modelo de amenazas](docs/04-modelo-amenazas.md).

## Convenciones de este repositorio

- **[PROBADO]**: tecnología estandarizada y desplegada a escala, con historial de análisis público.
- **[EXPERIMENTAL]**: estandarizada recientemente o en borrador; poco historial operativo.
- **[ORIGINAL]**: propuesta de NEXUS CUBE; requiere validación propia.
- **[VALIDACIÓN EXTERNA]**: requiere criptógrafo, abogado, auditor o laboratorio independiente.
- **[VERIFICAR]**: dato que puede haber cambiado; confirmar contra la fuente primaria antes de usar.
