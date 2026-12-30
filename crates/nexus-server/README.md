# nexus-server

**NEXUS Server**: el servidor de organización que conecta a los trabajadores de una empresa (docs/03).

> **Prototipo, no auditado.** Debe publicarse detrás de TLS. La clave de firma de checkpoints está en un archivo
> de **desarrollo** (`trust-signing-key.dev`); en producción, en un HSM con quórum.

## Qué hace
- **Personas y equipos:** invitación con código de un solo uso (el servidor sólo guarda su hash), registro del equipo
  con su clave pública P-256, suspensión, baja y revocación de equipos.
- **Carpetas:** creadas por socios; miembros, responsable y contraparte (conflicto de intereses).
- **Aprobaciones M-de-N:** acceso (socio responsable), exportación y baja (2 custodios), reactivación, funciones
  privilegiadas (2 custodios tras la configuración inicial). Sin autoaprobación, sólo aprobadores autorizados, caducan a las 24 h.
- **Copias cifradas:** guarda bloques ya cifrados en el equipo (`nexus-vault-local`); inmutables; sólo para miembros.
- **NEXUS TRUST:** cada cambio se anota en el registro de transparencia *antes* de aplicarse (escritura previa) y
  devuelve un recibo. Checkpoints firmados y pruebas de inclusión y consistencia públicas para testigos.

## Seguridad de las peticiones
Cada petición la firma el equipo con ECDSA P-256 (en producción, clave en el TPM y firma autorizada con Windows Hello):
`NEXUS-REQ-v1 ‖ método ‖ ruta ‖ marca de tiempo ‖ nonce ‖ sha256(cuerpo)`. Se rechazan firmas inválidas, equipos
revocados, personas no activas, marcas de tiempo fuera de ±5 min y nonces repetidos.

## Uso
```bash
nexus-server init  --datos ./datos --organizacion "Bufete Demo" --origen nexuscube.com.co/trust/bufete-demo \
                   --admin "Laura M." --correo laura@bufete.example --equipo PC-LAURA --clave <P-256 SEC1 hex>
nexus-server serve --datos ./datos --escuchar 127.0.0.1:8443
```

## API (resumen)
| Método y ruta | Quién |
|---|---|
| `POST /v1/enroll` | Persona invitada, con su código |
| `GET /v1/me`, `GET /v1/people` | Cualquier persona activa |
| `POST /v1/people`, `.../suspend`, `.../offboarding`, `.../reactivation`, `.../functions`, `POST /v1/setup/finish` | Administración de identidad |
| `GET/POST /v1/folders`, `POST /v1/folders/{id}/access`, `DELETE /v1/folders/{id}/members/{p}`, `POST /v1/folders/{id}/export` | Socios, responsables y miembros |
| `GET /v1/approvals`, `POST /v1/approvals/{id}/approve`, `.../reject` | Aprobadores autorizados |
| `PUT/GET /v1/blobs/{carpeta}/{objeto}/{versión}` | Miembros de la carpeta |
| `GET /v1/trust/checkpoint`, `/key`, `/inclusion`, `/consistency` | Público (testigos y verificadores) |
| `GET /v1/trust/entries` | Auditoría, custodios, administración |

## Limitaciones conocidas
- Sin TLS propio, sin limitación de peticiones y sin HSM.
- El estado completo se guarda en un archivo JSON: adecuado para una empresa mediana, no para miles de organizaciones.
- La atestación TPM del equipo al registrarse **no** se verifica todavía (sólo la clave pública).
- Los nombres de carpetas y personas son visibles para el servidor (metadatos); el contenido no.
- Falta la distribución cifrada de claves de carpeta entre equipos (HPKE), necesaria para compartir carpetas cifradas de extremo a extremo.
