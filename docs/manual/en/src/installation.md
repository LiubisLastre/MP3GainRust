# Installation

## Build from source

Requirements:

- Rust 1.85 or newer (edition 2024) with `rustfmt` and `clippy`.
- A C/C++ compiler for the vendored FAAD2/mp4v2 sources used by `mp3gain-aac`:
  MSVC Build Tools on Windows, GCC or Clang on Linux/macOS.
- On Linux, the GUI needs X11/Wayland development packages (Ubuntu example):

```sh
sudo apt-get install -y build-essential libxkbcommon-dev libxkbcommon-x11-dev \
  libx11-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxrandr-dev \
  libxi-dev libxcursor-dev libxinerama-dev libwayland-dev pkg-config
```

Build the binaries:

```sh
cargo build --release -p mp3gain-cli --bin mp3gain
cargo build --release -p mp3gain-gui --bin mp3gain-gui
```

The resulting binaries are `target/release/mp3gain` (CLI) and
`target/release/mp3gain-gui` (GUI), with `.exe` on Windows.

## Release packages

GitHub releases publish ready-to-use artifacts:

- **Windows:** NSIS installer (per-user, optional shortcuts and uninstaller) and
  a portable ZIP with both executables, licenses and README.
- **Linux:** AppImage with GUI and CLI, `.deb` package with desktop entry,
  AppStream metadata and icons, and a CLI-only tarball.
- **macOS:** universal DMG with `MP3Gain.app` (GUI and CLI), using ad-hoc signing
  unless Developer ID secrets are configured.

Every artifact ships with `LICENSE`/`NOTICE` files and `SHA256SUMS`. Windows
releases can be Authenticode-signed for free through SignPath Foundation, in
which case the publisher shown is "SignPath Foundation". The first signed
download may still show a SmartScreen warning while reputation accumulates.
Signature warnings for SmartScreen or Gatekeeper on unsigned builds are
expected; see the release notes.

## Language catalogs

English (`en`) and Spanish (`es`) are compiled into the binaries. Additional
catalogs can be placed as JSON files in a `locales/` directory next to the
executable or in `<user data directory>/locales/`. A catalog is exposed only
when it covers at least 95 % of the English keys; otherwise it stays hidden and
English is used as fallback.

See [Troubleshooting](troubleshooting.md) if a catalog is not listed.
