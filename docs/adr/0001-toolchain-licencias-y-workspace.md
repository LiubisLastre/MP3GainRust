# ADR 0001 — Toolchain, licencias y estructura del workspace

- **Fecha:** 2026-12-17
- **Estado:** aceptado
- **Fase:** 1 (workspace, CI y harness)

## Contexto

La Fase 0 dejó documentados el comportamiento legado y el contrato de compatibilidad.
El código legado de MP3Gain usa LGPL 2.1 "or later" y AACGain usa GPL 2 "or later".
La siguiente fase debe crear el workspace Rust, fijar la base de toolchain y dejar
claro qué licencia aplica a cada crate antes de incorporar dependencias.

## Decisión

1. **Toolchain:** edición 2024 con MSRV 1.85, canal `stable` fijado en
   `rust-toolchain.toml` con `rustfmt` y `clippy`. `Cargo.lock` se versiona.
2. **Licencias por crate:**
   - `mp3gain-core`, `mp3gain-replaygain`, `mp3gain-mp3`, `mp3gain-tags` y
     `mp3gain-harness`: `LGPL-2.1-or-later`.
   - `mp3gain-cli`, futura `mp3gain-gui` y futuras `mp3gain-aac`/`mp3gain-mp4`:
     `GPL-2.0-or-later`, para poder enlazar la integración AAC sin relicenciar.
3. **Nombres:** paquetes con prefijo `mp3gain-*`; los crates de GUI y AAC/MP4 se
   crean en sus fases correspondientes. El binario final se llamará `mp3gain`.
4. **Dependencias:** solo permisivas y compatibles (MIT, Apache-2.0, BSD, ISC, Zlib,
   Unicode), auditadas con `cargo-deny` y `cargo-audit`. En Fase 1 se usan
   `thiserror`, `sha2` y `tempfile` (dev-dependency).
5. **Lints:** `unsafe_code = deny`, `clippy::all = deny`, `missing_docs = warn` en
   librerías, CI con `-D warnings`.

## Consecuencias

- Las bibliotecas del núcleo pueden reutilizarse en obras LGPL; las aplicaciones
  quedan bajo GPL, lo que simplifica la futura integración GPL de AACGain.
- Las dependencias con licencias no permitidas quedan bloqueadas hasta revisión.
- El MSRV se valida en CI con Rust 1.85.0.
