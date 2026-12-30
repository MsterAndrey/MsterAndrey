# Resultados — Lenguaje CIPHER, subconjunto de políticas

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componente | `crates/nexus-cipher-lang` (analizador, comprobación de tipos, evaluador, herramienta `cipher`) |
| Revisión por especialistas en lenguajes / métodos formales | **No realizada** |

## Pruebas (12, todas pasan)
- El ejemplo de política de docs/08 compila y decide como describe la especificación: un miembro con postura y AAL2
  lee; `Restricted` sin AAL3 se deniega aunque haya permiso; la exportación queda **pendiente de 2 custodios**,
  excluyendo al solicitante, con vencimiento de 24 h.
- Denegar por defecto (otro grupo, acción no contemplada).
- Errores que nunca conceden: postura ausente, clasificación ausente, nivel «AAL9», desbordamiento, división por cero.
- 14 errores de compilación con línea y columna (nombres desconocidos, llamadas, duplicados, tipos, quórum, etc.).
- Entradas hostiles: 5000 paréntesis o `not` anidados y 300 KiB se rechazan sin agotar la pila.
- Propiedades (proptest): texto arbitrario nunca hace fallar el compilador de forma abrupta; ninguna petición
  arbitraria sin pertenencia al grupo obtiene `permit`.

## Hallazgo corregido durante el desarrollo
- **L-1:** la comprobación de tipos trataba el lado derecho de `is`/`has` como variable y rechazaba `resource is Compartment`.

## Límites
Sólo políticas. Detecciones y playbooks (que usará SENTINEL) quedan para una versión siguiente; el compilador los
rechaza explícitamente.
