# Instalación

## Compilar desde el código

Requisitos:

- Rust 1.85 o superior (edición 2024) con `rustfmt` y `clippy`.
- Un compilador C/C++ para el vendor de FAAD2/mp4v2 que usa `mp3gain-aac`:
  MSVC Build Tools en Windows, GCC o Clang en Linux/macOS.
- En Linux, la GUI necesita paquetes de desarrollo de X11/Wayland (ejemplo en
  Ubuntu):

```sh
sudo apt-get install -y build-essential libxkbcommon-dev libxkbcommon-x11-dev \
  libx11-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxrandr-dev \
  libxi-dev libxcursor-dev libxinerama-dev libwayland-dev pkg-config
```

Compilar los binarios:

```sh
cargo build --release -p mp3gain-cli --bin mp3gain
cargo build --release -p mp3gain-gui --bin mp3gain-gui
```

Los binarios resultantes son `target/release/mp3gain` (CLI) y
`target/release/mp3gain-gui` (GUI), con `.exe` en Windows.

## Paquetes de release

Las releases de GitHub publican artefactos listos para usar:

- **Windows:** instalador NSIS (por usuario, accesos directos opcionales y
  desinstalador) y ZIP portable con ambos ejecutables, licencias y README.
- **Linux:** AppImage con GUI y CLI, paquete `.deb` con entrada de escritorio,
  metadatos AppStream e iconos, y tarball solo con la CLI.
- **macOS:** DMG universal con `MP3Gain.app` (GUI y CLI), con firma ad-hoc salvo
  que existan secretos de Developer ID.

Todos los artefactos incluyen `LICENSE`/`NOTICE` y `SHA256SUMS`. Las releases de
Windows pueden firmarse con Authenticode de forma gratuita mediante SignPath
Foundation; en ese caso el editor es «SignPath Foundation». La primera descarga
firmada aún puede mostrar un aviso de SmartScreen mientras se acumula la
reputación. Los avisos de SmartScreen o Gatekeeper en compilaciones sin firmar
son esperables; consulta las notas de la release.

## Catálogos de idioma

El inglés (`en`) y el español (`es`) se compilan dentro de los binarios. Se
pueden añadir catálogos adicionales como archivos JSON en un directorio
`locales/` junto al ejecutable o en
`<directorio de datos del usuario>/locales/`. Un catálogo solo se expone si
cubre al menos el 95 % de las claves de inglés; en caso contrario queda oculto
y se usa inglés como respaldo.

Consulta [Solución de problemas](solucion-de-problemas.md) si un catálogo no
aparece.
