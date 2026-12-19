# MP3Gain Rust — a fork of MP3Gain / AACGain

**Languages:** [Español](README.md) · English

**MP3Gain Rust** is an independent fork of MP3Gain and AACGain: a new version,
rewritten in Rust, created and maintained by [Liubis Lastre](https://github.com/LiubisLastre)
and based on the original software and authors. It is not the official version
of MP3Gain/AACGain and is not affiliated with its original authors. See
[Origin, fork and credits](#origin-fork-and-credits) and [`NOTICE`](NOTICE).

Normalize the loudness of your music in **MP3 and AAC/M4A without re-encoding
the audio**: it adjusts the gain inside the file itself and the ReplayGain tags,
with no generation loss. It keeps the classic MP3Gain 1.6.2 behavior and adds a
modern EBU R128 / ReplayGain 2.0 mode, a new graphical interface and tools for
large libraries.

[Download](https://github.com/LiubisLastre/MP3GainRust/releases) ·
[User manual](docs/manual/en/src/SUMMARY.md) ·
[Changelog](CHANGELOG.md)

## Why use MP3Gain Rust

- **Quality without re-encoding:** the audio is never compressed again; only
  the gain field and the ReplayGain tags are changed. Unmanaged tags and
  metadata are preserved.
- **Faithful to the original:** classic mode reproduces the results of MP3Gain
  1.6.2 and AACGain 1.9.0 byte for byte, validated against the original
  binaries.
- **Modern analysis:** EBU R128 / ReplayGain 2.0 with integrated loudness
  (LUFS), loudness range (LRA), true peak and presets for broadcast, streaming,
  podcast or music.
- **Faster:** parallel analysis per track and per album, with a configurable
  number of jobs.
- **New, convenient interface:** desktop GUI with light/dark themes, a table
  grouped by folder, previews, undo, shortcuts and logs.
- **Safe and reversible:** preview before writing, atomic writes, backups, undo
  and clipping detection.
- **Bilingual and portable:** Spanish and English; this first pre-release
  offers Windows x64 and the code is ready for Linux and macOS.

## What the fork adds and improves

### Complete rewrite in Rust

The analysis core, editing engine, command line and graphical interface are
written in Rust. The goal is safer, more predictable behavior without giving up
the original algorithms: classic mode and tag formats remain byte-compatible
with MP3Gain 1.6.2 and AACGain 1.9.0. The AAC part keeps the proven
AACGain/FAAD2 codec, and its boundary with the rest of the program is isolated
and audited.

### Modern analysis: EBU R128 / ReplayGain 2.0

- Integrated loudness in LUFS, loudness range (LRA) and true peak (dBTP).
- Album measurement with joint gating, including mixed MP3 + AAC albums.
- Five built-in presets: `classic`, `replaygain2`, `broadcast`, `streaming` and
  `podcast`.
- The GUI shows columns and details for LUFS, LRA, true peak and clipping; the
  CLI exports them as JSON and CSV.

### New graphical interface

- Guided workflow: add → analyze track, album or peak → preview → apply → undo.
- Drag and drop files, folders and M3U/M3U8 playlists, with recursive scanning
  of every subfolder.
- Table grouped by folder, with sorting, adjustable column widths, multi-select
  and a tri-state selector per folder.
- Configurable album grouping: each folder is an album, all files form one
  album, or use named manual groups.
- Light, dark or system themes, new iconography and logo, and texts in Spanish
  and English.
- Log viewer, keyboard shortcuts, results summary with an undo option and clear
  warnings before applying changes.

### Safety and user control

- **Preview before writing**, with gain steps, backup, tag format, warnings and
  projected peak.
- **Configurable clipping policy:** stop with an error, skip, clamp or allow;
  clipping analysis is independent for tracks and albums.
- **Maximum gain without clipping** per track and per album, calculated from the
  sample peak or the true peak in R128 mode.
- **Atomic, verified writes:** if an error occurs or the operation is cancelled,
  the original file remains untouched.
- **Backups and undo** from both the GUI and the CLI.
- **Local log** of analyses, changes and errors so you can review what was done.

### Performance for large libraries

- Parallel analysis of tracks and albums; results are combined in the same order
  as classic sequential analysis.
- The GUI distributes work across independent albums and lets you cancel the
  operation.
- By default it uses 75 % of the logical processors (minimum 1) and warns when
  you try to exceed the recommended number.

### Migration from classic MP3Gain

- Import M3U/M3U8 playlists (UTF-8, UTF-16 or CP1252, relative paths, comments
  and warnings for missing files).
- Import classic `.m3g` and `.csv` analysis files from the original GUI, with
  size and date validation (Classic mode only).
- Wizard to import classic settings from the Windows registry, in read-only
  mode.
- The ReplayGain tag names already used by media players are preserved.

### Ready for your desktop

- **Windows x64:** portable ZIP with no installation and a per-user NSIS
  installer with optional shortcuts and an uninstaller.
- **Linux:** packaging scripts (AppImage, `.deb` and CLI tarball) are included;
  their artifacts will be published in later versions.
- **macOS:** scripts for `MP3Gain.app` and the universal DMG are included; their
  artifacts will be published in later versions.
- New application icon, also shown in the window title bar.

## Quality and fidelity

MP3Gain Rust is designed so that audio quality and compatibility are never a
trade-off:

- **No re-encoding:** there is no generation loss. Only the gain fields of the
  MP3/AAC stream and the ReplayGain tags are modified; all other tags and
  metadata remain intact.
- **Classic mode, byte for byte:** same results as MP3Gain 1.6.2 and AACGain
  1.9.0. The rewrite is validated with 101/101 core reference cases, 114/114
  classic CLI cases and 25/25 AAC cases against the original binaries.
- **R128 checked:** 14 reference cases with tolerances of ±0.1 LU and ±0.2 dBTP,
  plus contrast against FFmpeg in continuous integration.
- **Verified operations:** atomic writes, post-write verification and
  replacement only after a successful finish.
- **Stability:** fuzzing and property tests on analysis and tag editing, with
  coverage of large files, long paths and I/O failures. Invalid inputs are
  rejected with a clear error and are never written.

## Analysis modes and presets

Classic mode is the default for maximum compatibility; EBU R128 mode is
optional. The built-in presets fix both the mode and the loudness target:

| Preset | Mode | Target | Recommended use |
| --- | --- | --- | --- |
| `classic` | Classic (MP3Gain 1.6.2) | 89.0 dB | Maximum compatibility with your library and players |
| `replaygain2` | EBU R128 / ReplayGain 2.0 | −18.0 LUFS | ReplayGain 2.0 reference |
| `broadcast` | EBU R128 | −23.0 LUFS | Broadcast and TV |
| `streaming` | EBU R128 | −14.0 LUFS | Streaming platforms |
| `podcast` | EBU R128 | −16.0 LUFS | Podcast and voice |

In classic mode gain is expressed in 1.5 dB steps and the target volume can be
set between 75 and 105 dB. In R128 mode you can set the loudness target between
−30 and −5 LUFS and measure the true peak. Both modes let you analyze tracks,
complete albums or only the peak.

Classic and R128 modes are not mixed: changing modes requires re-analysis and
replaces the managed tags. ReplayGain 2.0 tags use the same names
(`replaygain_track_gain`, `replaygain_album_gain`, `replaygain_track_peak`,
`replaygain_album_peak`, `minmax` and `undo`) with the semantics relative to
−18 LUFS.

## Quick start

### Graphical interface

1. Add files, folders or M3U/M3U8 playlists, or drag them into the window.
2. Choose the mode, preset and target.
3. Analyze track, album or peak.
4. Select the rows (or leave the selection empty to act on all of them) and
   choose an action: apply gain, maximum gain without clipping, constant gain,
   undo or delete gain tags.
5. Review the preview and confirm. The final summary lets you undo at that
   point.

Main shortcuts: `Ctrl+O` add files, `Ctrl+Shift+O` add folder, `Ctrl+T` analyze
track, `Ctrl+U` analyze album, `Ctrl+G` apply track, `Ctrl+B` apply album,
`Ctrl+Z` undo, `Ctrl+,` settings and `Esc` close or cancel.

### Command line

The `mp3gain` binary keeps the compatibility mode with the historical options
and adds modern subcommands for automation and export:

```sh
# Analyze and save a session
mp3gain analyze --preset=replaygain2 --save-session analysis.json song.mp3

# Preview an album apply with a backup
mp3gain apply --dry-run --album --backup folder/*.mp3

# Apply the saved session
mp3gain apply --yes --load-session analysis.json

# Export the tags of an AAC file to CSV
mp3gain tag show --csv song.m4a
```

The CLI can also export to JSON or CSV, choose the language, set the number of
jobs, apply a clipping policy and inspect or edit ReplayGain tags. The manual
contains the complete reference of options and exit codes.

## Download and installation

Published versions are available on
[GitHub Releases](https://github.com/LiubisLastre/MP3GainRust/releases). Each
release includes the two Windows x64 artifacts and release notes with their
SHA-256 hashes. Linux and macOS builds are not part of this first pre-release.

Windows has two options: the **installer** (creates shortcuts and an uninstaller
and does not ask for administrator rights) or the **portable ZIP** (no
installation required; you can run it from any folder or a USB drive).

If the installer shows “Error writing temporary file”, copy the `.exe` to a
local folder (for example `D:\` or the Desktop) and run it from Windows File
Explorer.

| Platform | Files | Notes |
| --- | --- | --- |
| **Windows x64** | `MP3Gain-<version>-windows-x64-portable.zip` and `MP3Gain-<version>-windows-x64-setup.exe` | The portable ZIP needs no installation; the installer is per-user and needs no administrator rights. Both include `mp3gain-gui.exe` and `mp3gain.exe`. |

**Signing and SmartScreen (Windows):** the project is ready to sign its Windows
executables and installer for free with SignPath Foundation. Each release's
notes state whether it is signed. If a version is not signed yet, SmartScreen
may show “Windows protected your PC”; if you trust the source, you can continue
with “Run anyway”. Even on signed releases, the first download may show a
warning while the certificate builds reputation.

## Supported formats and known limitations

**Supported formats:**

- **MP3:** MPEG 1/2/2.5 Layer III, CBR and VBR, with APEv1/v2, ID3v2.2, ID3v2.3,
  ID3v2.4, ID3v1 and Lyrics3v2 tags.
- **AAC:** AAC-LC in MP4/M4A/M4V containers with a single audio track (video
  with one audio track is allowed) and iTunes `ilst` tags.
- **Mixed albums** of MP3 and AAC.
- In the CLI, the classic tabulated output and the compatibility mode with the
  historical MP3Gain/AACGain options.

**Known limitations:**

- DRM (`.m4p`), Apple Lossless (ALAC), HE-AAC/SBR, raw AAC (ADTS), fragmented
  MP4, truncated or corrupt files and multiple audio tracks per file are not
  supported. The application does not play audio.
- In AAC, undo is functional but does not return a file bit-for-bit identical to
  the original; that is why automatic backup is enabled by default.
- R128 mode supports mono, stereo and 5.1; other layouts are rejected with a
  clear error. LRA may be unavailable for files shorter than 3 seconds.
- The analysis mode is not inferred from tags: if you switch between Classic and
  R128, you must re-analyze.
- Importing classic `.m3g`/`.csv` analyses is only available in Classic mode.
  Importing classic settings from the registry is only available on Windows and
  is read-only.

## Languages and privacy

The graphical interface and CLI messages are available in **Spanish and
English**. All processing (analysis, editing, tags, logs and reports) happens on
your computer; the application does not send files or data to the Internet.

## Documentation

- [User manual (English)](docs/manual/en/src/SUMMARY.md) and
  [Manual de usuario (español)](docs/manual/es/src/SUMMARY.md)
- [Changelog](CHANGELOG.md)
- [Attribution notice](NOTICE) and [license](LICENSE)
- Want to build or contribute? See [CONTRIBUTING.md](CONTRIBUTING.md) and the
  technical documentation in [`docs/`](docs/).

## Origin, fork and credits

MP3Gain Rust is not a new project from scratch: it is a **fork** of MP3Gain and
AACGain, created and maintained by **Liubis Lastre**. The original version of
MP3Gain (up to 1.6.2) was created by **Glen Sawyer** (Copyright 2001-2009);
**AACGain 1.9.0**, which added AAC/MP4 support on top of MP3Gain, by **David
Lasker, Altos Design, Inc.** (Copyright 2004-2010). Historical contributors
include Stefan Partheymüller, John Zitterkopf, Artur Polaczynski, Mark Armbrust
and other people from the original project. Original MP3Gain website:
<https://mp3gain.sourceforge.net/>.

What is preserved from the original project:

- The MP3Gain and AACGain names are kept to identify the software this version
  derives from and to credit its authors.
- Copyright notices, the LGPL-2.1-or-later / GPL-2.0-or-later licenses and
  third-party attributions are in [`NOTICE`](NOTICE), [`LICENSE`](LICENSE),
  [`LICENSE-LGPL-2.1`](LICENSE-LGPL-2.1) and [`LICENSE-GPL-2.0`](LICENSE-GPL-2.0).
- The original project's historical tree (MP3Gain 1.6.2, AACGain 1.9.0, legacy
  GUI and website) is kept in [`legacy/`](legacy/README.md) as a compatibility
  oracle and is not included in published artifacts.

The original authors do not maintain, sponsor or endorse this version; bugs or
changes in MP3Gain Rust belong to Liubis Lastre and contributors.

## Licenses and attribution

The MP3 core, the `mp3gain-loudness` meter, the engine and the harness are
distributed under LGPL-2.1-or-later; the CLI, GUI, shared i18n catalog and
`mp3gain-aac` are under GPL-2.0-or-later. `mp3gain-aac` vendors FAAD2 2.7
(GPL-2.0-or-later) and mp4v2 r355 (MPL-1.1 headers and LGPL-2.0 `COPYING`, kept
intact). See [`NOTICE`](NOTICE),
[`crates/mp3gain-aac/vendor/PROVENANCE.md`](crates/mp3gain-aac/vendor/PROVENANCE.md),
[`LICENSE-LGPL-2.1`](LICENSE-LGPL-2.1) and [`LICENSE-GPL-2.0`](LICENSE-GPL-2.0).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: Liubis Lastre ([@LiubisLastre](https://github.com/LiubisLastre))
- Approvers (release signing): Liubis Lastre ([@LiubisLastre](https://github.com/LiubisLastre))

Privacy: this program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it; audio analysis and editing are performed locally. During release signing, SignPath.io receives the Windows artifacts and the GitHub Actions run metadata. This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Windows executables and the installer in GitHub releases are Authenticode-signed through SignPath.io; the publisher shown by Windows is **SignPath Foundation**. Locally compiled binaries are not signed. Setup, CI variables and verification are described in [`.signpath/README.md`](.signpath/README.md).
