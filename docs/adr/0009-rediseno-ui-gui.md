# ADR 0009 — Rediseño visual y organizativo de la GUI

- **Fecha:** 2026-12-17
- **Estado:** aceptado e implementado (2026-12-17)
- **Fase:** 7 (cierre de producto)
- **Referencias:** [ADR 0005](0005-gui-iced-y-flujo-compartido.md), [ADR 0007](0007-replaygain2-ebu-r128-y-true-peak.md), [ADR 0008](0008-paridad-gui-migracion-i18n-empaquetado-y-release.md), [checklist manual de la GUI](../05-checklist-manual-gui.md)

## Contexto

La GUI Iced acumuló, entre las fases 4 y 7, ocho bandas de controles apiladas
(cuatro barras de acciones y cuatro filas de opciones), estilos por defecto de
Iced sin jerarquía visual, diálogos que sustituían por completo la vista
principal y una tabla con texto uniforme de 12 px sin señales visuales de
estado, selección o riesgo de clipping. El resultado era funcional, pero
denso, visualmente plano y con poca separación entre acciones primarias,
secundarias y destructivas.

## Decisión

1. **Sistema de diseño propio en `theme.rs`:** tokens de tipografía, radios y
   colores, más funciones de estilo para botones (primario, secundario,
   fantasma, enlace, peligro, segmentado, cabecera y orden), contenedores
   (tarjeta, panel, barra, tabla, insignia, aviso, modal, zona de arrastre),
   campos de texto, casillas, interruptores, barras de progreso, listas
   desplegables, tooltips, separadores y scrollbars.
2. **Temas claro y oscuro propios:** `Theme::custom` con una paleta de marca
   verde esmeralda y superficies, bordes, textos, estados y sombras derivados
   de tokens; `ThemeChoice::System` elige la variante clara u oscura según el
   tema detectado por el sistema operativo. Se conserva la preferencia
   persistida `system`/`light`/`dark` sin cambios de esquema.
3. **Iconografía SVG embebida:** iconos monocromos de 24×24 tintados con el
   tono semántico activo mediante `svg::Style { color }`, más un logotipo a
   color. Se eliminan las dependencias de glifos Unicode para acciones.
4. **Shell principal en bandas:** barra superior (logotipo, nombre, subtítulo,
   insignia de modo y accesos de Registros, Ajustes y Acerca de), tarjeta de
   comandos en tres filas (Archivos y Análisis; Ganancia; enlaces de Datos),
   tarjeta de opciones (modo, preajuste como lista desplegable, objetivo,
   agrupación de álbumes y ayudas/errores), espacio de trabajo (tabla y tira de
   detalles) y barra de estado (recuentos, mensaje, progreso global y Detener).
   El número de filas se adapta al ancho de la ventana.
5. **Tabla de archivos:** encabezado fijo con botón de selección total,
   ordenación visible (▲/▼), tiradores de redimensionado y anchos por defecto
   ajustados; filas con nombre y carpeta en dos líneas, chip de formato,
   insignia de estado por tono, valores numéricos monoespaciados alineados a la
   derecha, insignia de clipping, minibarra de progreso, selección con fondo de
   acento y rayado alterno. El conjunto se desplaza horizontalmente cuando las
   columnas superan el ancho disponible (por ejemplo en modo EBU R128) y los
   anchos persistidos siguen aplicándose.
6. **Tira de detalles estructurada:** la fila seleccionada muestra cuatro
   secciones (archivo, análisis de pista, análisis de álbum y etiquetas) con
   filas etiqueta/valor, avisos y errores como recuadros de color; en ventanas
   estrechas las secciones se apilan con desplazamiento vertical.
7. **Diálogos modales reales:** cada diálogo se dibuja como una tarjeta
   centrada sobre un velo oscuro y opaco (`stack` + `opaque`) con cabecera,
   cuerpo desplazable y pie de acciones; la vista principal permanece visible
   detrás. La elección de clipping se apila sobre la vista previa y los
   detalles de error sobre el resumen. Los ajustes se agrupan en secciones con
   controles segmentados e interruptores; la vista previa y el resumen usan
   tablas, insignias y tarjetas numéricas; los registros muestran marcas de
   tiempo legibles por tipo, operación y detalle.
8. **Accesibilidad:** contraste alto en ambos temas, foco visible en campos y
   controles segmentados, tooltips en botones de icono, tamaños de texto
   legibles y conservación de todos los atajos de teclado existentes. Se
   mantiene el alcance de accesibilidad de Iced 0.13 con accesskit.
9. **i18n:** se añaden seis claves nuevas (`gui_subtitle`, `gui_preset_custom`,
   `gui_details_track`, `gui_details_album`, `gui_details_peak`,
   `gui_wrap_short`) en inglés y español manteniendo la cobertura del 100 %;
   no se rompe ninguna clave existente ni los catálogos externos.
10. **Dependencia `chrono` en la GUI:** ya presente en el workspace, se usa
    solo para formatear las marcas de tiempo del visor de registros en hora
    local; no implica nuevas dependencias transitivas ni `unsafe`.

## Consecuencias

- Las vistas se separan en `crates/mp3gain-gui/src/ui/` (`main`, `table`,
  `details`, `settings`, `dialogs`, `icons` y componentes comunes en `mod`),
  dejando `app.rs` centrado en estado, mensajes y actualización; la lógica de
  negocio, los mensajes y los trabajadores no cambian y los 87 tests headless
  existentes siguen en verde.
- La apariencia deja de depender de los estilos por defecto de Iced: cualquier
  widget nuevo debe usar los tokens y estilos del módulo `theme`.
- El redimensionado de columnas y los anchos persistidos mantienen su
  compatibilidad; los valores por defecto se ajustan para que el modo clásico
  quepa en 1200 px y el modo R128 use desplazamiento horizontal.
- La verificación visual interactiva (DPI, temas, tooltips, lectores de
  pantalla) sigue siendo parte de la checklist manual de la GUI.

## Notas de implementación

- `Theme::custom` genera la paleta extendida de Iced a partir de la paleta de
  marca y los estilos propios leen los tokens según `is_dark`, de modo que
  cualquier widget no personalizado hereda colores coherentes.
- Los diálogos modales reutilizan `ModalSpec` (título, subtítulo, ancho, alto
  preferido del cuerpo y cierre) y `modal_shell`, con altura de cuerpo acotada
  por el alto de la ventana.
- Los iconos se guardan en `crates/mp3gain-gui/assets/icons/` y se incrustan
  con `include_bytes!` y `LazyLock`; los SVG usan trazo negro para que el
  filtro de color de Iced los tiña con el tono semántico.
- La barra de comandos reduce las acciones secundarias a botones de icono con
  tooltip y agrupa los enlaces de datos en una fila de bajo peso visual.
- Se actualizan el manual bilingüe (`docs/manual/{en,es}/src/gui.md`), el
  `CHANGELOG.md` y las pruebas de tema/ancho de columna afectadas por los
  nuevos valores por defecto.
