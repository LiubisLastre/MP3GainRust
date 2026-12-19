# Fase 6 — Modernización funcional: ReplayGain 2.0 / EBU R128, true peak, presets y sesión

- **Fecha:** 2026-12-17
- **Estado:** completada (2026-12-17); subfases 6.0–6.12 cerradas y verificadas
- **Depende de:** Fases 0–5.8 completadas
- **Referencias:** [reglas del proyecto](../.roo/rules/rules.md), [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [plan Fase 5](06-plan-fase-5.md), [ADR 0005](adr/0005-gui-iced-y-flujo-compartido.md), [ADR 0006](adr/0006-aac-mp4-ffi-y-backend-de-formato.md), [ADR 0007](adr/0007-replaygain2-ebu-r128-y-true-peak.md)

## 1. Objetivo

Añadir a MP3Gain un modo de análisis moderno **opcional** basado en EBU R128 / ReplayGain 2.0 y true peak, con presets integrados, exportación de resultados y sesión de análisis versionada, sin alterar en absoluto el modo clásico por defecto ni la compatibilidad con MP3Gain/AACGain.

```mermaid
flowchart LR
  A[Backends MP3 y AAC] --> B[PCM normalizado con ChannelLayout]
  B --> C[ReplayGain clasico]
  B --> D[mp3gain-loudness: EBU R128 y true peak]
  C --> E[Motor: planes, etiquetas, sesion]
  D --> E
  E --> F[CLI moderna]
  E --> G[GUI Iced]
```

Fuera de alcance de la Fase 6: paridad GUI restante (logs persistentes, M3U, grupos manuales, redimensionado de columnas y ganancia máxima sin clipping), migración desde la versión clásica, i18n ampliada, empaquetado multiplataforma, retirada del legado y port nativo AAC. Todo ello se planifica en la Fase 7 y se formaliza en el ADR 0008.

## 2. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Reparto de fases | Fase 6 = solo modernización del análisis y resultados; Fase 7 = paridad GUI de alto valor, migración, i18n, empaquetado y cierre. Descartados reproducción, estilos de barra, bandeja, beep y “siempre encima”. |
| Modo por defecto | El modo clásico sigue siendo el valor por defecto y no cambia: mismos valores, edición, etiquetas, salida humana, JSON `schema_version: 1`, CSV, códigos de salida y golden 101/114/25. El modo compatibilidad nunca ejecuta R128. |
| Semántica de etiquetas RG2 | Mismos siete nombres `replaygain_*`; ganancias relativas a −18 LUFS; `peak` = true peak lineal; `minmax` y `undo` se conservan. El objetivo LUFS (por defecto −18,0) es un offset de la ganancia aplicada, igual que el volumen objetivo clásico respecto a 89 dB. |
| Medidor | Crate nuevo `mp3gain-loudness`, `LGPL-2.1-or-later`, Rust puro, streaming y sin dependencias nuevas; separado de `mp3gain-replaygain`. |
| Algoritmo | K-weighting derivado por frecuencia nativa, bloques de 400 ms con 75 % de solapamiento, puertas −70 LUFS y −10 LU, LRA opcional, true peak 4× BS.1770, pesos L/R/C = 1,0 y Ls/Rs = 1,41 con LFE excluido, gating conjunto de álbum. |
| Cobertura | Todas las frecuencias del corpus (8–96 kHz) y layouts mono, estéreo y 5.1; layout desconocido = error claro en R128. AAC mono con upmix de FAAD2 mide el canal real sin duplicar energía. |
| Tolerancias | ±0,1 LU en loudness integrado y ±0,2 dBTP en true peak; contraste opcional con FFmpeg en CI Ubuntu (se omite con aviso si no está disponible). |
| Presets | Integrados e inmutables: `classic`, `replaygain2`, `broadcast`, `streaming`, `podcast`. Fijan solo modo, objetivo y peak; política de clipping, formato de etiqueta, backup, timestamps y confirmación son independientes. Sin presets de usuario. |
| CLI | `--preset`, `--analysis-mode classic` o `r128` y `--target-lufs`; el preset aporta defaults y las opciones explícitas los sobrescriben con reglas de consistencia. R128 emite `schema_version: 2`; el clásico permanece igual. |
| Exportación y sesión | Exportación CSV/JSON desde la GUI y sesión JSON versionada `mp3gain-session` compartida por motor, CLI y GUI; `.m3g`/`.csv` legados y logs quedan para Fase 7. |
| GUI | Selector de preset/modo y objetivo LUFS, columnas y detalles de LUFS/LRA/true peak, vista previa y clipping con true peak, aviso de referencia −18 LUFS, preferencias JSON v1 aditivas, i18n en/es. |
| Licencias | `mp3gain-loudness` bajo `LGPL-2.1-or-later`; sin dependencias de runtime nuevas. |

Detalle completo de la decisión en [ADR 0007](adr/0007-replaygain2-ebu-r128-y-true-peak.md).

## 3. Arquitectura objetivo

### 3.1 Crates y responsabilidades

| Crate | Licencia | Responsabilidad en Fase 6 |
|---|---|---|
| `mp3gain-loudness` | LGPL-2.1-or-later | Nuevo crate: K-weighting por frecuencia, bloques/gating EBU R128, LRA opcional, true peak 4× y acumulador de bloques de álbum. Rust puro y streaming. |
| `mp3gain-core` | LGPL-2.1-or-later | `AnalysisMode`, `ChannelLayout`, `TargetLoudness`, `LoudnessMetrics` y campos opcionales en `TrackAnalysis`/`AlbumAnalysis`; errores de layout/loudness/muestras insuficientes. |
| `mp3gain-replaygain` | LGPL-2.1-or-later | Sin cambios funcionales; el port clásico sigue siendo el oráculo exacto. |
| `mp3gain-mp3` | LGPL-2.1-or-later | Informa `ChannelLayout::Mono`/`Stereo` y el layout en `PcmSink`; sin cambios numéricos en el camino clásico. |
| `mp3gain-aac` | GPL-2.0-or-later | Informa `ChannelLayout` real (`Mono`/`Stereo`/`FivePointOne`/`Other`) y diferencia canales reales de canales de decodificación; sin cambios en FAAD2/mp4v2 ni en el camino clásico. |
| `mp3gain-engine` | LGPL-2.1-or-later | Integra `mp3gain-loudness` en el flujo de análisis, presets, objetivo LUFS, clipping con true peak, planes R128, sesión JSON y exportación; conserva el camino clásico aislado. |
| `mp3gain-i18n` | GPL-2.0-or-later | Nuevas claves en inglés/español para modos, presets, LUFS, true peak, sesión, exportación y avisos. |
| `mp3gain-cli` | GPL-2.0-or-later | Opciones nuevas, salida humana/JSON schema 2/CSV R128, `--save-session`/`--load-session` y errores de uso. |
| `mp3gain-gui` | GPL-2.0-or-later | Controles de modo/preset/objetivo, columnas y detalles, vista previa con true peak, exportación y sesión; preferencias aditivas. |
| `mp3gain-harness` | LGPL-2.1-or-later | Verificación de golden R128 y generación/validación del corpus de loudness; no enlaza crates GPL. |

### 3.2 Medidor `mp3gain-loudness`

- **Entrada:** muestras PCM normalizadas `-1.0..=1.0` en streaming (`f32` o `f64`), frecuencia de muestreo y `ChannelLayout`.
- **K-weighting:** filtro de dos etapas (shelving + RLB high-pass) con coeficientes biquad derivados para la frecuencia nativa mediante los parámetros analógicos estándar de BS.1770; sin remuestreo.
- **Bloques:** ventanas de 400 ms con 75 % de solapamiento (paso de 100 ms). Cada bloque guarda su potencia media ponderada por canal.
- **Gating:** puerta absoluta −70 LUFS, puerta relativa −10 LU; el loudness integrado se calcula con los bloques que superan ambas puertas. Si no existe ningún bloque o todos quedan por debajo de la puerta absoluta, el resultado es `None` y el motor devuelve error de muestras insuficientes en modo R128.
- **LRA opcional:** ventanas de 3 s con paso de 1 s, percentiles 10–95, puertas absoluta −70 y relativa −20, según EBU Tech 3342.
- **True peak:** sobremuestreo 4× BS.1770 con filtro polifásico en la frecuencia nativa; se reporta el máximo absoluto entre canales en lineal y en dBTP (`20 * log10(true_peak)`). Se conserva también el peak de muestra.
- **Pesos y layouts:** `Mono` (1 canal, peso 1,0), `Stereo` (L/R, peso 1,0 cada uno), `FivePointOne` en orden de PCM `c,l,r,bl,br,lfe` (C = 1,0; L/R = 1,0; BL/BR = 1,41; LFE = 0). `Other(n)` devuelve error en R128; el modo clásico conserva su mapeo heredado.
- **Álbum:** el acumulador conserva únicamente las potencias de bloque de cada pista (sin PCM), las une para el gating conjunto y toma el máximo true peak. El resultado no depende de la frecuencia de muestreo de cada pista.
- **API prevista:** `LoudnessMeter::new(sample_rate, layout)`, `push_interleaved(&[f64])`, `finish() -> LoudnessReport`, `AlbumLoudness::add_track(...)`, `AlbumLoudness::finish()`. Los nombres exactos pueden ajustarse en 6.1 sin cambiar el contrato de resultados.

### 3.3 Integración en modelo y motor

- **`mp3gain-core`:**
  - `AnalysisMode { Classic, EbuR128 }` con `reference_db()` (`89.0` clásico, `-18.0` R128).
  - `TargetLoudness` validado en `-30.0..=-5.0` LUFS con resolución 0,1 y default −18,0.
  - `ChannelLayout { Mono, Stereo, FivePointOne, Other(u8) }`.
  - `LoudnessMetrics { integrated_lufs: Option<f64>, loudness_range_lu: Option<f64>, true_peak: f64, true_peak_db: Option<f64> }` opcional en `TrackAnalysis` y `AlbumAnalysis`; `None` en modo clásico.
  - Errores nuevos y claros para layout no soportado en R128, loudness no calculable y conflicto de objetivo.
- **`mp3gain-engine/src/format.rs`:**
  - `StreamInfo` incluye `channel_layout`.
  - `PcmSink::begin_stream(sample_rate, decode_channels, layout)` informa canales de decodificación y layout real del track.
  - Un `LoudnessSink` alimenta el medidor en R128; el `EngineSink` clásico no cambia. En AAC mono con `decode_channels = 2` y `layout = Mono`, el medidor consume un solo canal real mientras el camino clásico conserva el upmix.
  - El análisis `peak_only` en R128 calcula sample peak y true peak y conserva `min/max`, sin exigir loudness completo.
- **Presets:** módulo compartido en el motor con los cinco presets inmutables. La CLI y la GUI resuelven un preset a `(AnalysisMode, objetivo, tipo de peak)`; las políticas de escritura se aplican aparte.
- **Planes de aplicación:** la ganancia de etiqueta se calcula con la referencia del modo (`gain_db = reference_db - loudness` en R128); la ganancia efectiva suma el offset del objetivo (`target_lufs - reference_db` para R128 o `target_volume - 89` para clásico) antes de `db_to_gain_steps`. La predicción de clipping usa `true_peak` en R128 y `max_amplitude` en clásico.
- **Etiquetas:** en R128, `track/album_gain` usan la referencia −18 LUFS, `track/album_peak` el true peak lineal, `minmax` el escaneo de `global_gain` y `undo` la semántica existente. La actualización tras aplicar ganancia reutiliza `apply_gain_change` y la escritura atómica verificada actual.
- **Compatibilidad:** `AnalysisRequest`/`ApplyRequest`/`UndoRequest`/`TagSetRequest`/`TagDeleteRequest` conservan sus defaults clásicos; las variantes nuevas son aditivas y los golden clásicos no cambian.

### 3.4 CLI moderna

- **Opciones:** `--preset <classic|replaygain2|broadcast|streaming|podcast>`, `--analysis-mode classic|r128`, `--target-lufs <valor>` en `analyze` y `apply`. `--target-volume` sigue siendo exclusivo del modo clásico; `--target-lufs` es exclusivo de R128. Cualquier combinación inconsistente devuelve error de uso (código 2).
- **Precedencia:** preset → defaults; las opciones explícitas sobrescriben solo los campos que definen. Si `--analysis-mode classic` se combina con un preset R128 o con `--target-lufs`, es error de uso.
- **Salida clásica:** sin cambios byte a byte en humana, JSON schema 1 y CSV.
- **Salida R128:** JSON `schema_version: 2` con `analysis_mode: "r128"`, `target_lufs`, `loudness_lufs`, `loudness_range_lu` (nullable), `true_peak` (lineal), `true_peak_db`; los campos existentes conservan su posición y significado relativo al modo. CSV R128 añade al final `analysis_mode`, `loudness_lufs`, `loudness_range_lu`, `true_peak_db`, `target_lufs`. Salida humana con columnas/etiquetas LUFS, LRA y dBTP.
- **Sesión:** `mp3gain analyze --save-session <ruta>` guarda la sesión tras analizar; `mp3gain apply --load-session <ruta>` aplica usando los análisis válidos de la sesión. Un modo/objetivo de sesión en conflicto con opciones explícitas es error de uso; las entradas inválidas se descartan con aviso y se recalculan o se tratan según el flujo del comando.
- **Sin cambios:** `tag show`, `undo`, modo compatibilidad, códigos de salida 0/1/2/3 y textos históricos.

### 3.5 GUI

- **Controles:** selector de preset y de modo (clásico/R128), campo de objetivo LUFS en R128 y volumen objetivo en clásico, con validación y restauración de defaults (−18,0 LUFS y 89,0 dB).
- **Tabla y detalles:** columnas y panel de detalles con loudness integrado, LRA y true peak (lineal/dBTP); en clásico se mantienen las columnas actuales.
- **Vista previa y clipping:** predicción con true peak en R128; aviso visible de que las etiquetas se escriben con referencia −18 LUFS y de que el modo no se infiere de las etiquetas; si el layout no es soportado en R128 se muestra el error localizado sin escribir.
- **Exportación y sesión:** exportar resultados a CSV/JSON con el mismo esquema de la CLI; guardar/cargar sesión JSON con validación de tamaño/mtime, avisos de entradas invalidadas y sin redecodificar audio para las entradas válidas.
- **Preferencias:** campos aditivos en JSON v1: `analysis_mode` (default `classic`), `target_lufs` (default −18,0), normalizados y tolerantes a su ausencia; los valores desconocidos caen a `classic`.
- **i18n:** claves nuevas en inglés/español, con la prueba de paridad existente.

### 3.6 Sesión y exportación

Formato `mp3gain-session` (JSON, `schema_version: 1`):

- Cabecera: `format`, `schema_version`, `analysis_mode`, `target_volume_db` (nullable), `target_lufs` (nullable).
- Entradas: `path`, `size_bytes`, `mtime_unix` (nullable), información de flujo (formato, códec, frecuencia, canales, layout), análisis de pista, grupo de álbum opcional y análisis de álbum opcional; los objetos de análisis usan los mismos campos que la salida JSON del modo.
- Validación al cargar: formato/versión incorrectos = error; archivo ausente o tamaño/mtime distinto = entrada omitida con aviso; sin audio embebido; nunca se escriben archivos de audio al guardar/cargar.
- Exportación de resultados: CSV/JSON deterministas desde el modelo del motor, con la misma información que la salida JSON/CSV de la CLI.

### 3.7 Pruebas y CI

- **Conformidad:** señales sintéticas propias equivalentes a EBU Tech 3341/3342: senoidal 1 kHz estéreo a niveles conocidos, secuencias con silencio y bloques por encima/debajo de las puertas, señales con picos inter-muestra para true peak, cobertura de frecuencias 8–96 kHz, layouts mono/estéreo/5.1, álbum y AAC mono con upmix.
- **Contraste externo opcional:** job en CI Ubuntu que ejecuta FFmpeg (`ebur128`/`loudnorm`) sobre el corpus y compara con tolerancias; si FFmpeg no está disponible, el test se omite con aviso.
- **Property tests:** troceado arbitrario del PCM debe producir el mismo resultado, sin pánicos, con bloques acotados; true peak finito y no negativo; gating monotónico.
- **Golden R128:** fixtures del corpus MP3/AAC/álbum mixto con manifiesto en `tests/golden-r128/` y subcomandos del harness `verify-r128-golden` y `check-r128-golden` con tolerancias ±0,1 LU / ±0,2 dBTP y min/max exactos.
- **Regresión:** 101/101 Fase 2, 114/114 golden MP3, 25/25 golden AAC, salida moderna clásica byte-idéntica y tests de CLI/GUI/i18n existentes.
- **CI:** `fmt`, `clippy -- -D warnings`, tests multiplataforma, MSRV 1.85, `cargo-deny`, `cargo-audit`; sin `unsafe` nuevo.

## 4. Subfases

### 6.0 — Documentación, ADR 0007 y contrato

- Crear [`ADR 0007`](adr/0007-replaygain2-ebu-r128-y-true-peak.md) con todas las decisiones de Fase 6.
- Crear este plan con subfases, contrato de salida, sesión y criterios de aceptación.
- Actualizar [`docs/01-compatibilidad.md`](01-compatibilidad.md): sección 2.10, matriz de pruebas y criterio de done de Fase 6.

**Aceptación:** ADR y plan aprobados; contrato de compatibilidad actualizado; alcance y fuera de alcance explícitos.

### 6.1 — Crate `mp3gain-loudness`: filtros, bloques y gating

- Crear el crate `mp3gain-loudness` (`LGPL-2.1-or-later`, `publish = false`, `#![forbid(unsafe_code)]`) en el workspace.
- Implementar K-weighting con coeficientes derivados por frecuencia nativa, bloques de 400 ms con 75 % de solapamiento, puertas absoluta −70 LUFS y relativa −10 LU, loudness integrado y LRA opcional.
- API streaming sin asignaciones por muestra, con buffers acotados y errores tipados; sin dependencias externas.

**Aceptación:** tests unitarios de filtros, bloques, puertas y LRA; resultados estables ante troceado arbitrario del PCM.

### 6.2 — True peak 4× y acumulador de álbum

- Implementar sobremuestreo 4× BS.1770 con filtro polifásico en la frecuencia nativa y cálculo de true peak lineal/dBTP.
- Implementar `AlbumLoudness`: unión de potencias de bloque de todas las pistas, gating conjunto y máximo true peak; memoria acotada (solo bloques, no PCM).

**Aceptación:** tests de picos inter-muestra, álbum multipista y frecuencias mixtas; true peak ≥ peak de muestra en los casos de prueba definidos.

### 6.3 — Conformidad y property tests del medidor

- Añadir señales sintéticas de conformidad equivalentes a EBU Tech 3341/3342 y tests de tolerancia.
- Añadir property tests de troceado, entradas degeneradas (silencio, menos de 400 ms, amplitudes extremas) y ausencia de pánicos.
- Dejar preparado el contraste opcional con FFmpeg para CI (sin dependencia de runtime).

**Aceptación:** suite del crate en verde; tolerancias ±0,1 LU / ±0,2 dBTP en las señales de referencia; contraste FFmpeg documentado y opcional.

### 6.4 — `ChannelLayout` y contrato PCM en core, motor y backends

- Añadir `ChannelLayout` a `mp3gain-core` y a `StreamInfo`.
- Extender `PcmSink::begin_stream` con canales de decodificación y layout real; actualizar `EngineSink`, backends MP3/AAC y sumideros de prueba.
- En AAC mono con upmix de FAAD2, informar `layout = Mono` y `decode_channels = 2`; en 5.1 informar `FivePointOne` con orden `c,l,r,bl,br,lfe`.
- Verificar que el camino clásico no cambia ningún valor ni golden.

**Aceptación:** tests de layout mono/estéreo/5.1 y AAC mono; 101/114/25 golden intactos.

### 6.5 — Modelo, motor, planes R128 y presets

- Añadir `AnalysisMode`, `TargetLoudness`, `LoudnessMetrics` y campos opcionales en `TrackAnalysis`/`AlbumAnalysis`.
- Integrar el medidor en `mp3gain-engine` para análisis de pista/álbum/peak y álbum mixto MP3+AAC; mantener el camino clásico aislado.
- Implementar presets integrados e inmutables y su resolución compartida.
- Implementar ganancia de etiqueta relativa a −18 LUFS, offset de objetivo, clipping con true peak y planes de aplicación R128; reutilizar escritura atómica y `apply_gain_change`.
- Añadir errores de layout no soportado, loudness no calculable y conflicto de objetivo.

**Aceptación:** tests de motor para pista/álbum/álbum mixto en R128, presets, clipping y etiquetas; camino clásico sin cambios.

### 6.6 — CLI moderna: opciones y salidas

- Parsear `--preset`, `--analysis-mode` y `--target-lufs` con precedencia y validación de conflictos (código 2).
- Emitir `schema_version: 2` y campos R128 en JSON, columnas nuevas en CSV y salida humana con LUFS/LRA/dBTP; mantener clásico byte-idéntico.
- Añadir claves i18n en inglés/español para errores y avisos nuevos.
- Tests de integración de CLI con corpus MP3/AAC/álbum mixto y compatibilidad sin cambios.

**Aceptación:** salidas deterministas y documentadas; clásico byte-idéntico; compatibilidad y `tag show` intactos.

### 6.7 — Sesión JSON y exportación en motor/CLI

- Implementar el modelo `mp3gain-session` y su serialización/validación en `mp3gain-engine`.
- Añadir `analyze --save-session <ruta>` y `apply --load-session <ruta>` con conflictos de modo/objetivo y entradas invalidadas con aviso.
- Implementar la exportación CSV/JSON compartida desde el modelo del motor.
- Tests de round-trip, corrupción, archivo ausente, tamaño/mtime cambiado y no escritura de audio.

**Aceptación:** sesión válida reutiliza análisis sin redecodificar; entradas obsoletas se invalidan con aviso; nunca se escriben archivos de audio al guardar/cargar.

### 6.8 — GUI: modo, preset, LUFS y true peak

- Añadir selector de preset/modo y objetivo LUFS con validación y persistencia aditiva en preferencias JSON v1.
- Mostrar columnas y detalles de LUFS, LRA y true peak; vista previa y clipping con true peak en R128; avisos de referencia −18 LUFS y de modo no inferible.
- Integrar errores localizados y textos en inglés/español.
- Tests headless de estado, update, diálogos, preferencias e i18n.

**Aceptación:** flujo R128 completo en GUI headless; defaults clásicos y tests MP3/AAC existentes sin regresiones.

### 6.9 — GUI: exportación y sesión

- Añadir exportación CSV/JSON desde la GUI usando el serializador compartido.
- Añadir guardar/cargar sesión con diálogo nativo, validación de tamaño/mtime, avisos y actualización de filas sin redecodificar entradas válidas.
- Tests headless de exportación, round-trip de sesión y entradas invalidadas.

**Aceptación:** exportación y sesión operativas; archivos de audio nunca se modifican por exportar o cargar sesión.

### 6.10 — Corpus, golden R128 y harness

- Definir fixtures y manifiesto `tests/golden-r128/` para análisis de pista/álbum/peak en MP3/AAC/álbum mixto, con valores de referencia y tolerancias documentadas.
- Añadir `verify-r128-golden` y `check-r128-golden` al harness; documentar la fuente de referencia y el entorno.
- Integrar la verificación en CI y en tests de integración de CLI/motor.

**Aceptación:** golden R128 verificados con tolerancias ±0,1 LU / ±0,2 dBTP y min/max exactos; corpus reproducible.

### 6.11 — Regresión, CI y endurecimiento

- Añadir el job opcional de contraste con FFmpeg en CI Ubuntu (se omite con aviso si falta).
- Ejecutar property tests, tests de corrupción de sesión y pruebas de cancelación/no escritura en R128.
- Verificar `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-targets`, `cargo +1.85.0 check`, `cargo-deny`, `cargo-audit`, 101/101, 114/114 y 25/25.

**Aceptación:** CI verde en Windows/Linux/macOS; MSRV 1.85; sin regresiones clásicas.

### 6.12 — Documentación, README y cierre

- Actualizar `README.md`, `docs/01-compatibilidad.md`, `docs/08-plan-fase-6.md` y las notas de implementación del ADR 0007.
- Documentar modos, presets, semántica de etiquetas RG2, schema 2, sesión, exportación y limitaciones.
- Registrar la verificación final y cerrar la Fase 6.

**Aceptación:** documentación y ADR actualizados; criterios de aceptación de Fase 6 cumplidos; alcance y limitaciones explícitos.

## 5. Criterios de aceptación de la Fase 6

1. El modo clásico permanece byte-idéntico: 101/101 Fase 2, 114/114 golden MP3, 25/25 golden AAC y salida moderna clásica (humana/JSON schema 1/CSV) sin cambios; el modo compatibilidad nunca ejecuta R128.
2. El modo R128 calcula loudness integrado y true peak dentro de ±0,1 LU / ±0,2 dBTP en señales de conformidad y corpus, con gating de álbum conjunto, cobertura 8–96 kHz, layouts mono/estéreo/5.1 y AAC mono sin duplicar energía.
3. Las etiquetas RG2 usan los mismos siete nombres con la semántica acordada (−18 LUFS, true peak lineal, `minmax` y `undo` conservados), y la aplicación/undo mantiene escritura atómica verificada; el modo no se infiere de etiquetas y se advierte.
4. Los presets integrados e inmutables resuelven modo/objetivo/peak; las políticas de escritura siguen siendo independientes; los conflictos de opciones son error de uso (código 2).
5. La CLI emite schema 2 aditivo solo en R128, CSV ampliado al final, y ofrece guardar/cargar sesión; la GUI cubre modo/preset, LUFS/LRA/true peak, vista previa con true peak, exportación y sesión con tests headless e i18n en/es.
6. La sesión JSON valida formato/versión/tamaño/mtime, no embebe audio, invalida entradas obsoletas con aviso y nunca escribe audio al guardar/cargar.
7. El nuevo crate es LGPL, Rust puro, sin `unsafe` ni dependencias de runtime nuevas; no hay pánicos ante entradas no confiables; property tests y contraste opcional con FFmpeg pasan.
8. CI verde en Windows/Linux/macOS, MSRV 1.85, `fmt`, `clippy -D warnings`, `cargo-deny` y `cargo-audit`; documentación, ADR y compatibilidad actualizados.

## 6. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Coeficientes K-weighting imprecisos en frecuencias distintas de 48 kHz | Derivación biquad desde parámetros BS.1770 por frecuencia nativa, tests en 8–96 kHz y contraste opcional con FFmpeg. |
| True peak 4× con coste alto o filtro incorrecto | Filtro polifásico en streaming, buffers acotados, señales con picos inter-muestra conocidos y contraste externo. |
| Memoria del álbum con pistas largas | Guardar solo potencias de bloque (~10/s), nunca PCM; test de álbum largo. |
| Ambigüedad de canal en AAC mono/5.1 | `ChannelLayout` explícito en core/backend/PcmSink; tests de mono con upmix y 5.1 con orden heredado. |
| Ambigüedad de etiquetas clásico vs RG2 | Mismos nombres documentados; aviso en GUI/CLI; cambiar modo reemplaza etiquetas gestionadas; tests de valores. |
| Ruptura de consumidores JSON/CSV | Clásico queda byte-idéntico; R128 usa schema 2 y columnas al final; tests de snapshots. |
| Sesión obsoleta o manipulada | Validación de formato/versión, tamaño/mtime, entradas omitidas con aviso y tests de corrupción. |
| Regresión del camino clásico | Camino R128 opt-in aislado, golden 101/114/25 y tests de CLI/GUI antes y después. |
| FFmpeg ausente en CI | Job opcional con omisión avisada; las pruebas de conformidad sintéticas son la puerta obligatoria. |
| Alcance creciente hacia Fase 7 | Fuera de alcance explícito en este plan y en ADR 0007; cualquier extra requiere decisión del usuario. |

## 7. Orden de ejecución recomendado

1. 6.0 Documentación, ADR 0007 y contrato.
2. 6.1 Crate `mp3gain-loudness`: filtros, bloques y gating.
3. 6.2 True peak y acumulador de álbum.
4. 6.3 Conformidad y property tests del medidor.
5. 6.4 `ChannelLayout` y contrato PCM.
6. 6.5 Modelo, motor, planes R128 y presets.
7. 6.6 CLI moderna: opciones y salidas.
8. 6.7 Sesión JSON y exportación en motor/CLI.
9. 6.8 GUI: modo, preset, LUFS y true peak.
10. 6.9 GUI: exportación y sesión.
11. 6.10 Corpus, golden R128 y harness.
12. 6.11 Regresión, CI y endurecimiento.
13. 6.12 Documentación, README y cierre.

## 8. Verificación de Fases 0–5.8 realizada antes de planificar

- Los documentos [`00-linea-base.md`](00-linea-base.md), [`01-compatibilidad.md`](01-compatibilidad.md), [`02-plan-fase-2.md`](02-plan-fase-2.md), [`03-plan-fase-3.md`](03-plan-fase-3.md), [`04-plan-fase-4.md`](04-plan-fase-4.md) y [`06-plan-fase-5.md`](06-plan-fase-5.md) declaran las fases completadas, incluidos los cierres 5.0–5.8.
- El workspace [`Cargo.toml`](../Cargo.toml) contiene los diez crates previstos; CI cubre formato, clippy, tests en Windows/Linux/macOS, GUI, MSRV 1.85, licencias, auditoría, oráculos MP3/AAC y ASan; existe [`fuzz.yml`](../.github/workflows/fuzz.yml).
- [`tests/golden/manifest.tsv`](../tests/golden/manifest.tsv) contiene 114 casos más cabecera; [`tests/golden-aac/manifest.tsv`](../tests/golden-aac/manifest.tsv) contiene 25 casos más cabecera; los 101 casos de Fase 2 están cableados en CI.
- Existen ADR 0001–0006, la auditoría [`07-auditoria-unsafe-aac.md`](07-auditoria-unsafe-aac.md) y la checklist manual [`05-checklist-manual-gui.md`](05-checklist-manual-gui.md).
- La búsqueda de `TODO`, `FIXME`, `unimplemented!` y `todo!` en `crates/` no encontró marcadores pendientes en producción.
- Deuda documentada que no contradice el cierre: checklist manual de escritorio pendiente, pendientes del corpus real ([`tests/corpus/real/README.md`](../tests/corpus/real/README.md:44)), tareas `cargo-deny`/`cargo-audit`/oráculos delegadas a CI y funciones GUI diferidas a Fase 7.
- Conclusión: no se detectó ninguna subfase 0–5.8 incompleta; el punto de partida para Fase 6 es consistente.

## 9. Cierre de la subfase 6.0 (2026-12-17)

- [`ADR 0007`](adr/0007-replaygain2-ebu-r128-y-true-peak.md) aceptado con las decisiones de Fase 6, alternativas descartadas y consecuencias.
- Plan de Fase 6 aprobado con subfases 6.0–6.12, criterios de aceptación, riesgos y orden de ejecución.
- [`docs/01-compatibilidad.md`](01-compatibilidad.md) actualizado con la sección 2.10, la matriz de pruebas y el criterio de done de Fase 6.
- Criterio de aceptación de 6.0 cumplido: ADR y plan aprobados; contrato de compatibilidad actualizado; alcance y fuera de alcance explícitos.

## 10. Decisiones de Fase 7 ya acordadas para ADR 0008

Estas decisiones se registraron con el usuario durante la planificación (Q8–Q15) y se formalizarán en la subfase 7.0:

- Paridad GUI seleccionada: logs persistentes de errores/cambios/análisis, importación de listas M3U, grupos manuales de álbumes, redimensionado interactivo de columnas y acciones separadas de ganancia máxima sin clipping. Descartados reproducción, estilos de barra, bandeja, beep y “siempre encima”.
- i18n: catálogos externos versionados y script de migración desde los `.mp3gain.ini` legados; inglés/español completos y solo se exponen idiomas con cobertura alta; el resto como borradores comunitarios con fallback a inglés.
- Migración: asistente en Windows con lectura en solo lectura del registro `HKCU\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp` y vista previa; importación de M3U y de análisis `.m3g`/`.csv` en todas las plataformas con validación de tamaño/mtime; nunca modificar audio durante la importación.
- Empaquetado: Windows NSIS + ZIP portable (sin MSI salvo necesidad empresarial); Linux AppImage + `.deb` + tarball CLI; macOS DMG universal con fallback por arquitectura; todos con LICENSE/NOTICE y `SHA256SUMS`.
- Firma: opcional por secretos; por defecto sin firmar con firma ad-hoc de la `.app` en macOS, checksums y avisos documentados de SmartScreen/Gatekeeper.
- Versiones: SemVer con tags `vX.Y.Z`; primera entrega `v2.0.0-rc.1` y después `v2.0.0`; winget, Homebrew y Flatpak diferidos.
- Legado: tag anotado `legacy-archive` y movimiento a `legacy/` actualizando scripts/CI y excluyéndolo de releases.
- Documentación: manual bilingüe en `docs/manual/` con formato mdBook; checklist manual de GUI registrada como puerta para `v2.0.0`, permitiendo publicar el `rc` con incidencias documentadas.

## 11. Cierre de la Fase 6 (2026-12-17)

### 11.1 Resultado por subfase

| Subfase | Resultado |
|---|---|
| 6.0 | ADR 0007, este plan y `01-compatibilidad.md` (sección 2.10, matriz y criterio de done) actualizados. |
| 6.1 | Crate `mp3gain-loudness` (`LGPL-2.1-or-later`, `#![forbid(unsafe_code)]`, sin dependencias de runtime): K-weighting por frecuencia nativa, bloques de 400 ms/75 %, puertas −70 LUFS y −10 LU, LRA EBU Tech 3342. |
| 6.2 | True peak 4× BS.1770 con filtro polifásico (12 taps/fase, Kaiser β 8,6, corte 0,25, muestra cruda incluida) y `AlbumLoudness` con unión de bloques y máximo true peak. |
| 6.3 | Señales sintéticas de conformidad, 3 property tests de troceado/gating y test opcional de contraste con FFmpeg (`ffmpeg_contrast.rs`, se omite con aviso si falta FFmpeg). |
| 6.4 | `ChannelLayout` en `mp3gain-core`, `StreamInfo` y `PcmSink`; AAC mono con upmix mide el canal real; 5.1 en orden `c,l,r,bl,br,lfe`; camino clásico sin cambios. |
| 6.5 | `AnalysisMode`, `TargetLoudness`, `LoudnessMetrics`; integración en motor (`LoudnessSink`, `AlbumAccumulator` con modo, `effective_gain_for_mode`, clipping por true peak, `presets` inmutables) y errores tipados. |
| 6.6 | CLI con `--preset`, `--analysis-mode` y `--target-lufs`; conflictos = código 2; JSON `schema_version: 2` solo en R128; CSV con columnas R128 al final; salida humana y clásica byte-idéntica. |
| 6.7 | `mp3gain-engine/src/export.rs` y `session.rs`: sesión `mp3gain-session` v1 validada, reutilización sin decodificar, invalidación con aviso, álbum reutilizado solo con grupo completo; CLI `--save-session`/`--load-session`. |
| 6.8 | GUI con modo/preset/objetivo LUFS, columnas y detalles LUFS/LRA/true peak, clipping con true peak, avisos de referencia, error localizado de layout no soportado y preferencias JSON v1 aditivas (`analysis_mode`, `target_lufs`). |
| 6.9 | GUI con exportación CSV/JSON usando el serializador del motor y guardar/cargar sesión con diálogo nativo, sin escritura de audio. |
| 6.10 | `tests/golden-r128/` con manifiesto de 14 casos (10 pista, 2 álbum, 2 peak), subcomandos `verify-r128-golden`/`check-r128-golden`, test de CLI `r128_golden`, pasos de CI y job opcional `loudness-ffmpeg`; `analyze --peak` añadido a la CLI. |
| 6.11 | Regresión completa, test de cancelación R128 sin escritura/backup, MSRV 1.85 y CI actualizada. |
| 6.12 | README, este plan, ADR 0007 y `01-compatibilidad.md` actualizados; Fase 6 cerrada. |

### 11.2 Verificación final local (2026-12-17, Windows MSVC)

- `cargo fmt --all -- --check`: verde.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: verde.
- `cargo test --workspace --all-targets`: verde.
- `cargo +1.85.0 check --workspace --all-targets`: verde.
- Golden clásicos: 101/101 Fase 2, 114/114 MP3, 25/25 AAC; la prueba de igualdad de la CLI confirma que `--preset=classic`/`--analysis-mode=classic` producen la misma salida que el modo por defecto.
- Golden R128: 14/14 casos en `verify-r128-golden` (MP3 en librería, sin enlazar GPL) y `check-r128-golden`/`r128_golden` por CLI (incluye AAC y álbum mixto).
- Conteo de tests observado: `mp3gain-loudness` 25 unitarios + 3 property tests + 1 test FFmpeg (omitido localmente sin FFmpeg); `mp3gain-engine` 49; `mp3gain-cli` 22 de CLI moderna + 1 golden R128; `mp3gain-gui` 71; `mp3gain-harness` 7 unitarios + 7 de integración + 1 de Fase 2; `mp3gain-i18n` 10; resto de crates sin regresiones.
- Dependencias nuevas de runtime: ninguna en `mp3gain-loudness`; `mp3gain-engine` y `mp3gain-harness` usan `serde`/`serde_json` ya presentes en el workspace.
- Delegado a CI (no disponible en el entorno local): `cargo-deny`, `cargo-audit`, oráculos legados, contraste real con FFmpeg (`loudness-ffmpeg`) y builds Linux/macOS.

### 11.3 Criterios de aceptación

1. Modo clásico byte-idéntico y compatibilidad sin R128: **cumplido** (golden 101/114/25 y test de igualdad).
2. R128 y true peak dentro de tolerancias, gating de álbum, layouts y AAC mono: **cumplido** (conformidad sintética, golden R128, tests de motor/GUI).
3. Etiquetas RG2, `minmax`/`undo` y escritura atómica: **cumplido** (tests de motor y CLI R128 apply/undo).
4. Presets y conflictos de opciones: **cumplido** (módulo `presets`, tests de CLI/GUI).
5. CLI schema 2/CSV y GUI completa con i18n: **cumplido**.
6. Sesión validada y sin escritura de audio: **cumplido**.
7. Crate LGPL puro sin `unsafe` ni dependencias nuevas; property tests y FFmpeg opcional: **cumplido** en local salvo FFmpeg, cubierto por CI.
8. CI verde, MSRV 1.85, fmt, clippy, deny/audit y documentación: **cumplido en local** para fmt/clippy/tests/MSRV; deny/audit y multiplataforma quedan en CI.

### 11.4 Limitaciones conocidas de la Fase 6

- El modo R128 no se infiere de las etiquetas: cambiar de modo reemplaza las etiquetas gestionadas y la GUI/CLI lo advierten.
- LRA puede ser `null` en archivos demasiado cortos (menos de 3 s); el resto de campos R128 siguen disponibles.
- Layouts distintos de mono, estéreo y 5.1 devuelven error claro en R128 (el modo clásico conserva su comportamiento).
- El contraste con FFmpeg es una prueba opcional de CI; si FFmpeg no está instalado, se omite con aviso.
- Fuera de alcance confirmado para Fase 7: logs persistentes, M3U, grupos manuales, redimensionado de columnas, ganancia máxima sin clipping separada, importación de datos legados, i18n externa, empaquetado y retirada del legado.
