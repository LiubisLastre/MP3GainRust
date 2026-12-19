# AAC y MP4

El soporte AAC edita el campo `global_gain` de cada muestra AAC sin recodificar
el audio.

## Entradas admitidas

- AAC-LC en contenedores MP4/M4A/M4V con una única pista de audio (se permite
  vídeo con una pista de audio).
- Etiquetas freeform `ilst` de iTunes con nombres `replaygain_*`.
- Álbumes mixtos MP3+AAC en análisis y aplicación de álbum.

## Rechazos explícitos

Archivos con DRM (`.m4p`), Apple Lossless (ALAC), HE-AAC/SBR, AAC crudo/ADTS,
MP4 fragmentado, varias pistas de audio y archivos truncados o corruptos se
rechazan con un error claro y nunca se escriben.

## Comportamiento específico de AAC

- `global_gain == 0` (silencio) no se modifica. No hay wrap: los cambios fuera de
  rango se recortan al rango válido en la CLI moderna y la GUI con un aviso,
  mientras que la compatibilidad clásica reporta el error heredado.
- La ganancia por canal (`-l`) solo es válida en estéreo.
- Los pasos son de 1,5 dB y el offset del volumen/sonoridad objetivo se comporta
  igual que en MP3.
- El formato de etiqueta `auto` resuelve a `ilst`; `none` no escribe etiquetas.
  `ape` o `id3v2` explícitos son error de uso en la CLI moderna y en la GUI caen
  a `ilst` con un aviso.
- **Deshacer es funcional pero no idéntico bit a bit** al archivo original. El
  backup automático está activado por defecto para AAC (`--no-backup` lo
  desactiva); la CLI y la GUI muestran un aviso al aplicar o deshacer AAC.

## Cancelación y verificación

Las ediciones AAC trabajan sobre una copia temporal, optimizan y verifican la
salida (contenedor, etiquetas `ilst` y huella de metadatos no gestionados) y
reemplazan el original de forma atómica. Una cancelación o fallo limpia los
temporales y deja el original intacto.
