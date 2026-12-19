# Fase 5 — Soporte AAC/MP4 (AACGain)

- **Fecha:** 2026-12-17
- **Estado:** aprobado y completado (2026-12-17); subfases 5.0–5.8 implementadas y verificadas
- **Depende de:** Fases 0, 1, 2, 3 y 4 completadas
- **Referencias:** [reglas del proyecto](../.roo/rules/rules.md), [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [plan Fase 4](04-plan-fase-4.md), [ADR 0005](adr/0005-gui-iced-y-flujo-compartido.md), [ADR 0006](adr/0006-aac-mp4-ffi-y-backend-de-formato.md), [AACGain legado](../legacy/aacgain/README), [`aacgain.cpp`](../legacy/aacgain/aacgain.cpp), [`syntax.c`](../legacy/aacgain/syntax.c), [`MP4MetaFile.cpp`](../legacy/aacgain/MP4MetaFile.cpp)

## 1. Objetivo

Añadir soporte de **AAC-LC en contenedor MP4/M4A/M4V** al rewrite, manteniendo la edición lossless (solo `global_gain` y metadatos, sin recodificar audio), la compatibilidad de etiquetas ReplayGain y la paridad funcional con AACGain 1.9. La primera integración será una **capa FFI vendorizada** sobre FAAD2 2.7 y mp4v2 r355 (con los parches de AACGain), encapsulada en un crate GPL, y el port nativo en Rust queda diferido con evaluación preliminar en ADR 0006.

```mermaid
flowchart LR
    A[Detectar formato por ftyp] --> B[Backend MP3 LGPL]
    A --> C[Backend AAC GPL con FFI]
    B --> D[Motor LGPL: analisis plan edicion etiquetas]
    C --> D
    D --> E[CLI compatibilidad y moderna]
    D --> F[GUI Iced]
```

Fuera de alcance de la Fase 5: AAC crudo/ADTS, HE-AAC/SBR, Apple Lossless, DRM, MP4 fragmentado, reproducción de audio, port nativo en Rust, migración de INI, M3U y empaquetado.

## 2. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Alcance | Fase 5 completa: backend AAC en motor, modo compatibilidad y CLI moderna, GUI Iced, etiquetas `ilst`, undo con advertencia, backup, oráculo/golden, CI multiplataforma y documentación. |
| Estrategia FFI | Vendorizar fuentes fijadas de **FAAD2 2.7** + [`decoder.c`](../legacy/aacgain/decoder.c) y [`syntax.c`](../legacy/aacgain/syntax.c) de AACGain + **mp4v2 r355** con [`mp4v2.patch`](../legacy/aacgain/mp4v2.patch) y `MP4MetaFile`, dentro de un shim C++ propio sin `exit()` ni estado global, compilado con `build.rs` y el crate `cc` (sin CMake). |
| Contingencia | Si la compilación de mp4v2 en MSVC/Clang modernos resulta inviable o se veta su licencia, se aplica el plan híbrido: FFI solo con FAAD2 2.7 modificado y contenedor/etiquetas MP4 en Rust puro (`mp3gain-mp4`). |
| Licencias | FAAD2 2.7 es GPL-2.0-or-later (COPYING con aviso histórico de Nero/Ahead). Verificación 2026-12-17 de mp4v2 r355: cabeceras MPL-1.1 y `COPYING` LGPL-2.0; se conservan ambos textos y la atribución a Glen Sawyer, David Lasker, Cisco Systems, Ximpo Group y colaboradores en `NOTICE`, `vendor/PROVENANCE.md` y ADR 0006. El port nativo se evalúa preliminarmente en ADR 0006 y se difiere. |
| Motor y licencias | `mp3gain-engine` sigue siendo LGPL-2.1-or-later con un trait/registro de backend de formato; la CLI y la GUI, ya GPL-2.0-or-later, dependen de `mp3gain-aac` e inyectan el backend AAC, incluyendo la mezcla MP3+AAC en un mismo álbum. |
| Crate AAC | Nuevo crate `mp3gain-aac` (`GPL-2.0-or-later`) con FFI encapsulada y API Rust segura; `unsafe` solo en el módulo FFI, documentado y probado. |
| Escritura | Atómica verificada: copia temporal en el mismo directorio, modificación de `global_gain` y etiquetas en una pasada, `MP4Optimize` a un temporal final, validación reabriendo el archivo, `fsync`, permisos/timestamps opcionales y `rename` final. Nunca `remove` + `rename` como el legado. |
| Undo y backup | El undo AAC no es bit a bit idéntico. En CLI moderna y GUI: backup automático por defecto para AAC (desactivable con opción/preferencia) y advertencia clara antes de aplicar y en el resumen. En modo compatibilidad: comportamiento y salida idénticos al legado, sin backup automático ni mensajes nuevos. |
| Límites 0–255 | Sin wrap en AAC. En compatibilidad, desbordar 0–255 produce el error legado `Wrap while modifying gain`. En CLI moderna y GUI, los pasos se limitan/clamp al máximo válido con advertencia. `global_gain == 0` (silencio) no se modifica. `-l` por canal solo en estéreo. |
| Salidas modernas | `schema_version: 1` aditivo: JSON añade `format` (`mp3`/`aac`) y, para AAC, `codec`, `channels` y `sample_rate_hz`; CSV añade una columna `format` al final conservando el orden actual; el modo compatibilidad (`-o` y demás) no cambia. |
| Formato de etiqueta AAC | `auto` resuelve a etiquetas freeform `ilst` de iTunes; `none` no escribe etiquetas; `ape`/`id3v2` explícitos en CLI moderna sobre AAC son error de uso; en GUI se avisa y se usan `ilst`; en compatibilidad `-s i` se ignora como el legado. |
| Gotchas de compatibilidad | `-s c/d`, `-s r/u`, `-o`, `-p`, `-u`, `-g`, `-l`, `-k`, `-c`, `-e`, `-x`, `-m`, `-d`, `-w` (ignorado: no habilita wrap), `/t` ignorado, `/f` ignorado, `-s i` ignorado, mezcla MP3+AAC en álbum y columnas `-o` idénticas. |
| Concurrencia | AAC se serializa en el proceso mediante un mutex en la capa FFI (el legado usa estado global `theGainData`); MP3 conserva el paralelismo actual. `--jobs` paraleliza MP3 y encola AAC en orden determinista. |
| Detección | Por contenido (`ftyp` en el offset 4) como el legado; extensiones `.mp4`/`.m4a`/`.m4v` para descubrimiento y GUI; `.m4p` se rechaza por DRM. |
| Rechazos | DRM (`.m4p`), Apple Lossless (`alac`), HE-AAC/SBR, AAC crudo/ADTS, más de un track de audio, archivos truncados/corruptos y sin muestras: error claro con archivo y causa, sin escritura. |
| Oráculo y corpus | Oráculo AACGain 1.9 construido en CI Ubuntu desde fuentes fijadas con SHA-256 (`AACGAIN_LEGACY_BIN`); golden AAC versionados en `tests/golden-aac/`; corpus M4A versionado en `tests/corpus/aac/` generado con FFmpeg AAC-LC de versión documentada a partir de los WAV sintéticos del harness, más fixtures de rechazo. Fallback: oráculo construido una vez en contenedor fijado y `ENVIRONMENT.txt`. |
| Pruebas | Unitarias, property-based, fuzz, golden AAC contra el oráculo, fallos inyectados, cancelación, Unicode/rutas largas y CI Windows/Linux/macOS con MSRV 1.85, `cargo-deny` y `cargo-audit`. |
| Documentación | `docs/06-plan-fase-5.md`, ADR 0006, `README.md`, `docs/01-compatibilidad.md` (corregir la numeración Fase 6 → Fase 5 de AAC/MP4), `NOTICE`, mapa de paridad y limitaciones. |

## 3. Arquitectura objetivo

### 3.1 Crates y responsabilidades

| Crate | Licencia | Responsabilidad en Fase 5 |
|---|---|---|
| `mp3gain-core` | LGPL-2.1-or-later | Tipos neutros de formato (`AudioFormat`, `StreamInfo`), errores comunes y contratos de control; sin dependencias de AAC. |
| `mp3gain-mp3` | LGPL-2.1-or-later | Implementación del backend MP3 adaptando las funciones actuales sin cambiar comportamiento ni golden. |
| `mp3gain-aac` | GPL-2.0-or-later | Nuevo crate: vendor de FAAD2 2.7 + mp4v2 r355 + parches, shim C++ sin `exit()` ni estado global, build.rs con `cc`, API Rust segura (`probe`, análisis con PCM en streaming, escaneo de `global_gain`, lectura/escritura de etiquetas `ilst`, aplicación de ganancia a temporal). |
| `mp3gain-engine` | LGPL-2.1-or-later | Trait/registro de backend de formato, dispatch por contenido, flujo AAC y mixto MP3+AAC, planes de clipping y límites, backup, undo y escritura atómica compartida. No depende de `mp3gain-aac`. |
| `mp3gain-tags` | LGPL-2.1-or-later | Sin cambios de formato; el AAC usa etiquetas `ilst` gestionadas por `mp3gain-aac`. |
| `mp3gain-i18n` | GPL-2.0-or-later | Nuevas claves en inglés y español para AAC, advertencias, backup, undo y rechazos. |
| `mp3gain-cli` | GPL-2.0-or-later | Registra los backends MP3 y AAC; compatibilidad histórica y subcomandos modernos con salidas humana/JSON/CSV. |
| `mp3gain-gui` | GPL-2.0-or-later | Filtros/DnD AAC, detección, aviso de undo, backup por defecto, preferencias e i18n. |
| `mp3gain-harness` | LGPL-2.1-or-later | Subcomandos `verify-aac-golden` y `check-aac-golden`; no enlaza el crate GPL (invoca binarios y compara hashes/salidas). |
| `fuzz` | desarrollo | Nuevo target para el wrapper seguro de `mp3gain-aac` con entradas malformadas (fuera del workspace). |

### 3.2 Frontera FFI y seguridad

- **Vendor fijado** en `crates/mp3gain-aac/vendor/`: FAAD2 2.7 (`libfaad`), `decoder.c` y `syntax.c` de AACGain, mp4v2 r355 con `mp4v2.patch` aplicado, `MP4MetaFile` y archivos de licencia. Un `PROVENANCE.md` registra origen, versión, SHA-256 y parches de cada fuente.
- **Shim propio** (`crates/mp3gain-aac/shim/`) con ABI C y handles opacos. No se usará [`aacgain.cpp`](../legacy/aacgain/aacgain.cpp) tal cual: contiene `exit(1)` en rutas de error y un `theGainData` global no reentrante. El shim devolverá códigos de error tipados, capturará excepciones C++ en la frontera, validará punteros y longitudes y nunca desenrollará pánicos a través de FFI.
- **Callbacks** de progreso y cancelación desde C hacia Rust (por muestra/evento del decodificador); cancelar aborta sin renombrar y limpia temporales.
- **Serialización**: un mutex de proceso protege las operaciones AAC (estado global heredado de FAAD2/syntax); el resto del motor sigue paralelo para MP3.
- **Rutas Unicode y largas en Windows**: se parcheará el I/O de mp4v2 en Windows para convertir UTF-8 a UTF-16 (`_wfopen`/`_wopen`) y soportar prefijo `\\?\`, con pruebas de nombres Unicode y largos.
- **Build**: `build.rs` con el crate `cc` (C11 para FAAD2/decoder/syntax, C++17 para mp4v2 y shim), flags por compilador (MSVC/GCC/Clang), cabeceras de configuración generadas y sin CMake. Los avisos del vendor se silencian; el shim se compila con avisos estrictos. `unsafe` permitido solo en el módulo FFI con comentarios `// SAFETY:`.
- **Rendimiento**: decodificación en streaming (PCM por unidad de acceso), buffers acotados, sin cargar el archivo completo en memoria Rust.

### 3.3 Análisis AAC y álbum mixto

- **Probe**: `ftyp` en offset 4, rechazo de `.m4p`, apertura en solo lectura, exactamente un track de audio (se permiten vídeos con un solo track de audio), rechazo de `stsd.alac`, lectura de `AudioSpecificConfig`, inicialización FAAD2 y rechazo de SBR (`sbr_present_flag`).
- **Decodificación y escaneo**: por cada muestra AAC se decodifica con FAAD2 modificado y se registran los `global_gain` (offsets de byte/bit y canal) y `min/max` ignorando el valor 0; el PCM `double` se entrega a Rust en streaming.
- **ReplayGain**: Rust aplica el mapeo de canales del legado (mono; estéreo; 5.1 `L+C*SQRTHALF+BL*SQRTHALF+LFE` y `R+C*SQRTHALF+BR*SQRTHALF+LFE`; resto: media), escala ×32768 y alimenta `mp3gain-replaygain` (mismo algoritmo clásico que MP3). `peak = max|s| * 32768`. El álbum mixto MP3+AAC acumula en el mismo analizador y respeta el reinicio por cambio de frecuencia de muestreo como el legado. `-x` omite `AnalyzeSamples` pero conserva peak y min/max.
- **Progreso y cancelación**: porcentaje por muestra como el legado, mapeado a `BatchProgress`; comprobación de cancelación por muestra y en el decodificador. Sin escrituras durante el análisis.

### 3.4 Edición lossless, etiquetas `ilst` y undo

- **Plan**: mismos pasos de 1.5 dB (`db_to_gain_steps`) y volumen objetivo; clipping y máximo sin clipping reutilizados. Sin wrap: en moderno se clamp al máximo que mantiene `global_gain` en 0–255 con advertencia; en compatibilidad, desbordar es error legado. `global_gain == 0` intacto. `-l` solo estéreo.
- **Modificación**: se parchean los bits de `global_gain` en las muestras (byte alineado o repartido en dos bytes con `bit_offset`) usando la lógica de [`MP4MetaFile.cpp`](../legacy/aacgain/MP4MetaFile.cpp) y la tabla de muestras de mp4v2.
- **Etiquetas**: freeform `----` con `mean = com.apple.iTunes` y nombres `replaygain_track_gain`, `replaygain_album_gain`, `replaygain_track_peak`, `replaygain_album_peak`, `replaygain_track_minmax`, `replaygain_album_minmax` y `replaygain_undo`; valores `%-.2f` y `%d,%d` con punto decimal; `undo` como `left,right` sin flag `W/N`; lectura tolerante; actualización/borrado solo de esas 7 claves preservando el resto de `ilst` y átomos desconocidos.
- **Undo**: portar la semántica de `changeGainAndTag` de AACGain (aplicar el par opuesto y actualizar la etiqueta), documentar que no es bit a bit idéntico y mostrar advertencia; en moderno, backup por defecto.

### 3.5 Escritura atómica y verificación

1. Copiar el original a un temporal en el mismo directorio (prefijo `.mp3gain-`, sufijo `.tmp`).
2. Modificar `global_gain` y etiquetas en la copia con mp4v2 (`MP4Modify`).
3. `MP4Optimize` hacia un temporal final.
4. Reabrir el temporal final y verificar: contenedor válido, un solo track de audio, configuración de códec, número de muestras, ganancias esperadas (re-escaneo) y etiquetas escritas; comparar metadatos no gestionados.
5. `fsync`, preservar permisos y timestamps si se pidió, y `rename` atómico sobre el original.
6. En cualquier error o cancelación: eliminar temporales, dejar el original intacto y reportar archivo, operación y causa.

### 3.6 CLI: compatibilidad y moderna

- **Detección** por `ftyp` en la compatibilidad y en la CLI moderna, con extensiones como pista para descubrimiento.
- **Compatibilidad**: paridad de AACGain en opciones y salidas (`-o`, errores de rechazo, wrap, `-s c/d`, `-s r/u`, `-p`, `-u`, mezcla de álbum MP3+AAC). `/t` se acepta e ignora (siempre atómico), `/f` y `-s i` se ignoran, `-w` no habilita wrap.
- **Moderna**: `analyze`, `apply`, `undo`, `tag show|set|delete` aceptan AAC; `--dry-run`, `--backup`/`--no-backup` (backup por defecto para AAC), `--yes`, `--jobs` (AAC serializado), `--tag-format` (AAC: `auto`→`ilst`, `none`→sin etiquetas, `ape`/`id3v2`→error de uso). JSON schema 1 aditivo (`format`, `codec`, `channels`, `sample_rate_hz`); CSV con columna `format` al final. Códigos 0/1/2/3 iguales a Fase 3. Textos nuevos en inglés y español.

### 3.7 GUI

- Filtros y DnD para `.mp4`/`.m4a`/`.m4v`; escaneo de carpetas con detección por contenido; indicador de formato/códec en fila/detalles.
- Mismo flujo agregar→analizar (pista/álbum/peak, incluido álbum mixto)→revisar→previsualizar→aplicar→deshacer; advertencia visible de undo AAC no bit a bit en la vista previa y en el resumen; backup por defecto para AAC (preferencia nueva opcional y tolerante en el JSON v1); errores claros.
- Preferencia de formato de etiqueta: para AAC se avisa y se usan `ilst` si está en `ape`/`id3v2`; `none` respeta el borrado de etiquetas.
- Tests headless del flujo AAC, advertencia, backup, rechazos y álbum mixto; i18n en/es.

### 3.8 Oráculo, corpus y golden

- `scripts/build_aac_oracle.sh`: descarga o usa fuentes fijadas con SHA-256 (FAAD2 2.7 + mp4v2 r355 + parches + mp3gain/aacgain legados), construye `aacgain` en Linux (Ubuntu) y lo deja en `target/legacy/aacgain`; variable `AACGAIN_LEGACY_BIN`. Fallback documentado: contenedor fijado + `ENVIRONMENT.txt`.
- `scripts/gen_aac_corpus.sh`: WAVs sintéticos del harness (mono/estéreo/5.1, 32/44.1/48 kHz, tonos/ruido/silencio) codificados con FFmpeg AAC-LC de versión fijada; metadatos de título/artista y carátula para probar preservación; nombres Unicode; vídeo con un solo track de audio; fixtures de rechazo (ALAC, HE-AAC/SBR si hay codificador o AudioSpecificConfig parcheado, truncado, no-MP4, `.m4p`, dos tracks de audio).
- Golden en `tests/golden-aac/` con manifiesto: análisis `-q -s s -o`, peak `-q -x -s s -o`, edición `-q -g N`, lectura/borrado de etiquetas, undo y errores de rechazo, capturados con el oráculo. Tolerancias: ≤ 0,01 dB en ganancias y peak, min/max exactos; edición/undo se comparan funcionalmente (decodificación equivalente y etiquetas), documentando cualquier diferencia de bytes del contenedor.

## 4. Subfases de implementación

### 5.0 — Documentación, ADR 0006 y matriz de paridad

- Crear ADR 0006 con las decisiones de Fase 5: FFI vendorizada, shim sin `exit()`/estado global, licencias FAAD2/mp4v2 y contingencia híbrida, motor LGPL con backend inyectado, escritura atómica, backup/undo, límites 0–255, salidas modernas, formato de etiqueta AAC, oráculo/corpus y evaluación preliminar del port nativo.
- Aprobar este plan; corregir en [`docs/01-compatibilidad.md`](01-compatibilidad.md) la numeración Fase 6 → Fase 5 para AAC/MP4; actualizar el mapa de funcionalidades legadas.
- Definir la matriz de paridad y el fuera de alcance explícito.

**Aceptación:** ADR 0006 y plan aprobados; alcance y limitaciones explícitos.

### 5.1 — Oráculo AACGain, corpus AAC/M4A y golden

- Implementar `scripts/build_aac_oracle.sh` y el job de CI Ubuntu que construye `aacgain` desde fuentes fijadas y verifica sus golden; documentar el fallback de contenedor fijado.
- Generar y versionar el corpus M4A en `tests/corpus/aac/` con `scripts/gen_aac_corpus.sh`, su `README.md`/`ENCODER.txt` y fixtures de rechazo; añadir la verificación de hashes al harness.
- Capturar `tests/golden-aac/` (análisis, peak, edición, etiquetas, undo, rechazos) y añadir `verify-aac-golden` y `check-aac-golden` al harness y a CI.

**Aceptación:** corpus reproducible; golden AAC capturados y verificados por el oráculo y por el harness; tolerancias y comparaciones funcionales documentadas.

### 5.2 — Crate `mp3gain-aac`: vendor, FFI y API segura

- Crear el crate GPL con el vendor fijado y `PROVENANCE.md` (SHA-256, licencias, parches aplicados).
- Implementar el shim C++ sin `exit()` ni estado global, con handles, callbacks de progreso/cancelación, errores tipados y captura de excepciones; parchear el I/O de mp4v2 para rutas Unicode/largas en Windows.
- Configurar `build.rs` con `cc` para MSVC/GCC/Clang y MSRV 1.85; verificar la compilación en las tres plataformas en CI.
- API Rust segura: `probe`, `AacAnalysisSink` (PCM en streaming, fixups, min/max, peak), `AacTags` (lectura/escritura/borrado), `apply`/`write_tags` a temporal con `MP4Optimize`, errores `thiserror`; mutex de serialización.
- Tests de probe, rechazos, decode, tags round-trip, malformed sin pánico y sin temporales huérfanos.

**Aceptación:** compila y pasa tests en Windows/Linux/macOS con MSRV 1.85; FFI aislada y documentada; sin `exit()` en el shim.

### 5.3 — Backend de formato y análisis AAC/mixto en el motor

- Definir en el motor el trait/registro de backend de formato y adaptar el backend MP3 existente sin cambiar su comportamiento.
- Integrar el backend AAC en `mp3gain-engine`: detección por contenido, análisis pista/álbum/peak con progreso y cancelación, mapeo de canales y escalado legacy, acumulación de álbum mixto MP3+AAC y orden determinista.
- Tests contra golden AAC (tolerancias ≤ 0,01 dB/peak; min/max exactos), mezcla MP3+AAC, cancelación intra-archivo, ausencia de escrituras y determinismo secuencial/paralelo.
- Verificar que 101/101 golden de Fase 2 y 114/114 de Fase 3 siguen intactos.

**Aceptación:** análisis AAC y mixto dentro de tolerancia frente al oráculo; golden MP3 intactos; tests verdes.

### 5.4 — Edición lossless AAC, etiquetas `ilst`, undo y escritura atómica

- Implementar el plan de aplicación AAC (pasos, volumen objetivo, clipping, clamp/error 0–255, `global_gain == 0`, `-l` estéreo) y la aplicación con mp4v2 sobre temporales con `MP4Optimize` y verificación posterior (estructura, track, muestras, ganancias, etiquetas y metadatos preservados) antes del `rename` atómico.
- Implementar lectura/escritura/borrado de las 7 etiquetas `ilst`, formatos exactos, preservación de metadatos desconocidos y undo con la semántica de AACGain.
- Test de aplicar/undo/borrar sobre el corpus comparando con el oráculo (funcional y etiquetas), fallos inyectados, cancelación en cada etapa, archivo modificado externamente y límites 0/255.

**Aceptación:** solo cambian `global_gain` y metadatos gestionados; verificación post-escritura obligatoria; rollback y cancelación sin temporales huérfanos; undo funcional con advertencia.

### 5.5 — CLI: compatibilidad AAC y subcomandos modernos

- Ampliar el modo compatibilidad para aceptar AAC/MP4 con la paridad de AACGain (detección, opciones, salidas `-o`, errores, mezcla de álbum, `-p`, undo, rechazos) y capturar/verificar golden compat AAC.
- Ampliar la CLI moderna: AAC en `analyze`/`apply`/`undo`/`tag`, backup por defecto desactivable, `--tag-format` con la semántica acordada, JSON schema 1 aditivo y CSV con `format`; textos i18n en/es; códigos 0/1/2/3.
- Tests de integración con el corpus AAC y mixto; confirmar 114/114 golden MP3 intactos.

**Aceptación:** paridad compat AAC frente al oráculo; salidas modernas deterministas y documentadas; golden MP3 intactos.

### 5.6 — GUI AAC

- Añadir filtros, DnD y escaneo de `.mp4`/`.m4a`/`.m4v`, detección por contenido e indicadores de formato/códec.
- Integrar el backend AAC en los trabajos de la GUI: análisis, vista previa con advertencia de undo AAC, backup por defecto con preferencia opcional tolerante, aplicación, deshacer, etiquetas y borrado, errores claros y i18n en/es.
- Tests headless del flujo AAC completo, advertencia, backup, rechazos, álbum mixto y ausencia de regresiones MP3.

**Aceptación:** flujo AAC completo en tests headless; advertencia visible; preferencias persistentes; sin regresiones.

### 5.7 — Fuzzing, endurecimiento y seguridad

- Añadir property tests y target de fuzz para el wrapper de `mp3gain-aac` con entradas malformadas/truncadas y límites de tamaño; ejecutar el job de fuzz existente y una pasada con ASan en Linux si es viable.
- Probar cancelación en decodificación/escritura, concurrencia (mutex), rutas Unicode y largas en Windows, archivos grandes con buffers acotados y fallos de E/S simulados.
- Auditar la frontera `unsafe`, documentar invariantes y verificar `cargo-deny`/`cargo-audit`.

**Aceptación:** sin pánicos ni cierres con entradas corruptas en fuzz/stress; sin temporales huérfanos; unsafe auditado.

### 5.8 — CI, documentación y cierre

- Extender CI: compilación y tests AAC en Windows/Ubuntu/macOS, job `aac-oracle` en Ubuntu, MSRV 1.85 con el vendor, manteniendo `fmt`, `clippy -D warnings`, `cargo-deny`, `cargo-audit`, golden MP3 114/114 y Fase 2 101/101.
- Actualizar `README.md` (estado, estructura, requisitos de compilador C/C++, comandos), `docs/01-compatibilidad.md`, ADR 0006, `NOTICE`/licencias/atribución, mapa de paridad y limitaciones conocidas (undo no bit a bit, sin DRM/ALAC/HE-AAC/AAC crudo/MP4 fragmentado, sin wrap, AAC serializado, MPL-1.1 documentada, port nativo diferido).
- Cerrar este plan con la verificación ejecutada.

**Aceptación:** CI verde en las tres plataformas; MSRV 1.85; todos los golden verdes; documentación y ADR actualizados.

## 5. Criterios de aceptación de la Fase 5

1. AAC-LC en MP4/M4A/M4V con un solo track de audio (incluidos vídeos con un único track de audio) se analiza en pista, álbum y peak con valores dentro de tolerancia frente a AACGain y min/max exactos; el álbum mixto MP3+AAC coincide con el oráculo.
2. La edición es lossless: solo cambian los bits de `global_gain` (nunca los que valen 0) y las etiquetas gestionadas; el archivo resultante es reproducible; el undo es funcionalmente equivalente con advertencia y backup por defecto en moderno.
3. Las etiquetas `ilst` son interoperables en ambos sentidos con AACGain y se preservan los metadatos desconocidos.
4. Toda escritura usa temporales en el mismo directorio, validación posterior, `fsync` y `rename` atómico; cancelar o fallar deja el original intacto y sin temporales huérfanos; permisos y timestamps se preservan cuando se pide.
5. La CLI de compatibilidad replica AACGain (opciones, `-o`, errores, rechazos, mezcla de álbum); la CLI moderna soporta AAC con JSON schema 1 aditivo, CSV con `format` y códigos 0/1/2/3; la GUI soporta AAC con advertencia de undo y backup.
6. Se rechazan con mensaje claro DRM/`.m4p`, ALAC, HE-AAC/SBR, AAC crudo, múltiples tracks de audio y archivos truncados/corruptos, sin pánicos ni escrituras.
7. `mp3gain-engine` conserva LGPL-2.1-or-later con backend inyectado; `mp3gain-aac` es GPL-2.0-or-later; `unsafe` está confinado y documentado; FAAD2/mp4v2 están vendorizados con procedencia, licencias y atribución.
8. CI verde en Windows, Linux y macOS; MSRV 1.85; `cargo fmt`, `cargo clippy -- -D warnings`, `cargo-deny` y `cargo-audit`; oráculo AAC y golden AAC verdes; 114/114 golden de CLI y 101/101 de Fase 2 intactos.
9. Documentación, ADR 0006, NOTICE, README, contrato de compatibilidad y mapa de paridad actualizados; alcance y limitaciones explícitos.

## 6. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| FAAD2 2.7/mp4v2 r355 no compilan en MSVC/Clang/GCC modernos | Parches mínimos acotados en el vendor, flags por compilador, CI temprano en 5.2 y sin CMake; contingencia híbrida (MP4 en Rust puro + FFI solo FAAD2). |
| El oráculo AACGain no compila en el runner actual | Script con fuentes fijadas y parches de compilador; fallback a contenedor fijado y `ENVIRONMENT.txt` con golden versionados. |
| Licencia MPL-1.1 de mp4v2 | Verificación del texto exacto al vendorizar, documentación en NOTICE/ADR 0006 y contingencia híbrida si se decide vetarla. |
| Estado global `theGainData` y no reentrancia | Shim sin estado global y mutex de proceso para AAC; MP3 conserva paralelismo; tests de concurrencia. |
| Rutas de error con `exit(1)` en el legado | Shim propio sin `exit()`; nunca invocar `aacgain.cpp` tal cual; errores tipados y limpieza de temporales. |
| Rutas Unicode y largas en Windows con mp4v2 | Parche de I/O a UTF-16 (`_wfopen`/`_wopen`) y prefijo `\\?\`; tests con nombres Unicode y largos. |
| Diferencias de decodificación o ReplayGain frente al oráculo | Usar el mismo FAAD2 2.7 y el algoritmo clásico ya verificado; validar tolerancias en 5.3 y documentar cualquier desviación. |
| Undo AAC no bit a bit idéntico | Advertencia visible, backup por defecto en moderno y comparación funcional de PCM y etiquetas. |
| Corrupción de metadatos `ilst` desconocidos | Actualizar solo las 7 claves ReplayGain y conservar el resto; tests de preservación con metadatos extra y round-trip con el legado. |
| Cancelación o fallo durante la escritura | Temporales en el mismo directorio, limpieza en todas las rutas y `rename` solo tras validación; tests con cancelación y fallos inyectados. |
| Archivos grandes y uso de memoria | PCM en streaming por muestra, buffers acotados y sin cargar el archivo completo en Rust. |
| Tamaño del vendor y deriva de versiones | Procedencia con SHA-256, verificación en CI y prohibición de actualizar versiones sin ADR. |
| Tiempo de compilación C/C++ en CI | Cache de compilación y build.rs que solo reconstruye si cambian las fuentes. |
| Alcance creciente hacia extras | Fuera de alcance explícito; cualquier extra requiere decisión del usuario. |

## 7. Mapa de paridad con AACGain

| Función legada | Fase 5 |
|---|---|
| Detección por `ftyp`; extensiones `.mp4`/`.m4a`/`.m4v` | Sí |
| Análisis de pista y de álbum | Sí |
| Análisis de máxima amplitud (`-x`) | Sí |
| Mezcla MP3+AAC en álbum | Sí |
| Edición lossless de `global_gain` | Sí |
| `global_gain == 0` intacto | Sí |
| No wrap / error de desbordamiento | Sí (compat error; moderno clamp con aviso) |
| `-l` solo en estéreo | Sí |
| `-w` ignorado para AAC | Sí |
| `/t` ignorado (siempre temporal) | Sí (atómico verificado) |
| `/f` y `-s i` ignorados | Sí |
| Etiquetas `ilst` freeform de iTunes | Sí |
| `-s c` y `-s d` | Sí |
| `-p` preservar timestamps | Sí |
| `-u` undo (no bit a bit idéntico) | Sí, con advertencia y backup moderno |
| `-o` columnas tabuladas | Sí |
| `MP4Optimize` / orden canónico | Sí (temporal + validación) |
| Rechazo DRM, ALAC, HE-AAC/SBR, AAC crudo | Sí, con mensajes claros |
| Rechazo de múltiples tracks de audio | Sí |
| Optimización de MP4 fragmentado | No (rechazo explícito) |
| Reproducción de audio | No (fuera de alcance) |
| Port nativo en Rust | Diferido (evaluación en ADR 0006) |

## 8. Orden de ejecución recomendado

1. 5.0 Documentación, ADR 0006 y matriz de paridad.
2. 5.1 Oráculo AACGain, corpus AAC/M4A y golden.
3. 5.2 Crate `mp3gain-aac`: vendor, FFI, build multiplataforma y API segura.
4. 5.3 Backend de formato y análisis AAC/mixto en el motor.
5. 5.4 Edición lossless AAC, etiquetas `ilst`, undo y escritura atómica.
6. 5.5 CLI: compatibilidad AAC y subcomandos modernos.
7. 5.6 GUI AAC.
8. 5.7 Fuzzing, endurecimiento y seguridad.
9. 5.8 CI, documentación y cierre.

## 9. Verificación de Fases 0–4 realizada antes de planificar

- Los documentos [`00-linea-base.md`](00-linea-base.md), [`01-compatibilidad.md`](01-compatibilidad.md), [`02-plan-fase-2.md`](02-plan-fase-2.md), [`03-plan-fase-3.md`](03-plan-fase-3.md) y [`04-plan-fase-4.md`](04-plan-fase-4.md) declaran las fases completadas y coinciden con la estructura del workspace.
- Existen los nueve crates del workspace, incluidos `mp3gain-engine`, `mp3gain-i18n` y `mp3gain-gui`; CI cubre formato, clippy, tests en tres sistemas, GUI, MSRV 1.85, licencias, auditoría y oráculo legado; `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml` y `fuzz/` están presentes.
- El manifiesto [`tests/golden/manifest.tsv`](../tests/golden/manifest.tsv) contiene 114 casos más cabecera; existen pruebas de integración de golden de Fase 2 y de CLI de Fase 3.
- No se encontraron `unsafe`, `todo!` ni `unimplemented!` en el código de producción de los crates.
- Brechas detectadas para Fase 5: no existe backend AAC; CLI y GUI solo aceptan `.mp3`; no hay corpus ni golden AAC; no hay oráculo AACGain; `mp3gain-engine` es LGPL y no puede depender directamente de un crate GPL sin inyección de backend.

## 10. Cierre de la subfase 5.0 (2026-12-17)

- Plan aprobado y [`ADR 0006`](adr/0006-aac-mp4-ffi-y-backend-de-formato.md) aceptado con las decisiones de Fase 5, la contingencia híbrida y la evaluación preliminar del port nativo diferido.
- [`docs/01-compatibilidad.md`](01-compatibilidad.md) actualizado: AAC/MP4 renumerado a Fase 5, criterios de aceptación AAC ampliados (FFI vendorizada, etiquetas `ilst`, límites 0–255, backup/undo, rechazos, salidas modernas y escritura atómica) y matriz de pruebas actualizada.
- Matriz de paridad y fuera de alcance documentados en este plan (§1, §7 y §8).
- Criterio de aceptación de 5.0 cumplido: ADR 0006 y plan aprobados; alcance y limitaciones explícitos.

## 11. Cierre de la subfase 5.1 (2026-12-17)

- Oráculo: [`scripts/build_aac_oracle.sh`](../scripts/build_aac_oracle.sh) construye `aacgain` 1.9 (código de `legacy/aacgain/` del repositorio) + `mp3gain` 1.6.2 con `-DAACGAIN` y `libmpg123`, FAAD2 2.7 (tag `FAAD2_2_7`, SHA-256 `939744dd…`) y mp4v2 r355 (SHA-256 `5b7d4e62…`) con `mp4v2.patch` y dos correcciones mínimas de compilador moderno ([`scripts/aac-oracle-patches/mp4v2-modern-compiler.patch`](../scripts/aac-oracle-patches/mp4v2-modern-compiler.patch)). Reporta `aacgain version 1.9.0, derived from mp3gain version 1.6.2`. Requiere `build-essential`, `autoconf`, `automake`, `libtool-bin`, `pkg-config`, `libmpg123-dev`, `bzip2`, `curl`, `patch` y `texinfo`.
- Corpus: [`scripts/gen_aac_corpus.sh`](../scripts/gen_aac_corpus.sh) genera con FFmpeg 6.1.1 (codificador AAC nativo) 15 fixtures en [`tests/corpus/aac/`](../tests/corpus/aac/README.md), incluidos base CBR/VBR, 48 kHz, mono, 5.1, faststart, metadatos + carátula, vídeo con un track de audio, Unicode, fixture pre-etiquetado (`aac_stereo_44100_tagged.m4a`, obtenido con `aacgain -q -r`) y rechazos (ALAC, multi-audio, truncado, no-MP4, `.m4p`). `ENCODER.txt` registra versión y ajustes.
- Golden: 25 casos en [`tests/golden-aac/`](../tests/golden-aac/README.md) (10 análisis, 2 peak, 3 edición/desbordamiento, 2 aplicación de pista, escritura/lectura/borrado de etiquetas, undo y 4 rechazos), capturados y reproducidos 25/25 por el oráculo.
- Determinismo: la única diferencia entre ejecuciones separadas del oráculo es un byte de `mvhd.modificationTime`; el harness normaliza los tiempos de `mvhd`/`tkhd`/`mdhd` al hashear salidas `.m4a/.mp4/.m4p` (documentado en `tests/golden-aac/ENVIRONMENT.txt` y README).
- Harness: nuevos subcomandos `capture-aac-golden`, `verify-aac-golden` y `check-aac-golden`; `run_golden_case` conserva la extensión del fixture (`input.<ext>`) y aplica la normalización; tests de coherencia del golden AAC y presencia del corpus; WAV sintético 5.1 añadido a `generate-wav`.
- CI: nuevo job `aac-oracle` en Ubuntu 24.04 que instala dependencias, construye el oráculo y ejecuta `verify-aac-golden` y `check-aac-golden`; el job `test` verifica la coherencia del golden AAC.
- Hallazgos legados: AACGain 1.9 segfaulta con el M4A truncado (mp4v2, exit 139), por lo que `truncated.m4a` queda fuera de los golden y se cubrirá con pruebas de rechazo seguro en `mp3gain-aac`; FFmpeg 6.1.1 nativo no genera HE-AAC/SBR, así que ese rechazo se cubrirá con pruebas sintéticas en 5.2.
- Criterio de aceptación de 5.1 cumplido: oráculo reproducible, corpus versionado, golden capturados/verificados y CI preparado.

## 12. Cierre de la subfase 5.2 (2026-12-17)

- Crate `mp3gain-aac` (`GPL-2.0-or-later`, `publish = false`) añadido al workspace con el vendor fijado en [`crates/mp3gain-aac/vendor/PROVENANCE.md`](../crates/mp3gain-aac/vendor/PROVENANCE.md):
  - FAAD2 2.7 (`939744dd2f72067fe9dccacf9077a4d4d4f7cf8bb3c4dead731419283fc55e79`) con `patches/faad2-portability.patch` (`lrintf` de la CRT en MSVC x64/ARM64) y `config.h` portable.
  - mp4v2 r355 (`5b7d4e62df506b1246463da82cc2f02415eb462e6ccd5848f98f5cdcfc1f3d4f`) con `patches/aacgain-mp4v2.patch`, `patches/mp4v2-modern-compiler.patch` y `patches/mp4v2-portability.patch` (rutas UTF-8→UTF-16 y largas en Windows con `CreateFileW`, `FindFirstFileW`, `GetFileAttributesExW`, `_wrename`/`_wremove` y prefijo `\\?\`; `<stdint.h>`; sin `dllimport` por `_DLL`; macros `INT*_C` y `snprintf` corregidas) y `config.h` portable.
  - Archivos de AACGain (`decoder.c`, `syntax.c`, `aacgaini.h`, `aacgainf.h`, `MP4MetaFile.cpp`, `MP4MetaFile.h`, `COPYING`).
- Licencias verificadas: FAAD2 2.7 es GPL-2.0-or-later (COPYING con el aviso histórico de Nero/Ahead sobre uso no-GPL); mp4v2 r355 declara **MPL-1.1** en las cabeceras (Cisco Systems, Ximpo Group y colaboradores) y su `COPYING` es **LGPL-2.0**. Se conservan ambos textos y la atribución en `NOTICE` y `PROVENANCE.md`; la combinación con GPL-2.0-or-later hereda la del AACGain legado conforme a la decisión del proyecto.
- Build sin CMake: [`crates/mp3gain-aac/build.rs`](../crates/mp3gain-aac/build.rs) usa `cc` (MSRV 1.65) y compila/enlaza en orden shim C++ → mp4v2 + `MP4MetaFile` → `decoder.c`/`syntax.c` → FAAD2. Verificado en Windows MSVC (Visual Studio 18) y Linux GCC (Ubuntu 24.04); macOS usará `c++`/`m` y queda cubierto por CI.
- Shim C++ propio (`shim/mp3gain_aac_ffi.h`/`shim/mp3gain_aac_ffi.cpp`): ABI C, errores tipados, validación previa del layout MP4 (rechaza truncados y `mvex`), captura de excepciones en la frontera, sin `exit()`, callbacks de progreso/PCM/cancelación y `theGainData` liberado en cada operación. `unsafe` confinado a `src/ffi.rs`; mutex de proceso para serializar.
- API Rust segura: `probe`, `analyze` (PCM en streaming), `read_tags`, `apply_gain`, `write_tags` y `clear_tags`, con `AacError` (`thiserror`). Se separan `channels` (track real) y `decode_channels` (PCM de FAAD2) por el upmix PS implícito de FAAD2 2.7 en mono, conservando el comportamiento de AACGain.
- Pruebas: 9 tests de integración en [`crates/mp3gain-aac/tests/aac_ffi.rs`](../crates/mp3gain-aac/tests/aac_ffi.rs) sobre `tests/corpus/aac/`, verdes en Windows MSVC y Linux GCC: variantes AAC-LC, rechazos (ALAC, multi-audio, no-MP4, DRM, truncado), golden de análisis (base min 106/max 187/peak 28957.867188; 5.1 min 116/max 182/peak 22812.037109), etiquetas, aplicación/escritura/borrado, wrap/canal sin escritura, cancelación, Unicode y concurrencia.
- CI: `build-essential` añadido a los jobs `clippy`, `test` (Linux), `gui` (Linux) y `msrv` para compilar el vendor; Windows y macOS usan sus compiladores preinstalados. Se mantienen `aac-oracle` y los jobs multiplataforma.
- Documentación: `NOTICE` con atribución de terceros, `README.md` con el crate, requisitos de compilador C/C++ y comandos AAC, ADR 0006 con notas de implementación y licencias verificadas.
- Criterio de aceptación de 5.2 cumplido: el crate compila y pasa sus tests con el vendor en Windows y Linux; FFI aislada y documentada; shim sin `exit()`; MSRV 1.85 cubierto por `cargo +1.85.0 check` en CI.

## 13. Cierre de la subfase 5.3 (2026-12-17)

- Núcleo: [`mp3gain-core`](../crates/mp3gain-core/src/model.rs) añade `AudioFormat`, `AudioCodec`, `StreamInfo` y el campo `TrackAnalysis::stream`; [`error.rs`](../crates/mp3gain-core/src/error.rs) añade variantes neutrales para DRM, ALAC, HE-AAC/SBR, múltiples tracks, contenedor inválido, ausencia de muestras y error de decodificación.
- Decodificación MP3 en streaming: [`mp3gain-mp3`](../crates/mp3gain-mp3/src/analyze.rs) expone `PcmStreamSink`, `Mp3StreamScan` y `decode_track_streaming`; `AlbumAnalyzer` se refactorizó sobre esa función sin cambiar su comportamiento (101/101 golden de Fase 2 intactos).
- Motor: [`mp3gain-engine/src/format.rs`](../crates/mp3gain-engine/src/format.rs) define `FormatBackend`, `PcmSink`, `BackendTrackOptions`, `BackendTrackResult`, `FormatRegistry`, `Mp3Backend`, `AlbumAccumulator` y `analyze_track_file_with_formats`; [`workflow.rs`](../crates/mp3gain-engine/src/workflow.rs) añade `analyze_paths_with_formats`. El registro por defecto sigue siendo solo MP3 y el motor no depende de `mp3gain-aac` (LGPL).
- Mapeo y escalado heredados en el motor: MP3 mono ×32768 y estéreo ×32767 con peak ×32768; AAC mono/estéreo ×32768, 5.1 `c,l,r,bl,br,lfe` con `SQRTHALF` y resto como media; `global_gain == 0` ignorado. El álbum mixto comparte un único `GainAnalyzer` y conserva el histograma al cambiar la frecuencia de muestreo.
- Backend AAC: [`mp3gain-aac/src/backend.rs`](../crates/mp3gain-aac/src/backend.rs) implementa `AacBackend` (detección por `ftyp` en offset 4 o extensión `.m4p`, progreso porcentual 0–100 mapeado a `Decode`, cancelación cooperativa y errores neutrales). `mp3gain-aac` depende de `mp3gain-engine` (GPL → LGPL), nunca al revés.
- Golden AAC: [`engine_analysis.rs`](../crates/mp3gain-aac/tests/engine_analysis.rs) verifica los 10 fixtures de análisis con tolerancia ≤ 0,01 dB/peak y min/max exactos (base -8,85/28957.867188/106/187; VBR -8,82/18043.291016/104/175; 48 kHz -8,72/22516.644531/107/186; mono -8,89/27819.679688/110/187; ruido -2,30/23412.667969/140/167; 5.1 -16,35/22812.037109/116/182), `-x` en estéreo y 5.1, y álbum.
- Mezcla MP3+AAC frente al oráculo: `aacgain -q -s s -o tests/corpus/real/mpeg1_44100_stereo_cbr_128.mp3 tests/corpus/aac/aac_stereo_44100_lc_128k.m4a` produce pista MP3 -8,34/16722.539062/132/210, pista AAC -8,85/28957.867188/106/187 y álbum -8,84 dB (-6 pasos)/28957.867188/106/210; el test `mixed_mp3_aac_album_matches_oracle` lo comprueba y verifica que invertir el orden no altera el álbum.
- Pruebas: `cargo test --workspace --all-targets` verde (24 tests de motor, 15 de `mp3gain-aac`, 114/114 golden de CLI, 101/101 de Fase 2, 9 de CLI moderna y 23 de `mp3gain-mp3`), `cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --all -- --check` limpios; cancelación AAC sin escrituras, determinismo secuencial/paralelo y rechazos neutrales verificados.
- Criterio de aceptación de 5.3 cumplido: análisis AAC y mixto dentro de tolerancia frente al oráculo, golden MP3 intactos y pruebas verdes.

## 14. Cierre de la subfase 5.4 (2026-12-17)

- Edición y etiquetas en el motor: `FormatBackend` ampliado con `resolve_tag_format`, `read_replaygain` y `edit_track` (`BackendEditRequest`); `Mp3Backend` delega en `tag_ops`/workflow actuales sin cambios; `AacBackend` resuelve `auto`→`ilst`, `none`→sin etiquetas y rechaza `ape`/`id3v2`; lectura/escritura/borrado de las 7 etiquetas freeform con formatos `%-.2f` y `%d,%d` y `undo` sin flag.
- API de lotes con backend inyectado: `apply_gain_batch_with_formats`, `apply_constant_gain_batch_with_formats`, `undo_batch_with_formats`, `tag_show_batch_with_formats`, `tag_set_batch_with_formats` y `tag_delete_batch_with_formats`; las funciones existentes delegan en el registro solo MP3. `GainRangePolicy` (`Error` por defecto, `Clamp` para moderno/GUI) recorta los pasos AAC al rango 0–255 con aviso `GainRangeClamped`; el undo AAC emite `AacUndoNotBitExact`; el wrap `-w` se ignora en AAC y `-l` por canal sigue la regla heredada.
- Edición atómica AAC ([`crates/mp3gain-aac/src/edit.rs`](../crates/mp3gain-aac/src/edit.rs)): copia temporal `.mp3gain-*.aacwork.tmp` en el mismo directorio, `MP4Modify` + `MP4Optimize` a `.mp3gain-*.aacout.tmp`, verificación reabriendo (contenedor/track/códec/muestras, re-análisis de `min/max` esperados devueltos por el shim, etiquetas leídas y huella FNV de metadatos `ilst` no gestionados), `fsync`, permisos y timestamps opcionales, `persist` atómico y limpieza de temporales en error o cancelación.
- Shim: `mp3gain_aac_apply` devuelve `mp3gain_aac_apply_info` (`modified_fields`, `min_gain`, `max_gain`) para verificar las ganancias resultantes; nueva `mp3gain_aac_metadata_fingerprint` hashea de forma estable y orden-independiente los ítems `ilst` no gestionados (carátulas, título/artista, etc.).
- Oráculo y paridad exacta: [`engine_edit.rs`](../crates/mp3gain-aac/tests/engine_edit.rs) compara hashes SHA-256 normalizados de la salida del motor con los golden AAC: aplicar `-r` sobre la base (`34ca1465…`), undo sobre el fixture etiquetado (`6f25a702…`) y borrar etiquetas (`461b3130…`) coinciden byte a byte salvo timestamps normalizados. También cubre round-trip de etiquetas, clamp/error de rango, ganancia constante con clamp, cancelación en edición y verificación sin temporales huérfanos, archivo modificado externamente, backup y preservación de timestamps, y metadatos desconocidos con `aac_stereo_44100_metadata.m4a`.
- Pruebas: `cargo test --workspace --all-targets` verde (9 tests nuevos de edición AAC, 6 de análisis AAC, 9 de FFI, 24 de motor, 114/114 golden CLI y 101/101 Fase 2), `cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --all -- --check` limpios.
- Criterio de aceptación de 5.4 cumplido: solo cambian `global_gain` y metadatos gestionados; verificación posterior obligatoria; rollback y cancelación sin temporales huérfanos; undo funcional con advertencia y paridad con el oráculo.

## 15. Cierre de la subfase 5.5 (2026-12-17)

- Motor: `FormatBackend::validate` (implementado en `AacBackend`) devuelve `StreamInfo` sin decodificar; `FileOutcome` expone `stream: Option<StreamInfo>` y lo puebla en análisis/edición y en undo/etiquetas; las solicitudes de escritura añaden `backup_aac` para crear copia automática solo en AAC sin alterar el comportamiento MP3; `apply` y ganancia constante AAC emiten `AacUndoNotBitExact`; `run_compat_with_formats` se exporta para la CLI.
- Compatibilidad AAC: `mp3gain-cli` registra `AacBackend` + `Mp3Backend` e inyecta el registro en `run_compat_with_formats`; cubre detección, rechazos con mensajes legados (ALAC, multi-audio, DRM, no-MP4), `-s i` ignorado, `-w` ignorado (sin wrap), `-l` solo estéreo, `-p`, `-s c/d/r/u`, `-o`, undo, aplicación con/sin etiquetas y álbum mixto MP3+AAC. Los 25 golden AAC se verifican 25/25 con `golden_aac_compat.rs` y con `mp3gain-harness check-aac-golden` usando el binario de la CLI; pruebas extra cubren álbum mixto (-8,34/-8,85/-8,84 dB), `-s i` con hash golden `2c896ecc…`, wrap con `-w`, `-l` en 5.1 y `-p`.
- CLI moderna: `analyze`, `apply`, `undo`, `tag show/set/delete` usan el registro mixto; backup automático para AAC por defecto con `--no-backup` (desactivable) y `--backup` para forzar todos los formatos, sin copias automáticas en MP3; `--tag-format` resuelve `auto`→`ilst`, `none`→sin etiquetas y `ape`/`id3v2` sobre AAC devuelve error de uso (código 2); `--jobs` conserva la serialización AAC; `apply` usa `GainRangePolicy::Clamp`; códigos 0/1/2/3 sin cambios.
- Salidas e i18n: JSON `schema_version: 1` añade `format` (`mp3`/`aac`) y, para AAC, `codec`, `channels` y `sample_rate_hz` (nulos en MP3); CSV añade `format` como última columna; nuevas claves en inglés/español en `mp3gain-i18n` para `gain_range_clamped`, `aac_undo_not_bit_exact`, `aac_tag_format_unsupported`, `tag_format_none`, `album_failed` y rechazos AAC/MP3 (`error_drm`, `error_alac`, `error_he_aac`, `error_multi_audio`, `error_no_samples`, `error_gain_range`, `error_invalid_channel_gain`, `error_invalid_container`, `error_unsupported_format`, `error_no_valid_frames`, `error_truncated_frame`), además de la ayuda con AAC y `--no-backup`.
- Pruebas: `golden_aac_compat.rs` 4/4 (25 golden AAC + álbum mixto + switches `-s i`/`-w`/`-l` + timestamps `-p`), `golden_compat.rs` 114/114 MP3, `modern_cli.rs` 15/15 (6 pruebas nuevas de AAC, mixto, backup, etiquetas y rechazos), `mp3gain-aac` 24, `mp3gain-engine` 24, `mp3gain-i18n` 3; `cargo test --workspace --all-targets`, `cargo clippy --workspace --all-targets --all-features -- -D warnings` y `cargo fmt --all -- --check` verdes en Windows y en contenedor Linux Ubuntu 24.04 (engine, aac y cli).
- CI: el job `aac-oracle` añade la comprobación de `check-aac-golden` con el binario `mp3gain` de la CLI Rust.
- Criterio de aceptación de 5.5 cumplido: paridad AAC de compatibilidad verificada contra los golden del oráculo, CLI moderna con AAC, backup/etiquetas/salidas/i18n y 114/114 golden MP3 intactos.

## 16. Cierre de la subfase 5.6 (2026-12-17)

- Registro mixto y dependencia: `mp3gain-gui` depende de `mp3gain-aac` (GPL-2.0-or-later) y construye el registro AAC+MP3 en [`crates/mp3gain-gui/src/formats.rs`](../crates/mp3gain-gui/src/formats.rs); los trabajos de análisis, mutación y vista previa usan las variantes `*_with_formats` y `GainRangePolicy::Clamp` para AAC.
- Gestión de archivos: el diálogo de archivos filtra `.mp3/.m4a/.mp4/.m4v`; DnD y el escaneo de carpetas admiten las extensiones de audio soportadas (incluida `.m4p` para reportar el rechazo DRM); el formato se detecta por contenido con el registro mixto y se muestra en la nueva columna `Format` y en el panel de detalles (`AAC-LC · Hz · canales`). `load_row_metadata` lee etiquetas `ilst` y valida el flujo AAC sin decodificar audio.
- Flujo AAC: análisis de pista/álbum/peak y álbum mixto MP3+AAC, aplicación, ganancia constante, undo y borrado con el backend AAC; `GainRangePolicy::Clamp` recorta pasos fuera de 0–255 con aviso; `wrap` no se aplica a AAC en la actualización visual; el borrado explícito de etiquetas se respeta aunque la preferencia de formato sea `none`.
- Backup y advertencias: nueva preferencia aditiva `backup_aac` (por defecto `true`, tolerante en JSON v1 sin la clave) que activa el backup automático solo para AAC y no altera MP3; la vista previa y el resumen muestran la advertencia de undo AAC no bit a bit (`aac_undo_not_bit_exact`), el backup efectivo y, si la preferencia es APE/ID3v2 con AAC, el aviso de sustitución por `ilst` (`gui_aac_tag_format_fallback`). Los rechazos se muestran con claves i18n en/es (DRM, ALAC, HE-AAC, multi-audio, sin muestras, contenedor inválido, rango de ganancia, canal, formato, frames).
- i18n: nuevas claves en inglés/español para formato, backup AAC, fallback `ilst`, pista de ayuda de formato de etiqueta y textos actualizados de archivo no soportado y Acerca de.
- Pruebas: 19 pruebas nuevas en `mp3gain-gui` (64 en total): ingestión AAC/Unicode, escaneo de carpetas, metadatos `ilst`, indicador de formato, análisis AAC contra golden, álbum mixto, apply con backup por defecto y undo desde el resumen, desactivación de backup y no regresión MP3, fallback APE→`ilst`, clamp de rango en ganancia constante, borrado AAC con y sin `none`, aplicación mixta MP3+AAC, rechazos localizados sin escritura y persistencia de `backup_aac`. `mp3gain-i18n` 3/3; 114/114 golden MP3 y 101/101 de Fase 2 intactos.
- Criterio de aceptación de 5.6 cumplido: flujo AAC completo en tests headless; advertencia visible en vista previa y resumen; preferencias persistentes; sin regresiones MP3.

## 17. Cierre de la subfase 5.7 (2026-12-17)

- **Fuzzing AAC:** nuevo target [`fuzz/fuzz_targets/aac.rs`](../fuzz/fuzz_targets/aac.rs) en el crate `fuzz`: ignora entradas de más de 1 MiB, ejecuta `probe`/`read_tags`, analiza con cancelación tras dos frames y aplica ganancia solo si `probe` acepta la entrada. `fuzz/Cargo.toml` añade `mp3gain-aac` y el bin `aac`; `.github/workflows/fuzz.yml` incorpora `aac` a la matriz, instala `build-essential` e instrumenta el vendor C/C++ con `CFLAGS`/`CXXFLAGS=-fsanitize=address` y `-max_len=1048576`. El target compila con `cargo check --manifest-path fuzz/Cargo.toml --bin aac` (Windows MSVC).
- **Property tests:** [`crates/mp3gain-aac/tests/proptest_aac.rs`](../crates/mp3gain-aac/tests/proptest_aac.rs) con 96 casos por propiedad: bytes arbitrarios (probe, etiquetas y `apply_gain` sin salida ni modificación), prefijos truncados del fixture válido (rechazo), mutaciones aleatorias de un MP4 válido (sin pánicos ni bloqueos) y ruido con cabecera `ftyp` (sin errores internos).
- **Endurecimiento:** [`crates/mp3gain-aac/tests/hardening.rs`](../crates/mp3gain-aac/tests/hardening.rs) cubre un archivo con caja `free` de 4 MiB (probe, análisis y edición correctos con valores golden), un no-MP4 de 8 MiB rechazado sin leerlo completo, una ruta > 260 caracteres con Unicode (probe, etiquetas y `apply_gain`), concurrencia mixta serializada y rutas inexistentes/directorios. [`engine_edit.rs`](../crates/mp3gain-aac/tests/engine_edit.rs) añade entrada inexistente, destino de solo lectura en Windows y directorio sin escritura en Unix (saltando el caso si se ejecuta como root), verificando original intacto y ausencia de temporales huérfanos.
- **Correcciones de robustez:** `extended_win32_path` del shim no vuelve a prefijar rutas que ya son `\\?\` o `\\.\`; en Windows, si `persist` falla se limpia el atributo de solo lectura del temporal para que `TempPath` pueda eliminarlo.
- **Auditoría `unsafe`:** [`docs/07-auditoria-unsafe-aac.md`](07-auditoria-unsafe-aac.md) documenta la superficie (solo `src/ffi.rs`), la ABI C, los invariantes de punteros/longitudes/callbacks/serialización, la validación previa del MP4 (tope de 64 MiB para `moov`), la captura de excepciones y las pruebas asociadas. `mp3gain-aac` activa `#![deny(clippy::undocumented_unsafe_blocks)]` y todos los bloques `unsafe` llevan `// SAFETY:`.
- **ASan:** [`scripts/run_asan.sh`](../scripts/run_asan.sh) instrumenta el vendor C/C++ con AddressSanitizer y enlaza los tests de `mp3gain-aac`; CI incorpora el job `asan` en Ubuntu con `build-essential`.
- **Pruebas y verificación local (Windows MSVC):** `cargo test -p mp3gain-aac` verde (9 FFI + 6 análisis + 11 edición + 5 endurecimiento + 4 property), `cargo clippy --workspace --all-targets --all-features -- -D warnings` y `cargo fmt --all -- --check` limpios; golden MP3 (114/114), Fase 2 (101/101) y AAC (25/25) intactos. `cargo-deny` y `cargo-audit` no están instalados en el entorno local y quedan cubiertos por CI.
- Criterio de aceptación de 5.7 cumplido: sin pánicos ni cierres con entradas corruptas en fuzz/property/stress; sin temporales huérfanos; `unsafe` auditado y documentado.

## 18. Cierre de la subfase 5.8 (2026-12-17)

- **CI:** `.github/workflows/fuzz.yml` con matriz `[scan, edit, tags, aac]`; `.github/workflows/ci.yml` añade el job `asan`, manteniendo `fmt`, `clippy`, `test` en Windows/Ubuntu/macOS, `gui`, `msrv` 1.85, `deny`, `audit`, `legacy-oracle` y `aac-oracle` (incluido `check-aac-golden` con el binario Rust).
- **Documentación:** [`README.md`](../README.md) actualiza el estado a Fase 5 completada, añade comandos de fuzz/ASan y enlaza la auditoría `unsafe`; [`docs/01-compatibilidad.md`](01-compatibilidad.md) explicita las limitaciones y la matriz de endurecimiento; [`ADR 0006`](adr/0006-aac-mp4-ffi-y-backend-de-formato.md) registra las notas de 5.7/5.8 y las limitaciones conocidas; `NOTICE`, `LICENSE-*` y `vendor/PROVENANCE.md` ya reflejan las licencias y atribuciones de FAAD2 2.7 y mp4v2 r355 (MPL-1.1/LGPL-2.0 documentadas).
- **Verificación final:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-targets`, `cargo +1.85.0 check --workspace --all-targets`, `verify-phase2-golden` (101/101), `golden_compat` (114/114), `verify-aac-golden`/`check-aac-golden` (25/25) y `verify-corpus` (20/20) verdes en Windows MSVC, y `cargo check --manifest-path fuzz/Cargo.toml --bin aac` para el target de fuzz. La compilación y los tests en Linux/macOS, `cargo-deny`, `cargo-audit`, el oráculo AAC y los jobs de fuzz/ASan quedan a cargo de GitHub Actions.
- Criterio de aceptación de 5.8 cumplido: CI multiplataforma y documentación actualizadas; alcance y limitaciones explícitos; plan cerrado.
