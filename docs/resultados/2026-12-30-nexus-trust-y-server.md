# Resultados — NEXUS TRUST 0.1.0 y NEXUS Server 0.1.0

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componentes | `crates/nexus-trust`, `crates/nexus-server` |
| Entorno | Linux x86_64, Rust 1.97.0 |
| Revisión externa | **No realizada** |

## NEXUS TRUST
- Raíces y hashes de hoja **idénticos a los vectores RFC 6962** de transparency-dev/merkle.
- Firma de *signed note* **idéntica byte a byte** a la implementación de referencia de Go (`golang.org/x/mod/sumdb/note`).
- Pruebas de inclusión y de consistencia verificadas **para todos los índices y pares de tamaños hasta 70**.
- Pruebas con alteraciones aleatorias (proptest): ningún byte alterado en una prueba verifica.
- Escenarios de testigos: rollback, reescritura del pasado, vista dividida y registro impostor **detectados**.

## NEXUS Server
- 10 pruebas de reglas (núcleo puro) y 5 de extremo a extremo con firmas ECDSA P-256 reales: **pasan**.
- Comprobado: sin firma, firma de otra ruta, otra clave, marca de tiempo fuera de margen y repetición → **401**.
  Autoaprobación y aprobador no autorizado → **403**. Sobrescribir una copia cifrada → **409**. Acceso retirado y
  persona suspendida → sin acceso inmediato.
- Un tercero verifica con la API pública la inclusión de un recibo y la consistencia entre dos checkpoints.
- Recortar el registro TRUST en disco impide arrancar el servidor.
- Binario real: `init` rechaza claves inválidas; `serve` publica el checkpoint en formato C2SP; la clave de firma de
  desarrollo queda con permisos `600`.

Todo el proyecto: 81 pruebas, `cargo clippy -D warnings` sin avisos.

## Hallazgos
- **S-1 (producto):** con sólo dos custodios, una empresa no puede dar de baja a nadie (la baja exige dos custodios
  distintos de quien la solicita y de la persona afectada). Es el comportamiento correcto, pero implica que **cada
  empresa necesita al menos tres custodios**. Decisión pendiente del fundador (P-E1).
- **S-2 (corregido):** la subida de copias cifradas escribía el archivo antes de anotarlo en TRUST; ahora se comprueba,
  se anota y después se escribe.
- **S-3 (corregido):** `init` aceptaba cualquier texto como clave pública del primer equipo; ahora exige una clave P-256 válida.
