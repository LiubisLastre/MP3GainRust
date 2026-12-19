# ADR 0004 — Etiquetas APE/ID3v2 y CLI de MP3Gain

- **Fecha:** 2026-12-17
- **Estado:** aceptado
- **Fase:** 3 (etiquetas y CLI)

## Contexto

Las Fases 0–2 dejaron el workspace, el análisis ReplayGain clásico, el
parser/editor lossless de MP3 y la escritura atómica verificada. Quedan
pendientes las etiquetas reales (APE, ID3v2, ID3v1 y Lyrics3v2), la CLI con
modo de compatibilidad histórica y los subcomandos modernos con salidas
humana/JSON/CSV. El contrato exige compatibilidad bidireccional con el legado
y el manifiesto golden incluye siete casos `tag_*` con SHA-256 exacto.

## Decisión

1. **Alcance:** la Fase 3 completa incluye etiquetas APE/ID3v2, motor de flujo,
   CLI de compatibilidad y CLI moderna con JSON/CSV, en las subfases 3.0–3.6
   descritas en [`docs/03-plan-fase-3.md`](../03-plan-fase-3.md).
2. **Fidelidad de etiquetas:** las escrituras, borrado y undo de etiquetas deben
   coincidir **byte a byte** (SHA-256) con el legado en el corpus, replicando
   orden de campos, flags, header/footer y padding, además de verificaciones
   semánticas de interoperabilidad.
3. **Implementación:** se implementan parsers y escritores propios en Rust puro
   dentro de [`mp3gain-tags`](../../crates/mp3gain-tags/src/lib.rs), sin
   dependencias nuevas para APE/ID3, portando fielmente
   [`apetag.c`](../../legacy/mp3gain/apetag.c) e [`id3tag.c`](../../legacy/mp3gain/id3tag.c).
4. **Orquestación:** se crea el crate `mp3gain-engine` (`LGPL-2.1-or-later`) que
   depende de `mp3gain-core`, `mp3gain-mp3` y `mp3gain-tags`. La CLI y la futura
   GUI consumen el motor; el núcleo no se acopla a formatos concretos.
5. **Binario e invocación:** el binario final se llama `mp3gain`. Si el primer
   argumento es un subcomando conocido (`analyze`, `apply`, `undo`, `tag`,
   `version`, `help`) se usa la CLI moderna; en cualquier otro caso se activa el
   modo de compatibilidad. `--compat` fuerza el modo histórico.
6. **Clipping:** en modo compatibilidad se replica el prompt `Make change? [y/n]:`
   solo si stdin es TTY; si no es TTY se trata como respuesta negativa con aviso
   en stderr, igual que el EOF del legado. En la CLI moderna se usa
   `--clip-policy=error|skip|clamp|allow` con `error` por defecto.
7. **Escritura directa:** `-t` y `-T` se aceptan por compatibilidad, pero toda
   escritura usa siempre [`write_atomic()`](../../crates/mp3gain-core/src/atomic.rs):
   temporal en el mismo directorio, sincronización, validación y rename. `-T`
   emite un aviso en modo no silencioso y se documenta la divergencia.
8. **Corpus y golden:** se mantienen los 108 casos actuales y se añaden fixtures
   y casos golden nuevos (ID3v2.2/2.3/2.4 al inicio y al final, APE v1 y sin
   header, campos desconocidos, Lyrics3v2, clipping, álbum multiarchivo) que se
   capturan con el oráculo en el job Ubuntu de CI o en WSL local.
9. **Flujo con etiquetas:** se porta exactamente la lectura previa de etiquetas,
   los flags de recálculo (`FULL_RECALC`, `AMP_RECALC`, `MIN_MAX_GAIN_RECALC`)
   y la caché del legado, incluidas las tolerancias de comparación (0,01 dB en
   ganancias, 3,3 en amplitud y 0,0001 en peak de álbum).
10. **Mensajes:** en compatibilidad se replican los mensajes usados por los
    golden y los flujos principales (errores, progreso no silencioso, versión,
    ayuda); el texto libre restante no es contrato byte a byte.
11. **CLI moderna:** subcomandos `analyze`, `apply`, `undo`, `tag`
    (`show`/`set`/`delete`), `version` y `help`; opciones `--json`, `--csv`,
    `--format=human|json|csv`, `--dry-run`, `--backup`, `--clip-policy`,
    `--jobs`, `--track`/`--album`, `--tag-format=auto|ape|id3v2|none`. El JSON
    lleva `schema_version: 1`; CSV tiene cabecera estable y orden determinista.
12. **Backup y confirmación:** `--backup` opcional en `apply`/`undo` con archivo
    sidecar de nombre único; confirmación interactiva en TTY salvo `--yes`; en
    no-TTY no se bloquea. El modo compatibilidad no cambia.
13. **Paralelismo:** el motor ofrece análisis por archivo con concurrencia
    acotada y resultados en orden determinista; la escritura por archivo es
    serializada. La CLI moderna expone `--jobs`; compatibilidad es secuencial.
14. **Formato de etiqueta por defecto (CLI moderna):** `auto` (respeta la fuente
    ReplayGain existente y cae a APE); compatibilidad mantiene APE por defecto e
    ID3v2 con `-s i`.
15. **Códigos de salida modernos:** `0` éxito total, `1` error operativo, `2`
    error de uso y `3` éxito parcial. Compatibilidad conserva `0`/`!=0`.
16. **Subcomando `tag`:** `show`, `set` (campos ReplayGain/MP3Gain sin tocar el
    audio) y `delete` (solo campos de ganancia, preservando el resto).
17. **i18n:** la CLI moderna usa un catálogo interno inglés/español con
    selección por `--lang` o variable de entorno; el modo compatibilidad
    conserva los textos históricos. La infraestructura completa de i18n/INI se
    completará con la GUI.

## Consecuencias

- El motor compartido permite que la GUI reutilice el flujo completo sin
  duplicar lógica de negocio.
- Las escrituras combinadas de audio y etiqueta se realizan en una única
  transacción atómica verificada, mejorando la seguridad frente al legado.
- La fidelidad byte a byte de las etiquetas exige portar detalles del legado
  (padding de 2 KB, orden de campos, flags); cualquier cambio futuro en esos
  formatos debe actualizar los golden.
- La CLI conserva compatibilidad de scripts y añade una superficie moderna sin
  romper el modo histórico.
