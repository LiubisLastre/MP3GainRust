//! Compila el vendor C/C++ de `mp3gain-aac` con el crate `cc`, sin CMake ni
//! autotools: FAAD2 2.7, las copias modificadas de `decoder.c`/`syntax.c` de
//! AACGain, mp4v2 r355 (`src`, `libplatform`, `libutil`) y `MP4MetaFile`, más
//! el shim FFI propio.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_by_extension(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_by_extension(&path, extension, out);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            out.push(path);
        }
    }
}

fn add_msvc_defines(build: &mut cc::Build, is_msvc: bool) {
    if is_msvc {
        build.define("_CRT_SECURE_NO_WARNINGS", None);
        build.define("_CRT_NONSTDC_NO_WARNINGS", None);
        build.define("_SCL_SECURE_NO_WARNINGS", None);
        build.flag_if_supported("/EHsc");
    }
}

fn add_common_includes(build: &mut cc::Build, manifest_dir: &Path, vendor: &Path) {
    build.include(vendor.join("faad2"));
    build.include(vendor.join("faad2").join("libfaad"));
    build.include(vendor.join("faad2").join("include"));
    build.include(vendor.join("mp4v2").join("include"));
    build.include(vendor.join("mp4v2"));
    build.include(vendor.join("aacgain"));
    build.include(manifest_dir.join("shim"));
}

fn main() {
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR no definido"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR no definido"));
    let vendor = manifest_dir.join("vendor");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let is_windows = target_os == "windows";
    let is_msvc = target_env == "msvc";

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shim");
    println!("cargo:rerun-if-changed=vendor");

    if !vendor.join("faad2").is_dir() || !vendor.join("mp4v2").is_dir() {
        panic!("falta el vendor de FAAD2/mp4v2 en {}", vendor.display());
    }

    // 1. Shim C++ (avisos activados; es código propio).
    let mut shim = cc::Build::new();
    shim.cpp(true);
    shim.cargo_metadata(false);
    shim.pic(true);
    shim.warnings(true);
    add_common_includes(&mut shim, &manifest_dir, &vendor);
    add_msvc_defines(&mut shim, is_msvc);
    if !is_msvc {
        // Las cabeceras internas de mp4v2 incluidas por MP4MetaFile.h tienen
        // parámetros sin usar; el código del shim sí se compila con avisos.
        shim.flag_if_supported("-Wno-unused-parameter");
    }
    shim.file(manifest_dir.join("shim").join("mp3gain_aac_ffi.cpp"));
    shim.compile("mp3gain_aac_shim");

    // 2. mp4v2 r355 + MP4MetaFile (C++). La selección de archivos *_win32.cpp o
    //    *_posix.cpp depende del SO objetivo; los archivos comunes no llevan
    //    sufijo.
    let mut mp4v2_files = Vec::new();
    collect_by_extension(&vendor.join("mp4v2").join("src"), "cpp", &mut mp4v2_files);
    let mut platform_files = Vec::new();
    collect_by_extension(
        &vendor.join("mp4v2").join("libplatform"),
        "cpp",
        &mut platform_files,
    );
    for file in platform_files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if name.ends_with("_win32.cpp") && !is_windows {
            continue;
        }
        if name.ends_with("_posix.cpp") && is_windows {
            continue;
        }
        mp4v2_files.push(file);
    }
    collect_by_extension(
        &vendor.join("mp4v2").join("libutil"),
        "cpp",
        &mut mp4v2_files,
    );
    mp4v2_files.push(vendor.join("aacgain").join("MP4MetaFile.cpp"));

    let mut mp4v2 = cc::Build::new();
    mp4v2.cpp(true);
    mp4v2.cargo_metadata(false);
    mp4v2.pic(true);
    mp4v2.warnings(false);
    add_common_includes(&mut mp4v2, &manifest_dir, &vendor);
    add_msvc_defines(&mut mp4v2, is_msvc);
    for file in &mp4v2_files {
        mp4v2.file(file);
    }
    mp4v2.compile("mp3gain_aac_mp4v2");

    // 3. Copias modificadas de AACGain (decoder.c/syntax.c), en C.
    let mut aacgain = cc::Build::new();
    aacgain.cargo_metadata(false);
    aacgain.pic(true);
    aacgain.warnings(false);
    add_common_includes(&mut aacgain, &manifest_dir, &vendor);
    aacgain.define("HAVE_CONFIG_H", None);
    aacgain.define("HAVE_MEMCPY", None);
    add_msvc_defines(&mut aacgain, is_msvc);
    aacgain.file(vendor.join("aacgain").join("decoder.c"));
    aacgain.file(vendor.join("aacgain").join("syntax.c"));
    aacgain.compile("mp3gain_aac_aacgain");

    // 4. FAAD2 2.7 libfaad, en C.
    let mut faad2_files = Vec::new();
    collect_by_extension(&vendor.join("faad2").join("libfaad"), "c", &mut faad2_files);
    let mut faad2 = cc::Build::new();
    faad2.cargo_metadata(false);
    faad2.pic(true);
    faad2.warnings(false);
    add_common_includes(&mut faad2, &manifest_dir, &vendor);
    faad2.define("HAVE_CONFIG_H", None);
    faad2.define("HAVE_MEMCPY", None);
    add_msvc_defines(&mut faad2, is_msvc);
    for file in &faad2_files {
        faad2.file(file);
    }
    faad2.compile("mp3gain_aac_faad2");

    // Enlazado manual para fijar el orden (shim -> mp4v2 -> aacgain -> faad2) y
    // la biblioteca estándar de C++ al final.
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=mp3gain_aac_shim");
    println!("cargo:rustc-link-lib=static=mp3gain_aac_mp4v2");
    println!("cargo:rustc-link-lib=static=mp3gain_aac_aacgain");
    println!("cargo:rustc-link-lib=static=mp3gain_aac_faad2");

    if is_windows {
        println!("cargo:rustc-link-lib=dylib=ws2_32");
    }
    if !is_msvc {
        if target_os == "macos" || target_os == "ios" {
            println!("cargo:rustc-link-lib=dylib=c++");
        } else {
            println!("cargo:rustc-link-lib=dylib=stdc++");
        }
        if target_os != "macos" && target_os != "ios" {
            println!("cargo:rustc-link-lib=dylib=m");
        }
    }
}
