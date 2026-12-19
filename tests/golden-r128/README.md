# Golden R128 del análisis moderno

Golden baselines del modo EBU R128 / ReplayGain 2.0 (Fase 6, subfase 6.10).
Cubren análisis de pista, de álbum, de álbum mixto MP3+AAC y de solo peak sobre el
corpus reproducible de `tests/corpus/`.

## Fuente de referencia

- Medidor propio `mp3gain-loudness` v0.1.0: K-weighting derivado por frecuencia
  nativa (BS.1770), bloques de 400 ms con 75 % de solapamiento, puertas −70 LUFS
  y −10 LU, LRA opcional y true peak 4×.
- Los valores se capturaron con `mp3gain-cli analyze --analysis-mode=r128 --json`
  (objetivo por defecto −18 LUFS) y se redondearon a 3 decimales.
- El contraste independiente con FFmpeg (`ebur128=peak=true`) es opcional en CI y
  usa las mismas tolerancias; si FFmpeg no está disponible el test se omite con aviso.

## Formato de `manifest.tsv`

Cabecera de 13 columnas separadas por tabuladores:

```text
case_id  kind  fixtures  track_lufs  track_lra  track_true_peak_db  min_gain  max_gain  album_lufs  album_lra  album_true_peak_db  album_min_gain  album_max_gain
```

- `kind`: `track` (una pista), `album` (uno o varios archivos como álbum) o `peak`
  (solo peak de una pista con `--peak`). `peak` en R128 sigue reportando las
  métricas de loudness del medidor, por lo que también se verifican.
- `fixtures`: rutas relativas a `tests/corpus/`; varias rutas separadas por coma.
- Las celdas sin valor se escriben como `-`.

## Tolerancias

| Magnitud | Tolerancia |
|---|---|
| Loudness integrado (LUFS) | ±0,1 LU |
| True peak (dBTP) | ±0,2 dBTP |
| Rango de sonoridad (LU) | ±1,0 LU |
| `min_gain` / `max_gain` y `album_min_gain` / `album_max_gain` | exactos |

La ganancia de etiqueta se deriva de la referencia −18 LUFS
(`gain_db = -18.0 - integrated_lufs`), por lo que no se duplica en el manifiesto.

## Comandos

```sh
# Coherencia del manifiesto y verificación de casos MP3 con las librerías (sin crates GPL)
cargo run -p mp3gain-harness -- verify-r128-golden tests/corpus tests/golden-r128

# Verificación completa (MP3, AAC y álbum mixto) mediante el binario de la CLI
cargo run -p mp3gain-harness -- check-r128-golden target/debug/mp3gain tests/corpus tests/golden-r128
```

`verify-r128-golden` omite con aviso los casos con fixtures AAC porque el harness
es LGPL y no enlaza `mp3gain-aac` (GPL-2.0-or-later); `check-r128-golden` los
verifica ejecutando la CLI moderna, que sí integra AAC.

## Limitaciones

- El corpus real es corto (≈2 s), por lo que `track_lra` es `-` (LRA requiere
  ventanas de 3 s). El LRA de álbum sí se verifica al combinar segmentos.
- Los valores son reproducibles byte a byte con el mismo código; cambios futuros
  en filtros, true peak o decodificadores deben reflejarse aquí solo tras revisar
  el contraste con FFmpeg.
