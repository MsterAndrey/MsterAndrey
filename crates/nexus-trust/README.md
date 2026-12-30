# nexus-trust

**NEXUS TRUST**: registro de auditoría cuya integridad cualquiera puede verificar, incluso frente a un operador
malicioso ([ADR-0006](../../docs/adr/ADR-0006-auditoria-log-transparencia.md)).

| Pieza | Estándar | Comprobado con |
|---|---|---|
| Árbol de Merkle, pruebas de inclusión y de consistencia | RFC 9162 (Certificate Transparency v2) | Vectores RFC 6962 de transparency-dev; pruebas exhaustivas hasta 70 entradas; alteraciones aleatorias |
| Checkpoints firmados (Ed25519) | C2SP *signed note* / *tlog-checkpoint* | Firma idéntica byte a byte a la implementación de referencia de Go (`golang.org/x/mod/sumdb/note`) |
| Testigos | Co-firma tras verificar consistencia | Escenarios de rollback, reescritura del pasado y vista dividida |

## Qué detecta
- **Reescritura del pasado:** si se modifica o borra una entrada antigua, ninguna prueba de consistencia une el
  checkpoint viejo con el nuevo, y los testigos se niegan a co-firmar.
- **Rollback:** presentar un checkpoint más pequeño que el último visto.
- **Vista dividida:** mostrar a dos personas registros distintos del mismo tamaño.
- **Recibos verificables:** con una prueba de inclusión, cualquiera comprueba que un evento concreto está en el registro.

## Limitaciones
- La co-firma de los testigos usa el mismo formato de firma que el registro sobre el cuerpo del checkpoint, no el
  formato `cosignature/v1` de C2SP (con marca de tiempo). Migrar antes de interoperar con testigos públicos.
- El cálculo de raíces es recursivo y en memoria: adecuado para miles de entradas, no para millones. Para gran escala,
  usar árboles compactos o una implementación como Tessera.
- La omisión de eventos (no registrarlos) no se detecta aquí: se mitiga con escritura previa obligatoria (write-ahead)
  en el servidor.
