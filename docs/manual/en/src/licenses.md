# Licenses and attribution

This rewrite keeps the free-software spirit and attribution of the original
MP3Gain/AACGain projects.

## Components

| Component | License |
|---|---|
| `mp3gain-core`, `mp3gain-replaygain`, `mp3gain-loudness`, `mp3gain-mp3`, `mp3gain-tags`, `mp3gain-engine`, `mp3gain-harness` | LGPL-2.1-or-later |
| `mp3gain-cli`, `mp3gain-gui`, `mp3gain-i18n`, `mp3gain-aac` | GPL-2.0-or-later |

The complete license texts are in `LICENSE-LGPL-2.1` and `LICENSE-GPL-2.0`.

## Vendored AAC code

`mp3gain-aac` vendors FAAD2 2.7 (GPL-2.0-or-later) and mp4v2 r355 (MPL-1.1
headers with LGPL-2.0 `COPYING`). Both license texts are preserved under
`crates/mp3gain-aac/vendor/`; provenance, patches and the full attribution are
documented in `crates/mp3gain-aac/vendor/PROVENANCE.md` and `NOTICE`.

## Attribution

MP3Gain was created by Glen Sawyer and David Lasker, with contributions from
many translators and contributors. AACGain and the mp4v2/FAAD2 integration keep
their original copyright notices. The Rust rewrite preserves those notices and
adds its own contributors' attribution.

Third-party Rust dependencies are kept minimal and audited with `cargo-deny` and
`cargo-audit` in CI.
