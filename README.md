# MP3Gain Rust — fork de MP3Gain / AACGain

**Idiomas:** Español · [English](README.en.md)

**MP3Gain Rust** es un fork independiente de MP3Gain y AACGain: una versión
nueva, reescrita en Rust, creada y mantenida por [Liubis Lastre](https://github.com/LiubisLastre)
y basada en el software y los autores originales. No es la versión oficial de
MP3Gain/AACGain ni está afiliada a sus autores originales. Consulta
[Origen, fork y créditos](#origen-fork-y-créditos) y [`NOTICE`](NOTICE).

Normaliza la sonoridad de tu música en **MP3 y AAC/M4A sin recodificar el audio**:
ajusta la ganancia dentro del propio archivo y las etiquetas ReplayGain, sin
generaciones de pérdida. Mantiene el comportamiento clásico de MP3Gain 1.6.2 y
añade un modo moderno EBU R128 / ReplayGain 2.0, una interfaz gráfica nueva y
herramientas para bibliotecas grandes.

[Descargar](https://github.com/LiubisLastre/MP3GainRust/releases) ·
[Manual de usuario](docs/manual/es/src/SUMMARY.md) ·
[Novedades](CHANGELOG.md)

## Por qué usar MP3Gain Rust

- **Calidad sin recodificar:** el audio no se vuelve a comprimir; solo se ajusta
  el campo de ganancia y las etiquetas ReplayGain. Se conservan las etiquetas y
  metadatos no gestionados.
- **Fiel al original:** el modo clásico reproduce byte a byte los resultados de
  MP3Gain 1.6.2 y AACGain 1.9.0, validados contra los binarios originales.
- **Análisis moderno:** EBU R128 / ReplayGain 2.0 con sonoridad integrada (LUFS),
  rango de sonoridad (LRA), pico real y preajustes para emisión, streaming,
  podcast o música.
- **Más rápido:** análisis en paralelo por pista y por álbum, con un número de
  trabajos configurable.
- **Interfaz nueva y cómoda:** GUI de escritorio con temas claro/oscuro, tabla
  agrupada por carpetas, vista previa, deshacer, atajos y registros.
- **Seguro y reversible:** vista previa antes de escribir, escritura atómica,
  copias de seguridad, deshacer y detección de clipping.
- **Bilingüe y portable:** español e inglés; esta primera pre-release ofrece
  Windows x64 y el código está preparado para Linux y macOS.

## Novedades y mejoras del fork

### Reescritura completa en Rust

El núcleo de análisis, el motor de edición, la línea de comandos y la interfaz
gráfica están escritos en Rust. El objetivo es un comportamiento más predecible
y seguro, sin renunciar a los algoritmos originales: el modo clásico y los
formatos de etiquetas siguen siendo compatibles byte a byte con MP3Gain 1.6.2 y
AACGain 1.9.0. La parte AAC conserva el códec probado de AACGain/FAAD2 y su
límite con el resto del programa está aislado y auditado.

### Análisis moderno: EBU R128 / ReplayGain 2.0

- Sonoridad integrada en LUFS, rango de sonoridad (LRA) y pico real (dBTP).
- Medición de álbum con gating conjunto, también en álbumes mixtos MP3 + AAC.
- Cinco preajustes integrados: `classic`, `replaygain2`, `broadcast`,
  `streaming` y `podcast`.
- La GUI muestra columnas y detalles de LUFS, LRA, pico real y clipping; la CLI
  los exporta en JSON y CSV.

### Interfaz gráfica nueva

- Flujo guiado: añadir → analizar pista, álbum o peak → previsualizar → aplicar
  → deshacer.
- Arrastrar y soltar archivos, carpetas y listas M3U/M3U8, con escaneo recursivo
  de todas las subcarpetas.
- Tabla agrupada por carpeta, con ordenación, anchos de columna ajustables,
  selección múltiple y selector tri-estado por carpeta.
- Agrupación de álbumes configurable: cada carpeta es un álbum, todos los
  archivos son un álbum o grupos manuales con nombre propio.
- Temas claro, oscuro o del sistema, iconografía y logotipo nuevos, y textos en
  español e inglés.
- Visor de registros, atajos de teclado, resumen de resultados con opción de
  deshacer y avisos claros antes de aplicar cambios.

### Seguridad y control del usuario

- **Vista previa antes de escribir**, con pasos de ganancia, copia de
  seguridad, formato de etiqueta, avisos y pico proyectado.
- **Política de clipping configurable:** detener con error, omitir, limitar o
  permitir; el análisis de clipping es independiente para pista y álbum.
- **Ganancia máxima sin clipping** por pista y por álbum, calculada a partir del
  pico de muestra o del pico real en R128.
- **Escritura atómica y verificada:** si hay un error o se cancela, el archivo
  original queda intacto.
- **Copias de seguridad y deshacer** desde la GUI y la CLI.
- **Registro local** de análisis, cambios y errores para revisar qué se hizo.

### Rendimiento para bibliotecas grandes

- Análisis en paralelo de pistas y de álbumes; los resultados se combinan en el
  mismo orden que el análisis secuencial clásico.
- La GUI reparte el trabajo entre álbumes independientes y permite cancelar la
  operación.
- Por defecto se usa el 75 % de los procesadores lógicos (mínimo 1) y se avisa
  si se intenta usar más de lo recomendado.

### Migración desde MP3Gain clásico

- Importación de listas M3U/M3U8 (UTF-8, UTF-16 o CP1252, rutas relativas,
  comentarios y avisos por archivos ausentes).
- Importación de los análisis clásicos `.m3g` y `.csv` de la GUI original, con
  validación de tamaño y fecha (solo en modo Clásico).
- Asistente de importación de ajustes clásicos desde el registro de Windows,
  en modo de solo lectura.
- Se conservan los nombres de etiquetas ReplayGain que ya usan los
  reproductores.

### Listo para tu escritorio

- **Windows x64:** ZIP portable sin instalación e instalador NSIS por usuario
  con accesos directos opcionales y desinstalador.
- **Linux:** los scripts de empaquetado (AppImage, `.deb` y tarball CLI) están
  incluidos; sus artefactos se publicarán en versiones posteriores.
- **macOS:** los scripts para `MP3Gain.app` y el DMG universal están incluidos;
  sus artefactos se publicarán en versiones posteriores.
- Nuevo icono de la aplicación, también en la barra de título de la ventana.

## Calidad y fidelidad

MP3Gain Rust está pensado para que la calidad del audio y la compatibilidad no
sean una concesión:

- **Sin recodificación:** no hay pérdida de generación. Se modifican únicamente
  los campos de ganancia del flujo MP3/AAC y las etiquetas ReplayGain; el resto
  de etiquetas y metadatos se mantiene intacto.
- **Modo clásico byte a byte:** mismos resultados que MP3Gain 1.6.2 y AACGain
  1.9.0. La reescritura se valida con 101/101 casos de referencia del núcleo,
  114/114 de la CLI clásica y 25/25 de AAC frente a los binarios originales.
- **R128 contrastado:** 14 casos de referencia con tolerancias de ±0,1 LU y
  ±0,2 dBTP, además de contraste con FFmpeg en integración continua.
- **Operaciones verificadas:** escritura atómica, verificación posterior y
  sustitución solo al finalizar correctamente.
- **Estabilidad:** pruebas de fuzzing y de propiedades en el análisis y la
  edición de etiquetas, con cobertura de archivos grandes, rutas largas y fallos
  de E/S. Las entradas no válidas se rechazan con un error claro y nunca se
  escriben.

## Modos de análisis y preajustes

El modo clásico es el predeterminado para máxima compatibilidad; el modo EBU
R128 es opcional. Los preajustes integrados fijan el modo y el objetivo de
sonoridad:

| Preajuste | Modo | Objetivo | Uso recomendado |
| --- | --- | --- | --- |
| `classic` | Clásico (MP3Gain 1.6.2) | 89,0 dB | Máxima compatibilidad con tu biblioteca y reproductores |
| `replaygain2` | EBU R128 / ReplayGain 2.0 | −18,0 LUFS | Referencia ReplayGain 2.0 |
| `broadcast` | EBU R128 | −23,0 LUFS | Emisión y broadcast |
| `streaming` | EBU R128 | −14,0 LUFS | Plataformas de streaming |
| `podcast` | EBU R128 | −16,0 LUFS | Podcast y voz |

En el modo clásico la ganancia se expresa en pasos de 1,5 dB y el volumen
objetivo puede ajustarse entre 75 y 105 dB. En el modo R128 puedes fijar la
sonoridad objetivo entre −30 y −5 LUFS y medir el pico real. Ambos modos
permiten analizar pistas, álbumes completos o solo el pico.

El modo clásico y el R128 no se mezclan: cambiar de modo requiere reanalizar y
reemplaza las etiquetas gestionadas. Las etiquetas ReplayGain 2.0 usan los
mismos nombres (`replaygain_track_gain`, `replaygain_album_gain`,
`replaygain_track_peak`, `replaygain_album_peak`, `minmax` y `undo`) con la
semántica relativa a −18 LUFS.

## Uso rápido

### Interfaz gráfica

1. Añade archivos, carpetas o listas M3U/M3U8, o arrástralos a la ventana.
2. Elige el modo, el preajuste y el objetivo.
3. Analiza pista, álbum o peak.
4. Selecciona las filas (o déjalas vacías para actuar sobre todas) y elige una
   acción: aplicar ganancia, ganancia máxima sin clipping, ganancia constante,
   deshacer o borrar etiquetas de ganancia.
5. Revisa la vista previa y confirma. El resumen final permite deshacer en ese
   momento.

Atajos principales: `Ctrl+O` añadir archivos, `Ctrl+Shift+O` añadir carpeta,
`Ctrl+T` analizar pista, `Ctrl+U` analizar álbum, `Ctrl+G` aplicar pista,
`Ctrl+B` aplicar álbum, `Ctrl+Z` deshacer, `Ctrl+,` ajustes y `Esc` cerrar o
cancelar.

### Línea de comandos

El binario `mp3gain` mantiene el modo de compatibilidad con las opciones
históricas y ofrece subcomandos modernos para automatizar y exportar:

```sh
# Analizar y guardar una sesión
mp3gain analyze --preset=replaygain2 --save-session analisis.json cancion.mp3

# Previsualizar una aplicación de álbum con copia de seguridad
mp3gain apply --dry-run --album --backup carpeta/*.mp3

# Aplicar la sesión guardada
mp3gain apply --yes --load-session analisis.json

# Exportar las etiquetas de un AAC a CSV
mp3gain tag show --csv cancion.m4a
```

La CLI también permite exportar en JSON o CSV, elegir el idioma, ajustar el
número de trabajos, aplicar una política de clipping y consultar o editar las
etiquetas ReplayGain. El manual contiene la referencia completa de opciones y
códigos de salida.

## Descarga e instalación

Las versiones publicadas están en
[GitHub Releases](https://github.com/LiubisLastre/MP3GainRust/releases). Cada
release incluye los dos artefactos para Windows x64 y las notas con sus hashes
SHA-256. Las builds para Linux y macOS no forman parte de esta primera
pre-release.

Para Windows hay dos opciones: el **instalador** (crea accesos directos y
desinstalador, sin pedir administrador) o el **ZIP portable** (no requiere
instalación; puedes ejecutarlo desde cualquier carpeta o unidad USB).

Si al abrir el instalador aparece «Error writing temporary file», copia el
`.exe` a una carpeta local (por ejemplo `D:\` o el Escritorio) y ejecútalo desde
el Explorador de Windows.

| Plataforma | Archivos | Notas |
| --- | --- | --- |
| **Windows x64** | `MP3Gain-<versión>-windows-x64-portable.zip` y `MP3Gain-<versión>-windows-x64-setup.exe` | El ZIP portable no necesita instalación; el instalador es por usuario y no requiere administrador. Incluye `mp3gain-gui.exe` y `mp3gain.exe`. |

**Firma y SmartScreen (Windows):** el proyecto está preparado para firmar
gratuitamente los ejecutables y el instalador con SignPath Foundation. Las
notas de cada release indican si está firmada. Si una versión aún no está
firmada, SmartScreen puede mostrar «Windows protegió su PC»; si confías en el
origen, puedes continuar con «Ejecutar de todas formas». Incluso en releases
firmadas, la primera descarga puede mostrar un aviso mientras el certificado
acumula reputación.

## Formatos admitidos y limitaciones conocidas

**Formatos admitidos:**

- **MP3:** MPEG 1/2/2.5 Layer III, CBR y VBR, con etiquetas APEv1/v2, ID3v2.2,
  ID3v2.3, ID3v2.4, ID3v1 y Lyrics3v2.
- **AAC:** AAC-LC en contenedores MP4/M4A/M4V con una única pista de audio (se
  permite vídeo con una pista de audio) y etiquetas `ilst` de iTunes.
- **Álbumes mixtos** de MP3 y AAC.
- En la CLI, la salida clásica tabulada y el modo de compatibilidad con las
  opciones históricas de MP3Gain/AACGain.

**Limitaciones conocidas:**

- No se admiten DRM (`.m4p`), Apple Lossless (ALAC), HE-AAC/SBR, AAC sin
  contenedor (ADTS), MP4 fragmentado, archivos truncados o corruptos, ni varias
  pistas de audio en un mismo archivo. La aplicación no reproduce audio.
- En AAC, deshacer es funcional pero no devuelve un archivo idéntico bit a bit
  al original; por eso el backup automático está activado por defecto.
- El modo R128 admite mono, estéreo y 5.1; otros layouts se rechazan con un
  error claro. El LRA puede no estar disponible en archivos de menos de 3 s.
- El modo de análisis no se deduce de las etiquetas: si cambias entre Clásico y
  R128, hay que reanalizar.
- La importación de análisis clásicos `.m3g`/`.csv` solo está disponible en
  modo Clásico. La importación de ajustes clásicos desde el registro solo está
  disponible en Windows y es de solo lectura.

## Idiomas y privacidad

La interfaz gráfica y los mensajes de la CLI están disponibles en **español e
inglés**. Todo el procesamiento (análisis, edición, etiquetas, registros e
informes) se realiza en tu equipo; la aplicación no envía archivos ni datos a
Internet.

## Documentación

- [Manual de usuario (español)](docs/manual/es/src/SUMMARY.md) y
  [User manual (English)](docs/manual/en/src/SUMMARY.md)
- [Historial de cambios](CHANGELOG.md)
- [Aviso de atribución](NOTICE) y [licencia](LICENSE)
- ¿Quieres compilar o contribuir? Consulta [CONTRIBUTING.md](CONTRIBUTING.md) y
  la documentación técnica en [`docs/`](docs/).

## Origen, fork y créditos

MP3Gain Rust no es un proyecto nuevo desde cero: es un **fork** de MP3Gain y
AACGain, creado y mantenido por **Liubis Lastre**. La versión original de
MP3Gain (hasta 1.6.2) fue creada por **Glen Sawyer** (Copyright 2001-2009);
**AACGain 1.9.0**, que añadió el soporte AAC/MP4 sobre MP3Gain, por **David
Lasker, Altos Design, Inc.** (Copyright 2004-2010). Colaboradores históricos
incluyen a Stefan Partheymüller, John Zitterkopf, Artur Polaczynski, Mark
Armbrust y otras personas del proyecto original. Sitio original de MP3Gain:
<https://mp3gain.sourceforge.net/>.

Qué se conserva del proyecto original:

- Los nombres MP3Gain y AACGain se mantienen para identificar el software del
  que deriva esta versión y para acreditar a sus autores.
- Los avisos de copyright, las licencias LGPL-2.1-or-later / GPL-2.0-or-later y
  las atribuciones de terceros están en [`NOTICE`](NOTICE), [`LICENSE`](LICENSE),
  [`LICENSE-LGPL-2.1`](LICENSE-LGPL-2.1) y [`LICENSE-GPL-2.0`](LICENSE-GPL-2.0).
- El árbol histórico del proyecto original (MP3Gain 1.6.2, AACGain 1.9.0, GUI
  legada y sitio web) se conserva en [`legacy/`](legacy/README.md) como oráculo
  de compatibilidad y no se incluye en los artefactos publicados.

Los autores originales no mantienen, patrocinan ni respaldan esta versión; los
errores o cambios de MP3Gain Rust corresponden a Liubis Lastre y colaboradores.

## Licencias y atribución

El núcleo MP3, el medidor `mp3gain-loudness`, el motor y el harness se distribuyen
bajo LGPL-2.1-or-later; la CLI, la GUI, el catálogo i18n compartido y
`mp3gain-aac` lo hacen bajo GPL-2.0-or-later. `mp3gain-aac` vendoriza FAAD2 2.7
(GPL-2.0-or-later) y mp4v2 r355
(cabeceras MPL-1.1 y `COPYING` LGPL-2.0, conservados íntegros). Consulta
[`NOTICE`](NOTICE),
[`crates/mp3gain-aac/vendor/PROVENANCE.md`](crates/mp3gain-aac/vendor/PROVENANCE.md),
[`LICENSE-LGPL-2.1`](LICENSE-LGPL-2.1) y [`LICENSE-GPL-2.0`](LICENSE-GPL-2.0).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: Liubis Lastre ([@LiubisLastre](https://github.com/LiubisLastre))
- Approvers (firma de releases): Liubis Lastre ([@LiubisLastre](https://github.com/LiubisLastre))

Privacidad: este programa no transfiere información a otros sistemas en red salvo que lo solicite el usuario o quien lo instale o ejecute; el análisis y la edición de audio se realizan localmente. Durante la firma de las releases, SignPath.io recibe los artefactos de Windows y los metadatos de la ejecución de GitHub Actions. This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Los ejecutables y el instalador de Windows de las releases de GitHub se firman con Authenticode a través de SignPath.io; el editor que muestra Windows es **SignPath Foundation**. Los binarios compilados localmente no están firmados. El proceso de alta, las variables de CI y la verificación están en [`.signpath/README.md`](.signpath/README.md).
