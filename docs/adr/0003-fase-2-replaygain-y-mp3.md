# ADR 0003 — ReplayGain clásico y edición lossless de MP3

- **Fecha:** 2026-12-17
- **Estado:** aceptado
- **Fase:** 2 (ReplayGain y edición MP3)

## Contexto

La Fase 1 dejó el workspace, el harness y los golden baselines contra MP3Gain
1.6.2. La Fase 2 debía portar el algoritmo clásico de ReplayGain y el
parser/editor lossless de MP3 con paridad frente al oráculo, sin introducir
`unsafe` ni escrituras no atómicas.

## Decisión

1. **Decodificador para el análisis:** se usa el decodificador puro Rust
   `sori-mp3-dec` 0.1.2 (MIT OR Apache-2.0, sin `unsafe`) con `Trim::Raw`, de
   forma que se emiten todas las muestras de cada frame de audio. El adaptador
   convierte `f32` a `f64` y replica la escala del legado: `* 32768.0` para el
   peak y el análisis mono, y `* 32767.0` para el análisis estéreo. El frame
   Xing/Info lo excluye el propio decodificador y también el escáner de
   ganancias, igual que en `mp3gain.c`.
2. **Paridad del análisis:** [`mp3gain-replaygain`](../../crates/mp3gain-replaygain/src/lib.rs)
   porta literalmente las tablas Yule/Butter, la ventana de 50 ms, el percentil
   0,95, `PINK_REF = 64.82` y el orden de acumulación del C. Las muestras se
   pasan en la escala PCM de 16 bits del legado, no normalizadas a `-1..1`.
3. **Parser/editor streaming:** [`mp3gain-mp3`](../../crates/mp3gain-mp3/src/lib.rs)
   escanea el archivo con un buffer acotado de 64 KiB, emite los bytes crudos
   (ID3v2 inicial, huecos y cola) y los frames completos. Reproduce la búsqueda
   de sincronización del legado, exige la misma versión y frecuencia para los
   frames posteriores, rechaza formato libre y Layer I/II (salvo modo
   *reckless*), excluye el frame Xing/Info de la edición y aplica `clamp` o
   `wrap` con la regla histórica de `global_gain == 0`. El CRC se recalcula con
   el polinomio `0x8005` y las longitudes de cabecera del legado.
4. **Seguridad de escritura:** la edición a disco usa [`write_atomic()`](../../crates/mp3gain-core/src/atomic.rs):
   temporal en el mismo directorio, `sync_all`, validación y reemplazo. La
   validación recalcula el tamaño, la estructura de frames y dos hashes
   SHA-256: uno sobre todos los bytes fuera de las regiones editables
   (`global_gain` y CRC) y otro sobre las propias regiones editables. Si algo
   falla, el original no se toca y el temporal se elimina. Se preservan
   permisos y, opcionalmente, timestamps.
5. **Errores y límites:** un primer frame incompleto devuelve
   `TruncatedFrame`; una cola parcial tras frames válidos se preserva como
   bytes crudos igual que en el legado; un archivo sin frames válidos devuelve
   `NoValidFrames`. La ganancia por canal solo se admite en estéreo/dual.
6. **Pruebas:** `proptest` (MIT/Apache) en `mp3gain-mp3` para entradas
   arbitrarias y diferencias limitadas a spans de ganancia, más targets de
   `cargo-fuzz` en `fuzz/` (fuera del workspace) con workflow nocturno/manual.
7. **Tolerancias:** se mantienen las de [`docs/01-compatibilidad.md`](../01-compatibilidad.md):
   0,01 dB en ganancias y 0,01 en `Max Amplitude`, con columnas enteras y
   min/max exactos. Con `sori-mp3-dec` los 101 casos golden de Fase 2 pasan sin
   relajar ninguna tolerancia.

## Consecuencias

- No hay dependencias C ni `unsafe` en la Fase 2; el binario es portable a
  Windows/Linux/macOS sin DLL adicionales.
- El decodificador puro puede cambiar ligeramente el peak numérico frente a
  libmpg123; los golden actuales quedan dentro de la tolerancia contractual y
  cualquier relajación futura exigirá una decisión explícita.
- La verificación posterior a la escritura cuesta una segunda lectura del
  temporal, aceptable frente al requisito de integridad.
- La CLI, las etiquetas reales y la integración AAC/MP4 quedan para fases
  posteriores.
