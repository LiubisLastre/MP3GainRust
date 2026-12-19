# CLI moderna

Los subcomandos modernos están disponibles para flujos con scripts y salidas
legibles:

```text
mp3gain analyze [opciones] <archivos...>
mp3gain apply   [opciones] <archivos...>
mp3gain undo    [opciones] <archivos...>
mp3gain tag show   [opciones] <archivos...>
mp3gain tag set    [opciones] <archivos...>
mp3gain tag delete [opciones] <archivos...>
mp3gain version
mp3gain help
```

## Opciones comunes

- `--format=human|json|csv`, `--json`, `--csv`: formato de salida. El JSON
  clásico usa `schema_version: 1`; R128 añade campos con `schema_version: 2`.
- `--lang=<código>`: idioma de los mensajes (`en`, `es` o un catálogo externo
  expuesto).
- `--jobs=N`: concurrencia de análisis de pista, peak y álbum (en álbum se
  analizan pistas en paralelo y se fusionan en el orden original). Por defecto
  usa el máximo recomendado: el 75 % de los procesadores lógicos disponibles,
  redondeado hacia abajo y con mínimo 1. Si se indica un valor superior al
  recomendado, se avisa por stderr sin cambiar la salida estándar ni el código
  de salida.
- `--analysis-mode=classic|r128`: clásico es el valor por defecto.
- `--preset=classic|replaygain2|broadcast|streaming|podcast`: preajuste
  integrado e inmutable que fija modo y objetivo.
- `--target-volume=<dB>`: volumen objetivo clásico, 75,0–105,0, por defecto 89,0.
- `--target-lufs=<LUFS>`: sonoridad objetivo R128, −30,0 a −5,0, por defecto
  −18,0.
- `--track` / `--album`: alcance de análisis o aplicación.
- `--peak`: solo amplitud máxima (`analyze`).
- `--dry-run`, `--yes`: no escribir archivos / no pedir confirmación.
- `--backup`, `--no-backup`: backup sidecar y copia automática de AAC.
- `--clip-policy=error|skip|clamp|allow`: comportamiento ante clipping en `apply`.
- `--tag-format=auto|ape|id3v2|none`: formato de etiqueta; AAC usa `ilst` salvo
  `none`.
- `--save-session=<archivo>` / `--load-session=<archivo>`: sesión de análisis.

## Ejemplos

```sh
mp3gain analyze --json cancion.mp3
mp3gain analyze --preset=replaygain2 --save-session analisis.json cancion.mp3
mp3gain apply --dry-run --album cancion1.mp3 cancion2.m4a
mp3gain apply --yes --backup --clip-policy=clamp cancion.mp3
mp3gain apply --yes --load-session analisis.json
mp3gain tag show --csv cancion.m4a
mp3gain tag set --track-gain=-4.5 --track-peak=0.82 cancion.mp3
mp3gain undo --yes cancion.mp3
```

## Códigos de salida y errores

- `0`: éxito.
- `1`: error de proceso o de E/S.
- `2`: error de uso (opción o valor inválido, formato de etiqueta no soportado).
- `3`: confirmación cancelada o falta de información de undo.

Los errores incluyen archivo, operación y causa; una entrada inválida nunca
modifica un archivo. Los formatos de salida son deterministas, por lo que JSON y
CSV se pueden consumir desde scripts.
