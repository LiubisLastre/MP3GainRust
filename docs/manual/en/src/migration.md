# Migration from classic MP3Gain

## Legacy analysis files (`.m3g` / `.csv`)

The classic GUI saved analysis results using the VB `Write #` format with up to
seven fields per line: path, file name, `#date#`, size, `maxAmp`, track gain and
album gain (missing values are `?`). The GUI imports these files in **Classic
mode only**; in EBU R128 mode the action is rejected with a clear message.

- Encoding support: UTF-8 (with or without BOM) and CP1252 fallback.
- Paths resolve like the classic GUI: relative to the analysis file, Windows
  drive prefix for root-relative paths, `.\` and `..\` normalization.
- Every entry is validated: the file must exist, be MP3, have the exact stored
  size and, when the saved date is interpretable, a modification time within
  2 seconds. Entries with `?` or invalid gains/peak are skipped with a warning.
- Valid entries are combined with a `global_gain` scan to build classic
  analyses. Album gain is accepted only when all imported entries share it;
  otherwise the album result is discarded.
- Import never writes audio. Imported rows are marked in the table and still
  require the normal preview before applying changes.

## Playlists (M3U/M3U8)

M3U/M3U8 playlists can be imported with **Import M3U…** or by drag and drop.
UTF-8, UTF-16 with BOM and CP1252 are accepted; relative paths, comments,
duplicate entries and unsupported or missing files produce readable warnings.

## Language files (`.mp3gain.ini`)

Legacy translations can be converted to draft JSON catalogs with the harness:

```sh
cargo run -p mp3gain-harness -- migrate-legacy-lang legacy/website/lang locales/drafts
cargo run -p mp3gain-harness -- check-locales locales
```

The migration writes one draft per language plus `migration-report.md`, which
includes coverage against English and a legacy-key → modern-key equivalence
table. Drafts live in `locales/drafts/` and are not published; only catalogs
with at least 95 % coverage are exposed by the application.
