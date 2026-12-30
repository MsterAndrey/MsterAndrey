# nexus-client

Cliente de **NEXUS Server** para la aplicación de escritorio. **Prototipo, no auditado.**

- **Peticiones firmadas por el equipo** (ECDSA P-256) a través del rasgo `DeviceSigner`: en Windows la llave vive en el
  TPM (`nexus_tpm::TpmDeviceKey`) y nunca sale del chip; `SoftwareSigner` es sólo para pruebas.
- **El equipo como testigo de NEXUS TRUST** (`TrustMonitor`): fija la clave de checkpoints la primera vez y, desde
  entonces, sólo acepta un checkpoint nuevo con una prueba de consistencia válida. Detecta firma falsa, rollback,
  vista dividida y reescrituras. También comprueba que cada recibo está incluido en el registro.
- `desktop`: lógica de la app que no depende de Windows: configuración guardada (sin secretos), sólo `https://`
  (salvo `localhost`), lista cerrada de consultas permitidas y el **texto que se confirma con Windows Hello**, que
  compone el motor con datos del servidor y no la interfaz.

## Pruebas
`cargo test -p nexus-client` arranca un NEXUS Server real en un puerto local y lo usa con varios equipos con llaves distintas.

## Puente de pruebas para la interfaz
`cargo run -p nexus-client --example puente_ui -- 18600` arranca un servidor con una firma de ejemplo y expone los
comandos de la app en `http://127.0.0.1:18600/invoke/<persona>`, para probar la consola de administración en un
navegador sin Windows. **Sólo para desarrollo**: usa llaves de software.

## Limitaciones
- La clave de TRUST se fija en el primer contacto (confianza en el primer uso); debe comprobarse por otro canal (docs/18).
- Sin limitación de reintentos ni modo sin conexión para la consola.
