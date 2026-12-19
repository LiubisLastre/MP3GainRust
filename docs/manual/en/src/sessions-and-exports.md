# Sessions and exports

## Shared result model

The CLI and GUI share the same export model:

- **JSON:** classic results use `schema_version: 1`; R128 results use
  `schema_version: 2` with additive `analysis_mode`, `loudness_lufs`,
  `loudness_range_lu`, `true_peak_db` and `target_lufs` fields.
- **CSV:** deterministic header and row order. R128 adds its columns at the end;
  AAC adds a `format` column.

Both CLI (`--json`, `--csv`) and GUI (**Export JSON**, **Export CSV**) use this
model.

## Analysis sessions

A session is a versioned JSON document with format identifier
`mp3gain-session` and schema version `1`. It stores the analysis mode, targets,
stream information, per-track analysis, per-album analysis and file size/mtime
metadata.

- CLI: `mp3gain analyze --save-session session.json <files...>` and
  `mp3gain apply --load-session session.json`.
- GUI: **Save session** and **Load session**.

When a session is loaded, each entry is checked against the current file: if
the file is missing, changed in size or modified after capture, the entry is
reported with a warning and the file is re-analyzed instead of using stale data.
Album analysis is reused only when the complete album group matches. Conflicting
explicit mode/target options on the command line are usage errors.

Stale or missing entries never cause audio writes during session loading.
