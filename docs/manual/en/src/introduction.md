# Introduction

**MP3Gain Rust** is an independent fork created and maintained by Liubis Lastre,
and a Rust rewrite of MP3Gain (by Glen Sawyer) and AACGain (by David Lasker,
Altos Design, Inc.). It is a new version, not affiliated with the original
authors, that preserves compatibility with the original software and its
licenses.

MP3Gain Rust is a lossless loudness normalizer for MP3 and AAC/M4A files
written in Rust. It changes only the `global_gain` field of each audio frame or
AAC sample and the managed ReplayGain tags; audio is never decoded and
re-encoded to apply gain.

## Highlights

- **Classic mode is the default and byte-identical** to MP3Gain 1.6.2: classic
  ReplayGain analysis, 1.5 dB gain steps, 0–255 gain limits and the seven
  `replaygain_*` tags.
- **Optional EBU R128 / ReplayGain 2.0 mode** with integrated loudness (LUFS),
  loudness range (LRA) and 4× true peak, with ReplayGain 2.0 tags relative to
  −18 LUFS.
- **MP3 and AAC-LC in MP4/M4A/M4V**, including mixed MP3+AAC albums.
- **CLI and graphical interface** sharing the same analysis, preview, apply,
  backup, tag and undo engine.
- **Non-destructive by default**: atomic writes, verification, preview before
  writing, optional backups and undo support.

## Formats and scope

Supported formats are MPEG 1/2/2.5 Layer III (MP3, CBR and VBR) and AAC-LC in
MP4/M4A/M4V containers with a single audio track. DRM, Apple Lossless (ALAC),
HE-AAC/SBR, raw AAC/ADTS and fragmented MP4 are explicitly rejected with a
clear error and never modified.

See [Analysis modes and tags](modes-and-tags.md) for the numerical behavior and
[AAC and MP4](aac.md) for AAC-specific details.
