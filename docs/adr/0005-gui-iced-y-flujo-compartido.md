# ADR 0005 — GUI Iced, flujo compartido y control cooperativo

- **Fecha:** 2026-12-17
- **Estado:** aceptado e implementado (2026-12-17)
- **Fase:** 4 (GUI de escritorio)

## Contexto

Las Fases 0–3 dejaron un núcleo Rust seguro, el algoritmo clásico de ReplayGain, el parser/editor lossless de MP3, las etiquetas APE/ID3v2/ID3v1/Lyrics3v2, un motor de compatibilidad y una CLI moderna con salidas humana/JSON/CSV. La GUI histórica de Windows (VB6) no procesaba audio: invocaba al binario legado y parseaba su salida tabulada. El rewrite debe ofrecer una GUI multiplataforma con Iced sin repetir esa dependencia de proceso ni duplicar la lógica de negocio.

Al planificar la Fase 4 se detectaron cuatro brechas:

- La orquestación moderna (análisis de álbum, volumen objetivo, política de clipping, backup, resolución de formato de etiqueta, paralelismo) vivía dentro de `mp3gain-cli`, no en `mp3gain-engine`.
- El motor y el analizador no exponían progreso ni cancelación cooperativa; solo existía el variante `Error::Cancelled`.
- El catálogo i18n inglés/español estaba dentro del crate de la CLI y no era reutilizable por la GUI.
- No existía modelado del volumen objetivo de la GUI legada, que suma el offset `(target − 89)` a la ganancia dB antes de convertir a pasos, ni un crate de GUI.

La GUI legada tenía además funciones auxiliares (logs persistentes, guardar/cargar análisis, bandeja, beep, estilos de barra, grupos manuales de álbumes, listas M3U, reproducción) que no son necesarias para un primer flujo moderno completo.

## Decisión

1. **Alcance:** la Fase 4 entrega un MVP moderno con paridad operativa esencial: agregar archivos/carpetas, analizar pista/álbum/peak, revisar resultados, previsualizar y confirmar, aplicar ganancia, mostrar resumen y permitir deshacer. Quedan fuera de esta fase logs persistentes, guardar/cargar análisis, bandeja, beep, estilos de barra, grupos manuales de álbumes, listas M3U, reproducción, AAC/MP4 (Fase 5), instaladores (Fase 7), migración de INI legados y pruebas de píxeles/snapshots.
2. **Crate GUI:** se crea `mp3gain-gui` con licencia `GPL-2.0-or-later`, que expone biblioteca y binario `mp3gain-gui`. El binario usa Iced y la lógica de estado/update se mantiene testeable sin ventana.
3. **Orquestación compartida:** el flujo moderno se traslada a `mp3gain-engine` como API independiente de UI: análisis pista/álbum/peak, agrupación de álbumes, `TargetVolume`, planes de aplicación, políticas de clipping, backup, undo, borrado de etiquetas, resolución de formato de etiqueta y trabajos con concurrencia acotada, orden determinista, progreso y cancelación. La CLI moderna se refactoriza para consumir esta API sin cambiar salida, JSON schema 1, CSV, códigos de salida ni los 114 casos golden.
4. **i18n compartido:** se crea `mp3gain-i18n` (`GPL-2.0-or-later`) con los catálogos inglés/español y prueba de paridad de claves. La CLI moderna y la GUI lo consumen; el modo compatibilidad conserva los textos históricos.
5. **Volumen objetivo:** valor por defecto 89.0 dB, rango 75.0–105.0 en pasos de 0.1 dB. El offset `(target − 89)` se suma a la ganancia dB cruda de pista/álbum antes de convertir a pasos con `db_to_gain_steps`. Las etiquetas siguen guardando valores relativos a 89 dB y se actualizan con `apply_gain_change`. La CLI moderna acepta `--target-volume` (por defecto 89.0), sin alterar la salida por defecto ni el modo compatibilidad.
6. **Progreso y cancelación:** control cooperativo intra-archivo a nivel de frame/bloque en escáner, analizador y editor mediante un token de cancelación y observadores de progreso en `mp3gain-core`/`mp3gain-mp3`. Las firmas actuales se conservan como envoltorios sin control. La escritura atómica garantiza que cancelar o fallar deje el archivo original intacto y sin temporales huérfanos.
7. **Agrupación de álbumes y selección:** cada carpeta padre es un álbum automáticamente, con opción de tratar todo el conjunto como un solo álbum. Las acciones operan sobre la selección si existe o sobre toda la lista si no hay selección. Sin grupos manuales en esta fase.
8. **Clipping y confirmación:** toda aplicación se previsualiza y confirma. Si hay clipping se ofrece Ajustar al máximo sin clipping (opción por defecto), Omitir afectados, Aplicar igualmente o Cancelar. En preferencias se puede fijar la política (`ask` por defecto, `clamp`, `skip`, `allow`). Si faltan análisis se ejecutan automáticamente antes de construir el plan.
9. **Preferencias:** JSON versionado (`schema_version`) en el directorio de configuración del SO vía `directories`, tolerante a campos desconocidos, con escritura atómica y vuelta a defaults si falta o está corrupto. Incluye tema, idioma, volumen objetivo, jobs, formato de etiqueta, política de clipping, backup, preservar timestamps, últimos directorios, geometría de ventana y anchos de columna; las carpetas se recorren siempre de forma recursiva.
10. **Toolchain e Iced:** se mantiene MSRV 1.85 en todo el workspace y se fija la versión estable de Iced más reciente compatible. Si ninguna versión actual lo permite, se detiene la implementación y se consulta al usuario antes de subir el MSRV.
11. **Dependencias:** conjunto mínimo aprobado: `iced` (features mínimas: renderer `wgpu`, `default_font`, `svg`, `advanced` y `accesskit` si está disponible; sin `image`, `markdown` ni `canvas`), `rfd` con `xdg-portal` en Linux, `directories`, `serde` + `serde_json` y `sys-locale`. Sin runtime async adicional ni librerías de audio. Se auditan con `cargo-deny` y `cargo-audit` y se documentan en `NOTICE`.
12. **Pruebas y CI:** estado/update/workers/preferencias/i18n testeables sin ventana; tests de integración sobre el corpus; CI compila y prueba en Windows, Linux y macOS con las librerías de sistema necesarias; se mantienen fmt, clippy con warnings como errores, MSRV 1.85, `cargo-deny` y `cargo-audit`; verificación manual documentada de DnD, DPI, teclado, tema y lector de pantalla, sin automatización de píxeles.
13. **Licencias:** `mp3gain-gui` y `mp3gain-i18n` bajo `GPL-2.0-or-later`; el núcleo y el motor permanecen bajo `LGPL-2.1-or-later`; dependencias permisivas auditadas y atribuidas.

## Consecuencias

- La GUI no depende de la CLI ni duplica lógica de negocio; el mismo motor sirve a CLI y GUI.
- El motor gana abstracciones de control y trabajos que también benefician a futuras interfaces, con riesgo acotado porque las firmas existentes se conservan como envoltorios y los golden siguen siendo el oráculo.
- La semántica del volumen objetivo y el redondeo quedan centralizados y cubiertos por pruebas, evitando divergencias entre GUI y CLI.
- La introducción de Iced y dependencias asociadas aumenta el árbol de compilación y puede exigir librerías de sistema en Linux y ajustes de licencias en `cargo-deny`; se verifica temprano en la subfase 4.1.
- El progreso intra-archivo añade puntos de control en bucles críticos; deben ser baratos y no alterar los resultados numéricos del análisis ni la edición byte a byte.
- El alcance acotado deja explícitamente diferidas varias funciones de la GUI legada, que podrán añadirse en fases posteriores sin romper la arquitectura.

## Notas de implementación

- Versiones fijadas por MSRV 1.85: `iced = 0.13.1` (Iced 0.14 exige Rust 1.88) y `rfd = 0.15.4` (rfd 0.18 exige Rust 1.92); el resto de dependencias son `directories`, `serde`/`serde_json` y `sys-locale`.
- El motor expone `PrecomputedAnalysis` en `ApplyRequest` para aplicar sin reanalizar audio y `apply_constant_gain_batch`/`ConstantGainRequest` para la ganancia constante por canal; ambos comparten backup, etiquetas, preservación de timestamps y undo con la CLI.
- Las escrituras de la GUI se ejecutan en un único trabajo en segundo plano con escritura serializada por archivo; el resumen posterior ofrece Deshacer usando los mismos `row_ids` aplicados.
- La GUI se cubrió con 45 tests headless (estado, update, workers, diálogos, preferencias e i18n) y los golden de Fase 2 (101/101) y Fase 3 (114/114) permanecen en verde.
- La verificación manual interactiva (DnD, DPI, lector de pantalla, tema visual) se documenta en [`docs/05-checklist-manual-gui.md`](../05-checklist-manual-gui.md).
