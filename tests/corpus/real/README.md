# Corpus real de MP3

Archivos MP3 reales generados a partir de WAV sintéticos propios y codificados
con **LAME 3.100** (paquete Debian `lame 3.100-6`). No contienen audio de
terceros ni material con derechos de autor.

## Regeneración

```sh
bash scripts/gen_real_corpus.sh
```

El script:

1. Ejecuta `cargo run -p mp3gain-harness -- generate-wav <dir>` para crear WAV
   PCM de 16 bits deterministas (tonos, barrido y ruido).
2. Codifica con LAME 3.100 en CBR/VBR, MPEG 1/2/2.5, mono/estéreo/joint stereo.
3. Escribe `ENCODER.txt` con la versión exacta del encoder.

La generación es determinista con LAME 3.100: una segunda ejecución produce los
mismos hashes SHA-256. Si se usa otra versión de LAME, los bytes pueden cambiar.

## Archivos

| Archivo | MPEG | Bitrate | Sample rate | Canales | Etiquetas | Tamaño |
|---|---|---|---|---|---|---|
| `mpeg1_44100_stereo_cbr_128.mp3` | 1 | 128 kbps CBR | 44100 Hz | Estéreo | — | 33017 B |
| `mpeg1_48000_stereo_cbr_128.mp3` | 1 | 128 kbps CBR | 48000 Hz | Estéreo | — | 33024 B |
| `mpeg1_44100_mono_cbr_64.mp3` | 1 | 64 kbps CBR | 44100 Hz | Mono | — | 16508 B |
| `mpeg1_44100_stereo_vbr_q2.mp3` | 1 | VBR `-V 2` | 44100 Hz | Joint stereo | — | 19561 B |
| `mpeg1_32000_stereo_sweep_cbr_96.mp3` | 1 | 96 kbps CBR | 32000 Hz | Estéreo | — | 25056 B |
| `mpeg1_44100_stereo_noise_vbr_q4.mp3` | 1 | VBR `-V 4` | 44100 Hz | Joint stereo | — | 37872 B |
| `mpeg2_22050_stereo_cbr_64.mp3` | 2 | 64 kbps CBR | 22050 Hz | Estéreo | — | 16717 B |
| `mpeg2_24000_mono_cbr_48.mp3` | 2 | 48 kbps CBR | 24000 Hz | Mono | — | 12384 B |
| `mpeg25_11025_stereo_cbr_32.mp3` | 2.5 | 32 kbps CBR | 11025 Hz | Estéreo | — | 8776 B |
| `mpeg25_8000_mono_cbr_16.mp3` | 2.5 | 16 kbps CBR | 8000 Hz | Mono | — | 4320 B |
| `mpeg1_44100_stereo_id3v23_only.mp3` | 1 | 128 kbps CBR | 44100 Hz | Estéreo | ID3v2.3 | 33250 B |
| `mpeg1_44100_stereo_id3v23_id3v1.mp3` | 1 | 128 kbps CBR | 44100 Hz | Estéreo | ID3v2.3 + ID3v1 | 33378 B |
| `mpeg1_44100_stereo_id3v1_only.mp3` | 1 | 128 kbps CBR | 44100 Hz | Estéreo | ID3v1 | 33145 B |

Los archivos CBR incluyen la cabecera `Info`/`Xing` de LAME en el primer frame;
los VBR incluyen la cabecera `Xing` con conteo de frames.

## Cobertura y pendientes

Cubierto: MPEG 1/2/2.5, CBR y VBR, mono/estéreo/joint stereo, seis frecuencias
de muestreo, tonos, barrido, ruido, ID3v2.3 e ID3v1.

Pendiente para fases posteriores (se cubre parcialmente con los fixtures
sintéticos): ID3v2.2/2.4 real, APE, Lyrics3v2, cabecera VBRI, rutas Unicode
reales y casos de clipping pronunciado.
