# Corpus AAC/MP4

Archivos AAC-LC en contenedor MP4/M4A/M4V usados para validar análisis,
edición lossless, etiquetas `ilst` y rechazos. Se generan a partir de los WAV
sintéticos de `mp3gain-harness generate-wav` con el codificador AAC nativo de
FFmpeg (versión documentada en [`ENCODER.txt`](ENCODER.txt), FFmpeg 6.1.1 de
Ubuntu 24.04).

## Regeneración

```sh
# En Linux con FFmpeg, o dentro de un contenedor Ubuntu 24.04:
scripts/gen_aac_corpus.sh

# Reutilizando WAV ya generados:
cargo run --quiet -p mp3gain-harness -- generate-wav /tmp/wavs
WAV_DIR=/tmp/wavs scripts/gen_aac_corpus.sh
```

Los archivos están versionados: las pruebas normales no requieren FFmpeg ni
volver a ejecutar el script. `ENCODER.txt` registra versión, ajustes y fuentes.

## Fixtures

| Archivo | Códec | Sample rate | Canales | Notas |
|---|---|---|---|---|
| `aac_stereo_44100_lc_128k.m4a` | AAC-LC | 44100 | 2 | Base CBR 128k, `moov` al final |
| `aac_stereo_44100_lc_128k_faststart.m4a` | AAC-LC | 44100 | 2 | Igual con `-movflags +faststart` (`moov` al inicio) |
| `aac_stereo_44100_vbr_q3.m4a` | AAC-LC | 44100 | 2 | VBR nativo (`-q:a 3`) |
| `aac_stereo_48000_lc_192k.m4a` | AAC-LC | 48000 | 2 | Otra frecuencia de muestreo |
| `aac_mono_44100_lc_64k.m4a` | AAC-LC | 44100 | 1 | Mono |
| `aac_stereo_44100_noise_128k.m4a` | AAC-LC | 44100 | 2 | Ruido para variar ReplayGain |
| `aac_5_1_44100_lc_256k.m4a` | AAC-LC | 44100 | 6 | 5.1 para el mapeo de canales |
| `aac_stereo_44100_metadata.m4a` | AAC-LC | 44100 | 2 | `title`/`artist`/`album`/`date` + carátula PNG 16×16 adjunta |
| `aac_stereo_44100_tagged.m4a` | AAC-LC | 44100 | 2 | Base tras `aacgain -q -r` (etiquetas `ilst` ReplayGain + undo) |
| `video_with_audio.mp4` | AAC-LC + MPEG-4 Video | 44100 | 2 | Vídeo con un único track de audio (aceptado) |
| `unicode_canción_ñandú_日本語.m4a` | AAC-LC | 44100 | 2 | Copia del caso base con nombre Unicode |
| `alac_stereo_44100.m4a` | ALAC | 44100 | 2 | Rechazo: Apple Lossless |
| `multi_audio.m4a` | AAC-LC ×2 | 44100 | 2+1 | Rechazo: más de un track de audio |
| `truncated.m4a` | AAC-LC | — | — | Primeros 1024 bytes de la base; archivo truncado |
| `not_mp4.bin` | — | — | — | Bytes deterministas que no forman un MP4 |
| `drm_fake.m4p` | AAC-LC | 44100 | 2 | Copia de la base con extensión `.m4p` (rechazo DRM) |

### Fixture pre-etiquetado

`aac_stereo_44100_tagged.m4a` se obtuvo con el oráculo AACGain 1.9 del
repositorio (`scripts/build_aac_oracle.sh`) aplicando la ganancia de pista
recomendada sobre la base:

```sh
cp aac_stereo_44100_lc_128k.m4a aac_stereo_44100_tagged.m4a
target/legacy/aacgain -q -r aac_stereo_44100_tagged.m4a
```

Contiene `replaygain_track_gain`, `replaygain_track_peak`,
`replaygain_track_minmax` y `replaygain_undo` en etiquetas freeform `ilst`.
Se usa en los golden de lectura de etiquetas, borrado y undo.

### Fixtures de rechazo y notas

- `truncated.m4a` **no** se ejecuta contra el oráculo en los golden: AACGain 1.9
  sufre un segfault (`exit 139`) con archivos truncados en mp4v2. Nuestra
  implementación debe rechazarlo de forma segura sin escribir ni entrar en
  pánico; se cubrirá con pruebas de `mp3gain-aac`.
- FFmpeg 6.1.1 con el codificador AAC nativo no genera HE-AAC/SBR; su rechazo
  (`sbr_present_flag`) se cubrirá con fixtures sintéticos o pruebas unitarias
  en `mp3gain-aac`.
- El MP4 fragmentado queda fuera de alcance y se rechazará explícitamente.
