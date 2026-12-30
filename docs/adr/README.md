# Architecture Decision Records

Formato: contexto → decisión → consecuencias → alternativas. Estados: *Propuesto*, *Aceptado*, *En revisión*, *Reemplazado*.
Todos los ADR actuales están **Propuestos**: requieren aprobación del fundador y del responsable de seguridad.

| ADR | Título | Estado |
|---|---|---|
| [0001](ADR-0001-monolito-modular-con-servicios-aislados.md) | Monolito modular con servicios aislados donde el límite de seguridad lo exige | Propuesto |
| [0002](ADR-0002-criptografia-hibrida.md) | Criptografía híbrida clásica + poscuántica | Propuesto |
| [0003](ADR-0003-cipher-lenguaje-restringido.md) | CIPHER como lenguaje total, tipado y basado en capacidades | Propuesto |
| [0004](ADR-0004-ia-sin-credenciales-propias.md) | CIPHER AI sin credenciales propias | Propuesto |
| [0005](ADR-0005-biometria-solo-local.md) | Biometría sólo local | Propuesto |
| [0006](ADR-0006-auditoria-log-transparencia.md) | Auditoría como log de transparencia con testigos | Propuesto |
| [0007](ADR-0007-sin-clave-maestra-ni-admin-universal.md) | Sin clave maestra ni administrador universal | Propuesto |
| [0008](ADR-0008-recuperacion-asistida-por-ia.md) | Recuperación asistida por IA: la IA guía y no usa las claves | Aceptado |
| [0009](ADR-0009-local-first-aplicacion-escritorio.md) | Local-first: aplicación instalada en el computador | Propuesto |
| [0010](ADR-0010-web-independiente-distribucion-controlada.md) | Web independiente y distribución controlada | Propuesto |
| [0011](ADR-0011-compartimentos-legales-por-cliente-o-caso.md) | Sector legal: un compartimento por cliente o por caso | Aceptado |
| [0012](ADR-0012-tpm-2-obligatorio.md) | TPM 2.0 obligatorio, sin excepciones | Aceptado |
| [0013](ADR-0013-reparto-de-claves-hpke.md) | Reparto de claves de carpeta entre equipos con HPKE | Aceptado (prototipo) |
