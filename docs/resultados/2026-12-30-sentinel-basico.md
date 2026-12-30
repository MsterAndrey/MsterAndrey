# Resultados — NEXUS SENTINEL básico (detección de ransomware en la bóveda local)

| Campo | Valor |
|---|---|
| Fecha | 2026-12-30 |
| Componentes | `crates/nexus-sentinel`, `desktop/src-tauri/src/sentinel.rs`, aviso en la interfaz |
| Revisión externa / calibración con datos reales | **No realizadas** |
| Probado con ransomware real | **No** (y no se hará fuera de un laboratorio autorizado y aislado) |

## Pruebas automáticas (8, todas pasan)
- Reconoce formatos por su firma y estima entropía (texto < 5 bits/byte; datos aleatorios > 7,9).
- Ráfaga de 12 archivos «.pdf.locked» con datos aleatorios ⇒ aviso medio y después congelamiento sólo de esa carpeta.
  El estado guardado no contiene nombres de archivo.
- 200 escrituras normales (docx, jpg, pdf, txt) y 50 archivos pequeños aleatorios ⇒ ninguna alerta.
- 3 archivos que pasan de docx a «cifrado» ⇒ alerta alta antes del umbral general.
- Cifrado lento (una versión cada 10 min) ⇒ no se congela (limitación documentada).
- Simulación, disyuntor (4.ª carpeta en la hora sólo se propone), excepción con caducidad y motivo obligatorio.
- Persistencia tras reinicio y registro de cada acción con su inversa.
- Propiedad: el análisis nunca falla con nombres y datos arbitrarios.

## Recorrido en la interfaz (puente de desarrollo)
Ransomware simulado que guarda 12 archivos cifrados ⇒ la importación se detiene, aparece el aviso rojo con la
evidencia y los pasos a seguir ([captura](2026-12-30-sentinel-congelada.png)). «Recuperar como estaba antes» abre la
recuperación en el instante previo a la alerta (con Jarvis, la petición ya viene escrita). «Es un falso positivo…»
pide motivo y duración, y Windows Hello (simulado en el puente) para crear la excepción y descongelar.

## Hallazgos corregidos
- **S-1:** si SENTINEL detenía la importación, el aviso tardaba hasta 15 s en aparecer; ahora se refresca al momento.
- **S-2:** texto con doble punto («p. m..») y referencia a «Inicio» cuando el aviso está en todas las pantallas.
