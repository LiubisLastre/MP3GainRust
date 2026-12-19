//! Recursos de Windows (icono y versión) para el ejecutable de la GUI.

use std::path::PathBuf;

fn main() {
    let icon =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/mp3gain.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    #[cfg(windows)]
    {
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(icon.to_string_lossy().as_ref());
        resource.set("ProductName", "MP3Gain");
        resource.set(
            "FileDescription",
            "MP3Gain GUI — lossless ReplayGain normalizer",
        );
        resource.set("CompanyName", "Liubis Lastre");
        resource.set(
            "LegalCopyright",
            "Copyright (C) 2026 Liubis Lastre; GPL-2.0-or-later; MP3Gain Rust, fork based on MP3Gain by Glen Sawyer and AACGain by David Lasker",
        );
        resource.set("ProductVersion", &version);
        resource.set("FileVersion", &version);
        if let Err(error) = resource.compile_for("mp3gain-gui") {
            eprintln!("no se pudieron incrustar los recursos de Windows: {error}");
            std::process::exit(1);
        }
    }
}
