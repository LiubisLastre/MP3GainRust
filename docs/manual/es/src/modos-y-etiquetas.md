# Modos de análisis y etiquetas

## Modo clásico (por defecto)

El modo clásico es el port exacto de MP3Gain 1.6.2 / AACGain 1.9:

- Análisis ReplayGain basado en histograma con el percentil y la referencia
  −20 dBFS históricos.
- La ganancia se expresa en pasos de 1,5 dB (incrementos de `global_gain`) y se
  limita a 0–255 en el bitstream; `wrap` es opcional y solo para MP3.
- Los picos usan pico de muestra escalado a PCM de 16 bits (umbral de clipping
  32767).
- La salida tabulada `-o`, el JSON `schema_version: 1` y los golden 101/114/25
  permanecen idénticos byte a byte.

## Modo EBU R128 / ReplayGain 2.0 (opcional)

El modo R128 mide sonoridad integrada en LUFS (K-weighting BS.1770, bloques de
400 ms con 75 % de solapamiento, puertas absoluta −70 LUFS y relativa −10 LU),
rango de sonoridad (LRA) y pico real 4×. El análisis de álbum usa gating
conjunto sobre todas las pistas del álbum.

Las etiquetas conservan los mismos siete nombres pero su semántica es
ReplayGain 2.0 relativa a −18 LUFS; `peak` guarda el pico real lineal y la
sonoridad objetivo es un offset aplicado igual que el volumen objetivo clásico.
El modo no se infiere de las etiquetas: cambiar de modo exige reanalizar. R128
admite layouts mono, estéreo y 5.1 (8–96 kHz); otros layouts devuelven un error
claro.

Preajustes:

| Preajuste | Modo | Objetivo |
|---|---|---|
| `classic` | Clásico | 89,0 dB |
| `replaygain2` | EBU R128 | −18,0 LUFS |
| `broadcast` | EBU R128 | −23,0 LUFS |
| `streaming` | EBU R128 | −14,0 LUFS |
| `podcast` | EBU R128 | −16,0 LUFS |

Los preajustes son integrados e inmutables; las políticas de escritura como
backup o formato de etiqueta siguen siendo opciones independientes.

## Etiquetas

Los nombres gestionados son:

- `replaygain_track_gain`, `replaygain_album_gain`
- `replaygain_track_peak`, `replaygain_album_peak`
- `replaygain_track_minmax`, `replaygain_album_minmax` (`min,max` de global gain)
- `replaygain_undo` (`izq,der,W|N`)

Los archivos MP3 usan etiquetas APEv1/v2 por defecto, conservando ID3v2.2/2.3/2.4,
ID3v1 y Lyrics3v2; los frames y metadatos desconocidos se mantienen intactos.
Los archivos AAC usan átomos freeform `ilst` de iTunes (`mean = com.apple.iTunes`)
con los mismos nombres. El formato de etiqueta puede ser `auto`, `ape`, `id3v2`
o `none`.

## Clipping y seguridad

Antes de aplicar ganancia, la predicción de clipping de pista y álbum usa pico
de muestra en modo Clásico y pico real en R128. Las políticas son preguntar,
recortar al máximo sin clipping, omitir o permitir. Toda escritura es atómica y
verificada; el backup sidecar es opcional en MP3 y está activado por defecto en
AAC.
