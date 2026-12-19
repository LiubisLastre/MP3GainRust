# Empaquetado y release

Este directorio agrupa los scripts de empaquetado por plataforma:

- `windows/`: instalador NSIS por usuario y ZIP portable (`package.ps1`),
  recursos de icono/versión incrustados con `winresource`.
- `linux/`: AppImage, `.deb` con escritorio/AppStream/icono y tarball CLI
  (`package.sh`).
- `macos/`: `MP3Gain.app` firmada ad-hoc o con Developer ID y DMG universal con
  fallback por arquitectura (`package.sh`).

## Workflow de release

`.github/workflows/release.yml` se dispara con tags `v*` y, en esta primera
pre-release, publica las dos opciones para **Windows x64**:

1. Valida que el tag SemVer (`vX.Y.Z` o `vX.Y.Z-pre`) coincide con
   `[workspace.package].version` de `Cargo.toml` y extrae las notas de
   `CHANGELOG.md` (`## [X.Y.Z]`).
2. Compila los binarios, ejecuta el empaquetado (`package.ps1`) y verifica el
   instalador NSIS y el ZIP portable (incluida una instalación silenciosa).
3. Opcionalmente firma ejecutables e instalador con SignPath Foundation o con un
   certificado PFX propio.
4. Añade los hashes SHA-256 a las notas, intenta generar una atestación de
   procedencia de GitHub (opcional, no bloquea la publicación) y crea la release
   (prerelease si la versión contiene `-`) con el instalador y el ZIP.

Los scripts de `linux/` y `macos/` se conservan en el repositorio, pero sus
artefactos no se publican en este workflow. La verificación completa
(`fmt`, `clippy -D warnings`, tests del workspace, corpus/golden, catálogos,
enlaces del manual y MSRV 1.85) se ejecuta en el workflow de CI y localmente
antes de etiquetar la release.

## Secretos opcionales

- Windows (gratis para proyectos open source): firma con **SignPath
  Foundation**. Requiere el secret `SIGNPATH_API_TOKEN` y las variables
  `SIGNPATH_ENABLED`, `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`,
  `SIGNPATH_SIGNING_POLICY_SLUG`,
  `SIGNPATH_BINARIES_ARTIFACT_CONFIGURATION` y
  `SIGNPATH_INSTALLER_ARTIFACT_CONFIGURATION`; los pasos de alta están en
  [`.signpath/README.md`](../.signpath/README.md).
- Windows (alternativa con certificado propio): `WINDOWS_CERT_PFX_BASE64` (PFX
  en base64) y `WINDOWS_CERT_PASSWORD`. Si `SIGNPATH_ENABLED` es `true`,
  prevalece la ruta de SignPath.
- Sin ninguno de los dos se publica sin firmar con aviso de SmartScreen. La
  firma no elimina el posible aviso de las primeras descargas hasta acumular
  reputación.
- Los secretos de macOS (`MACOS_CERTIFICATE_P12_BASE64`, etc.) y GPG no se usan
  en el workflow de release actual, limitado a Windows.

Los artefactos nunca incluyen el código legado; tras la subfase 7.14 el legado
vive en `legacy/` y queda excluido de los paquetes.
