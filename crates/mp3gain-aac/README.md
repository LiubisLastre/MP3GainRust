# mp3gain-aac

Crate `GPL-2.0-or-later` con el soporte de **AAC-LC en MP4/M4A/M4V** para el
rewrite de MP3Gain. Encapsula una capa FFI sobre **FAAD2 2.7** y **mp4v2 r355**
vendorizados (ver [`vendor/PROVENANCE.md`](vendor/PROVENANCE.md)) y expone una
API Rust segura.

## API pública

- `probe(&Path) -> Result<AacInfo, AacError>`: valida contenedor y códec y
  devuelve sample rate, canales reales, canales de decodificación y número de
  muestras. Rechaza DRM (`.m4p`/`drms`), ALAC, HE-AAC/SBR, MP4 truncado o
  fragmentado, archivos sin `ftyp` y archivos con más de un track de audio.
- `analyze(&Path, on_pcm, on_progress) -> Result<AacAnalysis, AacError>`:
  decodifica en streaming con FAAD2 (PCM `double` intercalado, `FAAD_FMT_DOUBLE`),
  calcula `min/max` de `global_gain` (ignorando el valor 0) y la máxima amplitud
  escalada a 32768. Los callbacks devuelven `true` para continuar y `false` para
  cancelar.
- `read_tags(&Path) -> Result<AacTags, AacError>`: lee las siete etiquetas
  ReplayGain freeform `ilst` (`----`, `mean = com.apple.iTunes`).
- `apply_gain(input, output, left_steps, right_steps, updates, clear_mask, progress)`:
  modifica `global_gain` (sin wrap; error si sale de 0–255) y etiquetas sobre
  una copia de trabajo y escribe el temporal optimizado con `MP4Optimize`.
- `write_tags` y `clear_tags`: variantes sin cambio de ganancia.

`AacInfo::channels` / `AacAnalysis::channels` son los canales reales del track
según el contenedor; `decode_channels` son los canales del PCM entregado por
FAAD2. FAAD2 2.7 upmixea mono a 2 canales por PS implícito, comportamiento que
se conserva para coincidir con AACGain (el análisis de mono debe hacerse con
`decode_channels`).

## Backend para el motor

`AacBackend` implementa el trait `mp3gain_engine::FormatBackend` y se registra
junto a `Mp3Backend` para análisis de pista, álbum, peak y álbumes mixtos
MP3+AAC. La detección es por contenido (`ftyp` en el offset 4) o por extensión
`.m4p` (rechazo DRM), el progreso porcentual se mapea a
`ProgressStage::Decode` y la cancelación se propaga por el callback del shim.
Este crate depende de `mp3gain-engine` (LGPL); el motor no depende de
`mp3gain-aac`.

## Edición atómica y etiquetas

`AacBackend` implementa también la edición del trait del motor: resuelve
`auto`→`ilst` y `none`→sin etiquetas (rechaza `ape`/`id3v2`), lee y escribe
las siete etiquetas freeform `ilst` con los formatos `%-.2f` y `%d,%d`
(`replaygain_undo` como `left,right`) y aplica ganancia con `edit_file_atomic`:
copia temporal en el mismo directorio, `MP4Modify` + `MP4Optimize`, verificación
de estructura, re-análisis de `min/max`, etiquetas y huella de metadatos no
gestionados, `fsync`, permisos/timestamps opcionales y reemplazo atómico con
`persist`. El shim devuelve `modified_fields`, `min_gain` y `max_gain` para la
verificación y expone `metadata_fingerprint` para comparar los `ilst`
desconocidos (carátulas, título, artista, etc.).

## Compilación

`build.rs` usa el crate `cc` y compila sin CMake ni autotools:

1. shim C++ propio (`shim/mp3gain_aac_ffi.cpp`, avisos activados);
2. mp4v2 r355 + `MP4MetaFile` (C++);
3. `decoder.c`/`syntax.c` modificados de AACGain (C);
4. FAAD2 2.7 `libfaad` (C).

Requiere un compilador C y C++ (MSVC/Visual Studio Build Tools en Windows,
GCC o Clang en Linux/macOS). El MSRV del crate es 1.85 (el de `cc` es 1.65).

## Seguridad

- `unsafe` confinado a [`src/ffi.rs`](src/ffi.rs), documentado con comentarios
  `// SAFETY:` y con `#![deny(clippy::undocumented_unsafe_blocks)]`; el resto
  del crate es seguro. La auditoría completa está en
  [`docs/07-auditoria-unsafe-aac.md`](../../docs/07-auditoria-unsafe-aac.md).
- Todas las llamadas FFI se serializan con un mutex de proceso porque las
  copias modificadas de `decoder.c`/`syntax.c` usan el estado global
  `theGainData`.
- El shim no llama a `exit()`, captura excepciones C++ en la frontera, valida
  el layout de cajas MP4 antes de mp4v2 (evita el segfault del legado con
  archivos truncados) y rechaza `mvex` (MP4 fragmentado); la lectura de `moov`
  está acotada a 64 MiB.
- Los callbacks FFI capturan pánicos con `catch_unwind` y los convierten en
  cancelación.
- En Windows las rutas UTF-8 se convierten a UTF-16 y se usan APIs wide
  (`CreateFileW`, `FindFirstFileW`, `GetFileAttributesExW`,
  `_wrename`/`_wremove`) con prefijo `\\?\` para rutas largas; el prefijo no
  se duplica si la ruta ya es extendida.
- Si `persist` falla en Windows se restaura el atributo de escritura del
  temporal para que pueda eliminarse sin dejar restos.

## Pruebas

```sh
cargo test -p mp3gain-aac
cargo test -p mp3gain-aac --test proptest_aac --test hardening

# En Linux/macOS con compilador C/C++:
bash scripts/run_asan.sh
```

Usa el corpus versionado de `tests/corpus/aac/` (no requiere FFmpeg ni el
oráculo): probe de variantes AAC-LC, rechazos, análisis contra valores golden,
lectura/escritura/borrado de etiquetas, aplicación de ganancia, cancelación,
rutas Unicode y serialización concurrente. [`tests/engine_analysis.rs`](tests/engine_analysis.rs)
cubre el backend AAC en `mp3gain-engine`: análisis de los 10 fixtures frente a
golden, `-x`, álbum, mezcla MP3+AAC frente al oráculo, cancelación sin
escrituras, determinismo secuencial/paralelo y errores neutrales.
[`tests/engine_edit.rs`](tests/engine_edit.rs) cubre la edición atómica:
round-trip de etiquetas, clamp/error de rango, ganancia constante con clamp,
cancelación en edición y verificación sin temporales huérfanos, archivo
modificado externamente, backup/timestamps, metadatos desconocidos, fallos de
E/S (solo lectura en Windows, directorio sin escritura en Unix), entrada
inexistente y paridad exacta de hashes normalizados con los golden del oráculo.
[`tests/proptest_aac.rs`](tests/proptest_aac.rs) cubre entradas arbitrarias,
truncadas y mutadas; [`tests/hardening.rs`](tests/hardening.rs) cubre archivos
grandes con buffers acotados, rutas de más de 260 caracteres, concurrencia
mixta y rutas inválidas. El target de fuzz [`fuzz_targets/aac.rs`](../../fuzz/fuzz_targets/aac.rs)
se ejecuta en el workflow `fuzz.yml` junto al resto de targets.
