# Empaquetado Windows

Este directorio contiene el instalador NSIS y el empaquetado portable de
MP3Gain para Windows.

## Contenido

- `mp3gain.nsi`: instalador por usuario en
  `%LOCALAPPDATA%\Programs\MP3Gain` con accesos directos opcionales (menú Inicio
  y escritorio), desinstalador y metadatos de versión. Instala `mp3gain.exe`,
  `mp3gain-gui.exe`, `LICENSE`, `LICENSE-GPL-2.0`, `LICENSE-LGPL-2.1`, `NOTICE`
  y `README.md`. No incluye el código legado.
- `package.ps1`: compila los artefactos a partir de los binarios ya construidos
  en `target/release`:
  - `MP3Gain-<versión>-windows-x64-portable.zip`
  - `MP3Gain-<versión>-windows-x64-setup.exe`
- `mp3gain.ico`: icono de la aplicación generado a partir del logotipo de la UI
  (`crates/mp3gain-gui/assets/icons/logo.svg`), con tamaños de 16 a 256 px. Se
  incrusta en ambos ejecutables mediante `winresource` (solo Windows), en el
  instalador y como icono de ventana de la GUI.

## Uso

```powershell
cargo build --release -p mp3gain-cli -p mp3gain-gui
./packaging/windows/package.ps1 -Version "2.0.0" -TargetDir "target/release" -OutDir "dist"
```

Requiere `makensis` (NSIS 3) en `PATH` y PowerShell 7/Windows PowerShell con
`Compress-Archive`. El workflow de release pasa la versión del workspace y
publica los artefactos junto con `SHA256SUMS` y el SBOM.

Una compilación local no queda firmada. Las releases de GitHub sí pueden
firmarse gratis con SignPath Foundation; los pasos de alta y las variables de
CI están en [`.signpath/README.md`](../../.signpath/README.md).
