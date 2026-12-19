# Licencias y atribución

Esta reescritura conserva el espíritu de software libre y la atribución de los
proyectos originales MP3Gain/AACGain.

## Componentes

| Componente | Licencia |
|---|---|
| `mp3gain-core`, `mp3gain-replaygain`, `mp3gain-loudness`, `mp3gain-mp3`, `mp3gain-tags`, `mp3gain-engine`, `mp3gain-harness` | LGPL-2.1-or-later |
| `mp3gain-cli`, `mp3gain-gui`, `mp3gain-i18n`, `mp3gain-aac` | GPL-2.0-or-later |

Los textos completos de las licencias están en `LICENSE-LGPL-2.1` y
`LICENSE-GPL-2.0`.

## Código AAC vendorizado

`mp3gain-aac` vendoriza FAAD2 2.7 (GPL-2.0-or-later) y mp4v2 r355 (cabeceras
MPL-1.1 con `COPYING` LGPL-2.0). Ambos textos de licencia se conservan en
`crates/mp3gain-aac/vendor/`; la procedencia, los parches y la atribución
completa están en `crates/mp3gain-aac/vendor/PROVENANCE.md` y `NOTICE`.

## Atribución

MP3Gain fue creado por Glen Sawyer y David Lasker, con contribuciones de muchos
traductores y colaboradores. AACGain y la integración mp4v2/FAAD2 conservan sus
avisos de copyright originales. La reescritura en Rust preserva esos avisos y
añade la atribución de sus colaboradores.

Las dependencias Rust de terceros se mantienen al mínimo y se auditan con
`cargo-deny` y `cargo-audit` en CI.
