# Resultados — Carpetas compartidas entre equipos (HPKE)

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componentes | `crates/nexus-keyshare`, `crates/nexus-server` (`org_keys`), `crates/nexus-client` (`keys`), app de escritorio |
| Revisión externa | **No realizada** |

## Comprobado
- **HPKE coincide con el vector oficial del CFRG** para X25519 + HKDF-SHA256 + AES-256-GCM.
- Sobres: no abren con otro equipo, carpeta o época, ni alterados; una clave distinta de la comprometida se detecta.
- **Contra un servidor real** con equipos de llaves distintas:
  - el primer equipo miembro genera la clave de la época;
  - un no miembro no ve ni los sobres (403);
  - tras aprobar un acceso, el nuevo miembro espera hasta que otro miembro le entrega la clave, y recibe la misma;
  - nadie entrega claves a no miembros (403) ni sobrescribe sobres (409);
  - retirar el acceso pasa a la época 2 con una clave nueva que no llega a la persona retirada;
  - revocar un equipo también obliga a rotar;
  - las versiones antiguas siguen abriendo con la clave de su época;
  - todo queda en NEXUS TRUST, sin claves.
- Reglas puras del servidor: suite desconocida, época equivocada, compromiso distinto y equipo sin clave HPKE, rechazados.
- **App de Windows:** la clave privada HPKE se guarda sellada por el TPM; compila y pasa clippy para Windows.
- **Recorrido en navegador:** al abrir la consola se generan las claves; tras la aprobación de otro socio, la app de
  la responsable entrega la clave al nuevo miembro sin intervención.

## Pendiente
- Sincronizar las copias cifradas de los archivos entre equipos usando la clave de carpeta (hoy el almacén local usa
  su propia KEK por equipo).
- Verificación automática de huellas HPKE contra NEXUS TRUST (hoy: registrada y visible, no comprobada por el cliente).
- Prueba en hardware del sellado con TPM (`seal_with_tpm`).
