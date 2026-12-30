# nexus-cipher-lang

**CIPHER**, primer subconjunto: **políticas de autorización** (`permit`, `forbid`, `require_approval`), según la
gramática de [docs/08](../../docs/08-cipher-lenguaje.md). **Prototipo, no auditado.** La gramática y la semántica deben
revisarlas especialistas en lenguajes y métodos formales antes de usarse en producción.

## Garantías implementadas (con pruebas)
| Objetivo (docs/08) | Cómo |
|---|---|
| Denegar por defecto | Sin un `permit` aplicable ⇒ `deny`. `forbid` prevalece sobre `permit`. |
| C6: los errores no conceden | Atributo ausente, tipos incompatibles, nivel inventado, desbordamiento o división por cero ⇒ el `permit` no aplica y el `forbid`/`require_approval` cuenta como aplicable. |
| C2: total | Sin bucles, funciones ni recursión. Profundidad máxima 64, 10 000 pasos por política, programas de hasta 256 KiB. |
| C4: determinista | Sin reloj ni azar; el tiempo llega como atributo de la petición. |
| Sin autoridad ambiental | Las políticas no pueden llamar a nada (las llamadas son un error de compilación). |
| Explicable | Cada decisión trae el motivo y la traza de cada política (aplica, no aplica, error). |

## Uso
```
cargo run -p nexus-cipher-lang -- check ejemplos/bufete.cipher
cargo run -p nexus-cipher-lang -- eval ejemplos/bufete.cipher ejemplos/peticion.json
```
La petición es JSON con `principal`, `action`, `resource`, `device` y `request`. `principal in "grupo"` usa
`principal.groups`; `resource is Compartment` usa `resource.type`; `has` comprueba que un atributo exista.

## Aún no implementado
`entity`, `detection`, `playbook`, `fn`, `const`, `Secret<T>`, `Tainted<T>`, efectos, firma de paquetes (C5),
traducción a SMT y conexión con el servidor de la organización (las reglas actuales de NEXUS siguen en Rust).
El compilador las rechaza con un mensaje claro en lugar de ignorarlas.
