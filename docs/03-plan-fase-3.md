# Fase 3 — Plan de etiquetas y CLI

- **Fecha:** 2026-12-17
- **Estado:** implementado y verificado (114/114 golden de CLI, incluidos los 6 casos nuevos capturados con el oráculo)
- **Depende de:** Fases 0, 1 y 2 completadas
- **Referencias:** [línea base](00-linea-base.md), [contrato de compatibilidad](01-compatibilidad.md), [ADR 0004](adr/0004-etiquetas-y-cli.md), [reglas del proyecto](../.roo/rules/rules.md)

## 1. Decisiones cerradas

| Tema | Decisión |
|---|---|
| Alcance | Fase 3 completa: etiquetas APE/ID3v2 + motor + CLI de compatibilidad + CLI moderna con humana/JSON/CSV, en subfases 3.0–3.6. |
| Fidelidad de etiquetas | Escritura, borrado y undo byte a byte (SHA-256) frente al legado en el corpus, con verificación semántica adicional. |
| Implementación de etiquetas | Rust puro dentro de `mp3gain-tags`, sin dependencias nuevas para APE/ID3, portando `apetag.c` e `id3tag.c`. |
| Orquestación | Crate nuevo `mp3gain-engine` (`LGPL-2.1-or-later`), compartido por CLI y futura GUI. |
| Binario e invocación | Binario único `mp3gain`: primer argumento subcomando conocido → CLI moderna; resto → modo compatibilidad; `--compat` fuerza el modo histórico. |
| Clipping | Compat: prompt solo en TTY, no-TTY = "no" con aviso; Moderna: `--clip-policy=error|skip|clamp|allow`, por defecto `error`. |
| `-T` / escritura directa | Se acepta `-T` pero siempre se usa escritura atómica verificada; aviso en modo no silencioso. |
| Corpus y golden | Mantener los 108 casos actuales y ampliar fixtures/casos; captura con el oráculo en CI Ubuntu o WSL local. |
| Flujo con etiquetas | Portar fielmente lectura previa, flags de recálculo y caché del legado. |
| Mensajes | Compat: replicar los mensajes usados en golden y flujos principales; el resto del texto libre no es contrato. |
| CLI moderna | `analyze`, `apply`, `undo`, `tag` (`show`/`set`/`delete`), `version`, `help`; `--json`, `--csv`, `--format`, `--dry-run`, `--backup`, `--clip-policy`, `--jobs`, `--track`/`--album`, `--tag-format`. JSON con `schema_version: 1`; CSV determinista. |
| Backup y confirmación | `--backup` opcional con sidecar único; confirmación en TTY salvo `--yes`; no bloqueante en no-TTY; compat sin cambios. |
| Paralelismo | Análisis paralelo acotado con orden determinista; escritura serializada; `--jobs` en CLI moderna; compat secuencial. |
| Etiqueta por defecto (moderna) | `auto` (respeta fuente existente y cae a APE); compat mantiene APE por defecto e ID3v2 con `-s i`. |
| Códigos de salida modernos | `0` éxito, `1` error operativo, `2` error de uso, `3` éxito parcial. |
| Subcomando `tag` | `show`, `set` (campos ReplayGain/MP3Gain sin tocar audio) y `delete` (solo campos de ganancia). |
| i18n | Catálogo interno inglés/español en la CLI moderna; compatibilidad conserva textos históricos. |

## 2. Subfases

### 3.0 — Documentación y ADR

- ADR 0004 con las decisiones de etiquetas, motor y CLI.
- Actualización de `README.md`, `docs/01-compatibilidad.md` y este plan.
- Definición de la matriz de pruebas de etiquetas y CLI.

### 3.1 — `mp3gain-tags`: modelo y APEv2

- Modelo `ReplayGainInfo` con los mismos campos y semántica que `MP3GainTagInfo`.
- Lectura APEv1/v2: footer/header, items, campos de ganancia, `otherFields`
  preservados byte a byte, detección de ID3v1 y Lyrics3v2 al final.
- Escritura APEv2 fiel a `WriteMP3GainAPETag`: header+footer, versión, flags,
  longitudes, `TagCount`, orden de campos y formatos exactos:
  - gains `%-+9.6f` + `" dB"` con clamp a `[-99.99999, 99.99999]`;
  - peaks `%-8.6f` con clamp a `[0.000000, 9.999999]`;
  - min/max `%03d,%03d`;
  - undo `%+04d,%+04d,%c`.
- Borrado de campos de ganancia preservando `otherFields`, Lyrics3v2 e ID3v1.

### 3.2 — `mp3gain-tags`: ID3v2, ID3v1 y Lyrics3v2

- Lectura ID3v2.2/2.3/2.4 al inicio o al final (footer `3DI`), unsync de tag y
  de frame, extended header ignorado, flags de frame, tabla de upgrade v2.2,
  TYER→TDRC, descartes del legado, conversión de PIC a APIC.
- Decodificación RVA2 (track/album, canal master, ganancia ×512, peak de 16
  bits) y TXXX (claves ReplayGain y MP3GAIN).
- Escritura ID3v2.4 completamente unsynchronized, sin footer, padding a
  múltiplo de 2048, frames nuevos en el orden del legado y eliminación de
  frames ReplayGain previos.
- Conversión de ID3v1 a ID3v2 cuando no existe ID3v2 (TIT2, TPE1, TALB, TDRC,
  COMM, TRCK) dejando ID3v1 intacto.
- Eliminación del APE de ganancia obsoleto al escribir con `-s i`.

### 3.3 — `mp3gain-engine`: flujo de análisis y escritura combinada

- Lectura de etiquetas por archivo (APE e ID3v2 según modo).
- Flags de recálculo `FULL_RECALC`, `AMP_RECALC`, `MIN_MAX_GAIN_RECALC` y
  lógica de caché del legado con sus tolerancias.
- Análisis pista/álbum reutilizando `mp3gain-mp3` y `mp3gain-replaygain`;
  soporte de modo solo amplitud (`-x`) y de rescan mínimo de min/max.
- Aplicación combinada de ganancia + etiquetas en una única transacción
  atómica verificada; actualización de campos de etiqueta según
  `changeGainAndTag` (gains, peaks, min/max con clamp/wrap, undo).
- Operaciones `-g`, `-l`, `-r`, `-a`, `-u`, `-s c/d/s/r/u/i/a`, `-m`, `-d`,
  `-k`, `-c`, `-p`, `-e`, `-f`, `-w`.
- Progreso y cancelación mediante traits/canales independientes de la UI.
- Análisis en paralelo acotado con resultados en orden determinista.

### 3.4 — `mp3gain-cli`: modo compatibilidad

- Parser histórico: `-` y `/`, mayúsculas/minúsculas, valores pegados o
  separados, opciones desconocidas con aviso y continuación, ayuda/versión.
- Precedencia de flujos de `main_impl` y salida tabulada `-o` exacta.
- Códigos de salida 0/!=0; clipping TTY/no-TTY según ADR; `-T` atómico.
- Mensajes de golden y flujos principales.

### 3.5 — `mp3gain-cli`: subcomandos modernos

- Autodetección de subcomando y `--compat`.
- `analyze`, `apply`, `undo`, `tag show|set|delete`, `version`, `help`.
- `--json`, `--csv`, `--format`, `--dry-run`, `--backup`, `--clip-policy`,
  `--jobs`, `--track`/`--album`, `--tag-format`.
- Confirmación TTY/`--yes`, catálogo i18n en/es y códigos 0/1/2/3.

### 3.6 — Harness, corpus, golden, fuzz y cierre

- Fixtures nuevos: ID3v2.2, v2.3, v2.4 inicio/fin, APE v1 y sin header,
  campos desconocidos, Lyrics3v2+ID3v1, clipping alto, álbum multiarchivo.
- Golden nuevos capturados con el oráculo y `verify-phase3-golden`.
- Comparación del binario nuevo contra los golden (`check-golden`).
- `proptest` y `cargo-fuzz` para parsers de etiquetas.
- CI: fmt, clippy `-D warnings`, tests multiplataforma, MSRV 1.85,
  `cargo-deny`, `cargo-audit` y job del oráculo.

## 3. Criterios de aceptación

1. Los 7 casos `tag_*` existentes pasan con SHA-256 exacto, los 6 casos nuevos
   con etiquetas especiales pasan con el oráculo y los 114 casos del manifiesto
   pasan con la CLI nueva en modo compatibilidad.
2. Los nuevos casos golden de etiquetas y CLI pasan; el oráculo reproduce el
   manifiesto en el job Ubuntu.
3. Round-trip e interoperabilidad: el legado lee las etiquetas nuevas y la
   herramienta nueva lee las del legado; campos desconocidos, ID3v1 y
   Lyrics3v2 permanecen idénticos byte a byte.
4. Escritura combinada atómica: ante errores inyectados el original queda
   intacto y no quedan temporales huérfanos.
5. CLI compatibilidad: opciones históricas, `-o`, códigos y clipping no
   bloqueante validados con pruebas de integración.
6. CLI moderna: subcomandos, JSON/CSV deterministas, backup y códigos 0/1/2/3.
7. Cero `unsafe` y cero pánicos en proptest/fuzz; CI verde en Windows, Linux y
   macOS; MSRV 1.85, `cargo-deny` y `cargo-audit` en verde.
8. Documentación y ADR actualizados.

## 4. Resultado de la implementación

- `mp3gain-tags`: lectura/escritura APEv1/v2, ID3v2.2/2.3/2.4 (inicio y final),
  ID3v1 y Lyrics3v2; escritura ID3v2.4 sin sincronizar con padding de 2048 y
  orden de campos del legado; preservación byte a byte de campos desconocidos.
- `mp3gain-engine`: flujo de compatibilidad con caché y flags de recálculo,
  edición combinada de audio + etiquetas en una sola transacción atómica
  verificada, undo, clipping, backup y paralelismo acotado con orden determinista.
- `mp3gain-cli`: binario `mp3gain` con autodetección de modo, compatibilidad
  histórica (114/114 casos golden), subcomandos `analyze`, `apply`, `undo`,
  `tag show|set|delete`, `version` y `help`; salidas humana/JSON (schema 1)/CSV,
  `--dry-run`, `--backup`, `--yes`, `--jobs`, `--tag-format`, `--clip-policy` e
  i18n inglés/español.
- Corpus sintético ampliado a 20 fixtures (ID3v2.2, ID3v2.3, ID3v2.4 al final,
  APEv1 sin header, Lyrics3v2+ID3v1); los 6 casos golden nuevos se capturaron
  y versionaron con el oráculo legado (manifiesto de 114 casos).
- Pruebas: 114/114 golden de CLI, pruebas de integración modernas, fixtures de
  etiquetas, `proptest` en `mp3gain-tags` y target `tags` de `cargo-fuzz`.
- Reproducibilidad de la captura: el oráculo recompilado en contenedor Linux
  (`rust:1.85-bookworm` + `libmpg123-dev`) produjo el mismo SHA-256 de binario
  que el registrado y reprodujo byte a byte los 108 casos previos; solo se
  añadieron las 6 filas nuevas al manifiesto.
