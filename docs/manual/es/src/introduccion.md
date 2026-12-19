# Introducción

**MP3Gain Rust** es un fork independiente, creado y mantenido por Liubis Lastre,
y una reescritura en Rust de MP3Gain (de Glen Sawyer) y AACGain (de David
Lasker, Altos Design, Inc.). Es una versión nueva, sin afiliación con los
autores originales, que conserva la compatibilidad con el software original y
sus licencias.

MP3Gain Rust es un normalizador de sonoridad sin pérdida para archivos MP3
y AAC/M4A escrito en Rust. Solo modifica el campo `global_gain` de cada frame o
muestra AAC y las etiquetas ReplayGain gestionadas; el audio nunca se decodifica
y recodifica para aplicar ganancia.

## Características

- **El modo clásico es el predeterminado y es idéntico byte a byte** a MP3Gain
  1.6.2: análisis ReplayGain clásico, pasos de ganancia de 1,5 dB, límites 0–255
  y las siete etiquetas `replaygain_*`.
- **Modo opcional EBU R128 / ReplayGain 2.0** con sonoridad integrada (LUFS),
  rango de sonoridad (LRA) y pico real 4×, con etiquetas ReplayGain 2.0
  relativas a −18 LUFS.
- **MP3 y AAC-LC en MP4/M4A/M4V**, incluidos álbumes mixtos MP3+AAC.
- **CLI e interfaz gráfica** comparten el mismo motor de análisis, vista previa,
  aplicación, backup, etiquetas y deshacer.
- **No destructivo por defecto**: escritura atómica, verificación, vista previa
  antes de escribir, backup opcional y deshacer.

## Formatos y alcance

Se admiten MPEG 1/2/2.5 Layer III (MP3, CBR y VBR) y AAC-LC en contenedores
MP4/M4A/M4V con una única pista de audio. DRM, Apple Lossless (ALAC), HE-AAC/SBR,
AAC crudo/ADTS y MP4 fragmentado se rechazan de forma explícita con un error
claro y nunca se modifican.

Consulta [Modos de análisis y etiquetas](modos-y-etiquetas.md) para el
comportamiento numérico y [AAC y MP4](aac.md) para los detalles de AAC.
