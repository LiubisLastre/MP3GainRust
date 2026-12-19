# Contribuir

Gracias por contribuir a **MP3Gain Rust**, un fork independiente y una
reescritura en Rust de MP3Gain (Glen Sawyer) y AACGain (David Lasker, Altos
Design, Inc.), creado y mantenido por Liubis Lastre ([@LiubisLastre](https://github.com/LiubisLastre)).
Esta versión nueva mantiene la compatibilidad byte a byte con el legado, la
seguridad de los archivos del usuario y la claridad del código, y conserva las
referencias y los avisos de los autores originales (ver [`NOTICE`](NOTICE) y
[`README.md`](README.md#origen-fork-y-créditos)).

## Entorno

- Rust 1.85 o superior (edición 2024). El toolchain del repositorio usa `stable`
  con `rustfmt` y `clippy`.
- Compilador C/C++ para `mp3gain-aac` (MSVC en Windows, GCC/Clang en Linux/macOS).
- `cargo-deny` y `cargo-audit` para las comprobaciones de licencias y seguridad.
- Opcional: `mdbook` 0.4.x para construir el manual y `ffmpeg` para el contraste
  de loudness.

## Comprobaciones antes de enviar cambios

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cargo run -p mp3gain-harness -- check-locales locales
cargo run -p mp3gain-harness -- check-manual-links docs/manual
cargo deny check
cargo audit
```

Para cambios en el manual:

```sh
mdbook build docs/manual/en
mdbook build docs/manual/es
```

## Reglas del proyecto

- **No recodificar audio** para aplicar ganancia: solo se edita `global_gain` y
  las etiquetas gestionadas.
- **Compatibilidad:** no se admiten regresiones en los golden clásicos
  (101/114/25) ni en los R128 (14). Los cambios de comportamiento clásico deben
  justificarse y actualizar el contrato en [`docs/01-compatibilidad.md`](docs/01-compatibilidad.md).
- **Código legado:** las carpetas históricas son el oráculo de compatibilidad y
  no se modifican salvo instrumentación de pruebas o correcciones críticas.
- **Sin `unsafe` nuevo** salvo justificación documentada, encapsulada y probada
  (por ejemplo, FFI AAC).
- **Sin pánicos ante datos no confiables** en parsers; errores explícitos con
  `thiserror` en librerías y contexto en CLI/GUI.
- **Escritura segura:** temporales en el mismo directorio, verificación y
  renombrado atómico; nunca truncar el original.
- **Dependencias mínimas** con licencias compatibles y auditadas. Revisa
  `deny.toml` y la sección de licencias del README.
- **i18n:** las claves nuevas deben añadirse a `locales/en.json` y
  `locales/es.json` con cobertura del 100 %; ejecuta `check-locales`.
- **Decisiones de arquitectura:** documenta cambios relevantes en un ADR dentro
  de `docs/adr/` y actualiza el plan de fase correspondiente.

## Estilo

- `rustfmt` con la configuración del repositorio y `clippy` sin avisos.
- Documentación `///` en elementos públicos (el workspace activa
  `missing_docs`).
- Mensajes de error claros con archivo, operación y causa.
- Pruebas unitarias para lógica pura y pruebas de integración/headless para
  CLI, GUI, motor y formatos. Los casos que requieren una ventana real se
  registran en [`docs/05-checklist-manual-gui.md`](docs/05-checklist-manual-gui.md).

## Licencias

Al contribuir aceptas que tu aportación se distribuya bajo las licencias del
componente correspondiente: `LGPL-2.1-or-later` para el núcleo, motor, medidor
de loudness, parser/etiquetas y harness; `GPL-2.0-or-later` para CLI, GUI, i18n
y la integración AAC. Conserva los avisos de copyright y atribución existentes,
incluidos los de MP3Gain (Glen Sawyer y colaboradores) y AACGain (David Lasker,
Altos Design, Inc.). No elimines las referencias al proyecto original ni
presentes esta versión como la oficial de MP3Gain/AACGain.
