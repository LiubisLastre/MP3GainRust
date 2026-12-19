# Procedencia del vendor de `mp3gain-aac`

Fecha de vendorización: 2026-12-17.

## FAAD2 2.7

- **Origen:** tarball del tag `FAAD2_2_7` del repositorio oficial
  <https://github.com/knik0/faad2> (equivalente al release FAAD2 2.7).
- **URL:** `https://github.com/knik0/faad2/archive/refs/tags/FAAD2_2_7.tar.gz`
- **SHA-256:** `939744dd2f72067fe9dccacf9077a4d4d4f7cf8bb3c4dead731419283fc55e79`
- **Licencia:** GPL-2.0-or-later (COPYING y cabeceras de las fuentes).
- **Contenido vendorizado:** `faad2/libfaad/` (fuentes y cabeceras internas),
  `faad2/include/` (`neaacdec.h`, `faad.h`), `faad2/COPYING`, `faad2/README`.
- **Añadido por `mp3gain-aac`:**
  - `faad2/config.h`: configuración portable equivalente a la generada por
    `configure` para el build del oráculo (punto flotante, sin DRM).
  - `patches/faad2-portability.patch`: usa el `lrintf` de la CRT en MSVC
    moderno (x64/ARM64) en lugar del `__asm` inline x86 de
    `libfaad/common.h`.

## mp4v2 r355

- **Origen:** snapshot `trunk-r355` de Google Code (el usado por AACGain 1.9).
- **URL:** `https://storage.googleapis.com/google-code-archive-downloads/v2/code.google.com/mp4v2/mp4v2-trunk-r355.tar.bz2`
- **SHA-256:** `5b7d4e62df506b1246463da82cc2f02415eb462e6ccd5848f98f5cdcfc1f3d4f`
- **Licencia (verificada el 2026-12-17):** las cabeceras de las fuentes
  declaran **MPL-1.1**, mientras que el archivo `COPYING` del proyecto es
  **LGPL-2.0**. Se conservan ambos textos y los avisos de copyright originales;
  ver ADR 0006.
- **Contenido vendorizado:** `mp4v2/src`, `mp4v2/include`, `mp4v2/libplatform`,
  `mp4v2/libutil`, `mp4v2/COPYING`, `mp4v2/README`.
- **Añadido por `mp3gain-aac`:** `mp4v2/libplatform/config.h` portable.
- **Parches aplicados (en este orden, desde `crates/mp3gain-aac/vendor` con
  `patch -p0`):**
  1. `patches/aacgain-mp4v2.patch`: transformación de `legacy/aacgain/mp4v2.patch`
     (no recalcular bitrate medio/máximo y corrección de átomos `url`/`cios`).
  2. `patches/mp4v2-modern-compiler.patch`: correcciones mínimas para
     compiladores modernos (`rtphint.cpp` `*pSlash != '\0'`; `Utility.cpp`
     `switch` sobre `unsigned int`).
  3. `patches/mp4v2-portability.patch`: rutas UTF-8 y largas en Windows
     (`CreateFileW`, `FindFirstFileW`, `GetFileAttributesExW`,
     `_wrename`/`_wremove`), `<stdint.h>` en MSVC moderno, sin `dllimport`
     por `_DLL`, macros `INT*_C` sin redefinir y sin macro `snprintf`.

## Archivos de AACGain

- **Origen:** `legacy/aacgain/` de este repositorio (AACGain 1.9.0, Copyright
  David Lasker; derivado de FAAD2 2.7 y mp3gain 1.5.2).
- **Copiados sin cambios:** `legacy/aacgain/decoder.c`,
  `legacy/aacgain/syntax.c`, `legacy/aacgain/aacgaini.h`,
  `legacy/aacgain/aacgainf.h`, `legacy/aacgain/MP4MetaFile.cpp`,
  `legacy/aacgain/MP4MetaFile.h`, `legacy/aacgain/COPYING`.
- **Licencia:** GPL-2.0-or-later (cabeceras y COPYING).

## Reproducción del vendor

1. Extraer los tarballs de FAAD2 2.7 y mp4v2 r355 verificando sus SHA-256.
2. Copiar `faad2/libfaad`, `faad2/include`, `faad2/COPYING`, `faad2/README`,
   `faad2/config.h`.
3. Copiar `mp4v2/src`, `mp4v2/include`, `mp4v2/libplatform`, `mp4v2/libutil`,
   `mp4v2/COPYING`, `mp4v2/README`, `mp4v2/libplatform/config.h`.
4. Aplicar los tres parches de `patches/` en el orden indicado.
5. Copiar los archivos de `legacy/aacgain/` listados arriba.

El script [`scripts/build_aac_oracle.sh`](../../../scripts/build_aac_oracle.sh)
construye el oráculo AACGain desde las mismas fuentes fijadas (sin el vendor)
para capturar los golden.
