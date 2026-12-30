# Resultados — Fase 3: consola de administración conectada a NEXUS Server

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componentes | `crates/nexus-client`, `crates/nexus-tpm` (llave del equipo), `desktop/src-tauri/src/server.rs`, `desktop/src/service/adminReal.ts` |
| Revisión externa | **No realizada** |
| Prueba en un PC con TPM real | **Pendiente** (la hará el fundador) |

## Qué se comprobó
- **Cliente contra servidor real** (HTTP en un puerto local, cinco equipos con llaves distintas): invitación, registro
  del equipo, autoaprobación rechazada con mensaje legible, aprobación, subida y descarga de copias cifradas,
  sobrescritura rechazada, retiro de acceso inmediato y verificación de recibos: **pasan**.
- **El monitor de TRUST** rechaza firma de otra clave, rollback, vista dividida y crecimiento sin prueba válida.
- **El texto canónico firmado es idéntico** en cliente y servidor.
- **Aplicación de Windows**: compila y pasa `clippy -D warnings` para `x86_64-pc-windows-gnu` (incluida la llave
  ECDSA P-256 en el TPM vía NCrypt). La compilación oficial MSVC y el instalador los produce la CI.
- **Recorrido en navegador** de la consola real contra el servidor real (con el puente de pruebas y llaves de software):
  invitación con código de un solo uso, bloqueo por conflicto de intereses, solicitud propia no aprobable,
  aprobación por otro socio y verificación del registro desde el equipo.

## Hallazgos y correcciones
- **F3-1 (corregido, importante):** el texto de Windows Hello mostraba «carpeta f-12» a un aprobador que no es miembro
  de la carpeta. Ahora el servidor adjunta a cada solicitud los nombres que involucra, sólo para quien puede verla;
  la lista de carpetas sigue siendo sólo para miembros (prueba añadida).
- **F3-2 (corregido):** las solicitudes pendientes no aparecían primero (orden por identificador en texto).
- **F3-3 (corregido):** puntos dobles en textos con nombres terminados en punto.

## Pendiente
- Prueba en hardware: `cargo test -p nexus-tpm -- --ignored` (firma P-256 en el TPM verificada de forma independiente).
- Atestación del TPM al registrar el equipo (hoy el servidor ve «sin verificar», y así se muestra).
- Distribución de claves de carpeta entre equipos (HPKE) para compartir carpetas cifradas de extremo a extremo.
