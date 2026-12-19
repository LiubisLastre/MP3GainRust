# Solución de problemas

## Un archivo fue rechazado u omitido

- **Riesgo de clipping:** ajusta la política de clipping (recortar/omitir/permitir)
  o usa **Máx. pista** / **Máx. álbum** para calcular la ganancia máxima sin
  clipping.
- **El archivo cambió en disco:** reanaliza antes de aplicar; la GUI invalida
  análisis obsoletos cuando cambian tamaño o fecha de modificación.
- **Rechazos AAC:** DRM, ALAC, HE-AAC/SBR, AAC crudo, MP4 fragmentado, varias
  pistas de audio o archivos corruptos no están soportados por diseño y nunca se
  modifican.
- **Rutas de solo lectura o sin permisos:** la operación falla indicando archivo y
  causa, y deja el original intacto.

## ¿Dónde están los ajustes y los registros?

- Ajustes: `settings.json` en el directorio de configuración del sistema para la
  aplicación (`ProjectDirs` de `MP3Gain`).
- Registros: `gui.jsonl` en `<data_dir>/logs/`. El registro rota a 1 MiB con
  hasta tres archivos. El registro persistente se puede desactivar en ajustes;
  los errores del visor no son fatales.

## Un idioma no aparece

Los catálogos externos deben ser archivos JSON válidos de esquema v1 en
`locales/` junto al ejecutable o en `<data_dir>/locales/`. Los catálogos con
claves duplicadas, esquema no soportado o cobertura inferior al 95 % de las
claves inglesas se rechazan u ocultan y no se ofrecen en la GUI ni en `--lang`.
Usa `cargo run -p mp3gain-harness -- check-locales locales` para diagnosticar un
directorio de catálogos.

## No aparece la importación del registro

El asistente de ajustes clásicos es exclusivo de Windows. Si la clave del
registro no existe, la GUI clásica nunca se usó en esa cuenta; el error se
muestra en la barra de estado y en el registro.

## La importación `.m3g`/`.csv` rechaza entradas

Las entradas se omiten con aviso cuando el archivo falta, no es MP3, tiene otro
tamaño, una fecha de modificación a más de 2 segundos de la guardada o valores de
pico/ganancia ausentes (`?`). La importación también se rechaza en modo EBU R128;
cambia primero a modo Clásico. La ganancia de álbum se descarta cuando las
entradas importadas no comparten el mismo valor de álbum.

## La GUI de Linux no arranca

Instala los paquetes de desarrollo X11/Wayland indicados en
[Instalación](instalacion.md). En servidores sin escritorio usa la CLI o ejecuta
las pruebas de la GUI (`cargo test -p mp3gain-gui`).

## Fallos de compilación o verificación

Ejecuta las mismas comprobaciones que CI:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cargo run -p mp3gain-harness -- check-locales locales
```

Para los golden baselines y las pruebas opcionales de contraste con FFmpeg,
consulta el README del repositorio y `docs/01-compatibilidad.md`.
