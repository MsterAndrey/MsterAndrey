# ADR-0013 — Reparto de claves de carpeta entre equipos con HPKE

- **Estado:** Aceptada (prototipo)
- **Fecha:** 2026-12-30

## Contexto
Una carpeta compartida (un cliente o un caso) debe poder abrirse en los equipos de todas las personas autorizadas, y
sólo en ellos. El servidor de NEXUS no debe poder leer el contenido ni la clave, y retirar un acceso debe impedir que
la persona retirada lea lo que se guarde después.

## Decisión
- **HPKE (RFC 9180), modo base, suite 1:** `DHKEM(X25519, HKDF-SHA256)` + `HKDF-SHA256` + `AES-256-GCM`, con la
  implementación `hpke` 0.15.2 (rozbb), verificada en nuestras pruebas contra el **vector oficial del CFRG** para esa suite exacta.
- Cada equipo genera un par HPKE; la privada se guarda **cifrada por la clave raíz del TPM** del equipo y sólo se
  descifra en memoria al usarla. La pública se registra una vez en el servidor (con su huella en NEXUS TRUST).
- Cada carpeta tiene una **clave por época**. La genera un equipo miembro y la cifra para cada equipo de cada miembro.
  El `info` de HPKE liga el sobre a organización, carpeta, equipo y época.
- **Compromiso público** por época (`SHA-256` etiquetado de la clave): todos los equipos comprueban que recibieron la
  misma clave.
- **Rotación:** retirar un acceso, dar de baja, suspender o revocar un equipo sube la época; la siguiente vez que un
  miembro abre la app se genera y reparte una clave nueva. Las versiones antiguas siguen abriéndose con la clave de su época.
- El campo `suite` permite migrar a un KEM híbrido postcuántico (**X-Wing**, ML-KEM-768 + X25519) cuando su
  especificación sea definitiva. Hoy es un borrador del IETF y no se adopta (no usamos algoritmos no estandarizados).

## Consecuencias
- El servidor sólo guarda sobres cifrados y aplica reglas (sólo miembros entregan; sólo a equipos activos de miembros;
  ningún sobre se sobrescribe; todo queda en NEXUS TRUST).
- **Riesgos residuales (documentados):**
  - Un servidor malicioso podría sustituir la clave pública HPKE de un equipo por la suya. Queda registrado en NEXUS
    TRUST y la huella puede compararse por otro canal, pero hoy no se impide automáticamente.
  - La rotación **no** quita a la persona retirada lo que ya pudo descifrar antes (es imposible); sólo protege lo nuevo.
  - La clave privada HPKE existe en memoria mientras se usa (no se descifra dentro del TPM).
