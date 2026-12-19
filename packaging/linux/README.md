# Empaquetado Linux

`package.sh` genera tres artefactos a partir de binarios ya compilados:

- `MP3Gain-<versión>-linux-<arch>.AppImage`: GUI y CLI. `./MP3Gain-*.AppImage`
  abre la GUI; `./MP3Gain-*.AppImage --cli ...` ejecuta la CLI interior.
- `mp3gain_<versión>_<arch>.deb`: incluye `mp3gain-gui`, `mp3gain`, entrada de
  escritorio (`io.github.mp3gain.MP3Gain.desktop`), metadatos AppStream,
  icono 256×256 en hicolor y licencias en `/usr/share/doc/mp3gain/`.
- `mp3gain-<versión>-linux-<arch>-cli.tar.gz`: solo `mp3gain`, `LICENSE`,
  `LICENSE-GPL-2.0`, `LICENSE-LGPL-2.1`, `NOTICE` y `README.md`.

## Uso

```sh
cargo build --release -p mp3gain-cli -p mp3gain-gui
APPIMAGETOOL=/ruta/appimagetool ./packaging/linux/package.sh 2.0.0 target/release dist
```

Requiere `tar`, `dpkg-deb`, `sed` y `appimagetool` (fijado en CI a la versión
1.9.1). `SKIP_APPIMAGE=1` omite la AppImage para pruebas locales. La versión
SemVer se convierte a versión Debian sustituyendo el primer `-` por `~` y
añadiendo la revisión `-1` (por ejemplo `2.0.0-rc.1` → `2.0.0~rc.1-1`).

## Icono

`mp3gain.png` deriva de `legacy/website/images/mp3gain.png` del proyecto legado y se
conserva con la atribución a Glen Sawyer y colaboradores.
