# Fase 7 — Paridad GUI, migración, i18n, documentación, empaquetado y release 2.0

- **Fecha:** 2026-12-17
- **Estado:** aprobado (2026-12-17); subfase 7.0 completada; subfases 7.1–7.16 planificadas
- **Depende de:** Fases 0–6 completadas (golden clásicos 101/114/25 y R128 14/14)
- **Referencias:** [reglas del proyecto](../.roo/rules/rules.md), [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [plan Fase 6](08-plan-fase-6.md), [ADR 0005](adr/0005-gui-iced-y-flujo-compartido.md), [ADR 0006](adr/0006-aac-mp4-ffi-y-backend-de-formato.md), [ADR 0007](adr/0007-replaygain2-ebu-r128-y-true-peak.md), [ADR 0008](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md), [checklist manual de la GUI](05-checklist-manual-gui.md)

## 1. Objetivo

Cerrar el producto 2.0: completar la paridad GUI seleccionada, permitir la migración desde MP3Gain clásico sin riesgo, externalizar las traducciones, documentar el uso y la contribución, empaquetar y firmar opcionalmente artefactos para Windows, Linux y macOS, publicar `v2.0.0-rc.1` y `v2.0.0` mediante CI y archivar el código legado sin perder el oráculo de compatibilidad.

```mermaid
flowchart LR
  A[Nucleo, motor, CLI y GUI de Fases 0-6] --> B[Paridad GUI: logs, M3U, grupos, columnas, max no-clip]
  A --> C[Migracion: registro Windows, .m3g/.csv, INI de idioma]
  A --> D[i18n externa y manual mdBook]
  B --> E[Empaquetado Windows, Linux y macOS]
  C --> E
  D --> E
  E --> F[Release workflow: SBOM, checksums, firma opcional]
  F --> G[v2.0.0-rc.1 y v2.0.0 con checklist manual]
  G --> H[Archivo legacy-archive y cierre]
```

Fuera de alcance confirmado: reproducción de audio, bandeja del sistema, beep, estilos de barra, «siempre encima», presets de usuario, MSI, integración en winget/Homebrew/Flatpak, port nativo AAC y nuevos formatos de audio.

## 2. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Paridad GUI | Logs persistentes de errores/cambios/análisis, importación de listas M3U, grupos manuales de álbumes, redimensionado interactivo de columnas y acciones separadas de ganancia máxima sin clipping de pista y de álbum. |
| Logs | JSONL versionado en el directorio de datos de la GUI, rotación 1 MiB × 3, tipos `error`/`change`/`analysis`, sin datos de audio ni valores de etiquetas, visor con filtro y borrado confirmado, preferencia aditiva `logs_enabled` (default `true`), fallo de log no fatal. |
| M3U | Parser en el motor para `.m3u`/`.m3u8`, UTF-8 con/sin BOM y fallback CP1252 sin dependencias nuevas, rutas relativas a la lista, avisos por entradas inválidas/URL, deduplicación, sin escritura de audio. |
| Grupos manuales | `AlbumGrouping::Manual`, grupos con id/nombre/filas, creación/renombrado/eliminación/asignación, análisis de álbum por grupo, filas sin grupo excluidas con aviso, invalidación de resultados al cambiar, estado de GUI; el nombre se exporta como `album_group`. |
| Columnas | Tirador de arrastre en encabezados, límites 60–600 px (archivo 200–900), persistencia atómica en `column_widths` al soltar, acción de restablecer, tests headless y verificación manual. |
| Max-no-clip | Acciones separadas de pista y álbum; máximo de pasos enteros de 1,5 dB con pico ≤ 1,0 (muestra en clásico, true peak en R128); puede ser negativa si ya hay clipping; respeta rango/wrap; sin diálogo de clipping; usa el flujo normal de vista previa/aplicación/backup/etiquetas/undo. |
| Registro Windows | Asistente solo Windows en **solo lectura** de `HKCU\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp`, wrapper seguro `winreg` como dependencia objetivo, vista previa clave→valor→propuesta→estado, solo equivalencias seguras, nunca escribe el registro. |
| `.m3g`/`.csv` legados | Parser del formato VB `Write #` (7 campos), solo en modo clásico, rutas relativas como el legado, validación de tamaño exacto y mtime (tolerancia 2 s si la fecha es interpretable), omisión con aviso de entradas dudosas, reconstrucción con escaneo de `global_gain`, álbum solo si es consistente, sin escritura de audio al importar. |
| i18n | Catálogos JSON versionados en `locales/<código>.json`, en/es embutidos al 100 %, carga externa desde `locales/` junto al ejecutable y directorio de datos, umbral de exposición 95 % de claves inglesas, borradores en `locales/drafts/`, fallback idioma→inglés→clave, harness con `check-locales` y `migrate-legacy-lang`. |
| Documentación | Manual mdBook bilingüe (`docs/manual/en`, `docs/manual/es`), `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, SBOM CycloneDX en release y checklist manual ampliada como puerta de `v2.0.0`. |
| Empaquetado Windows | NSIS (por usuario por defecto, accesos directos opcionales, desinstalador) + ZIP portable con ambos ejecutables, LICENSE, NOTICE y README; icono legado con atribución y versión del workspace en recursos, instalador y nombres. |
| Empaquetado Linux | AppImage (GUI+CLI, `.desktop`, icono, AppStream), `.deb` (GUI+CLI, `.desktop`, metainfo, icono, licencias) y tarball CLI; herramientas fijadas en CI. |
| Empaquetado macOS | `MP3Gain.app` con GUI+CLI, `Info.plist` con versión e icono, universal `x86_64`+`aarch64` con `lipo`, DMG con enlace a Aplicaciones, fallback por arquitectura si la unión falla, firma ad-hoc por defecto. |
| Versiones y release | SemVer con tags `vX.Y.Z`; `v2.0.0-rc.1` y luego `v2.0.0`; workflow por tag que valida versión, ejecuta tests, empaqueta, genera SBOM, `SHA256SUMS` y release de GitHub (prerelease con `-`), notas desde `CHANGELOG.md`. |
| Firma | Opcional por secretos (Authenticode en Windows; Developer ID/notarización en macOS; GPG opcional para checksums); por defecto sin firmar con ad-hoc en macOS y avisos documentados de SmartScreen/Gatekeeper. |
| Legado | Tag anotado `legacy-archive` antes de mover `mp3gain/`, `aacgain/`, `VBGUI/`, `mp3gainwx/`, `website/`, `installer/` y `CVSROOT/` a `legacy/`; actualizar scripts, CI, docs y vendor; excluir de releases; no mover el vendor de `crates/`. |
| Calidad | Sin regresiones clásicas (101/114/25) ni R128 (14/14); sin `unsafe` nuevo; fmt, clippy, tests, MSRV 1.85, `cargo-deny`, `cargo-audit`, oráculos, ASan y builds multiplataforma en CI. |

Detalle completo en [ADR 0008](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md).

## 3. Arquitectura y cambios por área

### 3.1 Núcleo, motor y harness

- `mp3gain-engine/src/log.rs` (nuevo): `LogKind`, `LogEntry`, `LogBook` con JSONL `schema_version: 1`, append, lectura acotada, borrado y rotación; sin dependencia de UI.
- `mp3gain-engine/src/playlist.rs` (nuevo): parser M3U/M3U8 con decodificación UTF-8/CP1252, resolución de rutas y avisos tipados.
- `mp3gain-engine/src/legacy_analysis.rs` (nuevo): parser VB `Write #`, validación de tamaño/mtime y construcción de análisis clásicos con escaneo de `global_gain` vía backend.
- `mp3gain-engine/src/import.rs` o equivalente (nuevo): modelo de importación de ajustes del registro independiente de Windows (`RegistrySnapshot`/mapeo puro) para pruebas multiplataforma.
- `mp3gain-engine/src/workflow.rs`: helper de pasos máximos sin clipping (`max_no_clip_steps` o similar) reutilizable por pista y álbum, con modo y límites.
- `mp3gain-harness`: subcomandos `check-locales` y `migrate-legacy-lang`.
- `mp3gain-i18n`: refactor a catálogos JSON, carga externa y códigos dinámicos manteniendo `en`/`es` embebidos.

### 3.2 GUI

- Estado y mensajes nuevos para logs (visor, filtro, borrado), importación M3U, grupos manuales, arrastre de columnas y acciones de ganancia máxima separadas.
- Nuevas vistas/diálogos: visor de registros, gestión de grupos manuales y asistente de importación del registro (solo Windows).
- Preferencias JSON v1 aditivas: `logs_enabled` (default `true`); `column_widths` ya existe y se reutiliza; el idioma pasa a aceptar códigos de catálogo manteniendo `system`/`en`/`es`.
- Toda escritura de audio sigue pasando por vista previa, escritura atómica, backup y undo existentes; importar archivos o ajustes nunca escribe audio.

### 3.3 i18n y documentación

- `locales/en.json`, `locales/es.json` (completos), `locales/drafts/` (borradores comunitarios no publicados).
- `docs/manual/en/` y `docs/manual/es/` como libros mdBook independientes, con `book.toml`, `src/SUMMARY.md` y capítulos equivalentes.
- `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`; checklist manual ampliada.

### 3.4 Empaquetado y release

- `packaging/windows/` (NSIS, icono, recursos), `packaging/linux/` (`.desktop`, metainfo, icono), `packaging/macos/` (`Info.plist.in`, icono `.icns`, layout DMG).
- `scripts/` con utilidades de empaquetado multiplataforma y verificación de versión/tag.
- `.github/workflows/release.yml` y pasos de empaquetado/verificación en `ci.yml`.

## 4. Subfases

### 7.0 — Documentación y ADR 0008

- Crear [ADR 0008](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md) con las decisiones Q8–Q15.
- Crear este plan con subfases, arquitectura, criterios de aceptación, riesgos y orden.
- Mantener el contrato de compatibilidad y el README enlazados.

**Aceptación:** ADR y plan aprobados; alcance y fuera de alcance explícitos; decisiones sin ambigüedad.

### 7.1 — Logs persistentes de errores, cambios y análisis

- Implementar `mp3gain-engine/src/log.rs` (JSONL v1, rotación 1 MiB × 3, lectura acotada, borrado).
- Añadir `logs_enabled` a las preferencias (aditivo, default `true`) y registrar eventos de análisis, cambios y errores desde la GUI sin incluir audio ni valores de etiquetas.
- Añadir visor de registros con filtro por tipo, actualización y borrado con confirmación; fallo de log no fatal.
- Claves i18n en/es y tests de motor/GUI.

**Aceptación:** los tres tipos de evento quedan registrados y rotados con tamaño acotado; el visor funciona en headless; desactivar la preferencia no rompe operaciones; ningún test observa escritura de audio por log.

### 7.2 — Importación de listas M3U

- Implementar `playlist.rs`: `.m3u`/`.m3u8`, UTF-8/BOM/CP1252, `#EXTM3U`/`#EXTINF`/comentarios, rutas relativas, URL/entradas inválidas con aviso, deduplicación y orden.
- Añadir acción «Importar lista M3U» y arrastrar y soltar `.m3u`/`.m3u8` en la GUI con resumen de añadidos/omitidos/avisos.
- Claves i18n y tests del parser y de la GUI.

**Aceptación:** listas con BOM, CP1252, CRLF, rutas relativas, comentarios, URL y duplicados se procesan sin pánicos; solo se añaden archivos soportados existentes; nunca se escribe audio.

### 7.3 — Grupos manuales de álbumes

- Extender `AlbumGrouping` con `Manual` y modelar grupos manuales en el estado de la GUI.
- Añadir diálogo/acciones para crear desde la selección, renombrar, eliminar, asignar y quitar filas; mostrar el grupo en la columna de álbum y «Sin grupo» cuando corresponda.
- Integrar el análisis de álbum por grupo, la invalidación al cambiar agrupación/grupos y la limpieza de grupos vacíos.
- Usar el nombre del grupo como `album_group` al exportar sesión; claves i18n y tests headless.

**Aceptación:** cada grupo se analiza como álbum independiente y coincide con el análisis por carpeta/conjunto equivalente; filas sin grupo se omiten con aviso; cambiar grupos invalida resultados de álbum; sin escritura de audio.

### 7.4 — Redimensionado interactivo de columnas

- Añadir tiradores de arrastre en encabezados y estado de arrastre en la GUI; límites 60–600 px (archivo 200–900).
- Persistir los anchos en `column_widths` al soltar mediante la escritura atómica existente y añadir «Restablecer anchos».
- Tests headless de límites, persistencia y restablecimiento; añadir verificación manual a la checklist.

**Aceptación:** el ancho se actualiza en vivo y queda limitado; soltar persiste sin corrupción del JSON; restablecer recupera defaults; el arrastre real queda registrado como ítem manual.

### 7.5 — Ganancia máxima sin clipping de pista y de álbum

- Implementar el cálculo compartido de pasos máximos sin clipping (peak de muestra en clásico, true peak en R128; pasos enteros; resultado posiblemente negativo; límites de rango/wrap).
- Añadir dos acciones/mensajes separados en la GUI, con análisis automático si falta, vista previa con pico proyectado y ejecución por el flujo normal.
- Claves i18n y tests headless de pista/álbum, archivo ya clipping, R128 y ausencia de diálogo de clipping.

**Aceptación:** ambas acciones aplican el máximo de pasos que mantiene el pico ≤ 0 dBFS; el resultado coincide con la fórmula y respeta límites; no se abre el diálogo de clipping; backup/etiquetas/undo funcionan; sin escritura antes de confirmar.

### 7.6 — Importación de ajustes del registro de Windows

- Implementar el mapeo puro de claves legadas (`HKCU\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp`) y el lector Windows con `winreg` (dependencia objetivo, solo lectura).
- Añadir asistente en la GUI solo Windows con vista previa clave→valor→propuesta→estado y selección; aplicar actualiza ajustes de forma atómica.
- Tests del mapeo en todas las plataformas, compilación Windows y checklist manual.

**Aceptación:** el asistente lee sin escribir el registro, muestra todas las claves conocidas y desconocidas con su estado, aplica solo equivalencias válidas y nunca modifica audio; en otras plataformas no se ofrece.

### 7.7 — Importación de análisis legados `.m3g`/`.csv`

- Implementar el parser VB `Write #` y la resolución de rutas como el legado; soportar `.m3g` y `.csv`, UTF-8/CP1252, `?` y fechas `#...#`.
- Validar tamaño exacto y mtime (tolerancia 2 s), rechazar en modo R128 y reconstruir análisis clásicos con escaneo de `global_gain`; aceptar álbum solo si es consistente.
- Añadir acción de importación en la GUI con resumen, marca de origen legado y vista previa normal; tests con archivos sintéticos y fixtures reales.

**Aceptación:** entradas válidas reconstruyen análisis utilizables y pasan por vista previa; entradas con tamaño/fecha/ganancia dudosa se omiten con aviso; modo R128 no importa; nunca se escribe audio al importar.

### 7.8 — Catálogos i18n externos, migración y umbral de cobertura

- Externalizar `en`/`es` a `locales/*.json`, refactorizar `mp3gain-i18n` (códigos dinámicos, carga externa, validación, fallback, umbral 95 %) y adaptar CLI/GUI/preferencias.
- Implementar `check-locales` y `migrate-legacy-lang` en el harness; generar borradores en `locales/drafts/` desde `legacy/website/lang/*.mp3gain.ini` con informe de cobertura.
- Añadir comprobación de locales a CI y mantener los tests de paridad en/es.

**Aceptación:** en/es siguen completos y embebidos; catálogos externos válidos se cargan y los inválidos se rechazan con aviso; solo idiomas ≥95 % se exponen; borradores no se publican; CLI y GUI no tienen regresiones de textos.

### 7.9 — Manual mdBook bilingüe y metadatos de proyecto

- Crear `docs/manual/en/` y `docs/manual/es/` con capítulos de instalación, CLI clásica y moderna, GUI, modos/etiquetas, AAC, sesión/exportación, migración, solución de problemas y licencias.
- Añadir `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md` y la build de ambos libros a CI; enlazar el manual desde README.
- Ampliar [`05-checklist-manual-gui.md`](05-checklist-manual-gui.md) con los flujos de Fase 7 (logs, M3U, grupos manuales, columnas, max-no-clip, asistente de registro, importación legada, catálogos, empaquetado).

**Aceptación:** ambos libros compilan sin enlaces rotos en CI; la documentación de proyecto existe y es coherente con ADR/planes; la checklist cubre todos los puntos manuales nuevos.

### 7.10 — Empaquetado Windows (NSIS + ZIP portable)

- Crear `packaging/windows/` con script NSIS, icono (atribuido) y recursos de versión; incrustar icono/versión en la GUI/ejecutable con build-dependency auditada y limitada a Windows.
- Empaquetar instalador NSIS por usuario con accesos directos opcionales/desinstalador y ZIP portable con ambos ejecutables, LICENSE, NOTICE y README; nombres con versión.
- Integrar la construcción en CI Windows y verificar el contenido de los artefactos.

**Aceptación:** el instalador y el ZIP se generan en CI Windows, incluyen versión/icono/licencias correctos, no incluyen `legacy/` y el ZIP contiene ambos binarios ejecutables; pruebas de humo de `--version`/arranque headless.

### 7.11 — Empaquetado Linux (AppImage, `.deb` y tarball CLI)

- Crear `.desktop`, metainfo AppStream e iconos en `packaging/linux/` y la configuración de empaquetado.
- Construir AppImage con GUI+CLI, `.deb` con GUI+CLI/desktop/metainfo/icono/licencias y tarball con `mp3gain`+LICENSE+NOTICE+README.
- Validar artefactos en CI Linux (desktop/AppStream si están disponibles, ejecución de `--version`) y documentar dependencias de escritorio.

**Aceptación:** los tres artefactos se generan en CI Linux con contenido y metadatos correctos; el tarball ejecuta `mp3gain --version`; `.deb` y AppImage incluyen los dos binarios y licencias; sin `legacy/`.

### 7.12 — Empaquetado macOS (.app y DMG universal)

- Crear `packaging/macos/` con `Info.plist.in`, icono `.icns` y estructura del bundle con GUI+CLI y licencias.
- Construir `x86_64` y `aarch64`, unir con `lipo` para el binario universal y crear el DMG con enlace a Aplicaciones; prever fallback por arquitectura si la unión falla.
- Aplicar firma ad-hoc por defecto en CI macOS y verificar con `lipo -info`/`codesign --verify`.

**Aceptación:** el DMG universal se genera en CI macOS con la app firmada ad-hoc y ambos binarios; el fallback por arquitectura está implementado y documentado; el bundle incluye versión, icono y licencias.

### 7.13 — Workflow de release, SBOM, checksums y firma opcional

- Crear `.github/workflows/release.yml` disparado por tags `v*`, con validación de tag frente a versión del workspace, tests, builds y empaquetado en los tres sistemas.
- Generar SBOM CycloneDX con herramienta fijada, `SHA256SUMS`, firma GPG opcional, y publicar GitHub Release con notas de `CHANGELOG.md` y marca de prerelease para tags con `-`.
- Implementar firma opcional por secretos (Authenticode Windows; Developer ID/notarización macOS) con fallback sin firmar y avisos documentados; añadir comprobaciones de empaquetado a CI.

**Aceptación:** el workflow es válido y produce todos los artefactos/checksums/SBOM en una ejecución de tag; la validación de versión falla ante desajustes; sin secretos publica sin firmar con avisos; con secretos firma/notariza; permisos mínimos.

### 7.14 — Archivo del legado (`legacy-archive` y `legacy/`)

- Crear el tag anotado `legacy-archive` antes de mover directorios.
- Mover con `git mv` `mp3gain/`, `aacgain/`, `VBGUI/`, `mp3gainwx/`, `website/`, `installer/` y `CVSROOT/` a `legacy/`; actualizar scripts de oráculo/corpus/ASan, CI, documentación y referencias del vendor.
- Excluir `legacy/` de los artefactos de release y verificar que los oráculos siguen construyendo en CI.

**Aceptación:** el tag existe; no quedan referencias operativas a las rutas antiguas; CI (incluidos oráculos) sigue verde; los releases no contienen `legacy/`; el historial se conserva.

### 7.15 — Verificación final, checklist manual y publicación de `v2.0.0-rc.1`

- Actualizar la versión del workspace a `2.0.0-rc.1`, `CHANGELOG.md` con la sección del rc y las incidencias conocidas, y la checklist manual con el registro de verificación.
- Ejecutar `fmt`, `clippy -D warnings`, tests del workspace, MSRV 1.85, golden clásicos/R128, builds de empaquetado y, en CI, `cargo-deny`, `cargo-audit`, oráculos y ASan.
- Crear el tag anotado `v2.0.0-rc.1` y publicar mediante el workflow de release (incidencias manuales documentadas permitidas para el rc); verificar artefactos, checksums, SBOM y notas.

**Aceptación:** rc publicado con todos los artefactos y checksums verificados; versión/tag coincidentes; checklist con resultados headless y pendientes manuales documentados; CI verde en los tres sistemas.

### 7.16 — Publicación de `v2.0.0` y cierre

- Confirmar la checklist manual completada y registrada (puerta de `v2.0.0`).
- Actualizar la versión a `2.0.0`, `CHANGELOG.md`, `README.md`, este plan, ADR 0008 y reglas del proyecto; marcar la Fase 7 completada y el legado archivado.
- Ejecutar la verificación final, crear el tag anotado `v2.0.0`, publicar la release mediante el workflow y verificar artefactos, checksums, SBOM y avisos de firma.

**Aceptación:** release `v2.0.0` publicada y verificada; checklist manual completa; documentación, planes, ADR, README y reglas cerrados; no quedan tareas pendientes de Fase 7.

## 5. Criterios de aceptación de la Fase 7

1. La paridad GUI seleccionada (logs, M3U, grupos manuales, redimensionado y max-no-clip separado de pista/álbum) funciona con tests headless y sin regresiones de audio.
2. La migración desde la versión clásica (registro Windows solo lectura, M3U, `.m3g`/`.csv`) valida tamaño/mtime, nunca escribe audio al importar y exige vista previa antes de aplicar.
3. La i18n externa mantiene en/es al 100 %, aplica el umbral del 95 % para exponer idiomas, carga catálogos externos con fallback y dispone de migrador de `.mp3gain.ini` y comprobación en CI.
4. El manual mdBook bilingüe compila en CI, la documentación de proyecto existe y la checklist manual cubre todos los flujos nuevos y se registra como puerta de `v2.0.0`.
5. Los artefactos Windows (NSIS+ZIP), Linux (AppImage+`.deb`+tarball CLI) y macOS (`.app`+DMG universal con fallback) se generan en CI con icono, versión, licencias y sin `legacy/`.
6. El release workflow por tag valida la versión, genera SBOM CycloneDX, `SHA256SUMS`, firma opcional y publica la release con notas; `v2.0.0-rc.1` y `v2.0.0` quedan publicadas y verificadas.
7. El legado queda archivado con el tag `legacy-archive` y movido a `legacy/` sin romper scripts, CI, oráculos ni golden.
8. Sin regresiones en golden clásicos (101/114/25), R128 (14/14), tests de workspace, MSRV 1.85, `cargo-deny`, `cargo-audit`, oráculos, ASan y builds multiplataforma; sin `unsafe` nuevo.

## 6. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Logs con rutas personales o crecimiento ilimitado | Preferencia para desactivarlos, rotación 1 MiB × 3, sin audio/valores de etiquetas, borrado confirmado. |
| API de arrastre limitada en Iced 0.13 | `mouse_area` y estado de arrastre acotado, límites estrictos, acción de restablecer, verificación manual en escritorio. |
| Grupos manuales inconsistentes con sesión/exportación | Estado explícito en GUI, invalidación de álbum al cambiar, nombre exportado como `album_group`, tests headless. |
| Registro de Windows modificado o mapeo erróneo | Wrapper de solo lectura, mapeo puro probado en todas las plataformas, vista previa con estados y confirmación. |
| Análisis legado obsoleto o manipulado | Validación estricta de tamaño/mtime, rechazo en R128, escaneo de `global_gain`, omisión con avisos y vista previa obligatoria. |
| Refactor de i18n con regresiones de textos | en/es embebidos desde `locales/`, tests de paridad/cobertura, fallback inglés, CI con `check-locales`. |
| Herramientas de empaquetado o secretos ausentes | Versiones fijadas en CI, empaquetado multiplataforma con smoke tests, firma opcional con fallback ad-hoc y avisos. |
| Desajuste entre tag y versión del workspace | Validación obligatoria en el workflow de release antes de empaquetar/publicar. |
| Mover el legado rompe scripts/oráculos | Tag `legacy-archive` primero, búsqueda exhaustiva de rutas, actualización conjunta de scripts/CI/docs y ejecución de oráculos en CI. |
| Publicación bloqueada por la puerta manual | El rc puede publicarse con incidencias documentadas; la checklist completa es requisito solo para `v2.0.0`. |

## 7. Orden de ejecución recomendado

1. 7.0 Documentación y ADR 0008.
2. 7.1 Logs persistentes.
3. 7.2 Importación M3U.
4. 7.3 Grupos manuales de álbumes.
5. 7.4 Redimensionado interactivo de columnas.
6. 7.5 Ganancia máxima sin clipping de pista y álbum.
7. 7.6 Importación del registro de Windows.
8. 7.7 Importación de análisis `.m3g`/`.csv`.
9. 7.8 Catálogos i18n externos y migración de INI.
10. 7.9 Manual mdBook y metadatos.
11. 7.10 Empaquetado Windows.
12. 7.11 Empaquetado Linux.
13. 7.12 Empaquetado macOS.
14. 7.13 Workflow de release.
15. 7.14 Archivo del legado.
16. 7.15 Verificación final y `v2.0.0-rc.1`.
17. 7.16 `v2.0.0` y cierre.

## 8. Cierre de la subfase 7.0 (2026-12-17)

- [`ADR 0008`](adr/0008-paridad-gui-migracion-i18n-empaquetado-y-release.md) aceptado con las decisiones Q8–Q15, alternativas descartadas y consecuencias.
- Plan de Fase 7 aprobado con subfases 7.0–7.16, arquitectura, criterios de aceptación, riesgos y orden de ejecución.
- Criterio de aceptación de 7.0 cumplido: ADR y plan aprobados; alcance y fuera de alcance explícitos; decisiones sin ambigüedad.

## 9. Registro local de 7.14–7.15 (2026-12-17)

- Tag anotado `legacy-archive` creado y 358 archivos legados movidos a `legacy/` con renombres registrados en Git; scripts, CI, documentación, `NOTICE` y procencia del vendor actualizados; `legacy/` excluido de paquetes y del SBOM (`.syft.yaml`).
- Versión `2.0.0-rc.1` aplicada en `Cargo.toml`, catálogos en/es, tests y lockfiles; `CHANGELOG.md` incluye la sección `[2.0.0-rc.1]` con incidencias conocidas; verificación headless registrada en [`05-checklist-manual-gui.md`](05-checklist-manual-gui.md).
- Verificación local en Windows 11: `cargo fmt --check`, `clippy -D warnings`, 337 pruebas del workspace sin fallos, MSRV 1.85 con `--locked`, build release con recursos de versión `2.0.0-rc.1`; harness: corpus 20/20, Fase 2 101/101, CLI clásica 114/114, R128 14/14, AAC 25/25, locales 330 claves en/es al 100 % y manual 24 archivos/30 enlaces.
- Pendiente para cerrar 7.15/7.16: commit y tag `v2.0.0-rc.1`, remoto Git para ejecutar el workflow de release (no configurado en este entorno), comprobación CI multiplataforma y puerta manual de escritorio para `v2.0.0`.
