# AAC and MP4

AAC support edits the `global_gain` field of each AAC sample losslessly without
re-encoding audio.

## Supported inputs

- AAC-LC in MP4/M4A/M4V containers with a single audio track (video with one
  audio track is allowed).
- Freeform iTunes `ilst` tags named `replaygain_*`.
- Mixed MP3+AAC albums in analysis and album apply.

## Explicitly rejected

DRM-protected files (`.m4p`), Apple Lossless (ALAC), HE-AAC/SBR, raw AAC/ADTS,
fragmented MP4, multiple audio tracks, and truncated or corrupt files are
rejected with a clear error and never written.

## AAC-specific behavior

- `global_gain == 0` (silence) is not modified. There is no wrap: out-of-range
  changes are clamped to the valid range in the modern CLI/GUI with a warning,
  while classic compatibility reports the legacy error.
- Per-channel gain (`-l`) is only valid for stereo.
- Gain steps are 1.5 dB, and the target volume/loudness offset behaves as in
  MP3.
- Tag format `auto` resolves to `ilst`; `none` skips tags. Explicit `ape` or
  `id3v2` is a usage error in the modern CLI and falls back to `ilst` with a
  warning in the GUI.
- **Undo is functional but not bit-identical** to the original file. Automatic
  backup is enabled by default for AAC (`--no-backup` disables it); a warning is
  shown in CLI and GUI when applying or undoing AAC.

## Cancellation and verification

AAC edits run in a working temporary copy, optimize and verify the output
(container, `ilst` tags and untouched metadata fingerprint), then atomically
replace the original. Cancellation or failure cleans up temporary files and
leaves the original untouched.
