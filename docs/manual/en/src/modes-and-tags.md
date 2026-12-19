# Analysis modes and tags

## Classic mode (default)

Classic mode is the exact port of MP3Gain 1.6.2 / AACGain 1.9:

- Histogram-based ReplayGain analysis with the legacy percentile and −20 dBFS
  reference details.
- Gain is expressed in 1.5 dB steps (`global_gain` increments) and limited to
  0–255 in the bitstream; `wrap` is optional and MP3-only.
- Peaks use sample peak scaled to 16-bit PCM (`32767` clipping threshold).
- Tabulated `-o` output, JSON `schema_version: 1` and the 101/114/25 golden
  baselines remain byte-identical.

## EBU R128 / ReplayGain 2.0 mode (optional)

R128 mode measures integrated loudness in LUFS (BS.1770 K-weighting, 400 ms
blocks with 75 % overlap, −70 LUFS absolute and −10 LU relative gates), loudness
range (LRA) and 4× oversampled true peak. Album analysis uses joint gating over
all tracks in the album.

Tags keep the same seven names but their semantics are ReplayGain 2.0 relative
to −18 LUFS; `peak` stores linear true peak and the target LUFS is an offset
applied like the classic target volume. The mode is not inferred from tags:
switching mode requires reanalysis. R128 supports mono, stereo and 5.1 layouts
(8–96 kHz); other layouts return a clear error.

Presets:

| Preset | Mode | Target |
|---|---|---|
| `classic` | Classic | 89.0 dB |
| `replaygain2` | EBU R128 | −18.0 LUFS |
| `broadcast` | EBU R128 | −23.0 LUFS |
| `streaming` | EBU R128 | −14.0 LUFS |
| `podcast` | EBU R128 | −16.0 LUFS |

Presets are built-in and immutable; write policies such as backup or tag format
remain independent options.

## Tags

The managed tag names are:

- `replaygain_track_gain`, `replaygain_album_gain`
- `replaygain_track_peak`, `replaygain_album_peak`
- `replaygain_track_minmax`, `replaygain_album_minmax` (`min,max` global gain)
- `replaygain_undo` (`left,right,W|N`)

MP3 files use APEv1/v2 tags by default, with ID3v2.2/2.3/2.4, ID3v1 and
Lyrics3v2 preserved; unknown frames and metadata are kept intact. AAC files use
freeform iTunes `ilst` atoms (`mean = com.apple.iTunes`) with the same names.
Tag format selection is `auto`, `ape`, `id3v2` or `none`.

## Clipping and safety

Before applying gain, track and album clipping predictions use sample peak in
Classic mode and true peak in R128. Policies are ask, clamp to max no-clip, skip
or allow. Every write is atomic and verified; a backup sidecar is optional for
MP3 and enabled by default for AAC.
