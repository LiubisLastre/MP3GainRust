# Sesiones y exportación

## Modelo de resultados compartido

La CLI y la GUI comparten el mismo modelo de exportación:

- **JSON:** los resultados clásicos usan `schema_version: 1`; los de R128 usan
  `schema_version: 2` con campos aditivos `analysis_mode`, `loudness_lufs`,
  `loudness_range_lu`, `true_peak_db` y `target_lufs`.
- **CSV:** cabecera y orden de filas deterministas. R128 añade sus columnas al
  final; AAC añade una columna `format`.

Tanto la CLI (`--json`, `--csv`) como la GUI (**Exportar JSON**, **Exportar CSV**)
usan este modelo.

## Sesiones de análisis

Una sesión es un documento JSON versionado con identificador `mp3gain-session`
y versión de esquema `1`. Guarda el modo de análisis, los objetivos, información
del flujo, análisis por pista, análisis de álbum y metadatos de tamaño/mtime de
cada archivo.

- CLI: `mp3gain analyze --save-session sesion.json <archivos...>` y
  `mp3gain apply --load-session sesion.json`.
- GUI: **Guardar sesión** y **Cargar sesión**.

Al cargar una sesión, cada entrada se comprueba contra el archivo actual: si
falta, cambió de tamaño o se modificó después de capturarla, se avisa y se
reanaliza en lugar de usar datos obsoletos. El análisis de álbum solo se
reutiliza cuando coincide el grupo completo. Opciones explícitas de modo u
objetivo en conflicto con la sesión son errores de uso.

Las entradas obsoletas o ausentes nunca provocan escrituras de audio al cargar
la sesión.
