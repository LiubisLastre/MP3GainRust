# Plan — Progreso de importación en la GUI

## 1. Contexto y problema

Estado actual (verificado en el código):

- El escaneo de carpetas [`collect_audio_files()`](../crates/mp3gain-gui/src/workers.rs:838) se ejecuta en un hilo de trabajo pero no emite progreso ni comprueba cancelación. Lo usan [`pick_folder_task()`](../crates/mp3gain-gui/src/workers.rs:123) y [`scan_folder_task()`](../crates/mp3gain-gui/src/workers.rs:146).
- Al añadir rutas, [`add_paths_and_load_tags()`](../crates/mp3gain-gui/src/app.rs:4084) ejecuta [`AppState::add_paths()`](../crates/mp3gain-gui/src/app.rs:1094) en el hilo de UI (`is_file`, `canonicalize`, deduplicación lineal O(n²) y detección de formato por contenido) y después [`load_tags_task()`](../crates/mp3gain-gui/src/workers.rs:287), que procesa todos los archivos sin progreso ni cancelación y envía un único mensaje final (`TagsLoaded`/`FormatsLoaded`).
- Todos los orígenes convergen en esa ingesta: diálogo de archivos ([`pick_files_task()`](../crates/mp3gain-gui/src/workers.rs:111)), diálogo de carpeta, arrastrar y soltar ([`Message::FileDropped`](../crates/mp3gain-gui/src/app.rs:2153)), lista M3U ([`load_playlist_task()`](../crates/mp3gain-gui/src/workers.rs:175)) y análisis legado `.m3g`/`.csv` ([`load_legacy_analysis_task()`](../crates/mp3gain-gui/src/workers.rs:202) y [`load_legacy_analysis()`](../crates/mp3gain-engine/src/legacy_analysis.rs:145), que además escanea `global_gain` por pista sin control).
- La GUI ya tiene un patrón de progreso en la barra de estado ([`view_status_bar()`](../crates/mp3gain-gui/src/ui/main.rs:633)): texto, barra, porcentaje y botón «Detener»; usa [`AppState::global_progress()`](../crates/mp3gain-gui/src/app.rs:986) y [`Message::CancelJob`](../crates/mp3gain-gui/src/app.rs:2244), pero solo se activa con `active_job` (análisis/mutación). [`AppState::is_busy()`](../crates/mp3gain-gui/src/app.rs:980) tampoco contempla la importación.
- La barra de comandos usa `active_job.is_none()` ([`view_command_bar()`](../crates/mp3gain-gui/src/ui/main.rs:200)) y varios manejadores de mensajes no se protegen contra una importación concurrente.

Consecuencias con miles de archivos: la ventana se congela al añadir, el escaneo de carpetas y la lectura de etiquetas no muestran actividad, no se puede cancelar y el estado no refleja un trabajo en curso.

## 2. Decisiones acordadas con el usuario

1. **Alcance:** todos los orígenes que comparten la ingesta —archivos, carpeta, arrastrar y soltar, M3U y análisis legado `.m3g`/`.csv`—.
2. **Presentación:** reutilizar el área de progreso de la barra de estado inferior (texto de fase, barra, contador y botón «Detener»), con el estilo existente.
3. **Cancelación:** sí, con «Detener» en todas las fases. Al cancelar se retiran de la lista las filas añadidas por esa importación (las preexistentes no se tocan) y se muestra un resumen de cancelación. Los archivos en disco nunca se modifican durante la importación.
4. **Descubrimiento de carpetas:** texto con contador de archivos encontrados y barra indeterminada animada (sin porcentaje). Una vez conocido el total, fases determinadas: «Añadiendo archivos… x/M» y «Leyendo etiquetas… y/M».
5. **Aparición de filas:** progresiva por lotes conforme se validan; las columnas de formato/etiquetas se actualizan en la fase de metadatos. Orden determinista.
6. **Importación = ocupado:** mientras importa se deshabilitan las acciones en conflicto (añadir archivos/carpeta, importar M3U o legado, analizar, aplicar, deshacer, borrar etiquetas, quitar/limpiar filas, cargar sesión, arrastrar y soltar, atajos); solo queda activo «Detener». La tabla sigue siendo navegable, ordenable y seleccionable.
7. **Rendimiento:** este cambio solo aporta progreso, cancelación y responsividad. El procesamiento se mantiene secuencial y determinista por archivo; no se paraleliza la carga de metadatos en este cambio.

## 3. Diseño propuesto

### 3.1 Fases de una importación

```mermaid
flowchart TD
    A[Inicio de importacion] --> B{Origen}
    B -->|Carpeta o DnD de carpeta| C[Scanning: Buscando archivos N encontrados]
    B -->|Archivos DnD o M3U| E[Adding: Añadiendo archivos x de M]
    B -->|Analisis legado m3g o csv| L[Legacy: Importando analisis clasico x de M]
    C -->|FolderChosen| E
    L --> E
    E --> F[ReadingTags: Leyendo etiquetas y de M]
    F --> G[Finished: resumen y cierre]
    C -.->|Detener| X[Cancelar y rollback]
    L -.->|Detener| X
    E -.->|Detener| X
    F -.->|Detener| X
```

- **Scanning (solo carpetas):** recorre el árbol de forma recursiva (mismas reglas de enlaces simbólicos/junctions y orden determinista actuales). Emite `found` de forma acotada (cada ~100 entradas o ~50 ms). Cancelable por directorio y por entrada.
- **Adding:** valida cada ruta (`is_file`, extensión soportada), canonicaliza la clave, deduplica contra las claves existentes y dentro del lote, y detecta el formato por contenido. Emite lotes de filas aceptadas y rutas rechazadas. Total = número de entradas de origen.
- **ReadingTags:** para cada fila aceptada lee etiquetas ReplayGain y valida flujo/formato con el registro mixto MP3+AAC, reproduciendo exactamente el comportamiento actual de [`load_row_metadata()`](../crates/mp3gain-gui/src/workers.rs:300). Emite actualizaciones en el mismo orden de emisión de filas. Total = filas aceptadas.
- **Legacy (`.m3g`/`.csv`):** fase propia en el motor (lectura, validación de tamaño/mtime y escaneo de `global_gain`) con progreso por entrada y cancelación; al terminar continúa con Adding y ReadingTags como cualquier otro origen.
- **Finished:** resumen, logs y limpieza del estado de importación.

### 3.2 Modelo de estado y mensajes

En [`job.rs`](../crates/mp3gain-gui/src/job.rs):

- `ImportPhaseProgress`: `Scanning { found: usize }`, `Adding { done: usize, total: usize }`, `ReadingTags { done: usize, total: usize }`, `Legacy { done: usize, total: Option<usize> }`.
- `ImportRow { path: PathBuf, key: String, format: Option<AudioFormat> }`.
- `ImportRowMetadata { tags: Option<ReplayGainInfo>, format: RowFormatInfo }` (se empareja por orden con la cola de ids pendientes de la UI).
- `ImportEvent`: `Progress(ImportPhaseProgress)`, `Rows { rows: Vec<ImportRow>, rejected: Vec<PathBuf> }`, `Metadata { updates: Vec<ImportRowMetadata> }`, `Finished { cancelled: bool }`.

En [`app.rs`](../crates/mp3gain-gui/src/app.rs):

- Nuevo `ImportState` en `AppState`:
  - `phase: ImportPhaseProgress`;
  - `cancel: CancelToken`;
  - `added_ids: Vec<u64>` (filas creadas por esta importación, para rollback);
  - `pending_metadata_ids: VecDeque<u64>` (orden de asignación para emparejar `Metadata`);
  - `rejected: Vec<PathBuf>` y contadores de origen para el resumen;
  - `pending_legacy: Option<PendingLegacyImport>` (mapa clave canónica → datos de pista/álbum, ruta del análisis, contadores y si el álbum fue aceptado);
  - `tick: u64` para la animación indeterminada.
- `Message` nuevos: `ImportEvent(ImportEvent)`, `ImportTick`, `FolderPicked(Option<PathBuf>)`, `LegacyAnalysisPicked(Option<PathBuf>)`.
- [`AppState::is_busy()`](../crates/mp3gain-gui/src/app.rs:980) devuelve `active_job.is_some() || import.is_some()`.
- `AppState::import_progress()` devuelve la fase actual y la fracción conocida (o `None` en Scanning) para la barra de estado.
- [`Message::CancelJob`](../crates/mp3gain-gui/src/app.rs:2244): si hay `active_job`, cancela su token; si hay importación, marca `cancel` y pasa a estado «cancelando» (se ignoran lotes posteriores salvo `Finished`).
- Rollback al recibir `Finished { cancelled: true }`:
  - retirar de `rows` los ids de `added_ids`;
  - quitar esos ids de `selected` y depurar grupos manuales con el método existente;
  - descartar `pending_metadata_ids` y `pending_legacy`;
  - `next_id` no se retrocede;
  - mensaje de estado «Importación cancelada» (con avance si el total era conocido) y sin tocar archivos en disco.

### 3.3 Workers, control y lotes

En [`workers.rs`](../crates/mp3gain-gui/src/workers.rs):

- **Escaneo:** refactorizar `collect_audio_files` en una variante con control (callback de encontrados + `CancelToken`) que devuelva `Completed(FolderScan)` o `Cancelled { found }`. Se conserva el envoltorio actual para los tests existentes. Reglas de recorrido, orden, `skipped` y errores de raíz sin cambios.
- **Ingesta:** `ImportJob { paths, existing_keys, cancel, ... }` y `run_import_job(&job, &emit)` síncrono (testeable sin Iced, igual que `run_analysis_job`), más `import_paths_task(job)` que lo ejecuta en `spawn_stream` y reenvía `Message::ImportEvent`.
  - La lista de claves existentes se pasa como instantánea desde la UI; la UI vuelve a comprobar la clave al insertar (defensa).
  - La detección de formato y la lectura de etiquetas/metadatos se mueven íntegramente al hilo de trabajo (se extrae un helper por fila desde `load_row_metadata`).
  - Coalescencia: emitir lotes de ~100 archivos o ~50 ms; comprobar cancelación antes de cada archivo; progreso monótono.
  - `Finished { cancelled }` siempre al final (también si se cancela a mitad).
- **Carpeta:** `pick_folder_task` pasa a ser solo el diálogo y emite `FolderPicked(Option<PathBuf>)`; el update crea el estado/cancelación y lanza `scan_folder_task(root, cancel, emitter)`. El escaneo emite `Progress(Scanning { found })` y al terminar `Message::FolderChosen { root, files, skipped }` (se conserva el mensaje para los tests actuales). En `FolderChosen`, si hay cancelación pendiente se descarta y se hace rollback; si no, se transiciona a Adding con el mismo token.
- **Legado en el motor:** añadir variantes aditivas en [`legacy_analysis.rs`](../crates/mp3gain-engine/src/legacy_analysis.rs:145) —`load_legacy_analysis_with_control` / `import_legacy_analysis_with_control`— con callback de progreso y `CancelToken` (total = líneas no vacías tras leer el archivo; cancelación por línea y durante el escaneo). Las funciones actuales quedan como envoltorios sin control para no alterar tests/golden. La tarea de la GUI emite `Progress(Legacy { done, total })` y al terminar `LegacyAnalysisLoaded`.
- **Retirada del camino antiguo:** una vez migrados los orígenes y tests, retirar `load_tags_task` y los mensajes `TagsLoaded`/`FormatsLoaded` (o conservarlos solo si algún flujo los sigue usando); el pipeline nuevo actualiza etiquetas con `apply_tag_updates` y formato con `apply_format_updates` por lote.

### 3.4 Integración en `update` (todos los orígenes)

- `FilesChosen(paths)`: guardar contra `is_busy`; crear `ImportState` en Adding (`total = paths.len()`) y lanzar `import_paths_task`.
- `FolderPicked` / `FileDropped` con directorio: crear estado Scanning, lanzar escaneo controlado; actualizar `last_folder_dir` como hoy.
- `FileDropped` con archivo: iniciar job de importación con una ruta; ignorar el evento si hay trabajo ocupado.
- `PlaylistLoaded(Ok)`: conservar el resumen actual de la lista y lanzar el job de importación de sus entradas; `Err` como hoy.
- `ImportLegacyAnalysis` / `LegacyAnalysisPicked`: mantener los bloqueos actuales (modo R128 y ocupado); crear estado Legacy y lanzar la carga controlada. Al llegar `LegacyAnalysisLoaded`:
  - aplicar de inmediato los datos legados a filas ya existentes con la misma clave (duplicados preexistentes, como hoy);
  - guardar en `pending_legacy` los datos de las rutas que aún no están en la lista;
  - transicionar a Adding con esas rutas y continuar con ReadingTags;
  - al insertar cada fila con clave pendiente, aplicar la marca legada (estado `Analyzed`, `legacy_imported`, pista/álbum/ganancias efectivas, `refresh_metadata`), conservar la selección de la primera fila si no había selección, `recompute_effective`, log `legacy_analysis_import` y resumen `gui_legacy_imported` con álbum aceptado/rechazado.
- `ImportEvent::Rows`: asignar ids (`next_id`), crear `FileRow` con el formato detectado, aplicar legado pendiente si aplica, añadir a `rows`, `added_ids` y `pending_metadata_ids`; actualizar `last_files_dir` con la primera fila aceptada.
- `ImportEvent::Metadata`: emparejar por orden con `pending_metadata_ids` y aplicar `apply_tag_updates`/`apply_format_updates`.
- `ImportEvent::Finished`: limpiar `import`, fijar el mensaje/error final con la semántica actual por origen (ver 3.6) o el de cancelación; los logs de subcarpetas ilegibles se registran al recibir `FolderChosen` como hoy.

### 3.5 Interfaz

- [`view_status_bar()`](../crates/mp3gain-gui/src/ui/main.rs:633): nueva rama cuando `state.import` existe:
  - Scanning: texto «Buscando archivos… N encontrados» + barra indeterminada animada (sin porcentaje) + «Detener».
  - Adding/ReadingTags/Legacy: texto de fase + barra determinada con fracción + porcentaje + contador `x/M` + «Detener».
  - Botón «Detener» despacha `Message::CancelJob` (reutilizado).
- Animación: contador `tick` actualizado por `Message::ImportTick`; suscripción periódica mientras la importación esté en Scanning (o activa). Usar `iced::time::every` si el feature `time` está disponible en la versión fijada de Iced (habilitarlo en las features de `iced` en el `Cargo.toml` del workspace, sin dependencias nuevas); si no, generar los ticks con el patrón `spawn_stream` existente o `iced::window::frames`. La barra indeterminada anima la fracción con una onda/marqués sobre `progress_bar` existente.
- Bloqueo de acciones: [`view_command_bar()`](../crates/mp3gain-gui/src/ui/main.rs:200) y la zona de arrastre deben usar `!state.is_busy()` en lugar de `active_job.is_none()`; proteger los manejadores `AddFilesPressed`, `AddFolderPressed`, `ImportPlaylist`, `ImportLegacyAnalysis`, `FileDropped`, `RemoveSelected`, `RemoveAll`, `LoadSession`, atajos de teclado y cualquier otro que modifique filas; las acciones de análisis/aplicación ya consultan `is_busy()`.
- La tabla sigue operativa para navegar, ordenar y seleccionar; no se añade un `RowStatus` nuevo: las filas nacen `Queued` y las columnas de formato/etiquetas se rellenan en la fase de metadatos.

### 3.6 Resúmenes, errores y logs (preservar comportamiento)

- Archivos: primer rechazado → `gui_unsupported_file` como hoy; sin archivos válidos no se crea lista.
- Carpeta: `gui_folder_added`, `gui_folder_no_audio`, `gui_folder_skipped` con el formato actual de rutas omitidas y primer rechazado; logs `folder_scan`/`folder_unreadable`.
- M3U: resumen `gui_playlist_imported` (añadidos/omitidos/avisos) y log de error actuales.
- Legado: mismas validaciones R128/ocupado, resumen y log actuales; la importación nunca escribe audio.
- Cancelación: mensaje `gui_import_cancelled` (con `x/M` si el total era conocido); sin estado parcial ni filas a medio cargar.

### 3.7 i18n

Claves nuevas en [`locales/en.json`](../locales/en.json) y [`locales/es.json`](../locales/es.json) (mantener paridad que valida `mp3gain-i18n`/harness):

- `gui_import_scanning`: «Buscando archivos…» / “Scanning files…”
- `gui_import_found_count`: «encontrados» / “found”
- `gui_import_adding`: «Añadiendo archivos…» / “Adding files…”
- `gui_import_reading_tags`: «Leyendo etiquetas…» / “Reading tags…”
- `gui_import_legacy`: «Importando análisis clásico…» / “Importing classic analysis…”
- `gui_import_cancelled`: «Importación cancelada» / “Import cancelled”

El texto final se compone con el patrón existente (`format!("{}: {done}/{total}", tr(lang, key))`).

## 4. Fases de implementación

### Fase 1 — Modelo de importación, cancelación y rollback

Archivos: [`job.rs`](../crates/mp3gain-gui/src/job.rs), [`app.rs`](../crates/mp3gain-gui/src/app.rs).

- Tipos `ImportPhaseProgress`, `ImportRow`, `ImportRowMetadata`, `ImportEvent`.
- `ImportState` en `AppState`, `Message::ImportEvent`, `Message::ImportTick`, `FolderPicked`, `LegacyAnalysisPicked`.
- `is_busy()` con importación, `import_progress()`, `CancelJob` extendido y método de rollback/limpieza.
- Tests unitarios de estado: transiciones de fase, busy, rollback solo de filas añadidas, limpieza de selección/grupos.

**Aceptación:** el estado y las transiciones se prueban sin Iced; `cargo check -p mp3gain-gui` sin warnings.

### Fase 2 — Escaneo de carpetas con progreso y cancelación

Archivo: [`workers.rs`](../crates/mp3gain-gui/src/workers.rs).

- Variante controlada de `collect_audio_files` (encontrados + cancelación) y envoltorio actual intacto.
- `pick_folder_task` separado del escaneo (`FolderPicked`); `scan_folder_task` con emisor/cancelación.
- Emisión de `Progress(Scanning { found })` acotada y `FolderChosen` final (o descarte por cancelación).

**Aceptación:** tests de progreso creciente, cancelación sin añadir filas y reglas de recorrido/orden/`skipped` existentes en verde.

### Fase 3 — Trabajador de ingesta por lotes y control del análisis legado

Archivos: [`workers.rs`](../crates/mp3gain-gui/src/workers.rs), [`legacy_analysis.rs`](../crates/mp3gain-engine/src/legacy_analysis.rs).

- `ImportJob` + `run_import_job` síncrono + `import_paths_task`; fases Adding y ReadingTags con lotes, dedupe, detección de formato, etiquetas y metadatos; progreso monótono y cancelación por archivo.
- Helper por fila reutilizado por `load_row_metadata` (sin cambiar resultados).
- Variante con control de `load_legacy_analysis`/`import_legacy_analysis` (aditiva) con progreso por línea y cancelación.

**Aceptación:** tests de orden, dedupe contra existentes y duplicados, rechazados, paridad de metadatos MP3/AAC con `load_row_metadata`, progreso acotado y cancelación en ambas fases y en legado.

### Fase 4 — Integración en el `update` de todos los orígenes

Archivo: [`app.rs`](../crates/mp3gain-gui/src/app.rs).

- Conectar archivos, carpeta, DnD, M3U y legado al pipeline asíncrono; gestión de lotes de filas y metadatos, `pending_legacy`, resúmenes, logs y cancelación/rollback.
- Retirar la ingesta síncrona del camino de producción (`add_paths_and_load_tags`, `load_tags_task`, `TagsLoaded`/`FormatsLoaded` si quedan sin uso), manteniendo `AppState::add_paths` solo para carga de sesión/tests.

**Aceptación:** tests de los cinco orígenes con aparición por lotes, resúmenes idénticos a los actuales, cancelación con rollback y bloqueo de mensajes en conflicto.

### Fase 5 — UI, bloqueo de acciones e i18n

Archivos: [`ui/main.rs`](../crates/mp3gain-gui/src/ui/main.rs), [`app.rs`](../crates/mp3gain-gui/src/app.rs) (suscripción), [`locales/en.json`](../locales/en.json), [`locales/es.json`](../locales/es.json).

- Barra de estado con fases, contadores, barra determinada/indeterminada animada y «Detener».
- Suscripción de ticks y soporte del feature `time` de Iced (o alternativa indicada en 3.5).
- `view_command_bar`, zona de arrastre, atajos y manejadores protegidos por `is_busy()`.
- Claves i18n nuevas y paridad en/es.

**Aceptación:** `view(&state)` renderiza cada fase sin pánico; tests headless de textos de fase y bloqueo; paridad de locales en verde.

### Fase 6 — Pruebas integrales, documentación y verificación

- Tests nuevos y actualización de los existentes que simulan `FolderChosen`, `PlaylistLoaded` y `LegacyAnalysisLoaded` mediante un helper síncrono que ejecuta `run_import_job` y alimenta los mensajes.
- Prueba con muchos archivos sintéticos (lotes acotados, progreso monótono, cancelación rápida).
- Actualizar [`docs/05-checklist-manual-gui.md`](../docs/05-checklist-manual-gui.md) y [`docs/manual/es/src/gui.md`](../docs/manual/es/src/gui.md) con el flujo de importación con progreso, cancelación y bloqueo.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -D warnings`, `cargo test --workspace --all-targets` y verificación del harness de locales.

**Aceptación:** workspace completo en verde sin regresiones de golden; checklist manual actualizada.

## 5. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Inundación de mensajes con miles de archivos | Lotes de ~100 archivos o ~50 ms y actualización por lote en UI. |
| Carreras con deduplicación o rollback | La importación cuenta como ocupado; la UI revalida claves al insertar y bloquea acciones/DnD. |
| Filas legadas marcadas antes de existir | `pending_legacy` por clave canónica; se aplica al insertar y a filas preexistentes duplicadas. |
| Tests existentes síncronos | `run_import_job` síncrono + helper de prueba; se actualizan los pocos tests que simulan mensajes completados. |
| Animación sin feature `time` en Iced | Habilitar `time` en features de `iced` (misma dependencia) o usar el ticker con `spawn_stream`/`window::frames`. |
| Regresiones de orden/semántica de resúmenes | Pruebas de dedupe/orden y de textos de resumen por origen; sin cambios en motor MP3/AAC ni golden. |

## 6. Fuera de alcance

- Paralelizar validación o lectura de metadatos con `settings.jobs`.
- Progreso en carga de sesión o en el asistente de importación del registro.
- Conservar filas parciales al cancelar (decisión: rollback).
- Estimación de tiempo restante.
- Cambios en parsers/edición MP3/AAC o en la CLI.
