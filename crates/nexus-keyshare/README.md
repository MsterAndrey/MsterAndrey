# nexus-keyshare

Reparto de la **clave de carpeta** entre los equipos autorizados con **HPKE (RFC 9180)**: el servidor sólo ve sobres
cifrados. Decisión y riesgos: [ADR-0013](../../docs/adr/ADR-0013-reparto-de-claves-hpke.md). **Prototipo, no auditado.**

- Suite 1: `DHKEM(X25519, HKDF-SHA256)` + `HKDF-SHA256` + `AES-256-GCM` (`hpke` =0.15.2).
- Sobre ligado a organización, carpeta, equipo y época; compromiso público por época.

## Pruebas
- **Vector oficial del CFRG** (`test-vectors.json` del borrador de HPKE) para la suite exacta: clave encapsulada,
  texto cifrado y descifrado idénticos.
- Un sobre no abre con otro equipo, otra carpeta, otra época ni alterado; una clave distinta de la comprometida se detecta.
