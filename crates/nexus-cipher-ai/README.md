# nexus-cipher-ai

**CIPHER AI con un modelo local** («Jarvis»), servido en el propio equipo por Ollama, LM Studio, llama.cpp u otro
servidor con la interfaz compatible `/v1/chat/completions`. **Prototipo, no auditado.**

## Reglas (docs/09, ADR-0008): se asume que el modelo puede ser manipulado
- **Sólo modelos en este equipo:** se rechaza cualquier dirección que no sea `http://127.0.0.1`, `http://localhost` o
  `http://[::1]`; sin redirecciones. Ningún dato sale a internet.
- **Contexto mínimo:** la petición (recortada), la fecha y hora y los *nombres* de las carpetas. Nunca contenido,
  claves ni datos de otras personas.
- **Propone, no ejecuta:** el modelo responde un JSON que el motor valida (la carpeta debe ser de la lista, el momento
  debe ser pasado y bien formado). El texto que se confirma con Windows Hello lo compone el motor. La restauración la
  ejecuta la aplicación (`restore_at`) tras Windows Hello, en una carpeta nueva.

## Uso con Ollama (ejemplo)
1. Instala Ollama y ten disponible el modelo de Jarvis (p. ej. `ollama create jarvis -f Modelfile`).
2. En NEXUS CUBE → Recuperación → «Conectar CIPHER AI»: nombre `Jarvis`, dirección `http://127.0.0.1:11434/v1`,
   modelo `jarvis`. La aplicación comprueba que el modelo existe antes de guardarlo.

## Pruebas
Validación de fechas (incluye 31 de febrero, bisiestos y zonas horarias), direcciones no locales (incluidos trucos como
`127.0.0.1.evil.com` o `user@…@evil.com`), respuestas inválidas, carpetas ajenas propuestas por un modelo
«comprometido», modelo apagado, y una conversación completa con un servidor local simulado que comprueba qué recibe el modelo.

## Limitaciones
- No se probó todavía con el modelo «Jarvis» real del fundador ni con un modelo real (no hay uno disponible en el
  entorno de desarrollo). La calidad de las propuestas dependerá del modelo.
- Sólo cubre la recuperación. Explicar alertas de SENTINEL o redactar políticas CIPHER vendrá después, con las mismas reglas.
