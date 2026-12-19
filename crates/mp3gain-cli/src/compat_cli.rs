//! Parser y ejecución del modo de compatibilidad histórica.

use mp3gain_engine::{CompatIo, CompatOptions, run_compat_with_formats};

use crate::CliEnv;

const VERSION: &str = "1.6.2";

fn switch_char() -> char {
    if cfg!(windows) { '/' } else { '-' }
}

fn show_version(env: &mut CliEnv<'_>, program: &str) {
    let _ = writeln!(env.stderr, "{program} version {VERSION}");
}

fn print_banner(env: &mut CliEnv<'_>, program: &str) {
    show_version(env, program);
    let _ = writeln!(env.stderr, "copyright(c) 2001-2009 by Glen Sawyer");
    let _ = writeln!(
        env.stderr,
        "uses mpglib, which can be found at http://www.mpg123.de"
    );
}

fn err_usage(env: &mut CliEnv<'_>, program: &str) -> i32 {
    print_banner(env, program);
    let _ = writeln!(
        env.stderr,
        "Usage: {program} [options] <infile> [<infile 2> ...]"
    );
    let _ = writeln!(
        env.stderr,
        "  --use {}? or {}h for a full list of options",
        switch_char(),
        switch_char()
    );
    1
}

fn full_usage(env: &mut CliEnv<'_>, program: &str) -> i32 {
    print_banner(env, program);
    let sw = switch_char();
    let text = format!(
        "Usage: {program} [options] <infile> [<infile 2> ...]\n\
options:\n\
\t{sw}v - show version number\n\
\t{sw}g <i>  - apply gain i without doing any analysis\n\
\t{sw}l 0 <i> - apply gain i to channel 0 (left channel)\n\
\t          without doing any analysis (ONLY works for STEREO files,\n\
\t          not Joint Stereo)\n\
\t{sw}l 1 <i> - apply gain i to channel 1 (right channel)\n\
\t          without doing any analysis (ONLY works for STEREO files,\n\
\t          not Joint Stereo)\n\
\t{sw}e - skip Album analysis, even if multiple files listed\n\
\t{sw}r - apply Track gain automatically (all files set to equal loudness)\n\
\t{sw}k - automatically lower Track/Album gain to not clip audio\n\
\t{sw}a - apply Album gain automatically (files are all from the same\n\
\t              album: a single gain change is applied to all files, so\n\
\t              their loudness relative to each other remains unchanged,\n\
\t              but the average album loudness is normalized)\n\
\t{sw}m <i> - modify suggested MP3 gain by integer i\n\
\t{sw}d <n> - modify suggested dB gain by floating-point n\n\
\t{sw}c - ignore clipping warning when applying gain\n\
\t{sw}o - output is a database-friendly tab-delimited list\n\
\t{sw}t - mp3gain writes modified mp3 to temp file, then deletes original \n\
\t     instead of modifying bytes in original file (default)\n\
\t{sw}T - mp3gain directly modifies mp3 file (opposite of {sw}t)\n\
\t{sw}q - Quiet mode: no status messages\n\
\t{sw}p - Preserve original file timestamp\n\
\t{sw}x - Only find max. amplitude of file\n\
\t{sw}f - Assume input file is an MPEG 2 Layer III file\n\
\t     (i.e. don't check for mis-named Layer I or Layer II files)\n\
\t{sw}? or {sw}h - show this message\n\
\t{sw}s c - only check stored tag info (no other processing)\n\
\t{sw}s d - delete stored tag info (no other processing)\n\
\t{sw}s s - skip (ignore) stored tag info (do not read or write tags)\n\
\t{sw}s r - force re-calculation (do not read tag info)\n\
\t{sw}s i - use ID3v2 tag for MP3 gain info\n\
\t{sw}s a - use APE tag for MP3 gain info (default)\n\
\t{sw}u - undo changes made (based on stored tag info)\n\
\t{sw}w - \"wrap\" gain change if gain+change > 255 or gain+change < 0\n\
\t      (use \"{sw}? wrap\" switch for a complete explanation)\n\
If you specify {sw}r and {sw}a, only the second one will work\n\
If you do not specify {sw}c, the program will stop and ask before\n     applying gain change to a file that might clip\n"
    );
    let _ = env.stderr.write_all(text.as_bytes());
    0
}

fn wrap_explanation(env: &mut CliEnv<'_>) -> i32 {
    let sw = switch_char();
    let text = format!(
        "Here's the problem:\n\
The \"global gain\" field that mp3gain adjusts is an 8-bit unsigned integer, so\n\
the possible values are 0 to 255.\n\
\n\
MOST mp3 files (in fact, ALL the mp3 files I've examined so far) don't go\n\
over 230. So there's plenty of headroom on top-- you can increase the gain\n\
by 37dB (multiplying the amplitude by 76) without a problem.\n\
\n\
The problem is at the bottom of the range. Some encoders create frames with\n\
0 as the global gain for silent frames.\n\
What happens when you _lower_ the global gain by 1?\n\
Well, in the past, mp3gain always simply wrapped the result up to 255.\n\
That way, if you lowered the gain by any amount and then raised it by the\n\
same amount, the mp3 would always be _exactly_ the same.\n\
\n\
There are a few encoders out there, unfortunately, that create 0-gain frames\n\
with other audio data in the frame.\n\
As long as the global gain is 0, you'll never hear the data.\n\
But if you lower the gain on such a file, the global gain is suddenly _huge_.\n\
If you play this modified file, there might be a brief, very loud blip.\n\
\n\
So now the default behavior of mp3gain is to _not_ wrap gain changes.\n\
In other words,\n\
1) If the gain change would make a frame's global gain drop below 0,\n\
   then the global gain is set to 0.\n\
2) If the gain change would make a frame's global gain grow above 255,\n\
   then the global gain is set to 255.\n\
3) If a frame's global gain field is already 0, it is not changed, even if\n\
   the gain change is a positive number\n\
\n\
To use the original \"wrapping\" behavior, use the \"{sw}w\" switch.\n"
    );
    let _ = env.stderr.write_all(text.as_bytes());
    0
}

fn is_option(arg: &str) -> bool {
    if arg.len() < 2 {
        return false;
    }
    let first = arg.as_bytes()[0];
    if first == b'-' {
        let second = arg.as_bytes()[1];
        return second.is_ascii_alphabetic() || second == b'?';
    }
    if first == b'/' {
        if arg.len() == 2 {
            let second = arg.as_bytes()[1];
            return second.is_ascii_alphabetic() || second == b'?';
        }
        return cfg!(windows);
    }
    false
}

fn parse_leading_i32(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= bytes.len() {
        return 0;
    }
    let rest = &bytes[start..];
    let mut index = 0usize;
    let mut negative = false;
    if rest[index] == b'+' || rest[index] == b'-' {
        negative = rest[index] == b'-';
        index += 1;
    }
    let mut value: i64 = 0;
    let mut digits = 0usize;
    while index < rest.len() && rest[index].is_ascii_digit() {
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(rest[index] - b'0'));
        index += 1;
        digits += 1;
    }
    if digits == 0 {
        return 0;
    }
    let signed = if negative { -value } else { value };
    i32::try_from(signed).unwrap_or(if signed < 0 { i32::MIN } else { i32::MAX })
}

fn parse_leading_f64(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= bytes.len() {
        return 0.0;
    }
    let rest = &bytes[start..];
    let mut end = 0usize;
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_exp = false;
    let mut index = 0usize;
    if rest[index] == b'+' || rest[index] == b'-' {
        index += 1;
    }
    while index < rest.len() {
        let byte = rest[index];
        if byte.is_ascii_digit() {
            seen_digit = true;
            index += 1;
            end = index;
        } else if byte == b'.' && !seen_dot && !seen_exp {
            seen_dot = true;
            index += 1;
            end = index;
        } else if (byte == b'e' || byte == b'E') && seen_digit && !seen_exp {
            seen_exp = true;
            index += 1;
            if index < rest.len() && (rest[index] == b'+' || rest[index] == b'-') {
                index += 1;
            }
            end = index;
        } else {
            break;
        }
    }
    if !seen_digit {
        return 0.0;
    }
    std::str::from_utf8(&rest[..end])
        .ok()
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn consume_value(
    args: &[String],
    index: &mut usize,
    attached: &str,
    env: &mut CliEnv<'_>,
    program: &str,
) -> Result<String, i32> {
    if !attached.is_empty() {
        return Ok(attached.to_string());
    }
    if *index + 1 < args.len() {
        *index += 1;
        return Ok(args[*index].clone());
    }
    Err(err_usage(env, program))
}

/// Ejecuta el modo de compatibilidad con los argumentos restantes.
pub fn run_compat_cli(program: &str, args: &[String], env: &mut CliEnv<'_>) -> i32 {
    if args.is_empty() {
        return err_usage(env, program);
    }

    let mut options = CompatOptions::default();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        if is_option(arg) {
            let letter = arg.as_bytes()[1].to_ascii_uppercase();
            let attached = &arg[2..];
            match letter {
                b'A' => {
                    options.apply_track = false;
                    options.apply_album = true;
                }
                b'C' => options.ignore_clip_warning = true,
                b'D' => {
                    let value = match consume_value(args, &mut index, attached, env, program) {
                        Ok(value) => value,
                        Err(code) => return code,
                    };
                    options.db_gain_mod = parse_leading_f64(&value);
                }
                b'F' => options.reckless = true,
                b'G' => {
                    let value = match consume_value(args, &mut index, attached, env, program) {
                        Ok(value) => value,
                        Err(code) => return code,
                    };
                    options.direct_gain = true;
                    options.direct_single_channel_gain = false;
                    options.direct_gain_value = parse_leading_i32(&value);
                }
                b'H' | b'?' => {
                    let next_is_wrap = if !attached.is_empty() {
                        attached.starts_with('w') || attached.starts_with('W')
                    } else {
                        args.get(index + 1)
                            .is_some_and(|next| next.starts_with('w') || next.starts_with('W'))
                    };
                    if next_is_wrap {
                        return wrap_explanation(env);
                    }
                    return full_usage(env, program);
                }
                b'K' => options.auto_clip = true,
                b'L' => {
                    let (channel_text, value_text) = if !attached.is_empty() {
                        let value = match consume_value(args, &mut index, "", env, program) {
                            Ok(value) => value,
                            Err(code) => return code,
                        };
                        (attached.to_string(), value)
                    } else if index + 2 < args.len() {
                        let channel = args[index + 1].clone();
                        let value = args[index + 2].clone();
                        index += 2;
                        (channel, value)
                    } else {
                        return err_usage(env, program);
                    };
                    options.direct_single_channel_gain = true;
                    options.direct_gain = false;
                    options.which_channel = parse_leading_i32(&channel_text).max(0) as usize;
                    options.direct_gain_value = parse_leading_i32(&value_text);
                }
                b'M' => {
                    let value = match consume_value(args, &mut index, attached, env, program) {
                        Ok(value) => value,
                        Err(code) => return code,
                    };
                    options.mp3_gain_mod = parse_leading_i32(&value);
                }
                b'O' => options.database_format = true,
                b'P' => options.preserve_timestamps = true,
                b'Q' => options.quiet = true,
                b'R' => {
                    options.apply_track = true;
                    options.apply_album = false;
                }
                b'S' => {
                    let value = match consume_value(args, &mut index, attached, env, program) {
                        Ok(value) => value,
                        Err(code) => return code,
                    };
                    let choice = value
                        .as_bytes()
                        .first()
                        .copied()
                        .unwrap_or(0)
                        .to_ascii_uppercase();
                    match choice {
                        b'C' => options.check_tag_only = true,
                        b'D' => options.delete_tag = true,
                        b'S' => options.skip_tag = true,
                        b'R' => options.force_recalculate_tag = true,
                        b'U' => options.force_update_tag = true,
                        b'I' => options.use_id3 = true,
                        b'A' => options.use_id3 = false,
                        _ => return err_usage(env, program),
                    }
                }
                b'T' => {
                    options.using_temp = false;
                    options.direct_write_requested = true;
                }
                b'U' => options.undo_changes = true,
                b'V' => {
                    show_version(env, program);
                    return 0;
                }
                b'W' => options.wrap = true,
                b'X' => options.max_amplitude_only = true,
                b'E' => options.analysis_track = true,
                _ => {
                    let _ = writeln!(env.stderr, "I don't recognize option {arg}");
                }
            }
        } else {
            files.push(std::path::PathBuf::from(arg));
        }
        index += 1;
    }

    if options.direct_write_requested && !options.quiet {
        let _ = writeln!(
            env.stderr,
            "WARNING: direct write (-T) is not supported; using atomic write"
        );
    }

    let CliEnv {
        stdin,
        stdout,
        stderr,
        interactive,
    } = env;
    let mut read_line = || {
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line),
        }
    };
    let mut compat_io = CompatIo {
        stdout: *stdout,
        stderr: *stderr,
        interactive: *interactive,
        read_line: &mut read_line,
    };
    let formats = crate::format_registry();
    match run_compat_with_formats(&options, &files, &mut compat_io, &formats) {
        Ok(outcome) => {
            if outcome.success {
                0
            } else {
                1
            }
        }
        Err(error) => {
            let _ = writeln!(env.stderr, "error: {error}");
            1
        }
    }
}
