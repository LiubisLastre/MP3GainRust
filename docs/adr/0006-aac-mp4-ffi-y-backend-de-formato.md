# ADR 0006 — AAC/MP4 vía FFI vendorizada y backend de formato inyectado

- **Fecha:** 2026-12-17
- **Estado:** aceptado y completado (2026-12-17); subfases 5.0–5.8 implementadas (2026-12-17)
- **Fase:** 5 (AAC/MP4)

## Contexto

Las Fases 0–4 dejaron un núcleo Rust seguro, ReplayGain clásico, edición lossless de MP3, etiquetas APE/ID3v2/ID3v1/Lyrics3v2, motor compartido, CLI de compatibilidad y moderna y GUI Iced. Falta el soporte de **AAC en contenedor MP4/M4A/M4V** que AACGain 1.9 añadió al legado.

El legado AACGain ([`aacgain.cpp`](../../legacy/aacgain/aacgain.cpp), [`syntax.c`](../../legacy/aacgain/syntax.c), [`decoder.c`](../../legacy/aacgain/decoder.c), [`MP4MetaFile.cpp`](../../legacy/aacgain/MP4MetaFile.cpp)) funciona así:

- Detecta MP4 por el átomo `ftyp` en el offset 4 y rechaza `.m4p` (DRM), Apple Lossless (`alac`) y HE-AAC/SBR (`sbr_present_flag`).
- Decodifica cada muestra AAC con una copia modificada de FAAD2 2.7 para analizar PCM y capturar los offsets de los campos `global_gain` y sus valores `min/max` (ignorando `global_gain == 0`).
- Modifica los bits de `global_gain` dentro de las muestras con mp4v2 r355 y `MP4MetaFile::ModifySampleByte`; no permite wrap y falla si un valor saldría de 0–255.
- Guarda las 7 etiquetas ReplayGain como etiquetas freeform de iTunes (`moov.udta.meta.ilst.----`, `mean = com.apple.iTunes`) con formatos `%-.2f` y `%d,%d`; `replaygain_undo` es `left,right`.
- Copia a un temporal, modifica, ejecuta `MP4Optimize` y reemplaza con `remove` + `rename`; no es atómico. El undo no queda bit a bit idéntico al original.
- Usa un estado global `theGainData` no reentrante y rutas de error con `exit(1)`.

Restricciones y brechas detectadas:

- Las reglas del proyecto confirman para la primera fase AAC una **capa FFI sobre AACGain (FAAD2 + mp4v2)** y dejan el port nativo en Rust para más adelante.
- El repositorio solo contiene los archivos propios de AACGain; **FAAD2 2.7 y mp4v2 r355 no están versionados** y el README legado exige esas versiones exactas por las copias modificadas de `decoder.c`/`syntax.c`.
- `mp3gain-engine` es LGPL-2.1-or-later y la integración AAC es GPL-2.0-or-later; el motor no puede depender directamente del crate GPL sin cambiar de licencia.
- FAAD2 2.7 es GPL-2.0-or-later. En mp4v2 r355, la verificación del vendor (2026-12-17) encontró que las cabeceras de las fuentes declaran **MPL-1.1** (con copyright de Cisco Systems, Ximpo Group y colaboradores) mientras que el archivo `COPYING` es **LGPL-2.0**; la FSF considera MPL-1.1 incompatible con GPL-2.0, combinación que el AACGain legado ya heredaba y que se documenta en `NOTICE`.
- Las reglas exigen escritura atómica verificada, `unsafe` encapsulado y documentado, ausencia de pánicos, MSRV 1.85 y CI en Windows, Linux y macOS. mp4v2 usa rutas `char*` que en Windows no soportan Unicode.

## Decisión

1. **Alcance:** la Fase 5 entrega el soporte AAC completo: backend AAC en el motor, modo de compatibilidad histórico, CLI moderna, GUI Iced, etiquetas `ilst`, undo con advertencia, backup, oráculo/golden, CI multiplataforma y documentación.
2. **FFI vendorizada:** se vendorizan en `crates/mp3gain-aac/vendor/` las fuentes fijadas FAAD2 2.7 (`libfaad`), `decoder.c` y `syntax.c` de AACGain, mp4v2 r355 con [`mp4v2.patch`](../../legacy/aacgain/mp4v2.patch) aplicado y `MP4MetaFile`. Un `PROVENANCE.md` registra origen, versión y SHA-256 de cada fuente.
3. **Shim propio:** se escribe un shim C++ con ABI C y handles opacos; **no se invoca `aacgain.cpp` tal cual**. El shim elimina `exit(1)` y el estado global, valida punteros y longitudes, captura excepciones C++ en la frontera, devuelve errores tipados y expone callbacks de progreso y cancelación. Las operaciones AAC se serializan con un mutex de proceso; MP3 conserva su paralelismo.
4. **Build sin CMake:** `build.rs` con el crate `cc` compila C11 (FAAD2, `decoder.c`, `syntax.c`) y C++17 (mp4v2, shim) con flags por compilador (MSVC/GCC/Clang) y cabeceras de configuración generadas y versionadas. Los avisos del vendor se silencian; el shim se compila con avisos estrictos.
5. **Contingencia híbrida:** si mp4v2 r355 no compila de forma mantenible en MSVC/Clang modernos o se veta su licencia, se aplica el plan híbrido: FFI solo con FAAD2 2.7 modificado (decodificación y captura de `global_gain`) y lector/escritor MP4 con etiquetas `ilst` en Rust puro en un crate `mp3gain-mp4`.
6. **Licencias y atribución:** `mp3gain-aac` es GPL-2.0-or-later; FAAD2 2.7 es GPL-2.0-or-later (su `COPYING` incluye el aviso histórico de Nero/Ahead que prohíbe usos no-GPL) y no presenta conflicto. La verificación de mp4v2 r355 (2026-12-17) confirmó cabeceras **MPL-1.1** con `COPYING` **LGPL-2.0**; se conservan ambos textos, la atribución completa a Glen Sawyer, David Lasker, Cisco Systems, Ximpo Group y colaboradores en `NOTICE` y en `vendor/PROVENANCE.md`, y se mantiene la combinación adoptada en el legado conforme a la decisión del proyecto. El port nativo en Rust se evalúa preliminarmente en este ADR y se difiere.
7. **Motor LGPL con backend inyectado:** `mp3gain-engine` conserva LGPL-2.1-or-later y define un trait/registro de backend de formato. La CLI y la GUI (GPL-2.0-or-later) dependen de `mp3gain-engine` y de `mp3gain-aac` e inyectan los backends MP3 y AAC, incluida la mezcla MP3+AAC en un mismo álbum. El backend MP3 se adapta a las funciones actuales sin cambiar comportamiento ni golden.
8. **Crate AAC:** `mp3gain-aac` (GPL-2.0-or-later) expone una API Rust segura: `probe`, análisis con PCM en streaming, escaneo de `global_gain`, lectura/escritura/borrado de etiquetas `ilst` y aplicación de ganancia a un temporal. `unsafe` queda confinado al módulo FFI con comentarios `// SAFETY:` y pruebas; el resto del crate es seguro.
9. **Análisis AAC:** detección por `ftyp`; un solo track de audio (se permiten vídeos con un único track de audio); rechazo de DRM, ALAC y HE-AAC/SBR. El PCM `double` de FAAD2 se mapea como el legado (mono, estéreo, 5.1 con `SQRTHALF`, resto como media), se escala ×32768 y alimenta `mp3gain-replaygain`; `peak = max|s| * 32768`; `min/max` de `global_gain` ignorando 0. El álbum mixto MP3+AAC reutiliza el mismo acumulador y el reinicio por frecuencia de muestreo del legado. `-x` omite `AnalyzeSamples` pero conserva peak y min/max.
10. **Edición lossless:** solo se modifican los bits de `global_gain` de cada muestra y las etiquetas gestionadas; `global_gain == 0` no se toca. Sin wrap: en compatibilidad, desbordar 0–255 produce el error legado `Wrap while modifying gain`; en CLI moderna y GUI se limita/clamp al máximo válido con advertencia. `-l` por canal solo en estéreo. Se mantienen los pasos de 1.5 dB, el volumen objetivo y el plan de clipping.
11. **Etiquetas `ilst`:** mismas 7 claves ReplayGain en etiquetas freeform de iTunes (`----`, `mean = com.apple.iTunes`) con formatos `%-.2f` y `%d,%d`; lectura tolerante; actualización/borrado solo de esas claves preservando el resto de `ilst` y átomos desconocidos. `auto` resuelve a `ilst`; `none` no escribe etiquetas; `ape`/`id3v2` explícitos en CLI moderna sobre AAC son error de uso; en GUI se avisa y se usan `ilst`; en compatibilidad `-s i` se ignora.
12. **Undo y backup:** se porta la semántica de `changeGainAndTag`/`replaygain_undo` (`left,right`) de AACGain. El undo no es bit a bit idéntico: en CLI moderna y GUI se muestra advertencia y se activa backup automático por defecto para AAC (desactivable con opción/preferencia); en modo compatibilidad se conserva exactamente el comportamiento y la salida del legado, sin backup automático ni mensajes nuevos.
13. **Escritura atómica verificada:** copia temporal en el mismo directorio, modificación de `global_gain` y etiquetas en una pasada, `MP4Optimize` a un temporal final, reapertura y verificación (contenedor, track, configuración de códec, número de muestras, ganancias esperadas y etiquetas, metadatos no gestionados), `fsync`, preservación opcional de permisos y timestamps y `rename` atómico. En error o cancelación se eliminan temporales y el original queda intacto; nunca se usa `remove` + `rename`.
14. **Rechazos:** DRM (`.m4p`), Apple Lossless (`alac`), HE-AAC/SBR, AAC crudo/ADTS, más de un track de audio, MP4 fragmentado, archivos sin muestras y truncados/corruptos producen error claro con archivo, operación y causa, sin escritura ni pánico.
15. **Salidas y CLI:** el modo compatibilidad acepta AAC con la paridad de AACGain (`-o` sin cambios, opciones históricas, `/t` y `/f` ignorados, `-w` no habilita wrap, `-s i` ignorado, mezcla de álbum). La CLI moderna admite AAC en `analyze`/`apply`/`undo`/`tag`; JSON schema 1 aditivo con `format` (`mp3`/`aac`) y campos AAC (`codec`, `channels`, `sample_rate_hz`); CSV con columna `format` al final; códigos de salida 0/1/2/3 iguales a Fase 3; textos nuevos en inglés y español.
16. **GUI:** filtros, DnD y escaneo de `.mp4`/`.m4a`/`.m4v` con detección por contenido; indicador de formato; advertencia de undo AAC en vista previa y resumen; backup por defecto para AAC con preferencia opcional y tolerante en el JSON v1; preferencia de formato de etiqueta con aviso y uso de `ilst`; tests headless e i18n en/es.
17. **Rutas Unicode y largas:** se parchea el I/O de mp4v2 en Windows para convertir UTF-8 a UTF-16 (`_wfopen`/`_wopen`) y soportar el prefijo `\\?\`; pruebas con nombres Unicode y largos.
18. **Oráculo, corpus y golden:** `scripts/build_aac_oracle.sh` construye AACGain 1.9 en CI Ubuntu desde fuentes fijadas con SHA-256 (`AACGAIN_LEGACY_BIN`), con fallback documentado de contenedor fijado y `ENVIRONMENT.txt`. `scripts/gen_aac_corpus.sh` genera el corpus M4A versionado en `tests/corpus/aac/` con FFmpeg AAC-LC de versión documentada y fixtures de rechazo. Los golden se versionan en `tests/golden-aac/`; tolerancias: ≤ 0,01 dB en ganancias y peak, `min/max` exactos, y edición/undo comparados funcionalmente (decodificación equivalente y etiquetas).
19. **Pruebas y CI:** unitarias, property-based, fuzz sobre el wrapper, fallos inyectados, cancelación en cada etapa, concurrencia, archivos grandes con buffers acotados, CI Windows/Linux/macOS con MSRV 1.85, `cargo fmt`, `cargo clippy -- -D warnings`, `cargo-deny` y `cargo-audit`, manteniendo 114/114 golden de CLI y 101/101 de Fase 2.
20. **Documentación:** [`docs/06-plan-fase-5.md`](../06-plan-fase-5.md), este ADR, `README.md`, [`docs/01-compatibilidad.md`](../01-compatibilidad.md), `NOTICE`, paridad y limitaciones conocidas.

## Consecuencias

- La paridad de contenedor y etiquetas con AACGain es alta al reutilizar FAAD2 2.7 y mp4v2 r355, y el mismo decodificador elimina diferencias de tolerancia frente al oráculo.
- El motor sigue siendo LGPL y reutilizable; la CLI y la GUI comparten el mismo backend AAC y las mismas reglas de análisis, edición, etiquetas, backup y undo.
- La escritura deja de ser `remove` + `rename` como en el legado y pasa a ser atómica y verificada, con limpieza de temporales ante errores y cancelación.
- El vendor de C/C++ añade tamaño al repositorio, tiempo de compilación y riesgo de compilación en compiladores modernos; se mitiga con parches acotados, CI temprano y la contingencia híbrida.
- La convivencia GPL-2.0-or-later con MPL-1.1 (mp4v2) hereda el arreglo del legado; la verificación del texto exacto de licencia quedó documentada en 5.2 (cabeceras MPL-1.1 y `COPYING` LGPL-2.0) y en `NOTICE`/`vendor/PROVENANCE.md`.
- Las operaciones AAC se serializan por el estado global heredado de FAAD2/syntax; `--jobs` paraleliza MP3 y encola AAC en orden determinista.
- El undo AAC no es bit a bit idéntico; la advertencia visible y el backup por defecto reducen el riesgo para el usuario.
- El port nativo en Rust queda diferido y sujeto a una evaluación posterior con criterios explícitos.

## Evaluación preliminar del port nativo en Rust (diferida)

Se evaluarán alternativas nativas cuando el coste de mantenimiento de las fuentes C/C++ o los avisos de seguridad lo justifiquen. Criterios y riesgos a considerar:

- **Decodificación AAC:** un decodificador Rust (por ejemplo `symphonia`) debería reproducir las tolerancias de ganancia/peak frente a FAAD2; las diferencias de punto flotante entre decodificadores pueden afectar la tolerancia estricta y el percentil 95.
- **Captura de `global_gain`:** [`syntax.c`](../../legacy/aacgain/syntax.c) es una copia modificada de FAAD2 de ~2.700 líneas que recorre la sintaxis del `raw_data_block` para localizar los bits de `global_gain`; portarla a Rust es la parte más costosa y arriesgada.
- **Contenedor MP4:** un lector/escritor propio (o crates como `mp4`/`lofty`) debe cubrir tablas `stsc`/`stco`/`co64`, `ilst` freeform, metadatos desconocidos, vídeos con un solo track de audio y reubicación de `moov`/`mdat` sin corromper archivos.
- **Seguridad:** las librerías C sobre datos no confiables exigen fuzzing y aislamiento; un port Rust reduce esa superficie.
- **Criterios para revisar la decisión:** disponibilidad de un decodificador AAC Rust maduro con paridad verificada, aparición de vulnerabilidades en FAAD2/mp4v2, necesidad de compilación cruzada/WASM o aumento insostenible del coste de build.

Por ahora se mantiene la FFI vendorizada; este apartado se actualizará si se inicia la evaluación.

## Notas de implementación

### Subfase 5.1 — Oráculo, corpus y golden (2026-12-17)

- Oráculo: [`scripts/build_aac_oracle.sh`](../../scripts/build_aac_oracle.sh) construye AACGain 1.9 en Ubuntu desde FAAD2 2.7 (SHA-256 `939744dd2f72067fe9dccacf9077a4d4d4f7cf8bb3c4dead731419283fc55e79`) y mp4v2 r355 (SHA-256 `5b7d4e62df506b1246463da82cc2f02415eb462e6ccd5848f98f5cdcfc1f3d4f`) con `mp4v2.patch` y [`scripts/aac-oracle-patches/mp4v2-modern-compiler.patch`](../../scripts/aac-oracle-patches/mp4v2-modern-compiler.patch).
- Corpus: [`tests/corpus/aac/`](../../tests/corpus/aac/README.md) con 15 fixtures generados por [`scripts/gen_aac_corpus.sh`](../../scripts/gen_aac_corpus.sh) (FFmpeg 6.1.1, AAC-LC nativo) y `aac_stereo_44100_tagged.m4a` producido por el oráculo.
- Golden: 25 casos en [`tests/golden-aac/`](../../tests/golden-aac/README.md) con normalización de tiempos `mvhd`/`tkhd`/`mdhd`; subcomandos `verify-aac-golden` y `check-aac-golden` del harness y job `aac-oracle` en CI.
- Hallazgo: AACGain 1.9 segfaulta con `truncated.m4a` (exit 139); el shim de 5.2 lo rechaza de forma segura antes de mp4v2.

### Subfase 5.2 — Crate `mp3gain-aac` (2026-12-17)

- **Vendor y procedencia:** [`crates/mp3gain-aac/vendor/PROVENANCE.md`](../../crates/mp3gain-aac/vendor/PROVENANCE.md) registra origen, SHA-256 y parches. Contenido: FAAD2 2.7 (`libfaad`, `include`, `config.h` portable), mp4v2 r355 (`src`, `include`, `libplatform`, `libutil`, `config.h` portable) y archivos de `legacy/aacgain/` (`decoder.c`, `syntax.c`, `aacgaini.h`, `aacgainf.h`, `MP4MetaFile.cpp`, `MP4MetaFile.h`, `COPYING`).
- **Parches aplicados:** `vendor/patches/aacgain-mp4v2.patch` (transformación de `legacy/aacgain/mp4v2.patch`), `mp4v2-modern-compiler.patch` (`rtphint.cpp` y `Utility.cpp`), `mp4v2-portability.patch` (I/O UTF-16 y prefijo `\\?\` en Windows con `CreateFileW`, `FindFirstFileW`, `GetFileAttributesExW`, `_wrename`/`_wremove`; `<stdint.h>` en MSVC; sin `dllimport` por `_DLL`; macros `INT*_C` y `snprintf` corregidas) y `faad2-portability.patch` (`lrintf` de la CRT en MSVC x64/ARM64).
- **Licencias verificadas:** FAAD2 2.7 es GPL-2.0-or-later (el `COPYING` incluye el aviso histórico de Nero/Ahead sobre uso no-GPL). En mp4v2 r355 las cabeceras declaran MPL-1.1 (Cisco Systems, Ximpo Group y colaboradores) y el `COPYING` es LGPL-2.0; se conservan ambos textos y la atribución en `NOTICE`.
- **Build:** [`crates/mp3gain-aac/build.rs`](../../crates/mp3gain-aac/build.rs) usa `cc` (MSRV 1.65; el crate mantiene MSRV 1.85), con `cargo_metadata(false)`, C11 para FAAD2/`decoder.c`/`syntax.c` y C++17 para mp4v2/shim. Enlaza en orden `mp3gain_aac_shim` → `mp3gain_aac_mp4v2` → `mp3gain_aac_aacgain` → `mp3gain_aac_faad2`, más `ws2_32` en Windows o `stdc++`/`c++`/`m` en el resto; MSVC usa `/EHsc` y `_CRT_SECURE_NO_WARNINGS`. Los avisos del vendor se silencian; el shim se compila con avisos (y `-Wno-unused-parameter` en GCC/Clang por las cabeceras internas de mp4v2).
- **Shim y API:** [`shim/mp3gain_aac_ffi.h`](../../crates/mp3gain-aac/shim/mp3gain_aac_ffi.h) define la ABI C (códigos de estado tipados, structs de probe/análisis/etiquetas, callbacks y funciones `mp3gain_aac_probe`, `mp3gain_aac_analyze`, `mp3gain_aac_read_tags` y `mp3gain_aac_apply`). [`shim/mp3gain_aac_ffi.cpp`](../../crates/mp3gain-aac/shim/mp3gain_aac_ffi.cpp) valida el layout MP4 antes de mp4v2 (`ftyp` temprano, tamaños de caja, truncados y rechazo de `mvex`), captura excepciones C++ en la frontera, no llama a `exit()`, define/libera `theGainData` en cada operación y aplica las etiquetas en el orden del legado.
- **API Rust:** [`src/lib.rs`](../../crates/mp3gain-aac/src/lib.rs) expone `probe`, `analyze` (PCM en streaming), `read_tags`, `apply_gain`, `write_tags` y `clear_tags`; [`src/error.rs`](../../crates/mp3gain-aac/src/error.rs) define `AacError` con `thiserror`; `unsafe` queda confinado a [`src/ffi.rs`](../../crates/mp3gain-aac/src/ffi.rs) con comentarios `// SAFETY:`, mutex `AAC_LOCK` y callbacks que capturan pánicos con `catch_unwind`.
- **Canales:** FAAD2 2.7 upmixea mono a 2 canales por PS implícito; `AacInfo`/`AacAnalysis` separan `channels` (canales reales del track vía `MP4GetTrackAudioChannels`) de `decode_channels` (canales del PCM de FAAD2) para conservar el comportamiento de AACGain y rechazar `-l` por canal solo cuando el track real no es estéreo.
- **Rutas Unicode:** además del parche de mp4v2, el shim abre la entrada con ruta wide para la validación previa; las pruebas cubren nombres Unicode en `probe` y `apply_gain`.
- **Pruebas:** 9 tests de integración en [`tests/aac_ffi.rs`](../../crates/mp3gain-aac/tests/aac_ffi.rs) sobre `tests/corpus/aac/`: probe de 11 variantes AAC-LC, rechazos (ALAC, multi-audio, no-MP4, DRM, truncado, inexistente), análisis contra golden (base min 106/max 187/peak 28957.867188; 5.1 min 116/max 182/peak 22812.037109), etiquetas, aplicación/escritura/borrado, wrap y canal sin escribir, cancelación, ruta Unicode y concurrencia serializada. Verificadas el 2026-12-17 en Windows MSVC (Visual Studio 18) y Linux GCC (Ubuntu 24.04 en contenedor).
- **CI:** `build-essential` añadido a los jobs `clippy`, `test` (Linux), `gui` (Linux) y `msrv` para compilar el vendor; Windows y macOS usan sus compiladores preinstalados.
- Criterio de aceptación de 5.2 cumplido: compila y pasa tests con el vendor en Windows y Linux; FFI aislada y documentada; shim sin `exit()`; MSRV 1.85 cubierto por el job `msrv`.

### Subfase 5.3 — Backend de formato y análisis AAC/mixto (2026-12-17)

- **Core:** `AudioFormat`, `AudioCodec`, `StreamInfo` y `TrackAnalysis::stream` en `mp3gain-core`; variantes de error neutrales para rechazos AAC (DRM, ALAC, HE-AAC/SBR, múltiples tracks, contenedor inválido, ausencia de muestras y error de decodificación).
- **Backend MP3:** `mp3gain-mp3` expone `PcmStreamSink`, `Mp3StreamScan` y `decode_track_streaming`; `AlbumAnalyzer` se apoya en esa ruta sin cambiar valores (101/101 golden de Fase 2 intactos).
- **Motor:** [`crates/mp3gain-engine/src/format.rs`](../../crates/mp3gain-engine/src/format.rs) define `FormatBackend`, `PcmSink`, `BackendTrackOptions`, `BackendTrackResult`, `FormatRegistry`, `Mp3Backend`, `AlbumAccumulator` y `analyze_track_file_with_formats`; `workflow.rs` añade `analyze_paths_with_formats`. El motor sigue siendo LGPL y `FormatRegistry::default()` registra solo MP3; la detección por contenido (`ftyp` en offset 4, `.m4p` por extensión) vive en `AacBackend`.
- **AAC:** [`crates/mp3gain-aac/src/backend.rs`](../../crates/mp3gain-aac/src/backend.rs) implementa `AacBackend`, entrega el PCM `double` de FAAD2 al sumidero y traduce errores; `mp3gain-aac` depende de `mp3gain-engine`, no al contrario. El mapeo de canales y escalado legacy se centraliza en el motor (MP3 mono ×32768 y estéreo ×32767 con peak ×32768; AAC mono/estéreo ×32768, 5.1 `c,l,r,bl,br,lfe` con `SQRTHALF`, resto media y peak ×32768).
- **Verificación:** 10 casos de análisis AAC y 2 de peak dentro de ≤ 0,01 dB/peak con min/max exactos; álbum mixto MP3+AAC frente al oráculo (-8,84 dB, -6 pasos, peak 28957.867188, min 106, max 210); 114/114 golden de CLI y 101/101 de Fase 2 intactos; cancelación AAC sin escrituras y determinismo secuencial/paralelo.

### Subfase 5.4 — Edición lossless AAC, etiquetas `ilst`, undo y escritura atómica (2026-12-17)

- **Trait de edición:** `FormatBackend` añade `resolve_tag_format`, `read_replaygain` y `edit_track` (`BackendEditRequest`); nuevos `TagWrite::Ilst` y `ResolvedTagFormat::Ilst`. `Mp3Backend` delega en `tag_ops`/workflow existentes y `AacBackend` en `mp3gain-aac::edit`.
- **Lotes:** variantes `*_with_formats` para aplicar, ganancia constante, undo y mostrar/poner/borrar etiquetas; las funciones por defecto usan el registro solo MP3. `GainRangePolicy::Clamp` recorta pasos AAC con `OutcomeWarning::GainRangeClamped`; el undo AAC añade `OutcomeWarning::AacUndoNotBitExact`; el wrap `-w` se ignora en AAC.
- **Escritura atómica AAC** ([`crates/mp3gain-aac/src/edit.rs`](../../crates/mp3gain-aac/src/edit.rs)): copia de trabajo en el mismo directorio, `MP4Optimize` a temporal, verificación posterior (estructura, re-análisis de `min/max` frente a lo devuelto por el shim, etiquetas y huella de metadatos no gestionados), `fsync`, permisos/timestamps y `persist`; sin `remove`+`rename` y sin temporales huérfanos.
- **FFI:** `mp3gain_aac_apply` devuelve `modified_fields`/`min_gain`/`max_gain` en `mp3gain_aac_apply_info`; nueva `mp3gain_aac_metadata_fingerprint` para los metadatos `ilst` no gestionados.
- **Paridad:** hashes SHA-256 normalizados del motor iguales a los golden del oráculo para aplicar con etiquetas (`34ca1465…`), undo (`6f25a702…`) y borrar (`461b3130…`); 9 pruebas de edición AAC verdes en Windows y Linux.

### Subfase 5.5 — CLI de compatibilidad AAC y CLI moderna (2026-12-17)

- **Motor:** `FormatBackend::validate` (implementado en `AacBackend`) devuelve `StreamInfo`; `FileOutcome` añade `stream`; las solicitudes de escritura (`Apply`, `ConstantGain`, `Undo`, `TagSet`, `TagDelete`) añaden `backup_aac`; `apply`/ganancia constante AAC emiten `AacUndoNotBitExact`; `run_compat_with_formats` queda exportado.
- **Compatibilidad:** la CLI construye el registro mixto (`AacBackend` + `Mp3Backend`) y lo inyecta en `run_compat_with_formats`. Verificación 25/25 de `tests/golden-aac/manifest.tsv` con `golden_aac_compat.rs` y con el harness (`check-aac-golden` usando el binario de la CLI); pruebas adicionales cubren mezcla MP3+AAC, `-s i` ignorado (hash `2c896ecc…`), `-w` ignorado, `-l` en 5.1 y `-p`.
- **CLI moderna:** registro mixto en `analyze`/`apply`/`undo`/`tag`; `--backup`/`--no-backup` con backup AAC por defecto sin afectar a MP3; `--tag-format` sobre AAC (`ape`/`id3v2` = error de uso 2); `GainRangePolicy::Clamp` en `apply`; JSON schema 1 aditivo (`format`, `codec`, `channels`, `sample_rate_hz`) y CSV con `format` al final; avisos y rechazos AAC traducidos en inglés/español; códigos 0/1/2/3 intactos.
- **Pruebas:** `golden_aac_compat.rs` 4/4, `golden_compat.rs` 114/114, `modern_cli.rs` 15/15, `mp3gain-aac` 24, `mp3gain-engine` 24, `mp3gain-i18n` 3; workspace, clippy y fmt verdes en Windows y Linux (Ubuntu 24.04).
- **CI:** `aac-oracle` verifica además `check-aac-golden` con el binario `mp3gain` de la CLI.

### Subfase 5.6 — GUI AAC (2026-12-17)

- **Registro mixto:** `mp3gain-gui` (GPL-2.0-or-later) depende de `mp3gain-aac` y construye el registro AAC+MP3 en [`crates/mp3gain-gui/src/formats.rs`](../../crates/mp3gain-gui/src/formats.rs); los workers, la vista previa y la ejecución usan `*_with_formats` con `GainRangePolicy::Clamp` para AAC.
- **Archivos y formato:** diálogo filtrado para `.mp3/.m4a/.mp4/.m4v`, DnD/escaneo con extensiones de audio soportadas, detección por contenido y columna/panel de detalles con formato y códec; `load_row_metadata` valida el flujo AAC y lee `ilst` sin decodificar.
- **Flujo y preferencias:** análisis AAC y álbum mixto, apply/constante/undo/borrado AAC; `backup_aac` aditivo en JSON v1 (por defecto `true`, solo AAC, no afecta MP3); el borrado explícito de etiquetas funciona aunque el formato sea `none`; APE/ID3v2 sobre AAC se sustituye por `ilst` con aviso y `none` no escribe etiquetas.
- **Advertencias y errores:** vista previa y resumen muestran la advertencia de undo AAC no bit a bit y el backup efectivo; los rechazos AAC se traducen a claves i18n en/es.
- **Pruebas:** 64 tests headless en `mp3gain-gui` (19 nuevos de AAC, backup, fallback, clamp, borrado, rechazos y álbum mixto); 114/114 golden MP3 y 101/101 de Fase 2 intactos.

### Subfase 5.7 — Fuzzing, endurecimiento y seguridad (2026-12-17)

- **Fuzzing:** target `aac` en [`fuzz/fuzz_targets/aac.rs`](../../fuzz/fuzz_targets/aac.rs) con límite de 1 MiB, cancelación de análisis tras dos frames y aplicación de ganancia solo si `probe` acepta la entrada; el workflow `fuzz.yml` lo incluye en la matriz con `build-essential`, ASan en el vendor C/C++ y `-max_len=1048576`.
- **Property tests y endurecimiento:** [`tests/proptest_aac.rs`](../../crates/mp3gain-aac/tests/proptest_aac.rs) cubre bytes arbitrarios, truncados, mutaciones de un MP4 válido y ruido con `ftyp`; [`tests/hardening.rs`](../../crates/mp3gain-aac/tests/hardening.rs) y [`tests/engine_edit.rs`](../../crates/mp3gain-aac/tests/engine_edit.rs) cubren archivo grande con `free` de 4 MiB, no-MP4 de 8 MiB, rutas > 260 caracteres, concurrencia mixta, destino de solo lectura (Windows), directorio sin escritura (Unix), entrada inexistente y ausencia de temporales.
- **Correcciones:** el shim no duplica el prefijo extendido `\\?\`/`\\.\`; al fallar `persist` en Windows se restaura el atributo de escritura del temporal antes de limpiarlo.
- **Auditoría `unsafe`:** [`docs/07-auditoria-unsafe-aac.md`](../../docs/07-auditoria-unsafe-aac.md) documenta superficie, invariantes y verificación; el crate activa `#![deny(clippy::undocumented_unsafe_blocks)]`.
- **ASan:** [`scripts/run_asan.sh`](../../scripts/run_asan.sh) y job `asan` en CI Ubuntu.

### Subfase 5.8 — CI, documentación y cierre (2026-12-17)

- CI mantiene `fmt`, `clippy`, `test` (Windows/Ubuntu/macOS), `gui`, `msrv` 1.85, `deny`, `audit`, `legacy-oracle` y `aac-oracle`, y añade `asan`; `fuzz.yml` cubre `[scan, edit, tags, aac]`.
- README, `docs/01-compatibilidad.md`, este ADR y `docs/06-plan-fase-5.md` actualizados con el cierre, las limitaciones y la verificación ejecutada; `NOTICE` y `vendor/PROVENANCE.md` conservan las licencias y atribuciones verificadas.

## Limitaciones conocidas (cierre Fase 5)

- Solo AAC-LC en MP4/M4A/M4V con un único track de audio (incluidos vídeos con un solo track de audio). Fuera de alcance: DRM (`.m4p`), Apple Lossless (`alac`), HE-AAC/SBR, AAC crudo/ADTS, MP4 fragmentado, más de un track de audio, reproducción y port nativo en Rust (diferido).
- El undo AAC es funcional y conserva la semántica de AACGain (`replaygain_undo`), pero no es bit a bit idéntico; CLI moderna y GUI muestran advertencia y hacen backup automático por defecto (desactivable); el modo compatibilidad replica el comportamiento legado.
- Las operaciones AAC se serializan en el proceso por el estado global heredado de FAAD2/`syntax.c`; MP3 conserva el paralelismo con `--jobs`.
- El vendor C/C++ requiere compilador y superficie `unsafe` confinada/auditada; se cubre con fuzzing, property tests y ASan. La licencia MPL-1.1 de las cabeceras de mp4v2 y LGPL-2.0 de su `COPYING` se documentan en `NOTICE`/`PROVENANCE.md` conforme al legado.
- `cargo-deny`, `cargo-audit`, el oráculo AACGain y los jobs multiplataforma se ejecutan en GitHub Actions; el entorno local Windows valida fmt, clippy, tests, golden y corpus.

## Decisiones abiertas

Ninguna.
