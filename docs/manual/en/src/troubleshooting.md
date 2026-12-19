# Troubleshooting

## A file was rejected or skipped

- **Clipping risk:** adjust the clip policy (clamp/skip/allow) or use **Max
  track** / **Max album** to compute the maximum gain without clipping.
- **File changed on disk:** reanalyze before applying; the GUI invalidates stale
  analyses when size or modification time changes.
- **AAC rejections:** DRM, ALAC, HE-AAC/SBR, raw AAC, fragmented MP4, multiple
  audio tracks or corrupt files are unsupported by design and never modified.
- **Read-only or unwritable paths:** the operation fails with the file and cause
  and leaves the original untouched.

## Where are settings and logs?

- Settings: `settings.json` in the OS configuration directory for the
  application (`ProjectDirs` for `MP3Gain`).
- Logs: `gui.jsonl` under `<data_dir>/logs/`. The log rotates at 1 MiB with up
  to three files. Logging can be disabled in settings; viewer errors are
  non-fatal.

## Language does not appear

External catalogs must be valid JSON schema v1 files in `locales/` next to the
executable or `<data_dir>/locales/`. Catalogs with duplicate keys, unsupported
schema version or coverage below 95 % of the English keys are rejected or hidden
and are not offered in the GUI or `--lang`. Use
`cargo run -p mp3gain-harness -- check-locales locales` to diagnose a catalog
directory.

## Registry import is not offered

The classic settings import wizard is Windows-only. If the registry key does not
exist, the classic GUI was never used on that account; the error is shown in the
status bar and the log.

## Legacy `.m3g`/`.csv` import rejects entries

Entries are skipped with a warning when the file is missing, not MP3, has a
different size, a modification time more than 2 seconds from the saved date, or
missing (`?`) peak/gain values. Import is also rejected in EBU R128 mode; switch
to Classic mode first. Album gain is discarded when imported entries do not share
the same album value.

## Linux GUI does not start

Install the X11/Wayland development packages listed in
[Installation](installation.md). On headless servers use the CLI or run the GUI
tests (`cargo test -p mp3gain-gui`).

## Build or verification failures

Run the same checks as CI:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cargo run -p mp3gain-harness -- check-locales locales
```

For golden baselines and optional FFmpeg contrast tests, see the repository
README and `docs/01-compatibilidad.md`.
