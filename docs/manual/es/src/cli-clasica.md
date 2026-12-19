# CLI clásica

El binario `mp3gain` conserva un modo de compatibilidad que reproduce la
interfaz histórica de MP3Gain/AACGain. Se selecciona automáticamente cuando el
primer argumento no es un subcomando moderno, o de forma explícita con
`--compat`.

```sh
mp3gain [opciones clásicas] <archivos...>
mp3gain --compat [opciones clásicas] <archivos...>
```

El modo clásico nunca ejecuta análisis EBU R128 y conserva la salida histórica,
los códigos de salida y las columnas tabuladas de `-o`.

## Opciones habituales

| Opción | Efecto |
|---|---|
| `-r` | Analizar y aplicar ganancia de pista. |
| `-a` | Analizar y aplicar ganancia de álbum. |
| `-x` | Medir solo la amplitud máxima. |
| `-k` | Bajar automáticamente la ganancia para evitar clipping. |
| `-c` | Ignorar los avisos de clipping. |
| `-g N` | Aplicar un cambio constante de `global_gain` de N pasos. |
| `-l I J` | Aplicar pasos por canal (solo estéreo; izquierdo/derecho). |
| `-u` | Deshacer usando la etiqueta de undo guardada. |
| `-s c` / `-s d` | Consultar o borrar etiquetas ReplayGain. |
| `-s r` / `-s u` | Informar o escribir etiquetas ReplayGain. |
| `-o` | Salida separada por tabuladores para scripts. |
| `-p` | Preservar las fechas del archivo. |
| `-m` | Tratar todos los archivos como un solo álbum. |
| `-e` | Omitir el análisis de álbum aunque haya varios archivos. |
| `-f` | Modo reckless para archivos MPEG Layer I/II mal identificados. |
| `-w` | Bandera histórica de wrap (no se aplica a AAC). |
| `-q` | Salida silenciosa. |
| `/t`, `/f` | Aceptadas y gestionadas según la compatibilidad documentada. |

Ejemplos:

```sh
mp3gain -q -s c -o cancion.mp3
mp3gain -r -k -p cancion.mp3
mp3gain -a -q album/*.mp3
```

## Salida y códigos de salida

El formato tabulado de `-o` mantiene los nombres y el orden de columnas de
MP3Gain 1.6.2, de modo que los scripts existentes siguen funcionando. Los
valores ausentes en `-s c` se emiten como `NA` y la línea de resumen del álbum
usa `Album` como nombre de archivo.

El código `0` significa éxito y distinto de cero significa error. En los
subcomandos modernos los significados son `0` éxito, `1` error de proceso, `2`
error de uso y `3` confirmación cancelada o falta de información de undo, según
lo documentado en las pruebas de integración.

## Seguridad

Todas las escrituras usan un archivo temporal en el mismo directorio,
verificación posterior y renombrado atómico. Un fallo o cancelación deja el
archivo original intacto y sin temporales huérfanos.
