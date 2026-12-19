# Empaquetado macOS

`package.sh` crea `MP3Gain.app` (GUI y CLI) y un DMG que contiene la aplicación
y un enlace a `/Applications`.

## Uso

```sh
cargo build --release --locked --target x86_64-apple-darwin -p mp3gain-cli -p mp3gain-gui
cargo build --release --locked --target aarch64-apple-darwin -p mp3gain-cli -p mp3gain-gui
mkdir -p target/universal/release
lipo -create -output target/universal/release/mp3gain \
  target/x86_64-apple-darwin/release/mp3gain target/aarch64-apple-darwin/release/mp3gain
lipo -create -output target/universal/release/mp3gain-gui \
  target/x86_64-apple-darwin/release/mp3gain-gui target/aarch64-apple-darwin/release/mp3gain-gui
bash packaging/macos/package.sh 2.0.0 dist target/universal/release universal
```

Si la unión universal con `lipo` falla en CI, el workflow empaqueta dos DMG por
arquitectura (`x86_64` y `arm64`) como fallback documentado. El nombre del
artefacto incluye la arquitectura (`MP3Gain-<versión>-macos-<arch>.dmg`).

## Firma y notarización

Por defecto la `.app` se firma ad-hoc (`codesign --sign -`), suficiente para
abrirla localmente pero no para evitar Gatekeeper en descargas. Si existe el
secreto `CODESIGN_IDENTITY`, el script firma con Developer ID y hardened runtime;
el workflow de release puede notarizar con `xcrun notarytool` cuando estén
configurados los secretos de Apple. El DMG incluye las licencias en
`Contents/Resources/` y el binario `mp3gain` en `Contents/MacOS/`.

El icono se genera con `sips` e `iconutil` a partir de
`packaging/linux/mp3gain.png` (derivado del arte original del proyecto legado).
