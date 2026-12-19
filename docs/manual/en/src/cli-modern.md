# Modern CLI

Modern subcommands are available for scripted and human-friendly workflows:

```text
mp3gain analyze [options] <files...>
mp3gain apply   [options] <files...>
mp3gain undo    [options] <files...>
mp3gain tag show   [options] <files...>
mp3gain tag set    [options] <files...>
mp3gain tag delete [options] <files...>
mp3gain version
mp3gain help
```

## Common options

- `--format=human|json|csv`, `--json`, `--csv`: output format. Classic JSON uses
  `schema_version: 1`; R128 adds additive fields with `schema_version: 2`.
- `--lang=<code>`: message language (`en`, `es` or an exposed external catalog).
- `--jobs=N`: analysis concurrency for track, peak and album analysis (album
  tracks are analyzed in parallel and merged in original order). The default is
  the recommended maximum: 75% of the available logical processors, rounded
  down with a minimum of 1. If a value above the recommended maximum is given,
  a warning is printed to stderr without changing stdout or the exit code.
- `--analysis-mode=classic|r128`: classic is the default.
- `--preset=classic|replaygain2|broadcast|streaming|podcast`: built-in immutable
  preset that sets mode and target.
- `--target-volume=<dB>`: classic target volume, 75.0–105.0, default 89.0.
- `--target-lufs=<LUFS>`: R128 target loudness, −30.0 to −5.0, default −18.0.
- `--track` / `--album`: analysis or apply scope.
- `--peak`: maximum amplitude only (`analyze`).
- `--dry-run`, `--yes`: do not write files / skip confirmation prompts.
- `--backup`, `--no-backup`: sidecar backup and automatic AAC backup control.
- `--clip-policy=error|skip|clamp|allow`: clipping behavior on `apply`.
- `--tag-format=auto|ape|id3v2|none`: tag format; AAC uses `ilst` unless `none`.
- `--save-session=<file>` / `--load-session=<file>`: analysis session support.

## Examples

```sh
mp3gain analyze --json song.mp3
mp3gain analyze --preset=replaygain2 --save-session analysis.json song.mp3
mp3gain apply --dry-run --album song1.mp3 song2.m4a
mp3gain apply --yes --backup --clip-policy=clamp song.mp3
mp3gain apply --yes --load-session analysis.json
mp3gain tag show --csv song.m4a
mp3gain tag set --track-gain=-4.5 --track-peak=0.82 song.mp3
mp3gain undo --yes song.mp3
```

## Exit codes and errors

- `0`: success.
- `1`: processing or I/O error.
- `2`: usage error (invalid option, invalid value, unsupported tag format).
- `3`: confirmation cancelled or missing undo information.

Errors include the file, the operation and the cause; invalid input never
modifies a file. Output formats are deterministic, so JSON and CSV can be
consumed by scripts.
