# ADR 0007 — ReplayGain 2.0 / EBU R128 opcional, true peak, presets y sesión

- **Fecha:** 2026-12-17
- **Estado:** aceptado (2026-12-17); Fase 6 completada (subfases 6.0–6.12)
- **Fase:** 6 (modernización funcional)
- **Referencias:** [reglas del proyecto](../../.roo/rules/rules.md), [línea base](../00-linea-base.md), [contrato de compatibilidad](../01-compatibilidad.md), [plan Fase 5](../06-plan-fase-5.md), [ADR 0005](0005-gui-iced-y-flujo-compartido.md), [ADR 0006](0006-aac-mp4-ffi-y-backend-de-formato.md)

## Contexto

Las Fases 0–5.8 dejaron el rewrite con paridad funcional completa frente a MP3Gain 1.6.2 y AACGain 1.9: algoritmo clásico exacto de ReplayGain, edición lossless de `global_gain` en MP3 y AAC, etiquetas APE/ID3v2/ID3v1/Lyrics3v2 e `ilst`, motor compartido, CLI de compatibilidad y moderna, GUI Iced y escritura atómica verificada.

El contrato de compatibilidad fija que el **algoritmo clásico de MP3Gain es el comportamiento por defecto** y que EBU R128 / ReplayGain 2.0 y el true peak se añadirán como modo opcional sin reemplazar el comportamiento clásico. Hasta ahora:

- [`mp3gain-core`](../../crates/mp3gain-core/src/model.rs) solo modela resultados clásicos (`gain_db`, `gain_steps`, `max_amplitude`, `max_global_gain`, `min_global_gain`).
- [`mp3gain-replaygain`](../../crates/mp3gain-replaygain/src/lib.rs) implementa únicamente el port exacto de `gain_analysis.c`.
- [`mp3gain-engine`](../../crates/mp3gain-engine/src/format.rs) entrega PCM normalizado `-1.0..=1.0` a un [`PcmSink`](../../crates/mp3gain-engine/src/format.rs:40), pero el contrato solo comunica `sample_rate` y número de canales, sin layout de canal.
- La CLI moderna emite `schema_version: 1` y la GUI guarda preferencias JSON v1 con volumen objetivo clásico.
- No existen presets, exportación de resultados desde la GUI ni sesión de análisis guardable/cargable.

La Fase 6 se acordó con el usuario con las siguientes precisiones (Q1–Q7):

1. La Fase 6 es solo modernización del análisis y resultados; la paridad GUI restante, la migración, la i18n y el empaquetado van a la Fase 7. Se descartan reproducción, estilos de barra, bandeja, beep y “siempre encima”.
2. En ReplayGain 2.0 se mantienen los nombres estándar `replaygain_*`: ganancias relativas a −18 LUFS, `peak` como true peak lineal, `minmax` y `undo` conservados. El objetivo LUFS actúa como offset de la ganancia aplicada.
3. El medidor vive en un crate LGPL nuevo `mp3gain-loudness`, en Rust puro, streaming y sin dependencias nuevas.
4. Los presets son integrados e inmutables; las políticas de escritura quedan como opciones independientes.
5. El modo clásico sigue siendo byte-idéntico con `schema_version: 1`; el modo R128 emite `schema_version: 2` con campos aditivos.
6. La exportación CSV/JSON desde la GUI y una sesión JSON versionada compartida por CLI y GUI forman parte de la Fase 6; los archivos legados `.m3g`/`.csv` y los logs quedan para la Fase 7.
7. Se soportan todas las frecuencias del corpus con K-weighting derivado por frecuencia nativa, layouts mono/estéreo/5.1, true peak 4× BS.1770, gating conjunto de álbum, validación con señales EBU y contraste opcional con FFmpeg; tolerancias de aceptación ±0,1 LU y ±0,2 dBTP.

## Decisión

1. **Alcance de la Fase 6:** añadir modos de análisis modernos opcionales (EBU R128 / ReplayGain 2.0 y true peak), presets integrados, exportación de resultados y sesión de análisis versionada en motor, CLI moderna y GUI. Queda fuera: paridad GUI de Fase 7, migración de datos legados, i18n ampliada, empaquetado y port nativo AAC.

2. **Modo clásico intacto:** el modo clásico sigue siendo el valor por defecto en CLI, GUI y API. No cambian el algoritmo clásico, la edición, las etiquetas clásicas, la salida humana/JSON schema 1/CSV clásica, los códigos de salida ni el modo compatibilidad. Los 101 golden de Fase 2, 114 golden MP3 y 25 golden AAC deben seguir pasando sin cambios. El modo compatibilidad nunca ejecuta R128.

3. **Modelo de análisis:** se introduce `AnalysisMode { Classic, EbuR128 }`. En modo `EbuR128` se calculan loudness integrado en LUFS, loudness range (LRA) opcional, true peak lineal y en dBTP por pista y por álbum. En modo `Classic` no se instancia el medidor moderno y los resultados son exactamente los actuales.

4. **Semántica de etiquetas ReplayGain 2.0:** se conservan los mismos siete nombres (`replaygain_track_gain`, `replaygain_album_gain`, `replaygain_track_peak`, `replaygain_album_peak`, `replaygain_track_minmax`, `replaygain_album_minmax` y `replaygain_undo`), sin etiquetas nuevas:
   - `replaygain_track_gain = -18.0 - loudness_integrado_pista_lufs`.
   - `replaygain_album_gain = -18.0 - loudness_integrado_album_lufs`.
   - `replaygain_track_peak` y `replaygain_album_peak` guardan el true peak **lineal** (no dB).
   - `replaygain_track_minmax` y `replaygain_album_minmax` se siguen calculando con el escaneo de `global_gain`, porque dependen del bitstream y no del algoritmo de loudness.
   - `replaygain_undo` conserva la semántica actual.
   - El objetivo LUFS (por defecto −18,0 LUFS) es un offset de la ganancia aplicada, igual que el volumen objetivo clásico respecto a 89 dB: `ganancia_aplicada_db = ganancia_etiqueta_db + (target_lufs - (-18.0))`. Al escribir, la actualización de etiquetas reutiliza la semántica de `apply_gain_change`, de modo que la etiqueta refleja el estado tras la ganancia aplicada.
   - Cambiar un archivo de modo clásico a R128 o viceversa reemplaza las etiquetas gestionadas; el modo no se puede inferir de las etiquetas. La documentación y la GUI lo advierten.

5. **Crate `mp3gain-loudness`:** nuevo crate `LGPL-2.1-or-later`, `#![forbid(unsafe_code)]`, Rust puro, sin dependencias externas nuevas y con API de máquina de estados en streaming. Se mantiene separado de `mp3gain-replaygain` para no tocar el port clásico ni su garantía de exactitud.

6. **Algoritmo y cobertura:**
   - K-weighting (filtro shelving + RLB high-pass) con coeficientes derivados para la frecuencia de muestreo nativa, sin remuestrear para loudness.
   - Bloques de 400 ms con solapamiento del 75 % (paso de 100 ms); puerta absoluta −70 LUFS y puerta relativa −10 LU; loudness integrado según BS.1770/EBU R128.
   - LRA opcional según EBU Tech 3342 (ventanas de 3 s con paso de 1 s, percentiles 10–95, puertas absoluta −70 y relativa −20).
   - True peak con sobremuestreo 4× BS.1770 en la frecuencia nativa; se conserva también el peak de muestra clásico.
   - Pesos de canal BS.1770: L/R/C = 1,0; Ls/Rs = 1,41; LFE excluido. Layouts soportados: mono, estéreo y 5.1; un layout desconocido devuelve error claro en modo R128 mientras el modo clásico sigue funcionando.
   - Agregación de álbum: unión de los bloques con gating de todas las pistas y máximo true peak; independiente de cambios de frecuencia de muestreo entre pistas.
   - Cobertura de frecuencias: todas las del corpus (8–96 kHz).

7. **Contrato PCM y layout de canal:** se añade `ChannelLayout` (`Mono`, `Stereo`, `FivePointOne`, `Other(u8)`) a `StreamInfo` y a `PcmSink::begin_stream`. Los backends deben informar el layout real del track. En AAC mono, FAAD2 2.7 entrega dos canales por upmix PS implícito; el camino clásico conserva el upmix heredado, pero el medidor R128 mide el canal real sin duplicar energía. El 5.1 AAC se mapea en el orden heredado `c,l,r,bl,br,lfe` con los pesos anteriores.

8. **Objetivo y validación:** se define `TargetLoudness` con rango −30,0 a −5,0 LUFS, resolución 0,1 LUFS y valor por defecto −18,0 LUFS. El volumen objetivo clásico (75,0–105,0 dB, paso 0,1, por defecto 89,0) se mantiene para el modo clásico. Combinar `--target-lufs` con modo clásico o `--target-volume` con modo R128 es error de uso.

9. **Presets integrados e inmutables:** se define un módulo compartido con cinco presets:

   | Preset | Modo | Objetivo | Peak |
   |---|---|---|---|
   | `classic` | clásico | 89,0 dB | muestra |
   | `replaygain2` | R128 | −18,0 LUFS | true peak |
   | `broadcast` | R128 | −23,0 LUFS | true peak |
   | `streaming` | R128 | −14,0 LUFS | true peak |
   | `podcast` | R128 | −16,0 LUFS | true peak |

   Un preset fija solo modo, objetivo y tipo de peak. Política de clipping, formato de etiqueta, backup, timestamps y confirmación siguen siendo opciones independientes. No hay presets de usuario en esta fase.

10. **CLI moderna y esquema de salida:**
    - Opciones nuevas en `analyze` y `apply`: `--preset <nombre>`, `--analysis-mode classic|r128` y `--target-lufs <valor>`. El preset aporta valores por defecto; las opciones explícitas pueden sobrescribirlo con las reglas de consistencia del punto 8.
    - En modo clásico, la salida humana, JSON `schema_version: 1` y CSV permanecen sin cambios byte a byte respecto a Fase 5. `tag show` y el modo compatibilidad no cambian.
    - Cualquier invocación en modo R128 emite `schema_version: 2` con campos aditivos: `analysis_mode: "r128"`, `target_lufs`, `loudness_lufs`, `loudness_range_lu` (o `null` si no se calcula), `true_peak` (lineal), `true_peak_db`. Los campos existentes conservan su posición y significado relativo a la referencia del modo: `gain_db` es la ganancia de etiqueta relativa a −18 LUFS y los campos efectivos incluyen el offset del objetivo.
    - En CSV de modo R128 se añaden al final las columnas `analysis_mode`, `loudness_lufs`, `loudness_range_lu`, `true_peak_db` y `target_lufs`; el CSV clásico no cambia.
    - Códigos de salida 0/1/2/3 sin cambios; los conflictos de opciones son código 2.
    - La CLI moderna añade `analyze --save-session <ruta>` y `apply --load-session <ruta>`.

11. **Sesión y exportación:**
    - Nuevo modelo de sesión en `mp3gain-engine`, compartido por CLI y GUI, serializado como JSON con `format: "mp3gain-session"` y `schema_version: 1`.
    - Campos: modo de análisis, objetivo aplicable (`target_volume_db` o `target_lufs`), y entradas con `path`, `size_bytes`, `mtime_unix`, información de flujo, análisis de pista, grupo de álbum opcional y análisis de álbum opcional, usando los mismos campos que la salida JSON del modo correspondiente.
    - Al cargar: formato/versión incorrectos son error; entradas ausentes o con tamaño/mtime distinto se omiten con aviso; un modo/objetivo de sesión en conflicto con opciones explícitas es error. Nunca se embebe audio ni se escriben archivos de audio al guardar/cargar la sesión.
    - La GUI exporta resultados a CSV/JSON con el mismo modelo y ofrece guardar/cargar sesión.
    - La importación de `.m3g`/`.csv` legados y los logs persistentes quedan para Fase 7.

12. **GUI:** selector de preset/modo y objetivo LUFS; columnas y panel de detalles con LUFS, LRA y true peak; vista previa y predicción de clipping con true peak en modo R128; aviso visible de la referencia −18 LUFS y de que el modo no se infiere de las etiquetas. Preferencias JSON v1 aditivas: `analysis_mode` (por defecto `classic`) y `target_lufs` (por defecto −18,0), normalizadas y tolerantes a ausencia. Tests headless para todos los flujos y textos en inglés/español.

13. **Pruebas:** señales sintéticas de conformidad equivalentes a EBU Tech 3341/3342 (tonos y bloques con niveles/puertas conocidas), pruebas de true peak con picos inter-muestra, cobertura de frecuencias y layouts, AAC mono con upmix, álbum mixto MP3+AAC, property tests de troceado y gating, y contraste opcional en CI Ubuntu con FFmpeg (se omite con aviso si no está disponible). Tolerancias de aceptación: ±0,1 LU en loudness integrado y ±0,2 dBTP en true peak. Golden clásicos 101/114/25 sin regresiones.

14. **Licencias y dependencias:** el nuevo crate es `LGPL-2.1-or-later`; no se introducen dependencias de runtime nuevas. Las herramientas de empaquetado o test opcionales (FFmpeg en CI) no forman parte del binario. Se actualiza `NOTICE` solo si corresponde por activos nuevos.

15. **Relación con Fase 7:** la paridad GUI de alto valor (logs persistentes, M3U, grupos manuales, redimensionado de columnas y ganancia máxima sin clipping), la migración desde la versión clásica, la i18n ampliada, el empaquetado multiplataforma, la versión `v2.0.0-rc.1`/`v2.0.0` y la retirada del legado quedan fuera de este ADR y se formalizarán en el ADR 0008.

## Alternativas descartadas

- **Usar una crate externa tipo `ebur128`/libebur128 vía FFI:** añade C y `unsafe`, depende de una librería del sistema y complica el build multiplataforma; se prefiere Rust puro con pruebas de conformidad.
- **Remuestrear todo a 48 kHz:** simplifica los coeficientes pero añade coste, latencia y una fuente de error innecesaria; se derivan los biquads para la frecuencia nativa.
- **Escribir etiquetas relativas al objetivo elegido:** rompe la interoperabilidad con reproductores ReplayGain 2.0 que asumen −18 LUFS.
- **Crear etiquetas nuevas con otro namespace:** rompe la interoperabilidad con el ecosistema ReplayGain; se conservan los nombres estándar y se documenta la ambigüedad de modo.
- **Añadir campos R128 al schema 1 o cambiar la salida clásica:** rompe consumidores y golden; el modo R128 emite schema 2 y el clásico permanece igual.
- **Presets de usuario en esta fase:** amplía la superficie de configuración y CLI sin necesidad para el objetivo; se posponen.

## Consecuencias

- El modo clásico no cambia y sigue siendo el oráculo de compatibilidad; el coste de riesgo se concentra en un camino opt-in bien probado.
- El mismo crate de loudness sirve a MP3 y AAC mediante el PCM existente, sin tocar los decodificadores ni recodificar audio.
- La ambigüedad de etiquetas entre ReplayGain clásico y ReplayGain 2.0 (mismos nombres, distinta referencia) es inherente al estándar; se documenta y se avisa en la GUI/CLI, pero no se puede resolver automáticamente al leer.
- Añadir `ChannelLayout` y `loudness` a los modelos toca la API pública interna de core/engine; se hace de forma aditiva y con pruebas de regresión exhaustivas.
- El true peak y LRA aumentan el trabajo de análisis opt-in; el streaming y los buffers acotados evitan cargar audio en memoria.
- La sesión JSON permite reutilizar análisis en GUI/CLI sin redecodificar y obliga a validar tamaño/mtime para no aplicar planes obsoletos.
- La salida schema 2 coexistirá con schema 1; los consumidores deben leer `schema_version` antes de interpretar campos.

## Notas de implementación

### Subfase 6.0 — Documentación, ADR y contrato (2026-12-17)

- ADR 0007 aceptado y [`docs/08-plan-fase-6.md`](../08-plan-fase-6.md) aprobado con las subfases 6.0–6.12.
- [`docs/01-compatibilidad.md`](../01-compatibilidad.md) actualizado con la sección 2.10, la matriz de pruebas y el criterio de done de Fase 6.
- Decisiones Q1–Q15 registradas en el plan; las de Fase 7 se formalizarán en ADR 0008.

### Subfase 6.1 — Crate `mp3gain-loudness` (2026-12-17)

- Crate nuevo `LGPL-2.1-or-later`, `publish = false`, `#![forbid(unsafe_code)]`, sin dependencias de runtime.
- `filter.rs` deriva biquads de shelving y RLB high-pass para la frecuencia nativa; `gating.rs` implementa bloques de 400 ms con paso de 100 ms, puertas −70 LUFS/−10 LU y LRA EBU Tech 3342 (ventanas de 3 s/paso 1 s, puertas −70/−20); `lib.rs` expone la API streaming (`LoudnessMeter`).
- Tests unitarios de filtros, bloques, puertas, LRA y frecuencias 8–96 kHz.

### Subfase 6.2 — True peak y álbum

- `true_peak.rs`: sobremuestreo 4× BS.1770 polifásico (12 taps por fase, Kaiser β 8,6, corte 0,25, muestra cruda incluida).
- `AlbumLoudness`: conserva solo potencias de bloque, gating conjunto y máximo true peak; independiente de la frecuencia de muestreo de cada pista.
- Tests de picos inter-muestra, álbum multipista y frecuencias mixtas.

### Subfase 6.3 — Conformidad y property tests

- Señales sintéticas de conformidad equivalentes a EBU Tech 3341/3342 y tolerancias ±0,1 LU / ±0,2 dBTP.
- `tests/proptest_loudness.rs` (3 property tests): troceado arbitrario, finitud del true peak y monotonicidad del gating.
- `tests/ffmpeg_contrast.rs` opcional: se omite con aviso si no hay FFmpeg; job `loudness-ffmpeg` en CI Ubuntu.

### Subfase 6.4 — `ChannelLayout` y contrato PCM

- `ChannelLayout { Mono, Stereo, FivePointOne, Other(u8) }` en `mp3gain-core`, `StreamInfo` y `PcmSink::begin_stream(sample_rate, decode_channels, layout)`.
- Backends MP3/AAC informan el layout real; AAC mono con upmix declara `decode_channels = 2` y `layout = Mono`; 5.1 en orden `c,l,r,bl,br,lfe`.
- Camino clásico sin cambios (golden 101/114/25 intactos).

### Subfase 6.5 — Modelo, motor, planes R128 y presets

- `AnalysisMode { Classic, EbuR128 }`, `TargetLoudness` (−30,0..=−5,0, paso 0,1, default −18,0), `LoudnessMetrics` y campos opcionales en `TrackAnalysis`/`AlbumAnalysis`.
- `mp3gain-engine`: `LoudnessSink`, `AlbumAccumulator` con modo, `effective_gain_for_mode`, clipping por true peak en R128, requests con modo/objetivo y errores `UnsupportedChannelLayout`, loudness no calculable y conflicto de objetivo.
- `presets.rs` con los cinco presets inmutables (`classic`, `replaygain2`, `broadcast`, `streaming`, `podcast`).
- Tests de motor para pista/álbum/álbum mixto, presets, clipping, etiquetas R128 y cancelación sin escritura/backup.

### Subfase 6.6 — CLI moderna

- Opciones `--preset`, `--analysis-mode` y `--target-lufs` en `analyze`/`apply`; conflictos (objetivo clásico/R128, preset incompatible u opciones en `tag`) devuelven código 2.
- JSON `schema_version: 2` solo en R128 con campos aditivos; CSV R128 añade al final `analysis_mode`, `loudness_lufs`, `loudness_range_lu`, `true_peak_db`, `target_lufs`; salida humana con LUFS/LRA/dBTP; clásico byte-idéntico (test de igualdad con preset `classic`).
- Claves i18n en/es para opciones, columnas, errores y avisos.

### Subfase 6.7 — Exportación y sesión

- `mp3gain-engine/src/export.rs`: `render_export_json`/`render_export_csv` compartidos; replican el formato exacto de la CLI clásica/R128.
- `mp3gain-engine/src/session.rs`: `mp3gain-session` v1 con cabecera (`format`, `schema_version`, `analysis_mode`, `target_volume_db`, `target_lufs`) y entradas con `path`, `size_bytes`, `mtime_unix`, `stream`, `track`, `album_group` y `album`; validación estricta, estados `Valid/Missing/SizeMismatch/Modified`, avisos localizados, reutilización sin decodificar y álbum reutilizado solo para el grupo completo; nunca escribe audio.
- CLI: `analyze --save-session`, `apply --load-session` con detección de conflictos de modo/objetivo, avisos de entradas obsoletas y rutas automáticas desde la sesión.

### Subfase 6.8 — GUI: modo, preset, LUFS y true peak

- `AnalysisModeSetting` con serde manual (valor desconocido → `classic`), `target_lufs` con normalización/redondeo/clamp en preferencias JSON v1.
- Controles de modo/preset/objetivo, columnas y detalles LUFS/LRA/true peak, `would_clip` con true peak en R128, vista previa R128 con avisos de referencia −18 LUFS y modo no inferible, error localizado para layout no soportado.
- `workers`: jobs y mutaciones llevan `analysis_mode` y `target_loudness`.

### Subfase 6.9 — GUI: exportación y sesión

- `export_results_json`/`export_results_csv` usan el serializador del motor; `session_from_state`/`apply_session_to_state` con tareas de diálogo nativo `save_export_task`, `save_session_task`, `load_session_task`.
- Al cargar sesión se adoptan modo/objetivo, se reutilizan entradas válidas sin decodificar, se añaden rutas ausentes y se marcan obsoletas con aviso localizado; no se escribe audio (verificado por comparación de bytes).

### Subfase 6.10 — Corpus, golden R128 y harness

- `tests/golden-r128/manifest.tsv` con 14 casos (10 pista, 2 álbum, 2 peak) y 13 columnas; tolerancias: loudness ±0,1 LU, true peak ±0,2 dBTP, LRA ±1,0 LU y `min/max` exactos; `ENVIRONMENT.txt` y `README.md` documentan fuente y formato.
- `mp3gain-harness`: `verify-r128-golden` (librería, solo MP3 para no enlazar GPL), `check-r128-golden` (CLI, incluye AAC/álbum mixto) y test unitario del manifiesto.
- CLI `analyze --peak` (solo `analyze`) expone true peak sin ganancia para los casos `peak`.
- CI: verificación R128 en los tres sistemas y, en Linux, construcción de la CLI + `check-r128-golden`; job `loudness-ffmpeg` opcional.

### Subfase 6.11 — Regresión, CI y endurecimiento

- `fmt`, `clippy --all-targets --all-features -- -D warnings`, tests del workspace y MSRV 1.85 verdes; golden clásicos 101/114/25 intactos.
- Test `cancelled_r128_batch_does_not_modify_or_backup` y pruebas de corrupción/obsolescencia de sesión.

### Subfase 6.12 — Documentación y cierre (2026-12-17)

- `README.md` actualizado con estado de Fase 6, crate `mp3gain-loudness`, comandos R128/sesión/golden y limitaciones.
- [`docs/08-plan-fase-6.md`](../08-plan-fase-6.md) marcado como completado con resultados por subfase, verificación y criterios de aceptación.
- [`docs/01-compatibilidad.md`](../01-compatibilidad.md) con nota de verificación de cierre en la sección 2.10.

### Verificación final de Fase 6 (2026-12-17)

- `cargo fmt --all -- --check`: verde.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: verde.
- `cargo test --workspace --all-targets`: verde.
- `cargo +1.85.0 check --workspace --all-targets`: verde.
- Golden clásicos 101/101 (Fase 2), 114/114 (MP3) y 25/25 (AAC); golden R128 14/14.
- Conteo local observado: `mp3gain-loudness` 25+3+1; `mp3gain-engine` 49; `mp3gain-cli` 22 modernos + 1 R128; `mp3gain-gui` 71; `mp3gain-harness` 7+7+1; `mp3gain-i18n` 10.
- `cargo-deny` y `cargo-audit` no están instalados en el entorno local: se ejecutan en CI. El test de contraste FFmpeg se omite localmente sin FFmpeg y se ejecuta en el job `loudness-ffmpeg` de CI Ubuntu.

## Decisiones abiertas

Ninguna.
