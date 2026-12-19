# Auditoría de la frontera `unsafe` de `mp3gain-aac` (Fase 5.7)

- **Fecha:** 2026-12-17
- **Alcance:** [`crates/mp3gain-aac`](../crates/mp3gain-aac) y su shim C++ [`shim/mp3gain_aac_ffi.cpp`](../crates/mp3gain-aac/shim/mp3gain_aac_ffi.cpp)
- **Referencias:** [ADR 0006](adr/0006-aac-mp4-ffi-y-backend-de-formato.md), [`PROVENANCE.md`](../crates/mp3gain-aac/vendor/PROVENANCE.md), [`ffi.rs`](../crates/mp3gain-aac/src/ffi.rs), [`mp3gain_aac_ffi.h`](../crates/mp3gain-aac/shim/mp3gain_aac_ffi.h)

## 1. Superficie `unsafe`

El workspace declara `unsafe_code = "deny"` y todos los crates de producción usan
`#![forbid(unsafe_code)]` salvo `mp3gain-aac`, que lo permite **solo** en el
módulo [`src/ffi.rs`](../crates/mp3gain-aac/src/ffi.rs) mediante
`#[allow(unsafe_code)] mod ffi;`. El crate activa además
`#![deny(clippy::undocumented_unsafe_blocks)]` para exigir un comentario
`// SAFETY:` en cada bloque `unsafe`.

Inventario de elementos `unsafe` en `src/ffi.rs`:

| Elemento | Motivo | Invariantes |
|---|---|---|
| Declaraciones `extern "C"` (`mp3gain_aac_probe`, `_analyze`, `_read_tags`, `_metadata_fingerprint`, `_apply`) | Llamar al shim C++ con ABI C | Firmas y structs `#[repr(C)]` idénticos a `shim/mp3gain_aac_ffi.h`; llamadas siempre bajo `AAC_LOCK`; punteros válidos durante la llamada y no retenidos por el shim. |
| `progress_trampoline` | Callback C que invoca un closure Rust | `user` apunta a un closure vivo en la pila del llamador; `catch_unwind` impide desenrollar pánicos a través de C; devuelve `1` para cancelar. |
| `pcm_trampoline` | Recibir PCM `double` de FAAD2 | Comprueba `samples` nulo con `sample_count > 0`; construye el slice solo durante la llamada; `channels` se convierte con `try_from` y fallback 0; `catch_unwind` en la frontera. |
| Bloques `unsafe { mp3gain_aac_* }` | Llamada concreta a cada función C | Cada bloque tiene su comentario `// SAFETY:` y punteros a buffers de error de 512 bytes, structs de salida inicializados y rutas `CString` vivas hasta el retorno. |

No hay otros usos de `unsafe` en el workspace (los crates del núcleo, motor, CLI,
GUI, i18n y harness usan `#![forbid(unsafe_code)]`).

## 2. Invariantes de la frontera FFI

1. **Serialización:** todas las funciones del shim son síncronas y no
   reentrantes porque `decoder.c`/`syntax.c` de AACGain usan el global
   `theGainData`. `static AAC_LOCK: Mutex<()>` envuelve cada llamada; el shim
   instala un `GainDataGuard` con RAII por operación y lo libera al salir.
2. **Cadenas y rutas:** las rutas se convierten a `CString` UTF-8; una ruta no
   UTF-8 o con NUL devuelve `AacError::InvalidPath` sin llamar a C. En Windows el
   shim y mp4v2 convierten UTF-8 a UTF-16 y usan APIs wide, incluido el prefijo
   extendido `\\?\` (sin duplicarlo si ya está presente).
3. **Structs de salida:** todos los structs compartidos son `#[repr(C)]`, se
   inicializan a cero en Rust y el shim solo los rellena tras validar la entrada.
   Los campos `has_*` indican presencia; `out_info` de `apply` puede ser nulo.
4. **Buffers de error:** Rust pasa un buffer de 512 bytes; el shim escribe con
   `vsnprintf` y fuerza terminación NUL. Nunca se lee más allá del buffer.
5. **Callbacks:** los closures viven en la pila del llamador durante toda la
   llamada; el shim no guarda punteros `user` tras volver. Ambos trampolines
   capturan pánicos con `catch_unwind(AssertUnwindSafe)` y devuelven error de
   cancelación en lugar de desenrollar hacia C++.
6. **PCM:** `sample_count` es el número de `double` del buffer intercalado que
   entrega FAAD2 para un frame; el slice se limita a ese valor y no se conserva.
   El peak se acumula en Rust y se escala ×32768 al finalizar.
7. **Validación del contenedor:** el shim valida el layout MP4 antes de llamar a
   mp4v2: `ftyp` al inicio, tamaños de caja dentro del archivo, truncados,
   `offset == file_size` y rechazo de `mvex` (MP4 fragmentado). La lectura de
   `moov` para buscar `mvex` está acotada a 64 MiB y se omite si es mayor; nunca
   se cargan en memoria los datos de audio.
8. **Excepciones y errores:** cada punto de entrada C++ envuelve la lógica en
   `try/catch` (`std::exception` y `...`) y traduce a códigos de estado tipados;
   no se llama a `exit()` ni a `abort()`. El shim libera fijos `GainFixup` y
   handles con RAII (`ReadContext`, `GainDataGuard`) en todas las rutas.
9. **Rutas de error sin escritura:** `apply` valida y escanea antes de
   `MP4Modify`; si hay error no se crea la salida o se eliminan los temporales
   desde Rust. El reemplazo atómico lo hace [`src/edit.rs`](../crates/mp3gain-aac/src/edit.rs)
   con temporales en el mismo directorio, verificación posterior, `fsync`,
   permisos/timestamps y `persist`; si `persist` falla se restaura el atributo
   de escritura del temporal para que pueda eliminarse.

## 3. Pruebas y herramientas de verificación

- Pruebas de integración de la API y la FFI: [`tests/aac_ffi.rs`](../crates/mp3gain-aac/tests/aac_ffi.rs)
  (probe, rechazos, análisis, etiquetas, cancelación, Unicode y concurrencia).
- Pruebas del motor con backend AAC: [`tests/engine_analysis.rs`](../crates/mp3gain-aac/tests/engine_analysis.rs)
  y [`tests/engine_edit.rs`](../crates/mp3gain-aac/tests/engine_edit.rs)
  (álbum mixto, edición, undo, clamp, fallos de E/S, solo lectura en Windows,
  directorio sin escritura en Unix, temporales huérfanos).
- Pruebas property-based: [`tests/proptest_aac.rs`](../crates/mp3gain-aac/tests/proptest_aac.rs)
  (bytes arbitrarios, truncados, mutaciones de un MP4 válido y ruido con `ftyp`).
- Endurecimiento: [`tests/hardening.rs`](../crates/mp3gain-aac/tests/hardening.rs)
  (archivo grande con `free` de 4 MiB, ruta > 260 caracteres, concurrencia mixta,
  entradas inexistentes/directorios).
- Fuzzing: target [`fuzz/fuzz_targets/aac.rs`](../fuzz/fuzz_targets/aac.rs)
  (límite de 1 MiB, cancelación de análisis tras 2 frames y `apply_gain` sobre
  entradas aceptadas por `probe`), ejecutado en el workflow `fuzz.yml`.
- AddressSanitizer: [`scripts/run_asan.sh`](../scripts/run_asan.sh) instrumenta
  el vendor C/C++ y enlaza los tests con ASan; se ejecuta en el job `asan` de CI.

## 4. Revisión de riesgos residuales

- FAAD2 2.7 y mp4v2 r355 son código C/C++ antiguo vendorizado con parches
  acotados; su superficie se reduce con la validación previa del contenedor, el
  fuzzing continuo, property tests y ASan en CI.
- Cualquier cambio futuro en el shim o en la ABI debe actualizar a la vez
  `shim/mp3gain_aac_ffi.h`, `src/ffi.rs` y este documento, y pasar
  `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
- El port nativo en Rust sigue diferido según ADR 0006; revisar esta auditoría
  si se retoma.
