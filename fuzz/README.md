# Fuzzing de `mp3gain-mp3`, `mp3gain-tags` y `mp3gain-aac`

Targets de [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz) para el parser
y el editor lossless de MP3, los parsers de etiquetas y el wrapper seguro de AAC.
El crate está fuera del workspace principal y usa `libfuzzer-sys`, por lo que
requiere un toolchain nightly; el target `aac` necesita además un compilador
C/C++ para el vendor de FAAD2/mp4v2 (en Ubuntu, `build-essential`).

```sh
cargo install cargo-fuzz --locked
cargo +nightly fuzz run scan -- -max_total_time=60 -max_len=1048576
cargo +nightly fuzz run edit -- -max_total_time=60 -max_len=1048576
cargo +nightly fuzz run tags -- -max_total_time=60 -max_len=1048576
cargo +nightly fuzz run aac -- -max_total_time=60 -max_len=1048576
```

- `scan`: alimenta bytes arbitrarios a [`scan_mp3`](../crates/mp3gain-mp3/src/scanner.rs)
  y exige que nunca haya pánicos.
- `edit`: alimenta bytes arbitrarios a [`edit_mp3_stream`](../crates/mp3gain-mp3/src/editor.rs)
  con un cambio de ganancia uniforme; tampoco debe haber pánicos.
- `tags`: alimenta bytes arbitrarios a los lectores APE/ID3v2/ID3v1/Lyrics3v2 de
  [`mp3gain-tags`](../crates/mp3gain-tags/src/lib.rs); nunca debe haber pánicos.
- `aac`: ignora entradas de más de 1 MiB, llama a `probe`/`read_tags`, analiza
  con cancelación tras dos frames y ejecuta `apply_gain` solo si `probe` acepta
  la entrada; nunca debe haber pánicos, abortos ni bloqueos en el shim,
  mp4v2 o FAAD2.

El workflow [`.github/workflows/fuzz.yml`](../.github/workflows/fuzz.yml) ejecuta
los targets de forma programada y manual con AddressSanitizer en el vendor
C/C++.
