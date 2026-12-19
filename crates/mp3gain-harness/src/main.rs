//! Punto de entrada del binario `mp3gain-harness`.

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    mp3gain_harness::run_cli()
}
