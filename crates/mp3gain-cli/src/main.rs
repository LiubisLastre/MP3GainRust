//! Punto de entrada del binario `mp3gain`.

#![forbid(unsafe_code)]

use std::io::{IsTerminal, Write as _};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let stdin = std::io::stdin();
    let mut stdin_lock = stdin.lock();
    let stdout = std::io::stdout();
    let mut stdout_lock = stdout.lock();
    let stderr = std::io::stderr();
    let mut stderr_lock = stderr.lock();
    let interactive = std::io::stdin().is_terminal();
    let mut env = mp3gain_cli::CliEnv {
        stdin: &mut stdin_lock,
        stdout: &mut stdout_lock,
        stderr: &mut stderr_lock,
        interactive,
    };
    let code = mp3gain_cli::run(&args, &mut env);
    let _ = stdout_lock.flush();
    let _ = stderr_lock.flush();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
