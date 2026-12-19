# Classic CLI

The `mp3gain` binary keeps a compatibility mode that reproduces the historical
MP3Gain/AACGain command-line interface. It is selected automatically when the
first argument is not a modern subcommand, or explicitly with `--compat`.

```sh
mp3gain [classic options] <files...>
mp3gain --compat [classic options] <files...>
```

Classic mode never runs EBU R128 analysis and preserves the historical output,
exit codes and tabulated `-o` columns.

## Common options

| Option | Effect |
|---|---|
| `-r` | Analyze and apply track gain. |
| `-a` | Analyze and apply album gain. |
| `-x` | Measure maximum amplitude only. |
| `-k` | Lower the gain automatically to avoid clipping. |
| `-c` | Ignore clipping warnings. |
| `-g N` | Apply a constant `global_gain` change of N steps. |
| `-l I J` | Apply per-channel steps (stereo only; left/right). |
| `-u` | Undo using the stored undo tag. |
| `-s c` / `-s d` | Check or delete ReplayGain tags. |
| `-s r` / `-s u` | Report or set ReplayGain tags. |
| `-o` | Tab-separated output for scripts. |
| `-p` | Preserve file timestamps. |
| `-m` | Treat all files as one album. |
| `-e` | Skip album analysis even with multiple files. |
| `-f` | Reckless mode for misidentified MPEG Layer I/II files. |
| `-w` | Historical wrap flag (not enabled for AAC). |
| `-q` | Quiet output. |
| `/t`, `/f` | Accepted and handled as documented for compatibility. |

Examples:

```sh
mp3gain -q -s c -o song.mp3
mp3gain -r -k -p song.mp3
mp3gain -a -q album/*.mp3
```

## Output and exit codes

The tabulated `-o` format keeps the column names and order of MP3Gain 1.6.2, so
existing scripts continue to work. Missing values in `-s c` are emitted as
`NA`, and the album summary line uses `Album` as the file name.

Exit code `0` means success and non-zero means an error. In modern subcommands
the meanings are `0` success, `1` processing error, `2` usage error and `3`
authentication/confirmation or missing-undo conditions as documented by the
integration tests.

## Safety

All writes use a temporary file in the same directory, post-write verification
and an atomic rename. A failure or cancellation leaves the original file
untouched and no temporary files behind.
