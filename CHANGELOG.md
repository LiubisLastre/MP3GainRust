# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and this project adheres to [Semantic Versioning](https://semver.org/).

## [2.0.0-rc.2] - 2026-12-19

### Changed

- **Workflow de release para Windows x64:** el tag `v*` publica directamente las
  dos opciones de la pre-release (instalador NSIS y ZIP portable), con notas
  extraídas de este CHANGELOG, hashes SHA-256 en las notas, firma opcional con
  SignPath Foundation y atestación de procedencia opcional. Las builds para
  Linux y macOS quedan fuera de esta primera pre-release.
- **README bilingüe y paquetes de release:** README en español e inglés
  orientado al usuario final (novedades, calidad y fidelidad, modos y
  preajustes, guía rápida, descargas y limitaciones); los paquetes de Windows
  incluyen ambos README y la release se publica como instalador NSIS o ZIP
  portable.
- **Identidad de fork:** MP3Gain Rust, fork creado y mantenido por Liubis
  Lastre, se presenta en README, NOTICE, LICENSE,
  manual, diálogo «Acerca de», barra de título y metadatos de empaquetado como
  un fork independiente y una versión nueva de MP3Gain (Glen Sawyer) y AACGain
  (David Lasker, Altos Design, Inc.), conservando los créditos, avisos de
  copyright y licencias originales.
- **Icono de la aplicación y de la ventana:** los iconos de empaquetado se
  generan ahora desde el logotipo SVG de la interfaz (ICO multirresolución de
  16 a 256 px y PNG de 256 px) y la ventana de la GUI muestra el logotipo en la
  barra de título.
- **Firma gratuita de releases Windows:** el workflow de release puede firmar
  los ejecutables y el instalador con Authenticode a través de SignPath
  Foundation para proyectos open source, e intenta generar una atestación de
  procedencia de GitHub (opcional). La configuración del proyecto y las
  variables de CI se documentan en `.signpath/README.md`.
- **Control inteligente de trabajos de análisis:** el máximo recomendado se
  calcula como el 75 % de los procesadores lógicos detectados (redondeado hacia
  abajo, mínimo 1). La GUI limita el campo a 1–N, muestra el número detectado y
  el recomendado, avisa en vivo al superarlo o al usar todos los hilos, permite
  volver al recomendado con un botón y avisa si una preferencia guardada supera
  N al cargar. El motor y la CLI usan el mismo recomendado por defecto y
  `--jobs` avisa por stderr cuando se supera.
- **GUI — tabla adaptable al ancho de la ventana:** al ensanchar la ventana,
  la columna de archivo absorbe el espacio sobrante para que la tabla llene el
  ancho disponible; si esa columna se redimensiona manualmente se respeta el
  ancho elegido y «Restablecer columnas» recupera el ajuste automático. Con
  ventanas estrechas se mantiene el desplazamiento horizontal.
- **Análisis de álbum en paralelo:** el motor analiza cada pista de un álbum
  de forma aislada con hasta `jobs` hilos y fusiona los histogramas clásicos o
  los segmentos EBU R128 en el orden original, por lo que «Analizar álbum»
  obtiene el mismo resultado que la acumulación secuencial clásica, también en
  álbumes mixtos MP3+AAC. La GUI reparte además la concurrencia entre grupos
  de álbum independientes y conserva el orden de filas y grupos.
- **GUI — tabla agrupada por carpeta:** la ruta se muestra una sola vez en la
  cabecera de cada carpeta, que incluye un selector tri-estado para seleccionar
  o deseleccionar todas sus filas; cada fila muestra solo el nombre del archivo
  (ruta completa en la ayuda emergente) y la ordenación se aplica dentro de
  cada grupo.
- **GUI — rediseño visual y organizativo:** sistema de diseño propio con
  tokens y temas claro/oscuro de marca, iconografía SVG embebida, shell en
  bandas (barra superior, comandos agrupados, opciones, tabla y barra de
  estado), tabla con encabezado fijo, insignias de estado,
  chips de formato/clipping, selección resaltada y desplazamiento horizontal
  cuando las columnas no caben, y diálogos modales centrados sobre la vista
  principal con secciones, avisos y pies de acción coherentes
  ([ADR 0009](docs/adr/0009-rediseno-ui-gui.md)).

### Fixed

- **GUI — arrastrar y soltar carpetas:** soltar una carpeta y usar «Añadir
  carpeta» ahora recorren siempre todas las subcarpetas y añaden los archivos de
  audio anidados; las subcarpetas ilegibles se omiten con aviso y registro. Se
  elimina el ajuste de subcarpetas de Ajustes; la clave legada `AddSubFolders`
  se muestra sin equivalencia en el asistente de importación y los
  `settings.json` antiguos con `add_subfolders` se ignoran sin error.

### Known issues (2.0.0-rc.2)

- La firma de Windows está preparada con SignPath Foundation, pero pendiente de
  aprobación y configuración: esta pre-release se publica sin firmar y puede
  mostrar avisos de SmartScreen; macOS usa firma ad-hoc.
- Quedan pendientes las comprobaciones manuales de escritorio (lector de
  pantalla, escalado DPI, flujos interactivos del instalador/desinstalador y
  arranque en Linux/macOS).

## [2.0.0-rc.1] - 2026-12-17

### Added

- **Phase 6 — EBU R128 / ReplayGain 2.0 and true peak:**
  - Pure-Rust `mp3gain-loudness` crate (BS.1770 K-weighting per native sample
    rate, 400 ms blocks with 75 % overlap, −70 LUFS / −10 LU gating, LRA, 4×
    true peak and joint album gating).
  - Optional R128 analysis mode with ReplayGain 2.0 tags relative to −18 LUFS,
    true peak peaks, `minmax`/`undo` preserved and immutable built-in presets
    (`classic`, `replaygain2`, `broadcast`, `streaming`, `podcast`).
  - Modern CLI flags `--preset`, `--analysis-mode`, `--target-lufs`, additive
    JSON `schema_version: 2` and R128 CSV columns, `--save-session` /
    `--load-session` with the versioned `mp3gain-session` v1 format.
  - GUI mode/preset selector, LUFS/LRA/true peak columns and details, true-peak
    clipping prediction, JSON/CSV export and session save/load.
  - Golden R128 baselines and `verify-r128-golden` / `check-r128-golden`
    harness commands; optional FFmpeg contrast test.
- **Phase 7 — GUI parity and migration:**
  - Persistent JSONL GUI logs with 1 MiB × 3 rotation, log viewer with filters
    and confirmed clearing, and additive `logs_enabled` preference.
  - Tolerant M3U/M3U8 playlist import (UTF-8/UTF-16/CP1252, relative paths,
    duplicates and warnings) via button and drag-and-drop.
  - Manual album groups in the GUI with create/rename/assign/unassign/delete,
    analysis/apply integration and session/export labels.
  - Interactive column resizing with persisted widths and reset action.
  - Separate **Max track** and **Max album** no-clip actions computed from
    sample/true peak and applied through the normal preview/backup/tag/undo flow.
  - Read-only Windows registry import wizard for classic MP3Gain settings with
    key-by-key preview and atomic settings update.
  - Legacy `.m3g`/`.csv` classic analysis import with VB `Write #` parsing,
    relative path resolution, exact size and ±2 s mtime validation, `global_gain`
    scan, consistent album handling and imported-row marking.
  - External JSON i18n catalogs in `locales/` (embedded `en`/`es`, runtime
    loading from executable and user data directories, 95 % exposure threshold,
    fallback to English then key) and `check-locales` / `migrate-legacy-lang`
    harness commands with generated drafts in `locales/drafts/`.
  - Bilingual mdBook user manual (`docs/manual/en`, `docs/manual/es`), project
    metadata (`CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`) and CI manual
    build plus relative-link checks.

### Changed

- GUI language preferences accept external catalog codes while keeping
  `system`, `en` and `es` compatible with existing settings files.
- The i18n crate now loads versioned JSON catalogs instead of a compiled-in
  hard-coded table; English and Spanish remain embedded and complete.
- Added minimal audited dependencies: `chrono` (local date comparison for legacy
  analysis import), `winreg` (read-only Windows settings import) and `directories`
  in the i18n crate.

### Security

- All new workflows remain read-only until the normal preview is confirmed;
  registry access uses `KEY_READ` only and legacy imports never write audio.
- Settings, session and catalog writes stay atomic; untrusted catalog/legacy
  inputs are validated with explicit warnings and no panics.

### Known issues (rc)

- Interactive desktop checks from `docs/05-checklist-manual-gui.md` (real
  screen reader, 100/150/200 % DPI, interactive installer/uninstaller flows,
  Linux/macOS window launch and drag-and-drop, and signing/notarization with
  real certificates) remain pending for the final `2.0.0` gate.
- Release artifacts are unsigned unless signing secrets are configured:
  Windows may show a SmartScreen warning and macOS uses ad-hoc signing, so
  Gatekeeper may ask for confirmation.
- The archived legacy code lives under `legacy/` and is excluded from release
  packages and the SBOM.
