# Migración desde MP3Gain clásico

## Archivos de análisis legados (`.m3g` / `.csv`)

La GUI clásica guardaba los resultados con el formato `Write #` de VB: hasta
siete campos por línea (ruta, nombre, `#fecha#`, tamaño, `maxAmp`, ganancia de
pista y ganancia de álbum; los valores ausentes son `?`). La GUI importa estos
archivos **solo en modo Clásico**; en EBU R128 la acción se rechaza con un
mensaje claro.

- Codificación: UTF-8 (con o sin BOM) y respaldo CP1252.
- Las rutas se resuelven como en la GUI clásica: relativas al archivo de
  análisis, prefijo de unidad para rutas desde la raíz y normalización de `.\` y
  `..\`.
- Cada entrada se valida: el archivo debe existir, ser MP3, tener el tamaño
  exacto y, si la fecha es interpretable, una fecha de modificación a ±2
  segundos. Las entradas con `?` o ganancias/pico inválidos se omiten con aviso.
- Las entradas válidas se combinan con un escaneo de `global_gain` para
  reconstruir análisis clásicos. La ganancia de álbum solo se acepta si todas
  las entradas importadas la comparten; si no, se descarta.
- La importación nunca escribe audio. Las filas importadas se marcan en la
  tabla y siguen exigiendo la vista previa normal antes de aplicar.

## Listas (M3U/M3U8)

Las listas M3U/M3U8 se importan con **Importar M3U…** o arrastrando y soltando.
Se admiten UTF-8, UTF-16 con BOM y CP1252; las rutas relativas, comentarios,
duplicados y archivos ausentes o no soportados generan avisos legibles.

## Archivos de idioma (`.mp3gain.ini`)

Las traducciones legadas se pueden convertir a borradores JSON con el harness:

```sh
cargo run -p mp3gain-harness -- migrate-legacy-lang legacy/website/lang locales/drafts
cargo run -p mp3gain-harness -- check-locales locales
```

La migración escribe un borrador por idioma y `migration-report.md`, con la
cobertura frente a inglés y una tabla de equivalencias clave legada → clave
moderna. Los borradores viven en `locales/drafts/` y no se publican; solo se
exponen los catálogos con al menos un 95 % de cobertura.
