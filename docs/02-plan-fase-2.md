# Fase 2 — Plan de ReplayGain y edición lossless de MP3

- **Fecha:** 2026-12-17
- **Estado:** implementado y verificado (101/101 casos golden de Fase 2)
- **Depende de:** Fases 0 y 1 completadas
- **Referencias:** [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [reglas del proyecto](../.roo/rules/rules.md)

## 1. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Alcance | Solo `mp3gain-core`, `mp3gain-replaygain`, `mp3gain-mp3` y `mp3gain-harness`. Sin CLI y sin lectura/escritura real de etiquetas; las etiquetas se tratan como regiones opacas que se preservan byte a byte. |
| Decodificador | Decodificador puro Rust `sori-mp3-dec` (MIT/Apache, sin `unsafe`), evaluado contra los golden reales. Si `Max Amplitude` no cumple la tolerancia estricta actual de 0,01 absoluto, se consultará antes de relajar la tolerancia o cambiar de backend. |
| Modelo de I/O | Streaming de extremo a extremo con buffers acotados; primitivas internas sobre slices y tests en memoria con `Cursor`. |
| Pruebas dinámicas | `proptest` en CI para parser/editor, más targets de `cargo-fuzz` en `fuzz/` (fuera del workspace) con job nocturno/manual en nightly. |
| Entorno local | Se habilitará Visual Studio Build Tools C++ y se cargará su entorno en la terminal para validar con `cargo test` localmente. |
| Seguridad de escritura | Escritura atómica: temporal en el mismo directorio, sincronización, verificación de invariantes y rename. Si el parseo falla o el archivo está corrupto, no se escribe nada. |
| `unsafe` | Prohibido en toda la Fase 2; no se introduce FFI. |
| Tolerancia de análisis | Mantener la tolerancia contractual actual: ≤ 0,01 dB en columnas de ganancia y ≤ 0,01 en `Max Amplitude` mientras el backend puro la cumpla; columnas enteras y min/max exactos. |
| Mensajes de error | En la Fase 2 se valida la condición de error y la integridad del archivo; la réplica exacta de texto de salida/errores y códigos de la CLI legada se valida en la Fase 3 con la CLI. |

## 2. Subfases

### 2.0 — Fundaciones, dominio y ADR

- `mp3gain-core`:
  - Newtypes y modelos de dominio: versión MPEG, modo de canal, sample rate, pasos de ganancia, dB, peak, min/max y resultados de pista/álbum.
  - Opciones de análisis y edición (`wrap`, ganancia por canal, solo peak, preservación de timestamps).
  - Taxonomía de errores con `thiserror` (formato no soportado, Layer I/II, formato libre, sin frames válidos, frame truncado, ganancia por canal inválida, muestras insuficientes, error de E/S).
  - Conversión dB→pasos con el redondeo histórico de [`changeGainAndTag()`](../legacy/mp3gain/mp3gain.c:1148) y cálculo del máximo sin clipping.
  - Módulo de escritura atómica con `tempfile` (MIT/Apache) o equivalente auditado: temporal en el mismo directorio, `sync_all`, verificación previa al rename y preservación de permisos; timestamps solo si se solicita.
- ADR 0003 con las decisiones de Fase 2 (decodificador, arquitectura, seguridad, tolerancias).
- Tests unitarios de redondeo, límites de clipping, errores y rollback atómico con fallos inyectados.

### 2.1 — `mp3gain-replaygain`: port exacto del algoritmo clásico

- Port literal de [`gain_analysis.c`](../legacy/mp3gain/gain_analysis.c:1):
  - 12 frecuencias de muestreo (8 kHz a 96 kHz), ventana RMS de 50 ms, 100 pasos/dB, percentil 0,95 y `PINK_REF = 64.82`.
  - Tablas de filtros Yule/Butter en `f64`, buffers con `MAX_ORDER` y acumulación en el mismo orden que el C (incluido el bucle de 16).
  - Histogramas A/B con la misma semántica de [`ResetSampleFrequency()`](../legacy/mp3gain/gain_analysis.c:241), [`GetTitleGain()`](../legacy/mp3gain/gain_analysis.c:454), [`GetAlbumGain()`](../legacy/mp3gain/gain_analysis.c:476) y `GAIN_NOT_ENOUGH_SAMPLES`.
- API segura sin estado global: inicialización por frecuencia, reinicio por cambio de frecuencia, análisis de bloques mono/estéreo y consulta de ganancia de pista/álbum.
- Tests unitarios: todos los sample rates, silencios, señales de amplitud conocida, ventanas exactas, menos de una ventana, cambio de frecuencia y acumulación de álbum.

### 2.2 — Integración del decodificador puro Rust

- Adaptador en `mp3gain-mp3` sobre `sori-mp3-dec`:
  - Decodificación frame a frame sin gapless ni trimming.
  - Salida `f32` normalizada, conversión a `f64 * 32768`, duplicación de mono para el analizador y máximo absoluto por frame.
  - Verificación de canales y sample rate contra la cabecera; 1152 muestras por frame MPEG 1 y 576 en MPEG 2/2.5.
  - Errores tipificados ante frames que el decodificador no pueda procesar.
- *Spike* de paridad contra los golden `real_analyze_o__*` y `real_peak_x_o__*` antes de fijar el backend.
- Riesgo registrado: si `sori-mp3-dec` no permite alimentación frame a frame o no cumple la tolerancia de `Max Amplitude`, se adaptará el wrapper y, si es imprescindible cambiar de backend o tolerancia, se consultará al usuario.

### 2.3 — `mp3gain-mp3`: parser y editor lossless

- Parser MPEG 1/2/2.5 Layer III:
  - Tablas de bitrate/frecuencia y cálculo de longitud de frame idénticos al legado.
  - Side info y posiciones de `global_gain` para mono/estéreo en MPEG 1/2/2.5.
  - CRC: detección, lectura y recálculo con el mismo polinomio y longitudes de cabecera (23/38/15/23).
  - Misma búsqueda de frames que [`frameSearch()`](../legacy/mp3gain/mp3gain.c:367), salto de ID3v2 inicial como [`skipID3v2()`](../legacy/mp3gain/mp3gain.c:308), cola opaca preservada y detección de frames truncados.
  - Exclusión del frame Xing/Info en edición y análisis, igual que el legado.
  - Rechazo de formato libre y Layer I/II salvo opción *reckless*.
- Editor:
  - Semántica exacta de [`changeGain()`](../legacy/mp3gain/mp3gain.c:693): clamp a 0..255 sin `wrap`, módulo 256 con `wrap`, `gain == 0` intocable, ganancia por canal solo en estéreo/dual.
  - Si ambos cambios son cero, no se abre ni reescribe el archivo.
  - Solo se modifican los bytes de `global_gain` y CRC; el resto se copia byte a byte.
  - Escritura mediante el módulo atómico y verificación posterior (longitud, estructura de frames, invariantes de ganancia).
- Corpus y tests:
  - Añadir un fixture sintético con CRC presente y regenerar/verificar el corpus sintético.
  - Golden de edición exactos: `edit_*__*` (60 casos), `real_edit_plus3__*` (13 casos) comparando SHA-256 y longitud de salida.
  - Casos `error_*` (2): la operación devuelve error y el archivo de entrada permanece idéntico.
  - Tests de límites 0/1/128/254/255, wrap, CRC, Unicode y archivos truncados.

### 2.4 — Análisis de pista y álbum sobre MP3

- Orquestación parser + decodificador + `mp3gain-replaygain`:
  - Escaneo de `minGain`/`maxGain` como [`scanFrameGain()`](../legacy/mp3gain/mp3gain.c:624).
  - Máximo de amplitud (`-x`), `GetTitleGain`, conversión a pasos con redondeo histórico, límites de clipping y acumulación de álbum en varias pistas.
  - `GAIN_NOT_ENOUGH_SAMPLES` como error tipificado cuando no hay samples suficientes.
- Verificación golden:
  - `real_analyze_o__*` (13 casos) y `real_peak_x_o__*` (13 casos): columnas enteras y min/max exactos; `dB gain` y `Max Amplitude` dentro de la tolerancia contractual.
  - La fila `"Album"` de un solo archivo se valida con los mismos casos; la acumulación multiarchivo se cubre con tests unitarios y, si el oráculo está disponible en CI, con una comprobación adicional contra el binario legado.

### 2.5 — Harness, propiedades, fuzzing y cierre

- Refactorizar `mp3gain-harness` para usar el parser/editor/analizador de `mp3gain-mp3` y eliminar la lógica duplicada, manteniendo los subcomandos `inspect`, `compare` y `verify-corpus`.
- Añadir un verificador de golden de Fase 2 que seleccione los 101 casos relevantes del manifiesto (`edit_*__*`, `real_edit_plus3__*`, `real_analyze_o__*`, `real_peak_x_o__*`, `error_*`) y deje los 7 casos `tag_*` para la Fase 3.
- `proptest`: entradas arbitrarias para parser y editor; nunca pánico, errores tipificados y, en edición, diferencias limitadas a los spans permitidos.
- `cargo-fuzz`: targets en `fuzz/` para parseo y edición, excluidos del workspace, con job manual/nocturno en nightly.
- Actualizar README, ADR 0003 y documentación de compatibilidad; corregir el estado de Fase 1 en el README.
- Pasar `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test --workspace`, MSRV 1.85, `cargo-deny` y `cargo-audit`; validar el job del oráculo legado en CI.

## 3. Criterios de aceptación de la Fase 2

1. Los 101 casos golden MP3 de Fase 2 pasan: edición byte a byte (SHA-256 y longitud), análisis/peak dentro de tolerancia y errores sin modificar el archivo.
2. Cero pánicos con el corpus de property tests y los targets de fuzzing.
3. Escritura atómica verificada: ante errores inyectados el original queda intacto y no se deja temporal huérfano.
4. Ningún `unsafe` en el código de la fase.
5. CI verde en Windows/Linux/macOS, MSRV 1.85, `cargo-deny` y `cargo-audit`.
6. Documentación y ADR actualizados; los casos `tag_*` y la CLI quedan explícitamente asignados a la Fase 3.

## 4. Registro de precisiones resueltas

1. **Decodificador:** puro Rust `sori-mp3-dec` (MIT/Apache), evaluado contra los golden; consultar antes de relajar la tolerancia de `Max Amplitude`.
2. **Alcance:** estricto de Fase 2; solo núcleo, ReplayGain, MP3 y harness; etiquetas opacas, sin CLI ni `mp3gain-tags`.
3. **I/O:** streaming con buffers acotados; primitivas sobre slices y tests con `Cursor`.
4. **Pruebas dinámicas:** `proptest` en CI más targets `cargo-fuzz` con job nocturno/manual.
5. **Entorno local:** habilitar Visual Studio Build Tools C++ para validar con `cargo test` en Windows.

## 5. Resultado de la implementación

- `mp3gain-core`: modelos, errores, conversión dB→pasos, clipping y escritura atómica verificada.
- `mp3gain-replaygain`: port exacto del algoritmo clásico con pruebas de sample rates, silencio, bloques troceados, estéreo y acumulación de álbum.
- `mp3gain-mp3`: escáner streaming, parser/editor con CRC y clamp/wrap, escritura atómica con verificación por hashes y análisis de pista/álbum con `sori-mp3-dec`.
- Corpus sintético ampliado a 15 fixtures con `cbr_128_stereo_44100_crc.mp3`.
- Harness: `inspect`/`compare` usan el parser real, nuevo subcomando `verify-phase2-golden` y prueba de integración de los 101 casos golden.
- `proptest` en `mp3gain-mp3` y targets `cargo-fuzz` en `fuzz/` (job nocturno/manual).
- Verificación local: formato, clippy con warnings como errores, 45 tests del workspace, 101/101 golden de Fase 2, 15/15 fixtures y `cargo +1.85.0 check --locked`.
