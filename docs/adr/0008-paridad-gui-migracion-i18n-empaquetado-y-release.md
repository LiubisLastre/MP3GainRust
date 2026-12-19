# ADR 0008 — Paridad GUI, migración, i18n externa, empaquetado y release 2.0

- **Fecha:** 2026-12-17
- **Estado:** aceptado (2026-12-17); subfase 7.0 completada
- **Fase:** 7 (cierre de producto y distribución)
- **Referencias:** [reglas del proyecto](../../.roo/rules/rules.md), [contrato de compatibilidad](../01-compatibilidad.md), [plan Fase 6](../08-plan-fase-6.md), [ADR 0005](0005-gui-iced-y-flujo-compartido.md), [ADR 0006](0006-aac-mp4-ffi-y-backend-de-formato.md), [ADR 0007](0007-replaygain2-ebu-r128-y-true-peak.md), [checklist manual de la GUI](../05-checklist-manual-gui.md)

## Contexto

Las Fases 0–6 dejaron un producto funcional con paridad clásica MP3/AACGain, edición lossless, etiquetas APE/ID3v2/ID3v1/Lyrics3v2 e `ilst`, CLI de compatibilidad y moderna, GUI Iced, motor compartido, modo opcional EBU R128/ReplayGain 2.0 con true peak, presets, sesión JSON y exportación CSV/JSON. El modo clásico permanece byte-idéntico y los golden 101/114/25 y 14 R128 están verificados.

Para una entrega 2.0 falta cerrar la brecha de producto:

- Capacidades de la GUI clásica que siguen aportando valor: logs persistentes de errores/cambios/análisis, listas M3U, grupos manuales de álbumes, redimensionado interactivo de columnas y acciones separadas de ganancia máxima sin clipping de pista y de álbum.
- Migración desde MP3Gain clásico: ajustes del registro de Windows en solo lectura y archivos de análisis `.m3g`/`.csv`.
- Traducciones fuera del binario, con migración de los `.mp3gain.ini` históricos.
- Manual de usuario, documentación de contribución/seguridad y artefactos de release.
- Empaquetado firmable en Windows, Linux y macOS, versionado SemVer, checklist manual como puerta de calidad y archivo controlado del código legado.

Las precisiones Q8–Q15 se acordaron con el usuario:

1. Paridad GUI: logs persistentes, M3U, grupos manuales, redimensionado de columnas y ganancia máxima sin clipping separada de pista y álbum. Se descartan reproducción, estilos de barra, bandeja del sistema, beep y «siempre encima».
2. i18n: catálogos externos versionados y script de migración desde los `.mp3gain.ini` legados; inglés y español completos; solo se exponen idiomas con cobertura alta; el resto queda como borradores comunitarios con fallback a inglés.
3. Migración: asistente en Windows con lectura en solo lectura del registro y vista previa; importación de M3U y de análisis `.m3g`/`.csv` en todas las plataformas con validación de tamaño/mtime; nunca modificar audio durante la importación.
4. Empaquetado: Windows NSIS + ZIP portable (sin MSI salvo necesidad empresarial); Linux AppImage + `.deb` + tarball CLI; macOS DMG universal con fallback por arquitectura; todos con LICENSE/NOTICE y `SHA256SUMS`.
5. Firma: opcional por secretos; por defecto sin firmar con firma ad-hoc de la `.app` en macOS, checksums y avisos documentados de SmartScreen/Gatekeeper.
6. Versiones: SemVer con tags `vX.Y.Z`; primera entrega `v2.0.0-rc.1` y después `v2.0.0`; winget, Homebrew y Flatpak diferidos.
7. Legado: tag anotado `legacy-archive` y movimiento a `legacy/` actualizando scripts/CI y excluyéndolo de releases.
8. Documentación: manual bilingüe mdBook + checklist manual de GUI registrada como puerta para `v2.0.0`; el `rc` puede publicarse con incidencias documentadas.

## Decisión

1. **Alcance de la Fase 7:** implementar la paridad GUI seleccionada, la migración desde la versión clásica, la i18n externa con migración de traducciones, el manual bilingüe, el empaquetado multiplataforma, el workflow de release y el archivo del legado. Quedan fuera: reproducción de audio, bandeja/beep/estilos de barra/«siempre encima», presets de usuario, MSI, winget/Homebrew/Flatpak, port nativo AAC y nuevos formatos.

2. **Logs persistentes:** módulo independiente de UI en `mp3gain-engine` con archivo JSONL versionado (`schema_version: 1`) en el directorio de datos de la GUI (`logs/gui.jsonl`). Cada entrada registra `timestamp_unix`, `kind` (`error`, `change`, `analysis`), `operation`, `path` opcional, `code` estable y `detail` acotado; nunca incluye datos de audio ni valores de etiquetas. Rotación por tamaño (1 MiB, conservando 3 archivos). Preferencia aditiva `logs_enabled` (por defecto `true`). Visor en la GUI con filtro por tipo, actualización y borrado con confirmación; un fallo al escribir el log nunca aborta la operación en curso.

3. **Listas M3U:** parser en `mp3gain-engine` para `.m3u`/`.m3u8` con detección de UTF-8 con o sin BOM y fallback CP1252 sin dependencias nuevas; ignora `#EXTM3U`, `#EXTINF` y comentarios; resuelve rutas relativas respecto al directorio de la lista; descarta URL y entradas inexistentes o no soportadas con aviso; deduplica rutas canónicas y conserva el orden. La GUI añade una acción de importación y acepta `.m3u`/`.m3u8` por arrastrar y soltar; muestra un resumen de añadidos, omitidos y avisos. Nunca modifica audio.

4. **Grupos manuales de álbumes:** se añade `AlbumGrouping::Manual` y grupos con identificador, nombre y conjunto de filas. La GUI permite crear un grupo desde la selección, renombrar, eliminar, asignar y quitar filas; la columna de álbum muestra el nombre del grupo o «Sin grupo». En modo manual, el análisis de álbum procesa cada grupo no vacío por separado y excluye las filas sin grupo con un aviso localizado. Los cambios de agrupación invalidan los resultados de álbum como en los modos actuales y eliminar filas depura los grupos vacíos. Los grupos viven en el estado de la GUI (no en ajustes); al exportar sesión se usa el nombre del grupo como `album_group`.

5. **Redimensionado interactivo de columnas:** cada encabezado de columna de datos ofrece un tirador de arrastre; el ancho se actualiza en vivo y se limita a 60–600 px (columna de archivo 200–900 px). Al soltar se persiste en `column_widths` de las preferencias mediante la escritura atómica existente. Se añade una acción «Restablecer anchos» que limpia los valores guardados. Los tests headless cubren límites, persistencia y restablecimiento; el arrastre real se verifica en la checklist manual.

6. **Ganancia máxima sin clipping separada:** dos acciones explícitas en la GUI, «Ganancia máxima de pista» y «Ganancia máxima de álbum», calculan el mayor número entero de pasos de 1,5 dB que mantiene el pico predicho en 0 dBFS o menos: peak de muestra en modo clásico y true peak en modo R128. El resultado puede ser negativo si el archivo ya supera 0 dBFS, se limita según la política de rango/wrap vigente y se muestra en la vista previa con el pico proyectado. Por construcción no dispara el diálogo de clipping; si falta análisis se ejecuta antes, y la aplicación reutiliza el flujo normal de previsualización, escritura atómica, backup, etiquetas y undo.

7. **Importación de ajustes del registro de Windows:** asistente solo en Windows que lee en **solo lectura** `HKCU\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp` mediante el wrapper seguro `winreg` (dependencia objetivo `cfg(windows)`, sin `unsafe`). La vista previa muestra clave legada, valor actual, ajuste propuesto y estado (importable, sin equivalencia, ignorado). Solo se importan equivalencias seguras y validadas: `NormalTarget` → `target_volume_db` (recortado a 75–105 dB), `PreserveFileDate` → `preserve_timestamps`, `NoLayerCheck` → `reckless`, `LanguageFile` → `language` solo si el nombre identifica inglés o español, rutas de log no vacías → `logs_enabled`, y `FormWidth`/`FormHeight` → tamaño de ventana dentro de límites. `AddSubFolders` se muestra sin equivalencia porque las carpetas se recorren siempre de forma recursiva. El resto se muestra como sin equivalencia. El asistente nunca escribe en el registro; en otras plataformas la acción no se ofrece.

8. **Importación de análisis legados `.m3g`/`.csv`:** parser en `mp3gain-engine` del formato de VB `Write #` usado por la GUI clásica (hasta 7 campos: ruta, nombre, fecha, tamaño, `maxAmp`, ganancia de pista y ganancia de álbum; cadenas entrecomilladas, fechas `#...#`, números y `?` para valores ausentes), con extensión `.m3g` o `.csv`. Solo se importa en modo clásico; en R128 se rechaza con un mensaje claro para no mezclar semánticas. La ruta se resuelve como en el legado (relativa al archivo de análisis y raíz de unidad en Windows). Se valida tamaño exacto y, si la fecha es interpretable, mtime con tolerancia de 2 s; las entradas con `?` en ganancias o con tamaño/mtime discordante se omiten con aviso. Las ganancias y `maxAmp` importadas se combinan con el escaneo de `global_gain` del backend para construir análisis completos; la ganancia de álbum solo se acepta si todas las entradas importadas comparten el mismo valor de álbum. La GUI presenta un resumen, marca las filas como importadas y exige la vista previa normal antes de escribir; nunca modifica audio durante la importación.

9. **i18n externa:** catálogos JSON versionados en `locales/<código>.json` con esquema `schema_version: 1`, código de idioma, nombre visible y mapa de mensajes. `en` y `es` se embuten en `mp3gain-i18n` desde `locales/` y deben tener cobertura del 100 %. En tiempo de ejecución se pueden cargar catálogos externos desde `locales/` junto al ejecutable y desde el directorio de datos del usuario; un idioma solo se expone si alcanza al menos el 95 % de las claves de inglés, con fallback idioma → inglés → clave. Los borradores con cobertura inferior viven en `locales/drafts/` y no se publican. Se añade al harness `check-locales` (esquema, duplicados y cobertura) y `migrate-legacy-lang`, que convierte los `.mp3gain.ini` (secciones y claves `LCL_*`/componentes) a borradores con informe de cobertura y tabla de equivalencias. El tipo de idioma de la GUI/CLI pasa a aceptar códigos de catálogo manteniendo `system`, `en` y `es` compatibles.

10. **Documentación:** manual de usuario bilingüe en mdBook bajo `docs/manual/en/` y `docs/manual/es/` con instalación, CLI clásica y moderna, GUI, modos y etiquetas, AAC, sesión/exportación, migración, solución de problemas y licencias. Se añaden `CHANGELOG.md` (formato Keep a Changelog), `CONTRIBUTING.md` y `SECURITY.md`. La build de ambos libros forma parte de CI. La checklist manual de la GUI se amplía con los flujos nuevos y se registra como puerta de `v2.0.0`; para `v2.0.0-rc.1` pueden quedar incidencias documentadas.

11. **Empaquetado Windows:** scripts nuevos en `packaging/windows/` con instalador NSIS (por usuario por defecto, accesos directos opcionales, desinstalador) y ZIP portable con `mp3gain.exe`, `mp3gain-gui.exe`, LICENSE, NOTICE y README. El icono procede del artefacto legado `legacy/VBGUI/artwork/mp3gain_new.ico` (con atribución) y se incrusta en la GUI/ejecutable y en el instalador; la versión del workspace se refleja en recursos de ejecutable, instalador y nombre de artefactos. El empaquetado nunca incluye `legacy/`.

12. **Empaquetado Linux:** AppImage con GUI, CLI, `.desktop`, icono y metadatos AppStream; paquete `.deb` con GUI y CLI, `.desktop`, metainfo, icono y licencias; tarball solo con la CLI (`mp3gain`), LICENSE, NOTICE y README. Las herramientas de empaquetado se fijan en CI y los artefactos se validan (desktop/AppStream cuando estén disponibles).

13. **Empaquetado macOS:** bundle `MP3Gain.app` con GUI y CLI, `Info.plist` con versión e icono, y binario universal `x86_64` + `aarch64` mediante `lipo`. El DMG incluye el `.app` y el enlace a Aplicaciones. Si la unión universal falla en CI, se publican DMG por arquitectura como fallback documentado. Por defecto la `.app` se firma ad-hoc; con secretos se firma con Developer ID y se notariza.

14. **Release y versionado:** SemVer con tags `vX.Y.Z`; la primera entrega será `v2.0.0-rc.1` y la final `v2.0.0`. El workflow `.github/workflows/release.yml` se dispara con tags `v*`, valida que el tag coincide con la versión del workspace, ejecuta la verificación completa, construye y empaqueta los artefactos de los tres sistemas, genera SBOM CycloneDX con herramienta fijada, produce `SHA256SUMS` y crea la release de GitHub (marcada como prerelease si el tag contiene `-`) con notas extraídas de `CHANGELOG.md`. Las integraciones en winget, Homebrew y Flatpak quedan diferidas.

15. **Firma opcional:** si existen secretos de firma de Windows (`signtool`) o de macOS (Developer ID/notarización), el workflow firma y notariza; si no, publica sin firmar con firma ad-hoc de la `.app` en macOS, `SHA256SUMS` y avisos explícitos de SmartScreen/Gatekeeper en las notas y el manual. Si existe secreto GPG se adjunta firma de `SHA256SUMS`.

16. **Archivo del legado:** antes de mover nada se crea el tag anotado `legacy-archive`. Después se mueven con `git mv` a `legacy/` los directorios `mp3gain/`, `aacgain/`, `VBGUI/`, `mp3gainwx/`, `website/`, `installer/` y `CVSROOT/`, actualizando scripts de oráculo/corpus/ASan, rutas de CI, enlaces de documentación y referencias del vendor. Los directorios vendorizados dentro de `crates/mp3gain-aac/vendor/` no se mueven. `legacy/` queda excluido de los artefactos de release.

17. **Calidad y compatibilidad:** no se admiten regresiones en golden clásicos (101/114/25) ni R128 (14/14). No se introduce `unsafe` nuevo; `winreg` y las build-dependencies de recursos Windows se auditan con `cargo-deny`. CI mantiene `fmt`, `clippy -D warnings`, tests, MSRV 1.85, `cargo-deny`, `cargo-audit`, oráculos, ASan y builds multiplataforma, y añade la build del manual y pruebas de empaquetado.

## Alternativas descartadas

- **Reescribir la GUI en otro framework o clonar VB6:** Iced 0.13 ya cubre el flujo y los tests headless; cambiar de framework multiplicaría el riesgo sin aportar valor.
- **Cargar los `.mp3gain.ini` directamente en runtime:** perpetúa un formato no versionado y difícil de validar; se migran a catálogos JSON versionados.
- **Usar el registro de Windows como almacén de ajustes:** rompe la portabilidad y la atomicidad; solo se lee una vez en el asistente de importación.
- **Aceptar análisis legados sin validar tamaño/fecha o sin escanear `global_gain`:** podría aplicar planes obsoletos o fuera de rango; se valida y se completa con el escaneo del bitstream.
- **Logs en texto libre solo en la GUI:** dificulta tests y filtros; se usa JSONL en el motor con visor en la GUI.
- **MSI o firmas obligatorias:** añaden complejidad y secretos obligatorios; NSIS+ZIP y firma opcional cubren el caso general.
- **Publicar solo artefactos por arquitectura en macOS:** se intenta universal con fallback, no como opción única.
- **Integrar gestores de paquetes en 2.0:** pospuesto a después de estabilizar los formatos base.
- **Mantener el legado en la raíz indefinidamente:** tras crear el tag de archivo se mueve a `legacy/` para despejar el árbol y excluirlo de releases.

## Consecuencias

- La GUI alcanza la paridad funcional seleccionada sin tocar el núcleo de edición ni el modo clásico.
- La migración es explícita, reversible (no escribe el registro) y segura frente a análisis obsoletos.
- La i18n deja de requerir recompilar para añadir idiomas, a costa de un refactor del catálogo y de un umbral de cobertura verificable.
- El árbol de release se vuelve reproducible y auditable con SBOM, checksums y firma opcional.
- El movimiento del legado simplifica el repositorio, pero exige actualizar todos los scripts y referencias en el mismo cambio.
- La puerta manual de `v2.0.0` obliga a registrar la verificación en escritorio; el `rc` permite avanzar con incidencias documentadas.

## Notas de implementación

### Subfase 7.0 — Documentación y ADR 0008 (2026-12-17)

- ADR 0008 aceptado y [`docs/09-plan-fase-7.md`](../09-plan-fase-7.md) aprobado con las subfases 7.0–7.16, criterios de aceptación, riesgos y orden de ejecución.
- Decisiones Q8–Q15 formalizadas; alcance y fuera de alcance explícitos.
- `docs/01-compatibilidad.md`, `README.md` y los planes se actualizarán con el cierre de cada subfase.

## Decisiones abiertas

Ninguna.
