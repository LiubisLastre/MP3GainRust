# Checklist manual de la GUI (`mp3gain-gui`)

- **Fecha:** 2026-12-17
- **Fase:** 4 (cierre), 5.6 (AAC en la GUI), 6.x (R128) y 7.x (paridad GUI, migración e i18n)
- **Referencias:** [`04-plan-fase-4.md`](04-plan-fase-4.md), [`ADR 0005`](adr/0005-gui-iced-y-flujo-compartido.md), [`08-plan-fase-6.md`](08-plan-fase-6.md), [`ADR 0007`](adr/0007-replaygain2-ebu-r128-y-true-peak.md), [`09-plan-fase-7.md`](09-plan-fase-7.md), [`ADR 0008`](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md), [`01-compatibilidad.md`](01-compatibilidad.md) y el manual en `docs/manual/en` / `docs/manual/es`.

Este documento complementa a los tests headless de `mp3gain-gui` con la verificación interactiva que requiere una persona frente a una ventana real. Los puntos marcados como **headless** ya están cubiertos por `cargo test -p mp3gain-gui`; los marcados como **manual** deben ejecutarse en un escritorio Windows (prioridad 1), Linux o macOS antes de publicar un binario.

## 1. Compilación y ejecución

```sh
# Todo el workspace (pruebas headless; no abre ventana)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cargo +1.85.0 check --workspace --all-targets

# GUI
cargo build -p mp3gain-gui --bin mp3gain-gui
cargo test -p mp3gain-gui
cargo run -p mp3gain-gui
```

Dependencias de sistema en Ubuntu/Debian (las instala el CI):

```sh
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libx11-dev \
  libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxrandr-dev libxi-dev \
  libxcursor-dev libxinerama-dev libwayland-dev pkg-config
```

## 2. Lista de verificación

Leyenda: **H** = cubierto por tests headless; **M** = requiere verificación manual interactiva; **HM** = ambos.

### 2.1 Arranque y ventana

- [ ] **M** La aplicación abre con título `MP3Gain` y tamaño inicial 1200×800 (mínimo 640×480).
- [ ] **HM** Al cerrar y reabrir se restauran tamaño y posición de la ventana; los valores se guardan en el JSON de configuración del SO.
- [ ] **M** Con escalado DPI 100 %, 150 % y 200 % en Windows no hay texto ni controles recortados.
- [ ] **HM** Tema sistema/claro/oscuro cambia en vivo desde Ajustes y se conserva entre sesiones.
- [ ] **HM** El idioma cambia en vivo entre inglés, español (incluido «sistema») y los catálogos externos expuestos (≥ 95 % de cobertura) sin reiniciar; `system`/`en`/`es` siguen siendo compatibles en el JSON de preferencias.

### 2.2 Gestión de archivos y lista

- [ ] **M** «Añadir archivos» abre el diálogo nativo filtrado por `.mp3`/`.m4a`/`.mp4`/`.m4v` y recuerda el último directorio.
- [ ] **M** «Añadir carpeta» recorre siempre todas las subcarpetas y recuerda el último directorio.
- [ ] **M** Arrastrar y soltar archivos MP3/AAC (`.m4a`/`.mp4`/`.m4v`) y carpetas sobre la ventana resalta la zona vacía y añade los archivos; soltar una carpeta recorre siempre todas sus subcarpetas, muestra un resumen de añadidos, avisa de subcarpetas ilegibles omitidas y avisa si no encuentra audio.
- [ ] **HM** Al importar archivos, carpetas, listas M3U o análisis legados la barra de estado muestra la fase activa: «Buscando archivos… N encontrados» con barra indeterminada animada, «Añadiendo archivos… x/M» y «Leyendo etiquetas… y/M» con barra determinada, porcentaje y botón «Detener».
- [ ] **HM** Las filas aparecen por lotes durante la importación y sus columnas de formato y etiquetas se completan al terminar; con miles de archivos la ventana sigue siendo navegable, ordenable y seleccionable.
- [ ] **HM** «Detener» cancela el escaneo, la validación o la lectura de etiquetas: se retiran las filas añadidas por esa importación, las preexistentes se conservan y se muestra «Importación cancelada» sin modificar archivos en disco.
- [ ] **HM** Mientras hay una importación activa las acciones en conflicto quedan deshabilitadas (añadir, importar, analizar, aplicar, quitar/limpiar, cargar sesión) y arrastrar y soltar se ignora; «Detener» es la única acción disponible.
- [ ] **HM** Se rechazan extensiones no soportadas con mensaje claro y se deduplican rutas canónicas; los `.m4p` se aceptan para reportar el rechazo DRM.
- [ ] **HM** La columna `Format` muestra MP3 o AAC.
- [ ] **HM** Rutas Unicode (acentos, ñ, caracteres CJK) y nombres largos se muestran y procesan correctamente.
- [ ] **HM** Orden por columnas (archivo, estado, ganancia/peak de pista y álbum, clipping) y alternancia ascendente/descendente.
- [ ] **HM** La tabla agrupa las filas por carpeta con la ruta una vez por grupo y un selector tri-estado (ninguno/parcial/todos) para seleccionar o deseleccionar la carpeta completa.
- [ ] **HM** Selección con casillas, seleccionar todo/nada, quitar seleccionados y quitar todo.
- [ ] **HM** Regla de selección visible: si hay selección se opera sobre ella; si no, sobre toda la lista.

### 2.3 Análisis y revisión

- [ ] **HM** Analizar pista, analizar álbum y analizar peak actualizan la tabla, tanto en MP3 como en AAC/M4A.
- [ ] **HM** Un álbum mixto MP3+AAC se analiza en conjunto y coincide con el oráculo (ganancia de álbum y picos dentro de tolerancia).
- [ ] **HM** En modo álbum, cada carpeta es un álbum; la opción «todos los archivos son un álbum» agrupa el conjunto. Cambiar la agrupación invalida resultados de álbum.
- [ ] **HM** El progreso por fila y la barra global avanzan durante el análisis; «Detener» cancela y deja los archivos intactos.
- [ ] **HM** Cambiar el volumen objetivo (75.0–105.0 dB, 0.1) recalcula ganancia efectiva y predicción de clipping sin reanalizar; valores fuera de rango muestran error.
- [ ] **HM** «Limpiar análisis» vuelve las filas a «En cola».
- [ ] **HM** Si el archivo cambia en disco entre el análisis y la aplicación, se invalida el análisis y se muestra el aviso correspondiente.

### 2.4 Previsualización, clipping y ganancia constante

- [ ] **HM** Aplicar ganancia de pista y de álbum abre siempre la previsualización con archivos, pasos, resumen de backup, formato de etiqueta y preservación de timestamps.
- [ ] **HM** En AAC la vista previa muestra la advertencia de undo no bit a bit, el backup AAC efectivo (activado por defecto) y, si el formato de etiqueta es APE/ID3v2, el aviso de uso de `ilst`.
- [ ] **HM** Si faltan análisis al aplicar, se ejecutan automáticamente y luego se abre la previsualización.
- [ ] **HM** Con política «preguntar» y riesgo de clipping aparece el diálogo con Ajustar al máximo sin clipping (primario), Omitir afectados, Aplicar igualmente y Cancelar; Cancelar vuelve a la previsualización.
- [ ] **HM** Con política fijada (recortar/omitir/permitir) la previsualización refleja la política sin diálogo adicional.
- [ ] **HM** Ganancia constante: diálogo con dB y pasos sincronizados, validación de entradas no numéricas, canal ambos/izquierdo/derecho y aviso visible si `wrap` está activo.
- [ ] **HM** Confirmar la previsualización ejecuta la escritura en segundo plano con progreso y botón Detener; cancelar no deja temporales huérfanos.

### 2.5 Resultados, deshacer y etiquetas

- [ ] **HM** Al terminar se muestra el resumen con procesados, omitidos, cancelados, avisos y errores por archivo; en AAC se muestra la advertencia de undo no bit a bit.
- [ ] **HM** «Deshacer ahora» desde el resumen abre la previsualización de undo sobre las filas aplicadas; al confirmar se restauran audio y etiquetas (comprobado con hashes/bytes en tests headless); en AAC se avisa de que el undo no es bit a bit.
- [ ] **HM** Con backup activo se crea un sidecar único `*.mp3gain-backup`; un fallo de backup no modifica el archivo original. En AAC el backup automático está activo por defecto y se puede desactivar en Ajustes sin afectar a MP3.
- [ ] **HM** Los rechazos AAC (DRM `.m4p`, ALAC, multi-audio, truncado/corrupto) muestran un error claro y no escriben el archivo.
- [ ] **HM** Formato de etiqueta auto/APE/ID3v2/ninguno y preservación de timestamps se aplican según Ajustes.
- [ ] **HM** «Borrar etiquetas de ganancia» pide confirmación y limpia las etiquetas de ganancia conservando el resto.
- [ ] **HM** Los errores por archivo se muestran con archivo, operación y causa; el diálogo de detalles permite copiar el texto al portapapeles.
- [ ] **M** La copia al portapapeles pega el texto esperado en un editor externo.

### 2.6 Ajustes y preferencias

- [ ] **HM** Ajustes valida el rango de trabajos 1–N según los procesadores lógicos detectados, muestra «Procesadores lógicos: N · Recomendado: R», avisa en vivo al superar el recomendado o al usar todos los hilos, permite «Usar recomendado», y valida volumen objetivo, política de clipping, formato de etiqueta (con aviso de `ilst` para AAC), backup, backup AAC, timestamps, wrap, reckless (con aviso visible) y registros persistentes.
- [ ] **HM** Una preferencia guardada con más trabajos que los procesadores lógicos detectados se ajusta al máximo admitido y muestra el aviso de carga en la pantalla principal.
- [ ] **HM** Guardar escribe el JSON de forma atómica; Cancelar/Esc restaura los valores previos.
- [ ] **HM** Un JSON ausente, corrupto o con `schema_version` desconocida no bloquea el arranque y avisa usando defaults.
- [ ] **HM** Los anchos de columna guardados en `column_widths` se respetan al dibujar la tabla.
- [ ] **M** Con `reckless` activo se muestra el aviso de riesgo en Ajustes y de ganancia constante con `wrap`.

### 2.7 Teclado y accesibilidad

- [ ] **HM** Atajos: Ctrl+O (archivos), Ctrl+Shift+O (carpeta), Ctrl+T (analizar pista), Ctrl+U (analizar álbum), Ctrl+G (aplicar pista), Ctrl+B (aplicar álbum), Ctrl+Z (deshacer), Ctrl+, (ajustes), Supr (quitar seleccionados), Esc (cancelar/cerrar).
- [ ] **M** El foco es visible al tabular por botones, campos y tabla; Tab/Shift+Tab no quedan atrapados.
- [ ] **M** Lector de pantalla (Narrador en Windows): los textos y encabezados son legibles según las capacidades de Iced/accesskit; documentar limitaciones encontradas.
- [ ] **M** Contraste legible en tema claro y oscuro para textos, botones y estados de error.
- [ ] **M** El diálogo Acerca de muestra versión, atribución y lista de atajos.

### 2.8 Registros persistentes

- [ ] **HM** Las operaciones de análisis, cambio y error escriben entradas JSONL en `<data_dir>/logs/gui.jsonl` con ruta/código/detalle saneados y sin datos de audio ni valores de etiquetas.
- [ ] **HM** El archivo rota a 1 MiB conservando hasta tres copias; un fallo de escritura no aborta la operación.
- [ ] **HM** El visor **Registros** permite filtrar por tipo (todos/error/cambio/análisis), refrescar y borrar con confirmación; desactivar `logs_enabled` en Ajustes evita nuevas entradas sin afectar al resto de la aplicación.

### 2.9 Importación de listas M3U/M3U8

- [ ] **HM** **Importar M3U…** y arrastrar y soltar un `.m3u`/`.m3u8` añaden archivos existentes y deduplicados; se aceptan UTF-8 (con o sin BOM), UTF-16 con BOM y CP1252, rutas relativas, comentarios y `#EXTINF`.
- [ ] **HM** Las URL, archivos ausentes, extensiones no soportadas, duplicados y entradas inválidas se omiten con aviso y el resumen muestra añadidos, omitidos y avisos.

### 2.10 Grupos manuales de álbumes

- [ ] **HM** El diálogo **Gestionar grupos…** permite crear, renombrar, asignar la selección, quitarla y eliminar grupos; se valida el nombre y se impiden duplicados.
- [ ] **HM** En agrupación manual, el análisis de álbum y la aplicación de álbum operan por grupo; las filas sin grupo se omiten con aviso (o se rechaza la aplicación) y cambiar la agrupación o quitar filas invalida/prunea grupos correctamente.
- [ ] **HM** La etiqueta del grupo se muestra en la columna correspondiente y se exporta en sesión/resultados como `album_group`.

### 2.11 Redimensionado interactivo de columnas

- [ ] **HM** Arrastrar el tirador de cada encabezado actualiza el ancho en vivo sin saltos, respeta límites (60–600 px; archivo 200–900 px) y persiste al soltar en `column_widths`.
- [ ] **HM** **Restablecer columnas** limpia los anchos guardados y vuelve a los valores por defecto.
- [ ] **M** Al ensanchar la ventana por encima del tamaño por defecto, la tabla aprovecha el ancho extra ampliando la columna de archivo; si esa columna se redimensiona a mano se respeta el ancho elegido y **Restablecer columnas** recupera el ajuste automático.

### 2.12 Ganancia máxima sin clipping separada

- [ ] **HM** **Máx. pista** y **Máx. álbum** calculan el máximo de pasos enteros de 1,5 dB con pico predicho ≤ 0 dBFS (muestra en Clásico, pico real en R128), muestran el pico proyectado en la vista previa, pueden ser negativas si el archivo ya hace clipping y no abren el diálogo de clipping.
- [ ] **HM** Si falta análisis se ejecuta antes; la aplicación resultante pasa por vista previa, backup, etiquetas y undo normales.

### 2.14 Importación de análisis legados `.m3g`/`.csv`

- [ ] **HM** **Importar análisis clásico…** (y soltar un `.m3g`/`.csv`) funciona en modo Clásico; en EBU R128 se rechaza con un mensaje claro.
- [ ] **HM** El parser acepta el formato VB `Write #` (7 campos, comillas, fechas `#...#`, `?`, UTF-8/CP1252), resuelve rutas relativas como el legado y valida tamaño exacto y mtime ±2 s.
- [ ] **HM** Las entradas con `?`/valores inválidos o tamaño/fecha discordante se omiten con aviso; el álbum solo se acepta si todas las entradas comparten su ganancia; las filas importadas se marcan y nunca se escribe audio durante la importación.
- [ ] **HM** Las filas importadas siguen exigiendo la vista previa normal antes de aplicar cambios.

### 2.15 Catálogos externos e idiomas

- [ ] **HM** `locales/en.json` y `locales/es.json` cubren el 100 % y están embebidos; `cargo run -p mp3gain-harness -- check-locales locales` valida esquema, duplicados y cobertura (incluidos borradores en `locales/drafts/`).
- [ ] **HM** Un catálogo externo válido en `locales/` junto al ejecutable o en `<data_dir>/locales/` con ≥ 95 % de claves inglesas aparece en el selector de idioma y en `--lang`; uno inválido o por debajo del umbral se rechaza/oculta con aviso y se usa el fallback idioma → inglés → clave.
- [ ] **HM** `migrate-legacy-lang` genera borradores y `migration-report.md` con cobertura y tabla de equivalencias desde `legacy/website/lang/*.mp3gain.ini`.

### 2.16 Empaquetado y release

- [ ] **M** Windows: instalador NSIS por usuario (accesos directos opcionales, desinstalador) y ZIP portable con `mp3gain.exe`, `mp3gain-gui.exe`, LICENSE, NOTICE y README; icono y versión correctos; pruebas de humo de `--version` y arranque.
- [ ] **M** Linux: AppImage con GUI y CLI, `.deb` con `.desktop`, metainfo AppStream e icono, y tarball CLI; validación de contenido y ejecución de `mp3gain --version`.
- [ ] **M** macOS: `MP3Gain.app` con GUI/CLI, `Info.plist`, icono y DMG universal (o DMG por arquitectura como fallback); firma ad-hoc y aviso de Gatekeeper documentado.
- [ ] **HM** El workflow de release por tag valida versión, construye los tres sistemas, genera SBOM y `SHA256SUMS`, firma si hay secretos y publica notas desde `CHANGELOG.md`; los artefactos no incluyen `legacy/`.

## 3. Limitaciones conocidas

- Sin reproducción de audio, estilos de barra, minimizar a bandeja, beep ni «siempre encima» (descartados en Fase 7).
- En AAC no se soportan DRM, Apple Lossless, HE-AAC/SBR, AAC crudo/ADTS ni MP4 fragmentado; el undo AAC no es bit a bit idéntico y el backup automático está activo por defecto.
- Accesibilidad según lo que permita Iced 0.13 con `accesskit`; verificar con lector de pantalla real en cada plataforma.
- Los artefactos de empaquetado se construyen y validan en CI (subfases 7.10–7.13); el manual mdBook se compila en CI y el legado archivado en `legacy/` queda excluido de paquetes y SBOM (7.14).

## 4. Registro de verificación

| Fecha | Plataforma | Resultado | Notas |
|---|---|---|---|
| 2026-12-17 | Windows 11 (CI local/headless) | Parcial | `fmt`, `clippy -D warnings`, tests workspace (45 GUI), golden 101/101 y 114/114, MSRV 1.85 en verde. Los puntos **M** quedan pendientes de ejecución interactiva en escritorio. |
| 2026-12-17 | Windows 11 (CI local/headless, 5.6) | Parcial | AAC en la GUI: 64 tests headless de GUI (19 nuevos de AAC, backup, fallback ilst, clamp, borrado, rechazos y álbum mixto), `mp3gain-i18n` 3/3, 114/114 golden MP3 y 101/101 de Fase 2. Los puntos **M** de AAC quedan pendientes de ejecución interactiva en escritorio. |
| 2026-12-17 | Windows 11 (CI local/headless, Fase 7.1–7.9) | Parcial | Logs, M3U, grupos manuales, columnas, max-no-clip, asistente de registro, importación `.m3g`/`.csv`, i18n externa y manual: tests de motor/GUI/harness y `clippy -D warnings` en verde. Los puntos **M** nuevos quedan pendientes de escritorio. |
| 2026-12-17 | Windows 11 (verificación automática 7.14–7.15, versión `2.0.0-rc.1`) | Parcial | `cargo fmt --check`, `clippy --workspace --all-targets --all-features -D warnings`, `cargo test --workspace --all-targets` (337 pruebas, 0 fallos), MSRV 1.85 con `--locked`, build release Windows y recursos de versión `2.0.0-rc.1`; harness: corpus 20/20, Fase 2 101/101, CLI clásica 114/114, R128 14/14, AAC 25/25, locales 330 claves en/es al 100 % y manual 24 archivos/30 enlaces. `legacy-archive` creado y 358 archivos movidos a `legacy/`. Pendientes: verificación manual en escritorio y publicación de la release (no hay remoto Git configurado en este entorno). |
| 2026-12-17 | Windows 11 (CI local/headless, rediseño de UI, ADR 0009) | Parcial | `cargo fmt --check`, `clippy -p mp3gain-gui --all-targets -- -D warnings`, `cargo test --workspace --all-targets` en verde (87 tests de GUI), `check-locales` con 336 claves en/es al 100 % y `check-manual-links` con 24 archivos/30 enlaces. Los puntos **M** de la nueva disposición visual (temas, DPI, tooltips y lector de pantalla) quedan pendientes de ejecución interactiva en escritorio. |
| pendiente | Windows 11 escritorio | pendiente | Ejecutar la sección 2 completa con DPI 100/150/200 y Narrador, incluida la revisión visual del rediseño. |
| pendiente | Ubuntu / macOS escritorio | pendiente | Verificar apertura de ventana y DnD tras instalar dependencias del sistema. |
