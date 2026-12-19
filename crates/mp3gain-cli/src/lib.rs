//! Interfaz de línea de comandos del rewrite de MP3Gain.

#![forbid(unsafe_code)]

use std::io::{BufRead, Write};
use std::sync::Arc;

use mp3gain_aac::AacBackend;
use mp3gain_engine::{FormatRegistry, Mp3Backend};

pub mod compat_cli;
pub use mp3gain_i18n as i18n;
pub mod modern;

/// Entorno de entrada/salida de la CLI.
pub struct CliEnv<'a> {
    /// Entrada estándar.
    pub stdin: &'a mut dyn BufRead,
    /// Salida estándar.
    pub stdout: &'a mut dyn Write,
    /// Salida de error.
    pub stderr: &'a mut dyn Write,
    /// `true` si la entrada es interactiva.
    pub interactive: bool,
}

/// Construye el registro de formatos con el backend AAC y el de respaldo MP3.
#[must_use]
pub fn format_registry() -> FormatRegistry {
    FormatRegistry::new()
        .with_backend(Arc::new(AacBackend::new()))
        .with_backend(Arc::new(Mp3Backend::new()))
}

/// Ejecuta la CLI con los argumentos completos (incluido el nombre del
/// programa en `args[0]`) y devuelve el código de salida.
pub fn run(args: &[String], env: &mut CliEnv<'_>) -> i32 {
    if args.is_empty() {
        return compat_cli::run_compat_cli("mp3gain", &[], env);
    }
    let program = args[0].clone();
    let rest = &args[1..];
    let Some(first) = rest.first() else {
        return compat_cli::run_compat_cli(&program, rest, env);
    };
    if first == "--compat" {
        return compat_cli::run_compat_cli(&program, &rest[1..], env);
    }
    if matches!(
        first.as_str(),
        "analyze" | "apply" | "undo" | "tag" | "version" | "help" | "--help" | "--version"
    ) {
        return modern::run_modern(&program, first, &rest[1..], env);
    }
    compat_cli::run_compat_cli(&program, rest, env)
}

/// Ejecuta la CLI leyendo `std::env::args`.
pub fn run_from_env() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let stdin = std::io::stdin();
    let mut stdin_lock = stdin.lock();
    let stdout = std::io::stdout();
    let mut stdout_lock = stdout.lock();
    let stderr = std::io::stderr();
    let mut stderr_lock = stderr.lock();
    let interactive = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let mut env = CliEnv {
        stdin: &mut stdin_lock,
        stdout: &mut stdout_lock,
        stderr: &mut stderr_lock,
        interactive,
    };
    run(&args, &mut env)
}
