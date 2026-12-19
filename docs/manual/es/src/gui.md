# Interfaz gráfica

`mp3gain-gui` es una aplicación de escritorio Iced que comparte el mismo motor
que la CLI.

## Organización de la ventana

La ventana se organiza en bandas: barra superior con la marca, el modo activo y
los accesos a Registros, Ajustes y Acerca de; tarjeta de comandos con las
acciones de archivos, análisis, ganancia y datos; tarjeta de opciones con el
modo, el preajuste, el objetivo y la agrupación de álbumes; tabla de archivos
con encabezado fijo y desplazamiento horizontal cuando las columnas no caben;
y barra de estado con recuento, mensajes y progreso global. Los diálogos
(ajustes, vista previa, resumen,
registros, grupos, importación, ganancia constante y acerca de) se muestran
como tarjetas modales centradas sobre la ventana oscurecida.

## Flujo básico

1. Añade archivos con **Añadir archivos**, **Añadir carpeta**, arrastrando y
   soltando o importando una lista M3U/M3U8. Las extensiones admitidas son
   `.mp3`, `.m4a`, `.mp4`, `.m4v` y `.m4p` (esta última se valida y se reporta
   como DRM). Tanto al soltar una carpeta como con **Añadir carpeta** se
   recorren siempre todas sus subcarpetas. Durante la importación la barra de
   estado muestra la fase en curso —«Buscando archivos…» con contador y barra
   animada, «Añadiendo archivos… x/M» y «Leyendo etiquetas… y/M»—, las filas
   aparecen por lotes y **Detener** cancela la importación retirando las filas
   añadidas por ella sin tocar los archivos. Mientras dura la importación las
   acciones en conflicto quedan deshabilitadas.
2. Elige el modo de análisis (Clásico o EBU R128), el preajuste y el volumen o
   sonoridad objetivo.
3. Analiza **Pista**, **Álbum** o **Peak**.
4. Selecciona filas (o deja la selección vacía para actuar sobre todas) y
   elige una acción: aplicar ganancia de pista/álbum, ganancia máxima sin
   clipping de pista/álbum, ganancia constante, deshacer o borrar etiquetas de
   ganancia.
5. Revisa la previsualización (pasos, backup, formato de etiqueta, avisos y pico
   proyectado) y confirma. El resumen informa de archivos procesados, omitidos y
   fallidos y ofrece **Deshacer ahora**.

## Agrupación de álbumes

- **Cada carpeta es un álbum** (por defecto).
- **Todos los archivos son un álbum**.
- **Grupos manuales:** crea grupos con nombre, asigna o quita la selección
  actual, renombra o elimina grupos. En modo manual, las filas sin grupo se
  omiten en análisis y aplicación de álbum con un aviso visible.

## Barras de herramientas y tabla

- La tabla agrupa los archivos por carpeta: la ruta se muestra una sola vez en
  la cabecera de cada grupo, que incluye un selector para marcar o desmarcar
  todas sus filas (vacío, parcial o completo), mientras que cada fila muestra
  solo el nombre del archivo y la ruta completa queda en una ayuda emergente.
- La tabla admite ordenación por columnas (las filas se ordenan dentro de cada
  carpeta), casillas de selección y redimensionado interactivo arrastrando el
  tirador de cada encabezado; los anchos se guardan en el JSON de preferencias
  y **Restablecer columnas** recupera los valores por defecto.
- **Máx. pista** y **Máx. álbum** calculan el mayor número entero de pasos de
  1,5 dB que mantiene el pico predicho en 0 dBFS o menos (pico de muestra en
  Clásico, pico real en R128). El resultado puede ser negativo si el archivo ya
  hace clipping; la vista previa muestra el pico proyectado.
- **Registros** abre el visor de eventos persistentes (errores, cambios y
  análisis), con filtros por tipo, actualización y borrado con confirmación.
- **Importar análisis clásico…** importa archivos `.m3g`/`.csv` guardados por la
  GUI clásica. Solo se permite en modo Clásico; valida tamaño y fecha, escanea
  `global_gain`, marca las filas importadas y exige la vista previa normal antes
  de escribir.

## Preferencias

Los ajustes se guardan como JSON v1 en el directorio de configuración del
sistema con escritura atómica. Se persisten tema (sistema/claro/oscuro), idioma,
modo de análisis, objetivo, trabajos, política de clipping, formato de etiqueta,
backup, timestamps, wrap, modo reckless, registros y geometría de ventana. Las
carpetas se recorren siempre de forma recursiva, tanto al soltarlas como desde
**Añadir carpeta**. Los ajustes inválidos o desconocidos caen a los valores por
defecto con un aviso sin bloquear el arranque.

**Trabajos de análisis** se limita al rango 1–N, donde N es el número de
procesadores lógicos detectados. La GUI muestra el máximo recomendado (el 75 %
redondeado hacia abajo, con mínimo 1), avisa en vivo si se supera o si se usan
todos los hilos y ofrece **Usar recomendado** para volver a ese valor. Si una
preferencia guardada supera N al cargar, se ajusta a N y se muestra un aviso en
la pantalla principal.

El selector de idioma lista todos los catálogos expuestos: inglés y español
embebidos más los catálogos externos válidos con al menos un 95 % de cobertura.

## Atajos

`Ctrl+O` añadir archivos, `Ctrl+Shift+O` añadir carpeta, `Ctrl+T` analizar pista,
`Ctrl+U` analizar álbum, `Ctrl+G` aplicar pista, `Ctrl+B` aplicar álbum, `Ctrl+X`
ganancia máxima sin clipping de pista, `Ctrl+L` de álbum, `Ctrl+Z` deshacer,
`Ctrl+,` ajustes, `Supr` quitar seleccionados, `Esc` cancelar o cerrar.
