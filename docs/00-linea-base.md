# Fase 0 — Línea base del comportamiento legado

Este documento describe el comportamiento observable del código legado de MP3Gain/AACGain que el rewrite en Rust debe preservar (o corregir de forma explícita y documentada). Se basa en la lectura del código fuente del repositorio, no en suposiciones.

Referencias principales:
- Núcleo CLI y edición MP3: [mp3gain.c](../legacy/mp3gain/mp3gain.c), [mp3gain.h](../legacy/mp3gain/mp3gain.h), [gain_analysis.c](../legacy/mp3gain/gain_analysis.c), [apetag.c](../legacy/mp3gain/apetag.c), [id3tag.c](../legacy/mp3gain/id3tag.c).
- Soporte AAC/MP4: [aacgain.cpp](../legacy/aacgain/aacgain.cpp), [aacgain.h](../legacy/aacgain/aacgain.h), [README](../legacy/aacgain/README), [MP4MetaFile.cpp](../legacy/aacgain/MP4MetaFile.cpp).
- GUI Windows: [MP3Gain.vbp](../legacy/VBGUI/MP3Gain.vbp) y resto de `legacy/VBGUI/`.

## 1. Inventario de componentes y versiones

| Componente | Ubicación | Versión / estado |
|---|---|---|
| Núcleo MP3Gain (CLI, C) | `legacy/mp3gain/` | 1.6.2 (`MP3GAIN_VERSION` en [mp3gain.h](../legacy/mp3gain/mp3gain.h)) |
| AACGain (MP3 + AAC/MP4, C/C++) | `legacy/aacgain/` | 1.9.0 (`AACGAIN_VERSION` en [aacgain.h](../legacy/aacgain/aacgain.h)); derivado de mp3gain 1.5.2 según su README |
| GUI principal de Windows (VB6) | `legacy/VBGUI/` | 1.3.5 (`MP3Gain.vbp`), ejecutable `MP3GainGUI.exe` |
| GUI experimental wxWidgets | `legacy/mp3gainwx/` | Prototipo de 2004 generado con wxGlade |
| Instalador Windows | `legacy/installer/mp3gain.nsi` | 1.3.4, NSIS, variantes normal/full y varios idiomas |
| Sitio web | `legacy/website/` | PHP; descargas listadas: estable 1.2.5, beta 1.3.4, CLI 1.5.2 |

Nota: las versiones no están sincronizadas entre componentes; es una instantánea de distintas etapas del proyecto histórico.

## 2. Modelo de ejecución

El binario `mp3gain` (o `aacgain`) es una herramienta de línea de comandos. La GUI de Windows no implementa el procesamiento: invoca al ejecutable y parsea su salida tabulada (`-o`).

Flujo general observado en [mp3gain.c](../legacy/mp3gain/mp3gain.c):

1. Parseo de argumentos (opciones y lista de archivos).
2. Lectura de etiquetas existentes por archivo (APE por defecto, o ID3v2 si se indica).
3. Para cada archivo: análisis o aplicación directa de ganancia, según las opciones.
4. Si hubo análisis por pista y/o álbum, cálculo de la ganancia recomendada y escritura/actualización de etiquetas.
5. Salida por `stdout` (resultados y modo tabulado) y mensajes por `stderr`.

Existen varios flujos alternativos excluyentes en el bucle principal, con este orden de precedencia en el código:

1. `-s c` (solo consultar etiqueta).
2. `-u` (deshacer).
3. `-l` (ganancia directa a un canal).
4. `-g` (ganancia directa sin análisis).
5. `-s d` (borrar etiqueta).
6. Flujo normal: análisis y/o aplicación automática (`-r`, `-a`) o solo análisis.

## 3. Interfaz de línea de comandos

### 3.1 Sintaxis y parseo

```
mp3gain [options] <infile> [<infile 2> ...]
```

- En Windows el carácter de opción es `/` (también acepta `-` para opciones de un solo carácter). En Unix es `-` (y acepta `/` también para opciones de un solo carácter).
- Las opciones de letra son insensibles a mayúsculas/minúsculas en el código (`case 'a': case 'A':`).
- Algunas opciones admiten el valor pegado (`-g5`) o en el argumento siguiente (`-g 5`).
- Un opciones desconocida imprime `I don't recognize option ...` y el programa continúa (no aborta).
- Sin argumentos: mensaje de uso y salida con código 1.

### 3.2 Opciones

Extraídas de `fullUsage()` en [mp3gain.c](../legacy/mp3gain/mp3gain.c) y del parseo real de `main_impl()`:

| Opción | Significado | Notas |
|---|---|---|
| `-v` | Mostrar versión | Sale con código 0 |
| `-h`, `-?` | Ayuda | Sale con código 0 |
| `-? wrap` / `-h wrap` | Explicación del comportamiento de `global_gain` y wrap | Sale con código 0 |
| `-g <i>` | Aplicar ganancia `i` sin analizar | Sinónimo: `G`; valor entero en pasos de 1.505 dB |
| `-l <ch> <i>` | Aplicar ganancia `i` a un canal | `ch=0` izquierdo, `ch=1` derecho; solo estéreo/dual (no mono ni joint stereo) |
| `-e` | Omitir análisis de álbum aunque haya varios archivos | `analysisTrack = 1` en el código |
| `-r` | Aplicar ganancia de pista automáticamente | Si se combina con `-a`, gana la última indicada |
| `-a` | Aplicar ganancia de álbum automáticamente | Un único cambio para todos los archivos |
| `-k` | Bajar automáticamente la ganancia para evitar clipping | Usa `floor` sobre el máximo sin clipping |
| `-m <i>` | Modificar la ganancia MP3 sugerida en `i` pasos | Se suma tras el redondeo |
| `-d <n>` | Modificar la ganancia sugerida en `n` dB (float) | Se suma antes de convertir a pasos |
| `-c` | Ignorar aviso de clipping | Sin `-c`, pregunta por consola si hay riesgo |
| `-o` | Salida tabulada para bases de datos/scripts | Ver sección 3.4 |
| `-t` | Escribir a archivo temporal y luego reemplazar | **Valor por defecto** (`UsingTemp = 1`) |
| `-T` | Modificar directamente el archivo original | Inverso de `-t`; escritura en sitio |
| `-q` | Modo silencioso | Suprime mensajes de estado/progreso |
| `-p` | Preservar timestamp original | Guarda y restaura fecha/hora |
| `-x` | Solo calcular máxima amplitud | Sin análisis ReplayGain |
| `-f` | Asumir MPEG 2 Layer III / no rechazar por capa | Activa `Reckless`; `LayerSet = 1` |
| `-s c` | Solo consultar etiqueta | No procesa audio |
| `-s d` | Borrar etiqueta | Borra APE y, si aplica, ID3v2 |
| `-s s` | Ignorar etiquetas | No lee ni escribe etiquetas |
| `-s r` | Forzar recálculo | Ignora valores de etiqueta |
| `-s i` | Usar ID3v2 para la información de ganancia | Al escribir, elimina APE de ganancia si se actualiza ID3v2 |
| `-s a` | Usar APE para la información de ganancia | **Valor por defecto** (`useId3 = 0`) |
| `-s u` | Forzar actualización de etiqueta | Existe en el parseo aunque no aparece en `fullUsage()` |
| `-u` | Deshacer cambios usando la información almacenada | Usa `MP3GAIN_UNDO`; si no hay datos, marca fallo |
| `-w` | "Wrap": envolver `global_gain` si sale de 0..255 | Comportamiento original; solo MP3 |

Valores por defecto relevantes en el código: `QuietMode = 0`, `UsingTemp = 1`, `useId3 = 0`, `saveTime = 0`, `wrapGain = 0`, `Reckless = 0`.

### 3.3 Comportamiento por defecto (sin opciones de acción)

- Analiza los archivos indicados.
- Si se pasa más de un archivo, también calcula la ganancia de álbum (salvo `-e`).
- Si los valores calculados difieren de la etiqueta existente (o no hay etiqueta), escribe/actualiza la etiqueta (APE por defecto).
- Muestra resultados por `stdout` y mensajes de progreso por `stderr`.

### 3.4 Salida tabulada (`-o`)

Cabeceras (según el modo) en [mp3gain.c](../legacy/mp3gain/mp3gain.c):

- Modo normal:
  `File	MP3 gain	dB gain	Max Amplitude	Max global_gain	Min global_gain`
- Con `-s c` (check tag):
  `File	MP3 gain	dB gain	Max Amplitude	Max global_gain	Min global_gain	Album gain	Album dB gain	Album Max Amplitude	Album Max global_gain	Album Min global_gain`
- Con `-u` (undo):
  `File	left global_gain change	right global_gain change`
- La línea de álbum se emite con el literal `"Album"` como nombre de archivo.
- Valores ausentes en `-s c` se emiten como `NA`.

### 3.5 Códigos de salida y errores

- `0`: éxito, incluyendo `-v`, ayuda y `-? wrap`.
- `1`: errores de uso (sin argumentos, faltan valores de opciones), errores fatales de formato/lectura/decodificación que llaman a `exit(1)`, o si al final `gSuccess == 0`.
- Algunos problemas (por ejemplo, opción desconocida) solo imprimen aviso y no cambian el código de salida.
- En modo interactivo, si se detecta riesgo de clipping y no se pasó `-c`, se pregunta `Make change? [y/n]:` por consola.

## 4. Análisis ReplayGain clásico

Implementado en [gain_analysis.c](../legacy/mp3gain/gain_analysis.c) y [gain_analysis.h](../legacy/mp3gain/gain_analysis.h):

- Ventana RMS de 50 ms (`RMS_WINDOW_TIME_MS = 50`).
- Resolución de histograma: 100 pasos por dB (`STEPS_per_dB = 100`) y hasta 120 dB (`MAX_dB = 120`).
- Percentil usado: 0,95 (`RMS_PERCENTILE = 0.95`).
- Constante de calibración `PINK_REF = 64.82`.
- `GetTitleGain()` devuelve `PINK_REF - i / STEPS_per_dB` a partir del histograma de la pista desde la última llamada.
- `GetAlbumGain()` usa el histograma acumulado de todas las pistas del álbum.
- Si no hay muestras suficientes para completar al menos una ventana, devuelve `GAIN_NOT_ENOUGH_SAMPLES = -24601` y el programa reporta error.
- El resultado en dB es la ganancia recomendada relativa al estándar de 89 dB (las etiquetas ReplayGain se escriben respecto a ese estándar).
- Frecuencia de muestreo máxima considerada: 96 kHz (`MAX_SAMP_FREQ_KHZ = 96`).

### Conversión a pasos de ganancia MP3

En [mp3gain.c](../legacy/mp3gain/mp3gain.c):

```
pasos = dBchange / (5 * log10(2))     // 5*log10(2) ≈ 1.50515 dB
```

Redondeo: si la parte fraccionaria de `|pasos|` es menor que 0,5 se trunca hacia cero; si no, se suma `±1`. Después se aplica el ajuste `-m`. Cada paso de `global_gain` equivale a `2^(1/4)` en amplitud (≈ 1,505 dB); cuatro pasos equivalen a un factor 2 (≈ 6,0206 dB).

### Predicción de clipping

- Pista: `maxsample * 2^(intGainChange/4) > 32767` (maxsample en escala PCM de 16 bits).
- Álbum: `trackPeak * 2^(intGainChange/4) > 1.0` (peak normalizado 0..1).
- `-k` reduce la ganancia al máximo que no produce clipping; `-c` omite el aviso; sin ambas se pregunta al usuario.

### Valores derivados en etiquetas

- `peak` se almacena normalizado: `maxsample / 32768.0`.
- Al aplicar ganancia, las etiquetas se ajustan: `trackGain/albumGain -= leftgainchange * 1.505`, `peak *= 2^(gain/4)`, y `minGain/maxGain` se desplazan y recortan (o se eliminan si con wrap se pierde el rango real).
- `undoLeft/undoRight` acumulan el opuesto de la ganancia aplicada.

## 5. Edición lossless de MP3

### 5.1 Estructura procesada

- Se localizan frames MPEG Layer III mediante sincronización y validación de cabecera.
- Se ignoran etiquetas ID3v2 al inicio para empezar el escaneo (`skipID3v2()`).
- MPEG 1, MPEG 2 y MPEG 2.5, Layer III.
- Tamaño de side info usado por el código:
  - MPEG 1: 32 bytes (estéreo/joint/dual) o 17 bytes (mono), más 2 bytes si hay CRC.
  - MPEG 2/2.5: 17 bytes (estéreo) o 9 bytes (mono), más 2 bytes si hay CRC.
- El campo `global_gain` (8 bits sin signo) está dentro de la side info de cada gránulo/canal. El código lo localiza con estos desplazamientos:
  - MPEG 1: tras `main_data_begin` (9 bits), `private_bits` (3 estéreo / 5 mono), `scfsi` (4 bits por canal), y por cada uno de 2 gránulos × canal: 21 bits, `global_gain` de 8 bits, 38 bits más.
  - MPEG 2/2.5: tras `main_data_begin` (8 bits) y `private_bits` (1 mono / 2 estéreo), por cada canal: 21 bits, `global_gain` de 8 bits, 42 bits más.

### 5.2 Reglas de modificación de `global_gain`

En `changeGain()`:

- **Sin `-w` (por defecto):**
  - Si `gain != 0`:
    - Si `gain + cambio > 255`, se fija en 255.
    - Si `gain + cambio < 0`, se fija en 0.
    - En otro caso, se suma el cambio.
  - Si `gain == 0`, **no se modifica**, aunque el cambio sea positivo.
- **Con `-w`:**
  - Se suma el cambio con aritmética de `unsigned char` (módulo 256), reproduciendo el comportamiento histórico de wrap.
- Si la cabecera indica CRC presente, el CRC se recalcula tras modificar la ganancia.
- Formato libre (`bitrate index == 0`): no soportado, error.
- Layer I/II: rechazados salvo con `-f` (`Reckless`).
- Ganancia por canal (`-l`) solo permitida en archivos estéreo o dual-channel (no mono ni joint stereo).
- Si el cambio es 0 para ambos canales, `changeGain()` retorna sin hacer nada.

### 5.3 Escritura de archivos

- Por defecto (`UsingTemp = 1`): crea un archivo temporal cambiando los últimos 3 caracteres del nombre por `TMP` (o añade `.TMP` si ya termina en `TMP`), escribe la copia modificada, borra el original y renombra el temporal. Si el temporal queda más corto, trunca; si el disco no alcanza, reporta error.
- Con `-T`: modifica directamente el archivo abierto en modo `r+b` (buffer de escritura de cambios), sin archivo temporal.
- Con `-p`: guarda y restaura el timestamp del archivo.
- En Windows, el ejecutable tiene punto de entrada `wmain` que convierte la línea de comandos UTF-16 a UTF-8 (soporte Unicode añadido en esta instantánea).

> **Nota de compilación del oráculo (Fase 1):** esta instantánea incluye `<mpg123.h>` en [mp3gain.c](../legacy/mp3gain/mp3gain.c) y el [Makefile](../legacy/mp3gain/Makefile) enlaza `-lmpg123`; el binario legado se compila en Linux/WSL con `build-essential` y `libmpg123-dev` (ver `scripts/build_legacy.sh`). El directorio `mpglibDBL` no está presente y [mp3gain.vcxproj](../legacy/mp3gain/mp3gain.vcxproj) no incluye `mpg123`, por lo que el proyecto Visual Studio no compila tal cual. Los golden baselines se capturan con la compilación Linux de `mp3gain` 1.6.2.

## 6. Etiquetas

### 6.1 APE (por defecto)

Implementado en [apetag.c](../legacy/mp3gain/apetag.c). Se escribe APEv2 (versión 2000) al final del archivo, con header y footer opcionales según la etiqueta existente. Al reescribir conserva los campos desconocidos (`otherFields`) y reemplaza solo los campos ReplayGain/MP3Gain.

Claves y formatos escritos:

| Clave | Formato | Ejemplo |
|---|---|---|
| `REPLAYGAIN_TRACK_GAIN` | `%+9.6f dB` (9 caracteres + `" dB"`) | `-3.456789 dB` |
| `REPLAYGAIN_TRACK_PEAK` | `%8.6f` (8 caracteres) | `0.987654` |
| `REPLAYGAIN_ALBUM_GAIN` | `%+9.6f dB` | `-2.345678 dB` |
| `REPLAYGAIN_ALBUM_PEAK` | `%8.6f` | `0.876543` |
| `MP3GAIN_MINMAX` | `%03d,%03d` | `090,140` |
| `MP3GAIN_ALBUM_MINMAX` | `%03d,%03d` | `088,142` |
| `MP3GAIN_UNDO` | `%+04d,%+04d,%c` (`W` o `N`) | `+003,+003,N` |

- Los valores de ganancia se limitan a `[-99.99999, 99.99999]` y los peaks a `[0.000000, 9.999999]` para no desbordar el formato.
- La lectura de APE se hace desde el final del archivo, saltando ID3v1 y Lyrics3v2 si existen, y es insensible a mayúsculas en las claves.
- Si la etiqueta nueva es más corta que la original, se trunca el archivo en el offset de la etiqueta.

### 6.2 ID3v2 (`-s i`)

Implementado en [id3tag.c](../legacy/mp3gain/id3tag.c). Especificación tal como la documenta el propio código:

- Lee etiquetas ID3v2.2, v2.3 y v2.4, al inicio o al final del archivo.
- Escribe siempre una única etiqueta ID3v2.4 al inicio del archivo, completamente sin sincronizar (unsynchronized).
- Si existía ID3v2.2/2.3, la actualiza a v2.4. Si solo había ID3v1, copia los campos básicos a una nueva ID3v2 y deja la ID3v1 intacta.
- Datos ReplayGain en frames `RVA2` (uno para `track`, otro para `album`):
  - cadena de identificación `track` o `album`;
  - canal 1 (master volume);
  - ajuste de volumen int16 big-endian = `gain * 512` (1/512 dB; saturado a ±64 dB);
  - bits de peak = 16 (o 0 si no hay peak);
  - peak uint16 big-endian = `peak * 32768` (saturado a 0..65535).
- Además escribe/lee frames `TXXX` con claves (en minúsculas al escribir, por compatibilidad con Winamp):
  - `replaygain_reference_loudness` = `89.0 dB`
  - `replaygain_track_gain`, `replaygain_track_peak`, `replaygain_album_gain`, `replaygain_album_peak`
  - `MP3GAIN_MINMAX`, `MP3GAIN_ALBUM_MINMAX`, `MP3GAIN_UNDO`
- Al escribir etiquetas ID3v2 con éxito también se elimina la etiqueta APE de ganancia obsoleta.

### 6.3 Deshacer (`-u`)

- La etiqueta `MP3GAIN_UNDO` guarda `(left, right, wrap)` con la ganancia opuesta aplicada.
- `-u` llama a `changeGainAndTag()` con esos valores y actualiza la etiqueta (incluido el nuevo valor de undo).
- Si no hay información de undo, en modo normal marca fallo (`gSuccess = 0`) y en modo `-o` emite `0 0`.
- El flag `W/N` de undo permite saber si el cambio original usó wrap.

## 7. AAC/MP4 (AACGain)

Documentado en [aacgain/README](../legacy/aacgain/README) y [aacgain.cpp](../legacy/aacgain/aacgain.cpp):

- Soporta contenedor MP4/QuickTime (`.mp4`, `.m4a`, `.m4v`) además de MP3. Se detecta por el átomo `ftyp`.
- Usa FAAD2 modificado para decodificar AAC y analizar; usa mp4v2 y la clase `MP4MetaFile` ([MP4MetaFile.cpp](../legacy/aacgain/MP4MetaFile.cpp)) para modificar bytes de las muestras AAC (campos `global_gain`) sin recodificar.
- Las etiquetas ReplayGain se guardan como etiquetas freeform de iTunes (`moov.udta.meta.ilst.----`): `replaygain_track_gain`, `replaygain_album_gain`, `replaygain_track_peak`, `replaygain_album_peak`, `replaygain_track_minmax`, `replaygain_album_minmax`, `replaygain_undo`.
- `aacgain.exe` acepta las mismas opciones de CLI que `mp3gain`; puede renombrarse a `mp3gain.exe` para ser usado por la GUI VB6. Se pueden mezclar MP3 y AAC en el mismo cálculo de álbum.
- Comportamiento específico AAC:
  - `/t` se ignora: siempre se usa archivo temporal, y se usa la función Optimize de mp4v2 al reemplazar el archivo.
  - `/w` se ignora y se trata como error: no se permite wrap en AAC.
  - `/f` y `-s i` se ignoran para MP4/M4A/M4V.
  - Deshacer no es bit a bit idéntico al original (aunque funcionalmente equivalente); se recomienda copia de seguridad.
  - No soporta: DRM, Apple Lossless, HE-AAC/SBR, AAC crudo. Documentar y rechazar con mensaje claro.

## 8. Comportamientos del legado que el rewrite debe preservar o corregir

| Tema | Comportamiento legado | Regla para el rewrite |
|---|---|---|
| Edición MP3 | Modifica solo `global_gain`; pasos 1.505 dB; clamp/wrap | Preservar exactamente, incluyendo casos límite 0/255 |
| Análisis | ReplayGain clásico (ventana 50 ms, percentil 95, PINK_REF 64.82) | Preservar como modo por defecto; EBU R128 opcional |
| Etiquetas | APE por defecto; ID3v2.4 con RVA2/TXXX; conserva campos desconocidos | Mismos nombres, formatos y compatibilidad bidireccional |
| Escritura | Temporal o directa, sin verificación posterior exhaustiva | Escritura atómica, validación y verificación antes de reemplazar |
| Undo | Basado en etiqueta; en AAC no bit a bit idéntico | Mantener semántica y documentar limitaciones |
| Clipping | Pregunta interactiva sin `-c`; `-k` auto-recorta | Mantener en modo compatibilidad; comportamiento no interactivo seguro en CLI nueva |
| Errores | Algunos provocan `exit(1)` inmediato; opciones desconocidas solo avisan | Errores claros, códigos consistentes y sin pánicos |
| Unicode | `wmain` en Windows en esta instantánea; lógica heredada en C | Manejo correcto de UTF-8/UTF-16 en todas las plataformas |

## 9. Referencias de código

- Opciones y flujo principal: [mp3gain.c](../legacy/mp3gain/mp3gain.c) (`fullUsage`, `main_impl`).
- Análisis: [gain_analysis.c](../legacy/mp3gain/gain_analysis.c), [gain_analysis.h](../legacy/mp3gain/gain_analysis.h).
- Edición de frames: `changeGain()` en [mp3gain.c](../legacy/mp3gain/mp3gain.c).
- Etiquetas APE: [apetag.c](../legacy/mp3gain/apetag.c).
- Etiquetas ID3v2: [id3tag.c](../legacy/mp3gain/id3tag.c).
- AAC/MP4: [aacgain.cpp](../legacy/aacgain/aacgain.cpp), [MP4MetaFile.cpp](../legacy/aacgain/MP4MetaFile.cpp), [README](../legacy/aacgain/README).
- Man page: [mp3gain.sgml](../legacy/mp3gain/mp3gain.sgml).
