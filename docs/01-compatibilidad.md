# Fase 0 — Contrato de compatibilidad y criterios de aceptación

Este documento define qué significa que el rewrite en Rust sea "compatible" con MP3Gain/AACGain y cómo se verificará cada fase. Las reglas del proyecto están en [`.roo/rules/rules.md`](../.roo/rules/rules.md).

## 1. Definición de compatible

Un archivo procesado por la versión clásica debe seguir siendo legible por la nueva y viceversa. La compatibilidad tiene cuatro dimensiones:

1. **Bitstream MP3:** la edición de ganancia solo altera los campos `global_gain` (y CRC si existe) sin recodificar audio.
2. **Etiquetas:** nombres, formatos y semántica de ReplayGain/MP3Gain compatibles; etiquetas desconocidas preservadas.
3. **Valores de análisis:** los valores de ganancia por pista/álbum, peak y min/max coinciden con el algoritmo clásico dentro de las tolerancias definidas.
4. **CLI:** opciones históricas, códigos de salida y salida tabulada compatibles en el modo de compatibilidad.

## 2. Criterios de aceptación por área

### 2.1 Parser y estructura MP3

El parser/editor debe:

- Aceptar MPEG 1, MPEG 2 y MPEG 2.5 Layer III, CBR y VBR (Xing/Info/VBRI).
- Aceptar archivos con ID3v2 al inicio y al final, ID3v1, APE y Lyrics3v2, sin corromperlos.
- Rechazar con error claro: Layer I/II (salvo modo `-f`), formato libre (`bitrate index = 0`) y archivos sin frames válidos.
- Preservar exactamente todos los bytes ajenos a `global_gain` y a las regiones de etiqueta que se actualicen.
- Calcular correctamente los tamaños de side info y las posiciones de `global_gain` en todas las variantes (mono/estéreo, MPEG 1/2/2.5, CRC presente/ausente).
- No entrar en pánico con archivos truncados, corruptos o con cabeceras inválidas (fuzzing obligatorio).

**Criterio de aceptación:** el corpus sintético y el corpus real se parsean sin diferencias estructurales frente a la herramienta legada; inspección de frames y ganancias coincide.

### 2.2 Análisis ReplayGain

- Implementación exacta del algoritmo clásico: ventana RMS de 50 ms, 100 pasos/dB, percentil 0,95, `PINK_REF = 64.82`, máximo 96 kHz.
- `GetTitleGain()` y `GetAlbumGain()` con la misma semántica de acumulación y reinicio.
- Conversión de dB a pasos: `dB / (5*log10(2))` con el mismo redondeo (media unidad hacia afuera de cero).
- Mismo comportamiento para `-x` (solo peak), `-m`, `-d`, `-k`, `-c` y `-e`.

**Criterio de aceptación:** sobre el corpus real, la diferencia de `trackGain`/`albumGain` respecto al binario legado no supera una tolerancia definida (inicialmente **≤ 0,01 dB** para los mismos samples de entrada; idealmente coincidencia exacta con el mismo decodificador). Los valores `peak`, `minGain` y `maxGain` coinciden exactamente o dentro de la precisión de punto flotante documentada.

Nota: la fuente de muestras PCM (mpg123/mpglib en el legado) puede introducir diferencias mínimas; por eso el harness comparará primero sobre los mismos frames y documentará la tolerancia. Para archivos reales se acepta la tolerancia anterior, no diferencias de criterio.

### 2.3 Edición de ganancia MP3

Para cada frame MPEG Layer III:

- **Sin wrap (`-w` ausente):** si `gain != 0`, sumar el cambio con saturación a `[0, 255]`; si `gain == 0`, no cambiar.
- **Con wrap (`-w`):** sumar el cambio módulo 256.
- Aplicar la misma secuencia de bytes/valores por frame que el legado; recalcular CRC si la protección está presente.
- `-l` solo en estéreo/dual; error claro en mono/joint stereo.
- `-g` no debe analizar ni decodificar audio; `-s s` no debe leer/escribir etiquetas.

**Criterio de aceptación:** en pruebas `-s s -g <n>` (sin etiquetas), el archivo de salida tiene exactamente la misma longitud y todos los bytes difieren únicamente en las posiciones de `global_gain` (y CRC cuando aplique). Los valores de `global_gain` por frame coinciden exactamente con el legado, tanto en modo clamp como en modo wrap, incluyendo los límites 0 y 255.

### 2.4 Etiquetas

- **APE:** mismas claves, mismos formatos de valor (incluyendo espacios, `+`, signos y ` dB`), APEv2 versión 2000, header/footer coherentes. Preservar campos desconocidos y orden/bytes no gestionados.
- **ID3v2 (`-s i`):** lectura v2.2/v2.3/v2.4; escritura v2.4 sin sincronizar al inicio; frames RVA2 (canal master, ganancia ×512, peak 16 bits) y TXXX con los nombres documentados; conservar frames desconocidos; eliminar APE obsoleto al escribir ID3v2.
- **ID3v1 y Lyrics3v2:** no perder datos existentes al actualizar etiquetas.
- **Undo:** conservar la semántica de `MP3GAIN_UNDO`, incluido el flag `W/N` y los contadores.

**Criterio de aceptación:** las etiquetas escritas por la nueva herramienta son leídas correctamente por la legada y por herramientas estándar; las etiquetas escritas por la legada son leídas correctamente por la nueva. Comparación de valores con tolerancia de formato/float documentada. Los campos desconocidos permanecen idénticos byte a byte.

### 2.5 CLI

- Modo de compatibilidad con opciones históricas: `-` y `/`, mayúsculas/minúsculas, valores pegados o separados, mismas opciones de la tabla de línea base.
- Códigos de salida: 0 éxito; distinto de 0 en errores. La CLI nueva puede definir códigos más específicos en modo subcomandos, pero el modo compatibilidad debe preservar 0/!=0.
- Salida `-o` tabulada con las mismas cabeceras y número/orden de columnas.
- Dry-run / solo análisis sin modificar archivos.
- Salidas nuevas (`--json`, `--csv`, texto legible) sin alterar el modo de compatibilidad.
- Manejo no interactivo seguro: si hay clipping y no `-c`/`-k`, no bloquear indefinidamente; en scripts se debe poder forzar error o continuar según opción.

**Criterio de aceptación:** pruebas de integración que ejecutan ambos binarios con las mismas opciones sobre copias del corpus y comparan código de salida, columnas tabuladas (normalizadas por ruta) y estado de archivos.

### 2.6 Seguridad de escritura

- Nunca truncar ni escribir directamente sobre el original sin validación.
- Escribir en temporal del mismo filesystem, `fsync`, validar el resultado (estructura, tamaño, etiquetas, invariantes de ganancia) y renombrar atómicamente.
- Preservar permisos y timestamps cuando corresponda (`-p` en compatibilidad).
- Backup configurable o confirmación en operaciones destructivas.
- Si el parseo falla o el archivo está corrupto: no escribir nada y reportar archivo + causa.
- Probar fallos simulados (disco lleno, error de E/S, permiso denegado) y verificar que el original queda intacto.

**Criterio de aceptación:** suite de pruebas de fallo/rollback; nunca se pierde el original ante errores inyectados; verificación posterior obligatoria.

### 2.7 AAC/MP4 (Fase 5)

- Integración inicial vía FFI vendorizada sobre AACGain 1.9 (FAAD2 2.7 + mp4v2 r355 con `mp4v2.patch`), con shim propio sin `exit()` ni estado global; el motor LGPL inyecta el backend AAC desde CLI/GUI GPL. El port nativo en Rust queda diferido (evaluación en [ADR 0006](adr/0006-aac-mp4-ffi-y-backend-de-formato.md)).
- Detección por contenido (`ftyp` en el offset 4); extensiones `.mp4`/`.m4a`/`.m4v` para descubrimiento; se permiten vídeos con un único track de audio.
- Modificar únicamente el campo `global_gain` de las muestras AAC sin recodificar; `global_gain == 0` no se modifica; sin wrap (compatibilidad: error legado al desbordar 0–255; moderno/GUI: clamp al máximo válido con advertencia); `-l` solo en estéreo.
- Análisis de pista, álbum y peak (`-x`) con el mismo algoritmo ReplayGain clásico y el mapeo de canales del legado (mono, estéreo, 5.1 y resto), incluida la mezcla MP3+AAC en un mismo álbum.
- Etiquetas freeform `ilst` de iTunes (`----`, `mean = com.apple.iTunes`) con las mismas 7 claves ReplayGain y formatos `%-.2f` / `%d,%d`; preservación de metadatos desconocidos; `auto`→`ilst`, `none`→sin etiquetas, `ape`/`id3v2` explícitos = error de uso en CLI moderna, en GUI se avisa y se usan `ilst`; en compatibilidad `-s i` se ignora.
- Undo con la semántica de AACGain (`replaygain_undo` como `left,right`); no es bit a bit idéntico: advertencia visible y backup automático por defecto en CLI moderna y GUI (desactivable); en compatibilidad, comportamiento y salida idénticos al legado.
- Escritura atómica verificada: copia temporal en el mismo directorio, modificación y `MP4Optimize` a temporal, validación (estructura, track, muestras, ganancias y etiquetas), `fsync`, permisos/timestamps opcionales y `rename`.
- Rechazar con mensaje explícito: DRM (`.m4p`), Apple Lossless (`alac`), HE-AAC/SBR, AAC crudo/ADTS, más de un track de audio, MP4 fragmentado y archivos truncados/corruptos; nunca escribir ante error.
- Salidas modernas aditivas: JSON schema 1 con `format` (`mp3`/`aac`) y campos AAC (`codec`, `channels`, `sample_rate_hz`); CSV con columna `format` al final; el modo compatibilidad (`-o` y demás) no cambia.
- GUI: filtros, DnD y escaneo de `.mp4`/`.m4a`/`.m4v`; detección por contenido e indicador de formato/códec; flujo AAC y álbum mixto con `GainRangePolicy::Clamp`, advertencia de undo AAC en vista previa y resumen, backup AAC automático por defecto (`backup_aac`, desactivable), fallback de APE/ID3v2 a `ilst` con aviso y rechazos localizados.

**Criterio de aceptación:** archivos AAC/MP4 procesados son reproducibles, mantienen etiquetas y metadatos, y los valores de ganancia/peak coinciden con AACGain dentro de la tolerancia definida (≤ 0,01 dB/peak; min/max exactos); comparación funcional de undo y escritura atómica verificada; rechazos seguros sin escritura.

### 2.8 GUI (Fase 4)

- La GUI reutiliza el mismo motor y las mismas reglas de análisis, edición, etiquetas, clipping, backup y undo que la CLI, e inyecta el backend AAC desde la Fase 5.6.
- Flujo completo agregar→analizar (pista/álbum/peak)→revisar→previsualizar y confirmar→aplicar→resumen con Deshacer; ganancia constante con canal y validación; borrado de etiquetas con confirmación; AAC/MP4 con advertencia de undo no bit a bit y backup automático por defecto.
- No escribe sin previsualización y confirmación; ante cancelación o error deja el archivo original intacto y sin temporales huérfanos. Toda escritura es atómica y verificada.
- Antes de aplicar se comparan tamaño y fecha de modificación; si el archivo cambió en disco se invalida el análisis y se pide reanalizar.
- La aplicación usa el análisis precomputado del motor (`PrecomputedAnalysis`) para no reanalizar audio y actualiza las filas con la semántica de `changeGainAndTag` sin volver a leer el audio.
- El volumen objetivo usa la semántica legada: offset antes de convertir a pasos y etiquetas relativas a 89 dB.
- Las preferencias, últimos directorios, geometría de ventana y anchos de columna se guardan en JSON versionado del directorio de configuración; la migración de INI legados queda para una fase posterior.
- Tests headless de la GUI (estado, update, workers, diálogos, preferencias e i18n) en CI multiplataforma y lista de verificación manual en [`05-checklist-manual-gui.md`](05-checklist-manual-gui.md).
- Limitaciones conocidas del MVP: sin logs persistentes, guardar/cargar análisis, bandeja, beep, estilos de barra, grupos manuales de álbumes, listas M3U, reproducción de audio, migración de INI legados ni instaladores (Fase 7); en AAC, sin DRM/ALAC/HE-AAC/AAC crudo/MP4 fragmentado y undo no bit a bit; accesibilidad según capacidades de Iced.
- El detalle de alcance, subfases y fuera de alcance está en [`04-plan-fase-4.md`](04-plan-fase-4.md) y [`ADR 0005`](adr/0005-gui-iced-y-flujo-compartido.md).

### 2.9 Cierre de la Fase 5 y limitaciones explícitas

- **Endurecimiento (5.7):** fuzzing del wrapper AAC (`fuzz/fuzz_targets/aac.rs`), property tests de bytes arbitrarios/truncados/mutados, rutas > 260 caracteres en Windows, archivos grandes con buffers acotados, concurrencia serializada, fallos de E/S (solo lectura/directorio sin escritura) y auditoría `unsafe` en [`07-auditoria-unsafe-aac.md`](07-auditoria-unsafe-aac.md) con ASan en CI.
- **Alcance soportado:** AAC-LC en MP4/M4A/M4V con un único track de audio (incluidos vídeos con un solo track de audio); etiquetas freeform `ilst`; edición pérdida cero de `global_gain`; undo funcional con advertencia.
- **Limitaciones explícitas:** no se soportan DRM (`.m4p`), Apple Lossless (`alac`), HE-AAC/SBR, AAC crudo/ADTS, MP4 fragmentado, más de un track de audio, reproducción de audio ni port nativo en Rust (diferido según ADR 0006).
- **Undo AAC:** funcional pero no bit a bit idéntico; CLI moderna y GUI muestran advertencia y hacen backup automático por defecto (desactivable); el modo compatibilidad replica el comportamiento y la salida del legado.
- **Concurrencia:** las operaciones AAC se serializan en el proceso por el estado global heredado de FAAD2/`syntax.c`; `--jobs` paraleliza MP3 y encola AAC en orden determinista.
- **Vendor y licencias:** FAAD2 2.7 (GPL-2.0-or-later) y mp4v2 r355 (cabeceras MPL-1.1, `COPYING` LGPL-2.0) se documentan en `NOTICE` y `vendor/PROVENANCE.md`; el vendor exige compilador C/C++ y se cubre con fuzzing, property tests y ASan.
- **Verificación al cierre (2026-12-17):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-targets`, 101/101 golden de Fase 2, 114/114 golden de CLI, 25/25 golden AAC y 20/20 fixtures sintéticos verdes en Windows MSVC; CI cubre Windows/Linux/macOS, MSRV 1.85, oráculo AAC, `cargo-deny`, `cargo-audit`, fuzz y ASan.

### 2.10 Análisis moderno opcional (Fase 6)

- **Modo por defecto intacto:** el análisis clásico de MP3Gain sigue siendo el comportamiento por defecto y no cambia: 101/101 golden de Fase 2, 114/114 golden MP3, 25/25 golden AAC, salida humana/JSON `schema_version: 1`/CSV clásica byte a byte y modo compatibilidad sin cambios. El modo compatibilidad nunca ejecuta R128.
- **Modos:** `classic` (ReplayGain clásico, referencia 89 dB, peak de muestra) y `r128` (EBU R128/ReplayGain 2.0, loudness integrado LUFS, LRA opcional, true peak). El modo R128 es opt-in mediante preset, `--analysis-mode r128` o la GUI.
- **Semántica de etiquetas RG2:** mismos siete nombres `replaygain_*`; `replaygain_track_gain`/`replaygain_album_gain` relativos a −18 LUFS; `replaygain_track_peak`/`replaygain_album_peak` = true peak lineal; `replaygain_track_minmax`/`replaygain_album_minmax` y `replaygain_undo` se conservan del escaneo de `global_gain`. El objetivo LUFS (por defecto −18,0 LUFS, rango −30,0 a −5,0, paso 0,1) es un offset de la ganancia aplicada, igual que el volumen objetivo clásico respecto a 89 dB. El modo no se infiere de las etiquetas y se advierte en CLI/GUI.
- **Medidor:** crate LGPL `mp3gain-loudness` en Rust puro, streaming y sin dependencias nuevas; K-weighting derivado por frecuencia nativa (8–96 kHz), bloques de 400 ms con 75 % de solapamiento, puertas absoluta −70 LUFS y relativa −10 LU, LRA opcional, true peak 4× BS.1770 y gating conjunto de álbum (unión de bloques y máximo true peak). Pesos L/R/C = 1,0, Ls/Rs = 1,41, LFE excluido; layouts mono, estéreo y 5.1; layout desconocido = error claro en R128. En AAC mono con upmix de FAAD2, el medidor usa el canal real sin duplicar energía; el clásico conserva el upmix.
- **Presets integrados e inmutables:** `classic` (clásico, 89 dB, peak de muestra), `replaygain2` (−18 LUFS), `broadcast` (−23 LUFS), `streaming` (−14 LUFS) y `podcast` (−16 LUFS), los cuatro últimos con true peak. Las políticas de clipping, etiqueta, backup, timestamps y confirmación son independientes.
- **CLI moderna:** `--preset`, `--analysis-mode classic|r128` y `--target-lufs`; conflictos = error de uso (código 2). En R128 el JSON usa `schema_version: 2` con `analysis_mode`, `target_lufs`, `loudness_lufs`, `loudness_range_lu`, `true_peak` y `true_peak_db`, y el CSV añade al final `analysis_mode`, `loudness_lufs`, `loudness_range_lu`, `true_peak_db` y `target_lufs`; el clásico no cambia. `analyze --save-session` y `apply --load-session` usan la sesión JSON `mp3gain-session` v1 con validación de tamaño/mtime y sin audio embebido.
- **GUI:** selector de preset/modo y objetivo LUFS; columnas y detalles de LUFS/LRA/true peak; vista previa y clipping con true peak; avisos de referencia −18 LUFS y de modo no inferible; exportación CSV/JSON y guardar/cargar sesión; preferencias JSON v1 aditivas (`analysis_mode`, `target_lufs`) con defaults clásicos.
- **Verificación:** señales sintéticas de conformidad equivalentes a EBU Tech 3341/3342, contraste opcional con FFmpeg en CI Ubuntu, property tests de troceado y gating, golden R128 en `tests/golden-r128/` con tolerancias ±0,1 LU y ±0,2 dBTP y `min/max` exactos; regresión de los golden clásicos.
- **Verificación al cierre (2026-12-17):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-targets` y `cargo +1.85.0 check --workspace --all-targets` verdes en Windows MSVC; golden clásicos 101/101, 114/114 y 25/25; golden R128 14/14; `mp3gain-loudness` 25 unitarios + 3 property tests + 1 contraste FFmpeg opcional; `cargo-deny`, `cargo-audit`, oráculos, contraste FFmpeg y builds Linux/macOS en CI.
- **Fuera de alcance de Fase 6:** logs persistentes, M3U, grupos manuales, redimensionado de columnas, ganancia máxima sin clipping como acción separada, migración de datos legados, i18n ampliada, empaquetado y retirada del legado (Fase 7).
- El detalle completo está en [`08-plan-fase-6.md`](08-plan-fase-6.md) y [`ADR 0007`](adr/0007-replaygain2-ebu-r128-y-true-peak.md).

## 3. Matriz de pruebas

| Caso | Fichero(s) | Verifica | Fase mínima |
|---|---|---|---|
| CBR estéreo MPEG1 44,1 kHz | `cbr_128_stereo_44100.mp3` | Parser, analysis, gain edit, tags | 2 |
| CBR mono MPEG1 | `cbr_128_mono_44100.mp3` | Side info mono, `-l` rechazado | 2 |
| Joint stereo / dual | `cbr_192_joint_44100.mp3` | Modo de canal, `-l` rechazado | 2 |
| Distintas sample rates MPEG1 | `cbr_128_stereo_48000.mp3`, `cbr_128_stereo_32000.mp3` | Tablas de frecuencia y frame size | 2 |
| MPEG2 / MPEG2.5 | `mpeg2_64_stereo_22050.mp3`, `mpeg25_32_stereo_11025.mp3` | Side info 17/9 bytes y offsets | 2 |
| VBR con Xing | `vbr_mixed_xing_44100.mp3` | Frame sizes variables y cabecera Xing | 2 |
| Límites de ganancia | `cbr_128_stereo_44100_gain_bounds.mp3` | Clamp/no-wrap, wrap, gain==0 | 2 |
| ID3v2 al inicio | `cbr_128_stereo_44100_id3v2.mp3` | Lectura/escritura ID3v2 | 3 |
| APE + ID3v1 | `cbr_128_stereo_44100_ape_id3v1.mp3` | APE, ID3v1, campos desconocidos | 3 |
| Nombre Unicode | `unicode_canción_ñandú_日本語.mp3` | Rutas UTF-8/UTF-16 | 2 |
| Archivo truncado | `corrupt_truncated_frame.mp3` | Rechazo seguro, sin escritura | 2 |
| Archivo no MP3 | `not_mp3.bin` | Rechazo seguro | 2 |
| Clipping | archivos con peak alto | Aviso, `-k`, `-c` | 3 |
| Undo | archivo tras `-r` o `-g` | `MP3GAIN_UNDO`, `-u` | 3 |
| Golden baselines legado | `tests/golden/manifest.tsv` | Edición, etiquetas, errores y análisis vs `mp3gain` 1.6.2 | 1 (captura) / 2-3 (candidato) |
| AAC/MP4 | corpus `tests/corpus/aac/` (M4A versionado) | FFI vendorizada, análisis, edición `global_gain`, etiquetas `ilst`, undo funcional, rechazos | 5 |
| Endurecimiento AAC | `proptest_aac.rs`, `hardening.rs`, `fuzz_targets/aac.rs` | Entradas malformadas/truncadas, ruta > 260, archivo con `free` 4 MiB, concurrencia, fallos E/S y ASan | 5 |
| R128 / true peak | corpus `tests/golden-r128/`, señales sintéticas EBU | Loudness, LRA, gating, true peak 4×, layouts, álbum mixto | 6 |
| Sesión y exportación | `mp3gain-session` v1, CSV/JSON | Round-trip, validación de tamaño/mtime, entradas invalidadas, sin escritura de audio | 6 |

## 4. Criterios de "done" por fase

- **Fase 0:** documentación de línea base, criterios de aceptación, corpus sintético reproducible y script de comparación básico.
- **Fase 1:** workspace Rust (edición 2024, MSRV 1.85) compila en Windows/Linux/macOS; CI con fmt, clippy, tests, MSRV, `cargo-deny`, `cargo-audit` y oráculo legado en Ubuntu; harness integrado con verificación de corpus y golden baselines; corpus real versionado y reproducible con LAME 3.100; documentación y ADR actualizados.
- **Fase 2:** parser/editor MP3 y ReplayGain clásico pasan todos los golden tests MP3 del corpus; sin pánicos con fuzzing inicial.
- **Fase 3:** etiquetas APE/ID3v2 y CLI de compatibilidad pasan pruebas de integración; salida tabulada y códigos de salida validados.
- **Fase 4:** GUI Iced funcional para flujo completo (agregar, analizar, revisar, aplicar, deshacer, cancelar).
- **Fase 5:** AAC/MP4 vía FFI vendorizada con paridad AACGain (análisis, edición lossless, etiquetas `ilst`, undo no bit a bit con backup/advertencia), oráculo y golden AAC en CI, escritura atómica verificada, rechazos seguros, fuzzing/ASan y auditoría `unsafe`; cierre 5.0–5.8 completado.
- **Fase 6:** análisis moderno opcional EBU R128/ReplayGain 2.0 y true peak (`mp3gain-loudness` en Rust puro), semántica de etiquetas RG2 relativa a −18 LUFS con `minmax`/`undo`, presets integrados, CLI con JSON schema 2 aditivo y sesión `mp3gain-session` v1, exportación CSV/JSON y GUI con LUFS/true peak; modo clásico y golden 101/114/25 intactos; tolerancias ±0,1 LU / ±0,2 dBTP; cierre 6.0–6.12 completado.
- **Fase 7:** paridad GUI seleccionada (logs, M3U, grupos manuales, columnas, max-no-clip), migración desde la versión clásica (registro Windows en solo lectura y análisis `.m3g`/`.csv`), i18n externa, manual mdBook bilingüe, empaquetado Windows/Linux/macOS, workflow de release con SBOM/checksums/firma opcional, archivo del legado y publicación `v2.0.0-rc.1`/`v2.0.0`; detalle en [`09-plan-fase-7.md`](09-plan-fase-7.md) y [`ADR 0008`](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md).

## 5. No objetivos de compatibilidad

- No se busca ser bit a bit idéntico en contenedores MP4 después de un undo AAC (limitación conocida de AACGain).
- No se soportan DRM, Apple Lossless, HE-AAC/SBR ni AAC crudo.
- No se pretende reproducir bugs inseguros del legado (escritura directa sin validación, pánicos, etc.); se documentan y se corrigen en la nueva implementación.
- La salida de texto libre del legado no es un contrato byte a byte; el contrato es la salida tabulada (`-o`), los valores y los códigos de salida.
- El modo R128 no comparte semántica numérica con el clásico: usa los mismos nombres de etiqueta con referencia −18 LUFS y true peak; no se mezclan modos en un mismo archivo ni se infiere el modo desde las etiquetas.
