# nexus-sentinel

**NEXUS SENTINEL, primera fase** (docs/10 §A.1): detección sobre los eventos propios de NEXUS, sin agente de
endpoint. **Prototipo, no auditado; umbrales sin calibrar con datos reales.**

## Qué detecta
Cada versión nueva que entra en la bóveda local se resume en una *muestra* (formato por firma, entropía, tamaño y
extensión; el contenido no se conserva):

| Regla | Severidad | Condición (valores por defecto) |
|---|---|---|
| `cifrado_masivo` | alta | ≥ 10 versiones que *parecen cifradas* en 5 min y ≥ 60 % del total |
| `cambio_de_formato` | alta | ≥ 3 archivos que pasan de un formato reconocible a *parece cifrado* |
| `cifrado_parcial` | media | la mitad del umbral anterior |
| `nota_de_rescate` | media | nombre de archivo típico de nota de rescate |

*Parece cifrado* = sin firma de formato conocido (PDF, ZIP/Office, OLE, PNG, JPEG, GIF, WebP, MP4, MP3, GZIP, 7z, RAR,
texto), ≥ 4 KiB y entropía ≥ 7,5 bits/byte. Los formatos comprimidos legítimos tienen firma y no cuentan.

## Respuesta (sólo reversible, docs/10 §A.4)
- Alta ⇒ **congelar la carpeta** (sólo lectura). Inversa: descongelar, con Windows Hello en la aplicación.
- **Disyuntor:** más de 3 congelamientos automáticos en 1 h ⇒ sólo propone.
- **Simulación:** registra lo que habría hecho.
- **Excepciones** de 1 a 72 h con motivo obligatorio (las alertas se siguen registrando).
- Las alertas guardan identificadores de carpeta, recuentos y extensiones; **nunca nombres de archivo ni contenido**.

## Limitaciones conocidas
- Sólo ve lo que se guarda en NEXUS CUBE; no vigila el resto del disco (eso es un EDR, que se integra, no se
  sustituye: docs/10 §A.1).
- Falsos positivos: archivos cifrados legítimamente (GPG, contenedores) o formatos raros de alta entropía.
- Falsos negativos: ransomware lento (por debajo del umbral en la ventana) o que conserva la cabecera del formato.
- El estado (`sentinel.json`) lo podría alterar un programa con los permisos del usuario; protegerlo con el TPM o
  el servidor queda pendiente. Si el archivo está dañado, se aparta y se empieza de cero (no se desactiva).
