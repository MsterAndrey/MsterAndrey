# Resultados — CIPHER AI con «Jarvis» (modelo local)

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componentes | `crates/nexus-cipher-ai`, `desktop/src-tauri/src/ai.rs`, pantalla de Recuperación |
| Revisión externa | **No realizada** |
| Probado con el modelo Jarvis real | **No** (no disponible en el entorno de desarrollo) |

## Comprobado
- Sólo se aceptan direcciones de este mismo equipo; 7 direcciones engañosas rechazadas.
- El modelo recibe sólo la petición, la hora y los nombres de carpetas (comprobado leyendo lo que recibe un servidor simulado).
- Validación del motor: carpeta inexistente o ajena, momento futuro, fechas imposibles, texto que no es JSON y
  respuestas de error del modelo se descartan; lo que diga la «explicación» no cambia lo que se confirma.
- **Recorrido en navegador** de la app real con un modelo local simulado: Jarvis propone «Constructora Andina, ayer a
  las 18:00», la app muestra el texto que compone el motor y la restauración pasa por Windows Hello (simulado en el puente).
- App de Windows: compila y pasa clippy para Windows.

## Hallazgo corregido
- **J-1:** la pantalla decía «registrada en NEXUS TRUST (recibo #)» en la versión instalable, donde la restauración
  se registra en el registro de auditoría local y no hay recibo de TRUST. Ahora dice lo que realmente ocurre.
