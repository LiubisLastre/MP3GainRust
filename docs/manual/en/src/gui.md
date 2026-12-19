# Graphical interface

`mp3gain-gui` is an Iced desktop application sharing the same engine as the CLI.

## Window layout

The window is arranged in bands: a top bar with the brand, active mode and
access to Logs, Settings and About; a command card with file, analysis, gain
and data actions; an options card with mode, preset, target and album
grouping; the file table with a fixed header and horizontal scrolling when
columns do not fit; and a status bar with counts, messages and global progress.
Dialogs (settings, preview, summary, logs, groups, import, constant gain and
about) are shown as modal cards centered over the dimmed window.

## Basic workflow

1. Add files with **Add files**, **Add folder**, drag and drop, or import an
   M3U/M3U8 playlist. Supported extensions are `.mp3`, `.m4a`, `.mp4`, `.m4v`
   and `.m4p` (the latter is validated and reported as DRM). Both dropping a
   folder and using **Add folder** always scan all of its subfolders.
2. Choose the analysis mode (Classic or EBU R128), the preset and the target
   volume or loudness.
3. Analyze **Track**, **Album** or **Peak**.
4. Select rows (or leave the selection empty to target all rows) and choose an
   action: apply track/album gain, max no-clip track/album gain, constant gain,
   undo, or delete gain tags.
5. Review the preview dialog (steps, backup, tag format, warnings and projected
   peak), then confirm. A summary dialog reports processed/skipped/failed files
   and offers **Undo now**.

## Album grouping

- **Each folder is an album** (default).
- **Treat all files as one album**.
- **Manual groups:** create named groups, assign or unassign the current
  selection, rename or delete groups. In manual mode, ungrouped rows are skipped
  for album analysis and album apply with a visible warning.

## Toolbars and table

- The table groups files by folder: the path is shown once in each group header,
  which includes a selector to check or uncheck all of its rows (empty, partial
  or full), while each row shows only the file name and the full path is
  available as a hover tooltip.
- The table supports column sorting (rows are sorted within each folder),
  selection checkboxes, clipboard-free status reporting and interactive column
  resizing by dragging the handle on each header; widths are persisted in the
  settings JSON and **Reset columns** restores defaults.
- **Max track** and **Max album** compute the largest whole number of 1.5 dB
  steps that keeps the predicted peak at or below 0 dBFS (sample peak in Classic,
  true peak in R128). The result can be negative when a file already clips; the
  preview shows the projected peak.
- **Logs** opens the persistent event log viewer (errors, changes and
  analyses), with kind filters, refresh and confirmed clearing.
- **Import classic analysis…** imports `.m3g`/`.csv` files saved by the classic
  GUI. Import is only allowed in Classic mode; it validates size and file date,
  scans `global_gain`, marks imported rows and requires the normal preview
  before writing.

## Preferences

Settings are stored as JSON v1 in the OS configuration directory with atomic
writes. Theme (system/light/dark), language, analysis mode, target, jobs,
clipping policy, tag format, backup options, timestamps, wrap, reckless mode,
logs and window geometry are persisted. Folders are always scanned recursively,
both when dropped and from **Add folder**. Invalid or unknown settings fall back
to defaults with a warning without blocking startup.

**Analysis jobs** is limited to the range 1–N, where N is the number of detected
logical processors. The GUI shows the recommended maximum (75% rounded down,
with a minimum of 1), warns live when it is exceeded or when all threads are
used, and offers **Use recommended** to return to that value. If a saved
preference exceeds N on load, it is clamped to N and a warning is shown on the
main screen.

The language selector lists every exposed catalog: built-in English and Spanish
plus valid external catalogs with at least 95 % coverage.

## Shortcuts

`Ctrl+O` add files, `Ctrl+Shift+O` add folder, `Ctrl+T` analyze track, `Ctrl+U`
analyze album, `Ctrl+G` apply track, `Ctrl+B` apply album, `Ctrl+X` max no-clip
track, `Ctrl+L` max no-clip album, `Ctrl+Z` undo, `Ctrl+,` settings, `Delete`
remove selected, `Esc` cancel or close.
