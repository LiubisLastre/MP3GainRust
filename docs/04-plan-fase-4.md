# Fase 4 — GUI de escritorio con Iced

- **Fecha:** 2026-12-17
- **Estado:** completado (2026-12-17); subfases 4.0–4.9 implementadas y verificadas
- **Depende de:** Fases 0, 1, 2 y 3 completadas
- **Referencias:** [reglas del proyecto](../.roo/rules/rules.md), [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [plan Fase 2](02-plan-fase-2.md), [plan Fase 3](03-plan-fase-3.md), [ADR 0004](adr/0004-etiquetas-y-cli.md), [ADR 0005](adr/0005-gui-iced-y-flujo-compartido.md)

## 1. Objetivo

Construir la primera interfaz gráfica del rewrite con **Iced**, reutilizando el núcleo, el motor y el catálogo de mensajes compartidos, sin duplicar lógica de negocio ni acoplar el núcleo a la UI.

La Fase 4 entrega un **MVP moderno con paridad operativa esencial** respecto de la GUI VB legada:

```mermaid
flowchart LR
    A[Agregar archivos y carpetas] --> B[Analizar pista album o peak]
    B --> C[Revisar resultados y clipping]
    C --> D[Previsualizar plan y confirmar]
    D --> E[Aplicar ganancia y etiquetas]
    E --> F[Resumen con opcion de deshacer]
    C -.-> G[Cancelar trabajo]
```

El flujo debe ser no destructivo por defecto: analizar antes de aplicar, previsualizar y confirmar siempre, avisar de clipping, escribir de forma atómica verificada y permitir deshacer mediante la información de etiqueta existente.

## 2. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Alcance | MVP moderno con paridad operativa esencial: agregar→analizar (pista/álbum/peak)→revisar→aplicar→deshacer, volumen objetivo, política de clipping, backup, etiquetas, cancelación, i18n en/es, tema y preferencias. |
| Fuera de alcance (Fase 4) | Logs persistentes, guardar/cargar análisis, minimizar a bandeja, beep, estilos de barra, grupos manuales de álbumes, listas M3U, reproducción de audio, AAC/MP4 (Fase 5), instaladores (Fase 7), migración de INI legados, pruebas de píxeles/snapshots. |
| Crate GUI | Nuevo crate `mp3gain-gui` (`GPL-2.0-or-later`) con biblioteca y binario `mp3gain-gui`. |
| Compartición | Extraer la orquestación moderna a `mp3gain-engine` (análisis pista/álbum/peak, resolución de etiqueta, clipping, backup, undo, trabajos con progreso/cancelación) y crear `mp3gain-i18n` compartido. La CLI se refactoriza para consumirlos conservando 114/114 golden. |
| MSRV e Iced | Mantener MSRV 1.85 estricto en todo el workspace. Fijar la versión estable de Iced más reciente compatible; si ninguna lo es, detenerse y consultar antes de subir el MSRV. |
| Dependencias GUI | `iced` con features mínimas (renderer `wgpu`, `default_font`, `svg`, `advanced` y `accesskit` si está disponible; sin `image`, `markdown` ni `canvas`), `rfd` con `xdg-portal` en Linux, `directories`, `serde` + `serde_json`, `sys-locale`. Sin runtime async adicional ni librerías de audio. Todo auditado con `cargo-deny` y `cargo-audit`. |
| Progreso y cancelación | Cooperativos e intra-archivo a nivel de frame/bloque en escáner, analizador y editor, con callback de progreso y token de cancelación. La escritura atómica garantiza que cancelar deje el original intacto. |
| Agrupación de álbumes | Cada carpeta padre es un álbum automáticamente; opción de tratar todo el conjunto como un solo álbum. Sin agrupación manual en el MVP. Las acciones operan sobre la selección si existe o sobre toda la lista si no hay selección. |
| Volumen objetivo | Semántica legada exacta: 89.0 dB por defecto, rango 75.0–105.0 en pasos de 0.1 dB. El offset `(target − 89)` se suma a la ganancia dB cruda antes de convertir a pasos con `db_to_gain_steps`. Las etiquetas siguen guardando valores relativos a 89 dB y se actualizan con `apply_gain_change`. |
| Volumen objetivo en CLI | Añadir `--target-volume` a la CLI moderna (por defecto 89.0), sin alterar la salida por defecto ni el modo compatibilidad. |
| Clipping y confirmación | Previsualización y confirmación siempre. Si hay clipping, diálogo con Ajustar al máximo sin clipping (por defecto), Omitir afectados, Aplicar igualmente o Cancelar. En preferencias se puede fijar la política (`preguntar` por defecto, `recortar`, `omitir`, `permitir`). Si faltan análisis se ejecutan automáticamente antes de mostrar el plan. |
| Preferencias | Directorio de configuración del SO con `directories`, JSON versionado (`schema_version`) y tolerante a campos desconocidos, escritura atómica y vuelta a defaults si falta o está corrupto. Guardar tema, idioma, volumen objetivo, jobs, formato de etiqueta, política de clipping, backup, preservar timestamps, subcarpetas, últimos directorios, tamaño/posición/maximizado y anchos de columnas. |
| Pruebas y CI | Estado de la GUI testeable sin ventana (modelo, update, workers, eventos, preferencias e i18n) con tests unitarios e integración sobre el corpus. CI compila y ejecuta tests en Windows/Linux/macOS con las librerías de sistema necesarias, manteniendo fmt, clippy, MSRV, `cargo-deny` y `cargo-audit`. Lista de verificación manual documentada para DnD, DPI, teclado, tema y lector de pantalla, sin automatización de píxeles. |

## 3. Arquitectura objetivo

### 3.1 Crates y responsabilidades

| Crate | Licencia | Responsabilidad en Fase 4 |
|---|---|---|
| `mp3gain-core` | LGPL-2.1-or-later | Modelos, errores, conversión dB→pasos y primitivas de control cooperativo (`CancelToken`, progreso) reutilizables por los demás crates. |
| `mp3gain-mp3` | LGPL-2.1-or-later | Parser/editor/analizador con puntos de control de progreso y cancelación; sin cambios de comportamiento cuando no se usan hooks. |
| `mp3gain-tags` | LGPL-2.1-or-later | Sin cambios de formato; sigue siendo la fuente de lectura/escritura de etiquetas. |
| `mp3gain-engine` | LGPL-2.1-or-later | Nuevo módulo de flujo: análisis pista/álbum/peak, volumen objetivo, planes de aplicación, política de clipping, backup, undo, borrado de etiquetas, resolución de formato de etiqueta, trabajos con concurrencia acotada, orden determinista, progreso y cancelación. Sin dependencia de UI. |
| `mp3gain-i18n` | GPL-2.0-or-later | Catálogo compartido inglés/español con claves tipadas o constantes y prueba de paridad de claves. Lo consumen CLI moderna y GUI; el modo compatibilidad conserva sus textos históricos. |
| `mp3gain-cli` | GPL-2.0-or-later | Refactorizada para usar `mp3gain-engine` y `mp3gain-i18n`; conserva salida, JSON schema 1, CSV, códigos de salida y 114/114 golden; añade `--target-volume`. |
| `mp3gain-gui` | GPL-2.0-or-later | Estado de aplicación, update puro, workers, vistas Iced, tema, accesibilidad, i18n, preferencias y persistencia de ventana. |
| `mp3gain-harness` | LGPL-2.1-or-later | Sin cambios funcionales obligatorios; puede añadir utilidades de verificación del corpus para la GUI si aportan valor. |

### 3.2 Flujo en el motor

El motor expone operaciones de dominio independientes de la UI:

- `TargetVolume`: valor entre 75.0 y 105.0 con resolución 0.1; valor por defecto 89.0; `offset_db()` y cálculo de ganancia efectiva en dB y pasos.
- `AnalysisMode`: pista, álbum o solo peak (`-x`).
- `AlbumGroup`: agrupación por carpeta padre o conjunto único; selección explícita de archivos por parte de la GUI.
- `AnalysisRequest` / `AnalysisEvent`: solicitud, progreso por archivo, resultado por pista, resultado de álbum, errores y cancelación.
- `ApplyPlan`: cálculo sin escribir de pasos efectivos, peak resultante, riesgo de clipping, máximo sin clipping, advertencias, formato de etiqueta y backup.
- `ApplyPolicy`: preguntar, recortar, omitir o permitir clipping.
- `apply_plan()`: ejecución con escritura serializada por archivo, backup opcional, etiquetas y verificación atómica ya existentes.
- `undo_plan()` / `delete_gain_tags()`: operaciones equivalentes a la CLI moderna, con informes por archivo.
- `JobRunner`: concurrencia acotada para análisis de pista; análisis de álbum con pistas aisladas en paralelo y fusión ordenada de histogramas o segmentos de loudness (equivalente a la acumulación secuencial clásica) y grupos de álbum en paralelo; escritura serializada; resultados en orden determinista.

La GUI solo transforma mensajes de UI en solicitudes al motor y consume eventos de progreso/resultado. No conoce detalles de MP3, APE, ID3v2 ni de `sori-mp3-dec`.

### 3.3 Control cooperativo de progreso y cancelación

- `CancelToken` compartido por `Arc<AtomicBool>` en `mp3gain-core`.
- El escáner MP3 consulta el token en cada iteración del bucle y notifica bytes/frames procesados; un error del sumidero ya se propaga correctamente.
- El analizador informa dos etapas (escaneo de límites de ganancia y decodificación) con bytes leídos sobre tamaño total y comprueba cancelación por bloque/evento del decodificador.
- El editor y la escritura combinada de etiquetas consultan cancelación durante el escaneo y la verificación; si se cancela, `write_atomic()` elimina el temporal y el original queda intacto.
- Las funciones públicas existentes conservan sus firmas como envoltorios sin control; las nuevas variantes aceptan un observador opcional y un token. Así se preservan los golden y tests actuales.
- La GUI limita la frecuencia de actualizaciones de progreso (por ejemplo, coalesciendo eventos) para no saturar el bucle de mensajes.

### 3.4 Estado de la GUI

- `AppState`: filas de archivos, selección, orden, grupos de álbum, modo de análisis, volumen objetivo, diálogos, preferencias, trabajo activo, progreso global/por fila, errores y avisos.
- `Message`: eventos de UI y eventos del motor.
- `update(state, message) -> Task<Message>`: lógica pura y testeable sin ventana; los efectos se concentran en tareas de fondo y servicios inyectables.
- `FileRow`: ruta, estado, ganancia cruda dB/pasos, ganancia efectiva con volumen objetivo, peak, amplitud máxima, min/max global, ganancia de álbum, predicción de clipping, disponibilidad de undo, etiqueta existente y último error.
- La fila conserva los valores crudos y recalcula en vivo los valores efectivos cuando cambia el volumen objetivo, sin volver a analizar audio.
- Antes de aplicar se comparan tamaño y fecha de modificación con los de la última lectura; si el archivo cambió externamente, se invalida el análisis y se pide reanalizar.

### 3.5 Ventana y ergonomía

- Título "MP3Gain", tamaño inicial razonable, tamaño mínimo, tamaño/posición/maximizado persistidos.
- Barra superior con acciones principales: agregar archivos, agregar carpeta, quitar/limpiar, analizar pista, analizar álbum, analizar peak, aplicar ganancia de pista, aplicar ganancia de álbum, ganancia constante, deshacer, etiquetas, ajustes.
- Control de volumen objetivo con rango 75.0–105.0, paso 0.1 y botón de restaurar 89.0.
- Interruptor "tratar todo como un solo álbum" y regla visible de selección: si hay selección se opera sobre ella; si no, sobre toda la lista.
- Tabla con ordenamiento por columnas, selección múltiple (clic, Ctrl, Mayús), encabezados accesibles y rendimiento adecuado con listas grandes.
- Zona de arrastre vacía y resaltado al arrastrar archivos o carpetas.
- Panel/estado inferior con progreso global, progreso por archivo, botón Cancelar y mensajes claros con archivo, operación y causa.
- Diálogos: ajustes, ganancia constante, previsualización/confirmación, clipping, resumen posterior con acción Deshacer, detalles de error y acerca de.
- Tema claro/oscuro/sistema, escalado DPI, foco visible, atajos de teclado y etiquetas de accesibilidad; `accesskit` si la versión de Iced compatible con MSRV 1.85 lo permite.
- Iconos SVG propios o de licencia permisiva con atribución; sin fuentes externas ni recursos no auditados.

### 3.6 Preferencias

Esquema JSON v1 con `schema_version` y valores por defecto estables:

- Apariencia: tema (`system`, `light`, `dark`), idioma (`system`, `en`, `es`).
- Análisis: volumen objetivo, jobs de análisis, subcarpetas al agregar.
- Aplicación: política de clipping (`ask` por defecto, `clamp`, `skip`, `allow`), formato de etiqueta (`auto`, `ape`, `id3v2`, `none`), backup, preservar timestamps, wrap avanzado y opción avanzada *reckless* con aviso.
- Ventana: tamaño, posición, maximizado, anchos de columna.
- Últimos directorios usados y opciones de filtro/columna si se añaden.
- Guardado atómico; si el archivo falta, está corrupto o la versión es desconocida, se usan defaults y se informa sin bloquear el arranque.
- La migración de los INI históricos queda para una fase posterior; el esquema se diseña para mapear esos campos más adelante.

## 4. Subfases de implementación

### 4.0 — Documentación y ADR

- Crear ADR 0005 con las decisiones de Fase 4: Iced, extracción de flujo al motor, `mp3gain-i18n`, MSRV, dependencias, volumen objetivo, progreso/cancelación, agrupación de álbumes, preferencias, pruebas y licencias.
- Aprobar este plan y actualizar el mapa de funcionalidades legadas frente a la GUI nueva.
- Actualizar `README.md`, `docs/01-compatibilidad.md` y la sección de estado al cerrar la fase.

**Aceptación:** ADR 0005 y plan aprobados; alcance y fuera de alcance explícitos.

### 4.1 — `mp3gain-i18n` y esqueleto de `mp3gain-gui`

- Crear `mp3gain-i18n` con `Lang`, detección por entorno y por locale del sistema (GUI), catálogo en/es y prueba de paridad de claves.
- Refactorizar `mp3gain-cli/src/i18n.rs` para consumir el crate compartido sin cambiar ni un byte de los mensajes golden.
- Crear `mp3gain-gui` con `Cargo.toml`, licencia GPL, lints del workspace, biblioteca y binario; verificar la versión de Iced compatible con MSRV 1.85 y fijar features mínimas.
- Implementar el módulo de preferencias JSON v1 con defaults, carga tolerante, guardado atómico y tests de round-trip/corrupción/campos desconocidos.

**Aceptación:** 114/114 golden de CLI; tests de i18n y preferencias; `cargo +1.85.0 check --workspace --all-targets`; `cargo-deny` con las licencias nuevas aprobadas.

### 4.2 — Progreso y cancelación en núcleo y MP3

- Añadir a `mp3gain-core` el token de cancelación y los tipos de progreso/observador compartidos.
- Instrumentar `mp3gain-mp3`:
  - escáner con progreso y cancelación por frame/bloque;
  - analizador con etapas de escaneo y decodificación, progreso por bytes y cancelación por bloque/evento;
  - editor y escritura atómica con cancelación durante escaneo, copia y verificación.
- Propagar control a `mp3gain-engine` (`tag_ops` y flujo nuevo) y mantener envoltorios sin control para compatibilidad.
- Tests: cancelación en cada etapa devuelve `Error::Cancelled`; original intacto; sin temporales huérfanos; progreso monotónico; los 101 golden de Fase 2 siguen pasando.

**Aceptación:** tests de cancelación y atomicidad en verde; sin cambios de salida; sin `unsafe`.

### 4.3 — Flujo moderno en `mp3gain-engine` y refactor de la CLI

- Implementar en el motor:
  - `TargetVolume` con validación 75.0–105.0, resolución 0.1 y conversión efectiva dB→pasos;
  - agrupación de álbumes por carpeta o conjunto único;
  - análisis pista/álbum/peak con eventos de progreso y cancelación;
  - planes de aplicación con clipping, máximo sin clipping, skip/clamp/allow/ask;
  - resolución de formato de etiqueta, backup, aplicar ganancia+etiquetas, undo y borrar etiquetas;
  - trabajos con concurrencia acotada y orden determinista; escritura serializada.
- Refactorizar `mp3gain-cli/src/modern.rs` para delegar en el motor; mantener JSON schema 1, CSV, salida humana y códigos 0/1/2/3.
- Añadir `--target-volume` a la CLI moderna (por defecto 89.0):
  - en `apply` ajusta los pasos efectivos;
  - en `analyze` conserva los campos crudos existentes y añade `target_volume_db` y campos efectivos solo cuando la opción se pasa explícitamente, manteniendo idéntica la salida por defecto;
  - el modo compatibilidad no cambia.
- Tests: 114/114 golden; tests unitarios de volumen objetivo (incluidos límites y redondeo) y comparación con el cálculo legado; paralelismo determinista; cancelación; backup/undo; formatos de etiqueta.

**Aceptación:** 114/114 golden; nuevas pruebas del motor y CLI; la CLI no contiene lógica de negocio duplicada.

### 4.4 — Esqueleto Iced, tema, i18n y accesibilidad

- Crear la aplicación Iced con ventana, tema claro/oscuro/sistema, escalado DPI, icono, estado vacío y estructura de paneles.
- Implementar `AppState`, `Message`, `update` puro y separación entre estado testeable y vistas; workers y canal de eventos del motor.
- Integrar `mp3gain-i18n` con cambio de idioma en vivo, `sys-locale` para el valor por defecto y formato de números coherente.
- Añadir navegación por teclado, foco visible, etiquetas accesibles y `accesskit` si está disponible.
- Verificar compilación en Windows/Linux/macOS con MSRV 1.85 y dependencias de sistema documentadas.

**Aceptación:** la aplicación abre y muestra el shell completo; tests headless del estado; CI compila la GUI en las tres plataformas.

### 4.5 — Gestión de archivos y lista

- Agregar archivos con diálogo nativo (`rfd`), agregar carpeta con opción de subcarpetas, arrastrar y soltar archivos/carpetas, y abrir archivos pasados por línea de comandos.
- Aceptar `.mp3` sin distinguir mayúsculas; deduplicar por ruta canónica; preservar orden; reportar archivos no soportados con mensaje claro; manejar rutas Unicode y nombres largos.
- Leer etiquetas existentes al agregar sin analizar audio (APEv1/v2, ID3v2, ID3v1/Lyrics3v2) para mostrar información previa y disponibilidad de undo.
- Implementar tabla con columnas, orden, selección múltiple, seleccionar todo/nada, quitar/limpiar, agrupación visual por carpeta y regla de selección.
- Añadir indicadores de estado por fila y panel de detalles/errores.

**Aceptación:** pruebas de ingesta, deduplicación, orden, selección y Unicode con el corpus; UI responsiva al agregar carpetas grandes.

### 4.6 — Análisis y revisión de resultados

- Conectar trabajos de análisis de pista, álbum y peak con progreso por archivo/global y cancelación.
- Al cambiar el volumen objetivo, recalcular en vivo ganancia efectiva, pasos y predicción de clipping a partir de los valores crudos.
- Mostrar ganancia cruda, ganancia efectiva, peak, amplitud máxima, min/max de `global_gain`, ganancia de álbum, clipping y undo disponible.
- Implementar limpiar análisis y reanalizar; invalidar resultados si el archivo cambia en disco.
- Si faltan análisis al aplicar, ejecutarlos automáticamente antes de construir el plan.
- Tests: resultados del corpus dentro de las tolerancias del contrato; orden determinista; cancelación intra-archivo; sin escrituras durante el análisis.

**Aceptación:** análisis y cancelación operativos; valores consistentes con motor/golden; tests headless.

### 4.7 — Aplicación, clipping, backup, etiquetas y undo

- Diálogo de ganancia constante: dB o pasos, canal ambos/izquierdo/derecho solo en estéreo/dual, validación, pasos equivalentes y aviso de wrap si está activo.
- Aplicar ganancia de pista (con volumen objetivo), de álbum (un cálculo por grupo) y constante.
- Generar un plan sin escribir y mostrar siempre la previsualización/confirmación con archivos, pasos, dB, clipping, backup, formato de etiqueta y timestamps.
- Diálogo de clipping: Ajustar al máximo sin clipping por defecto, Omitir afectados, Aplicar igualmente y Cancelar; respetar la política guardada en preferencias.
- Ejecutar la aplicación en segundo plano con escritura serializada, progreso y cancelación segura; backup sidecar opcional con nombre único; formato de etiqueta `auto`/`ape`/`id3v2`/`none`; preservación opcional de timestamps.
- Actualizar las filas tras aplicar usando la misma semántica de `changeGainAndTag` sin reanalizar audio; mostrar resumen y acción Deshacer.
- Implementar deshacer y borrar etiquetas de ganancia con confirmación y manejo de errores por archivo.
- Tests: planes de clipping; aplicar/undo con backup y etiquetas sobre copias del corpus comparando hashes equivalentes a los golden; cancelación durante escritura; fallo de backup sin escritura; archivo modificado externamente.

**Aceptación:** flujo completo aplicar/deshacer seguro y verificado; semántica idéntica al motor/CLI; tests en verde.

### 4.8 — Preferencias, tema, accesibilidad y pulido

- Diálogo de ajustes con todas las preferencias acordadas, validación de rangos y guardado atómico.
- Persistencia de geometría de ventana y anchos de columna; restauración al arrancar.
- Tema claro/oscuro/sistema con contraste accesible; escalado DPI; atajos de teclado y ayuda de atajos.
- Revisión completa de textos en inglés y español; prueba de claves faltantes.
- Mensajes de error con archivo, operación y causa; detalles copiables; sin pánicos ante datos no confiables.
- Lista de verificación manual: DnD de archivos/carpetas, DPI 100/150/200, teclado, foco, lector de pantalla, cambio de tema/idioma, cancelación, backup/undo, rutas Unicode.

**Aceptación:** preferencias persistentes; i18n sin claves faltantes; lista manual documentada y ejecutada en Windows.

### 4.9 — CI, documentación y cierre

- Extender CI: compilar y probar `mp3gain-gui` en Windows, Ubuntu y macOS con las librerías de sistema necesarias y sin lanzar ventana; mantener fmt, clippy `-D warnings`, MSRV 1.85, `cargo-deny` y `cargo-audit`.
- Verificar que los jobs de golden de Fase 2 y Fase 3 siguen en verde.
- Actualizar `README.md` (estado, comandos, estructura), `docs/01-compatibilidad.md` (criterios de Fase 4), ADR 0005, `NOTICE` y la tabla de paridad legada.
- Documentar limitaciones conocidas de la GUI: sin logs/save/load/tray/beep, sin agrupación manual, sin M3U, sin AAC/MP4, sin migración INI, accesibilidad según capacidades de Iced.
- Lista de verificación manual de la GUI y comandos de compilación/ejecución.

**Aceptación:** CI verde en las tres plataformas; MSRV 1.85; 114/114 golden de CLI y 101/101 de Fase 2; checklist manual documentado; README y ADR actualizados.

## 5. Criterios de aceptación de la Fase 4

1. La GUI cubre el flujo completo agregar→analizar (pista/álbum/peak)→revisar→aplicar→deshacer con volumen objetivo, política de clipping, backup, etiquetas y cancelación segura.
2. Toda escritura usa escritura atómica verificada; cancelar o fallar deja el archivo original intacto y sin temporales huérfanos.
3. El motor no depende de la UI; la CLI moderna y la GUI comparten análisis, planes, etiquetas, backup, undo e i18n.
4. Se conservan 114/114 golden de CLI y 101/101 golden de Fase 2; el modo compatibilidad no cambia.
5. Tests headless de la GUI (estado, update, workers, preferencias, i18n) y del motor pasan; CI compila y prueba en Windows, Linux y macOS.
6. MSRV 1.85, `cargo fmt`, `cargo clippy -- -D warnings`, `cargo-deny` y `cargo-audit` en verde.
7. Sin `unsafe`; sin pánicos ante archivos no confiables; errores claros con archivo, operación y causa.
8. Preferencias persistentes, tema claro/oscuro/sistema, i18n en/es, DPI y accesibilidad básica verificados.
9. Documentación, ADR 0005, NOTICE y checklist manual actualizados; alcance y limitaciones explícitos.

## 6. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Iced no soporta MSRV 1.85 | Verificar versión compatible antes de fijar dependencias; si ninguna lo hace, detenerse y consultar. No subir MSRV silenciosamente. |
| Licencias nuevas no permitidas por `cargo-deny` | Revisar el árbol con `cargo deny check` en la subfase 4.1; justificar y añadir solo licencias permisivas auditadas; actualizar `NOTICE`. |
| Dependencias de sistema en Linux para Iced/`rfd` | Usar `rfd` con `xdg-portal` y documentar/instalar en CI las librerías necesarias para compilar; no lanzar ventana en CI. |
| Sobrecarga de eventos de progreso | Notificar cada N frames o por bloque y coalescer en la GUI; progreso monotónico y cancelación comprobada en bucles. |
| Cancelación durante la escritura | El temporal se elimina en `write_atomic()`; tests con cancelación inyectada en escaneo, copia y verificación. |
| Exactitud del análisis de álbum | Analizar cada pista con estado aislado y fusionar histogramas/segmentos en orden original, dentro de cada grupo y entre grupos; comparar con golden. |
| Redondeo del volumen objetivo | Sumar offset antes de `db_to_gain_steps`, igual que la semántica legada; tests de límites y casos de media unidad. |
| Archivo modificado entre análisis y aplicación | Comprobar tamaño y mtime; invalidar y pedir reanálisis; el motor vuelve a validar al escribir. |
| Listas grandes congelando la UI | Ingesta y trabajos en segundo plano con cancelación; lista lazy/virtualizada y actualizaciones acotadas. |
| Deriva de traducciones | Prueba de paridad de claves en/es y fallback explícito a inglés. |
| Preferencias corruptas | Lectura tolerante con defaults y guardado atómico; test de archivo truncado/corrupto. |
| Accesibilidad limitada por Iced | Activar `accesskit` si la versión compatible lo permite; foco visible, etiquetas, atajos y documentar limitaciones. |
| Alcance creciente hacia extras de la GUI VB | Lista explícita de fuera de alcance y tabla de paridad; cualquier extra requiere decisión del usuario. |

## 7. Mapa de paridad con la GUI legada

| Función legada | Fase 4 |
|---|---|
| Agregar archivos y carpetas, subcarpetas | Sí |
| Arrastrar y soltar | Sí |
| Listas M3U | Diferido |
| Análisis de pista y de álbum | Sí |
| Análisis de máxima amplitud (`-x`) | Sí |
| Columnas de volumen, ganancia, peak, clipping, min/max | Sí |
| Volumen objetivo | Sí, semántica legada exacta |
| Ganancia constante con canal izquierdo/derecho | Sí |
| Aplicar ganancia de pista y de álbum | Sí |
| Undo y borrado de etiquetas | Sí |
| Formato de etiqueta APE/ID3v2/auto/none | Sí |
| Preservar timestamps | Sí |
| Backup | Sí, sidecar opcional |
| Trabajar solo en seleccionados | Sí, selección automática si existe |
| Cada carpeta es un álbum / un solo álbum | Sí |
| Grupos manuales de álbumes | Diferido |
| Maximizar ganancia sin clipping como acción separada | Diferido; el diálogo de clipping ajusta al máximo sin clipping |
| Logs persistentes | Diferido |
| Guardar/cargar análisis | Diferido |
| Minimizar a bandeja, beep, estilos de barra | Diferido |
| Reproducción de archivo | Diferido |
| AAC/MP4 | Fase 5 |
| Otras traducciones históricas | Fase 7 |
| Instaladores y empaquetado | Fase 7 |

## 8. Orden de ejecución recomendado

1. 4.0 Documentación y ADR.
2. 4.1 `mp3gain-i18n` y esqueleto de `mp3gain-gui`.
3. 4.2 Progreso y cancelación en núcleo y MP3.
4. 4.3 Flujo moderno en motor y refactor de CLI.
5. 4.4 Esqueleto Iced, tema, i18n y accesibilidad.
6. 4.5 Gestión de archivos y lista.
7. 4.6 Análisis y revisión de resultados.
8. 4.7 Aplicación, clipping, backup, etiquetas y undo.
9. 4.8 Preferencias, tema, accesibilidad y pulido.
10. 4.9 CI, documentación y cierre.

## 9. Verificación de Fases 0–3 realizada antes de planificar

- Los documentos [`00-linea-base.md`](00-linea-base.md), [`01-compatibilidad.md`](01-compatibilidad.md), [`02-plan-fase-2.md`](02-plan-fase-2.md) y [`03-plan-fase-3.md`](03-plan-fase-3.md) declaran las fases completadas y coinciden con la estructura del workspace.
- Existen los crates `mp3gain-core`, `mp3gain-replaygain`, `mp3gain-mp3`, `mp3gain-tags`, `mp3gain-engine`, `mp3gain-cli` y `mp3gain-harness`, con CI multiplataforma, `deny.toml` y workflows de fuzzing.
- El manifiesto [`tests/golden/manifest.tsv`](../tests/golden/manifest.tsv) contiene 114 casos más cabecera; existen pruebas de integración de golden de Fase 2 y de CLI de Fase 3.
- No se encontraron `unsafe`, `todo!` ni `unimplemented!` en el código de producción revisado.
- Brechas detectadas para Fase 4: orquestación moderna dentro de `mp3gain-cli`, ausencia de progreso/cancelación en motor/analizador, i18n no compartido, falta de volumen objetivo y ausencia de crate GUI.

## 10. Cierre de la Fase 4 (2026-12-17)

- Subfases 4.0–4.9 implementadas: ADR y plan, `mp3gain-i18n`, esqueleto Iced, control cooperativo de progreso/cancelación, `mp3gain-engine` compartido, gestión de archivos, análisis y revisión, aplicación con clipping/backup/etiquetas/undo, preferencias y pulido, CI y documentación.
- Verificación ejecutada en Windows:
  - `cargo fmt --all -- --check` en verde.
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings` en verde.
  - `cargo test --workspace --all-targets`: 45 tests de `mp3gain-gui`, 20 de `mp3gain-engine`, 3 de `mp3gain-i18n`, 9 modernos de CLI, más el resto del workspace.
  - Golden de Fase 2 (101/101) y de Fase 3 (`cli_matches_all_phase3_golden_cases`, 114/114) en verde.
  - `cargo +1.85.0 check --workspace --all-targets` en verde (MSRV 1.85).
- CI ampliada con el job `gui` (Windows, Ubuntu y macOS), dependencias de sistema Linux para Iced/rfd y la ejecución de pruebas headless sin lanzar ventana.
- Checklist manual interactivo en [`05-checklist-manual-gui.md`](05-checklist-manual-gui.md); los puntos que dependen de interacción humana (DnD real, DPI, lector de pantalla) quedan marcados para verificación manual en escritorio.
